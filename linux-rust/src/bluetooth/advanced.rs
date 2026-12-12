//! AirPods' classic-Bluetooth ATT settings, based on the Android implementation.
//! A single channel is retained per device; a timeout poisons that channel so
//! a late response cannot be mistaken for an answer to a later write.
use bluer::l2cap::{SeqPacket, Socket, SocketAddr};
use bluer::{Address, AddressType};
use std::collections::{BTreeMap, HashMap};
use std::io::ErrorKind;
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::sync::{Mutex, OwnedMutexGuard};

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum Profile {
    Transparency,
    Hearing,
}

impl Profile {
    fn handle(self) -> u16 {
        match self {
            Self::Transparency => 0x18,
            Self::Hearing => 0x2a,
        }
    }
    fn min_len(self) -> usize {
        match self {
            Self::Transparency => 100,
            Self::Hearing => 104,
        }
    }

    pub fn band_max(self) -> f32 {
        match self {
            Self::Transparency => 100.0,
            Self::Hearing => 120.0,
        }
    }

    pub fn editable(self, data: &[u8]) -> bool {
        data.len() >= self.min_len() && (self == Self::Transparency || data.starts_with(&[2, 2]))
    }
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub loud: Result<bool, String>,
    pub transparency: Result<Vec<u8>, String>,
    pub hearing: Result<Vec<u8>, String>,
}

pub fn float_at(data: &[u8], offset: usize) -> Option<f32> {
    let bytes: [u8; 4] = data.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    let value = f32::from_le_bytes(bytes);
    value.is_finite().then_some(value)
}

/// Only offsets and ranges represented by the Android UI are writable.
pub fn valid_field(profile: Profile, offset: usize, value: f32) -> bool {
    if !value.is_finite() {
        return false;
    }
    match offset {
        4..=32 | 52..=80 if offset.is_multiple_of(4) => (0.0..=profile.band_max()).contains(&value),
        36 | 40 | 84 | 88 => (-1.0..=1.0).contains(&value),
        44 | 92 => value == 0.0 || value == 1.0,
        48 | 96 | 100 => (0.0..=1.0).contains(&value),
        0 if profile == Profile::Transparency => value == 0.0 || value == 1.0,
        _ => false,
    }
}

pub type Changes = BTreeMap<usize, f32>;

// Apply only the edited fields to the latest record. The other ear, unused
// bytes and changes made on another device since Load must survive the write.
fn update_fields(profile: Profile, mut data: Vec<u8>, changes: &Changes) -> Result<Vec<u8>, String> {
    if data.len() < profile.min_len()
        || changes.keys().any(|offset| offset.checked_add(4).is_none_or(|end| end > data.len()))
    {
        return Err("The AirPods returned an incomplete settings record; nothing was changed.".into());
    }
    if changes.is_empty() || changes.iter().any(|(&offset, &value)| !valid_field(profile, offset, value))
    {
        return Err("This value is outside the supported range.".into());
    }
    if !profile.editable(&data) {
        return Err("Hearing aid adjustments are locked. Reload to check enrollment.".into());
    }
    if profile == Profile::Hearing {
        // Android changes this length byte from 0x60 to 0x64 when writing.
        data[2] = 0x64;
    }
    for (&offset, &value) in changes {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    Ok(data)
}

fn matches_changes(data: &[u8], changes: &Changes) -> bool {
    changes.iter().all(|(&offset, &value)| {
        float_at(data, offset).is_some_and(|current| (current - value).abs() <= 0.0001)
    })
}

struct Att {
    socket: SeqPacket,
    operation: Arc<Mutex<()>>,
    usable: AtomicBool,
}
static CHANNELS: LazyLock<Mutex<HashMap<String, Arc<Att>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub async fn forget(mac: &str) {
    CHANNELS.lock().await.remove(mac);
}

async fn forget_if_same(mac: &str, att: &Arc<Att>) {
    let mut channels = CHANNELS.lock().await;
    if channels.get(mac).is_some_and(|current| Arc::ptr_eq(current, att)) {
        channels.remove(mac);
    }
}

async fn channel(mac: &str) -> Result<Arc<Att>, String> {
    let mut channels = CHANNELS.lock().await;
    if let Some(att) = channels.get(mac)
        && att.usable.load(Ordering::Acquire)
    {
        return Ok(att.clone());
    }
    channels.remove(mac);
    let att = Arc::new(Att::connect(mac).await?);
    channels.insert(mac.to_string(), att.clone());
    Ok(att)
}

impl Att {
    async fn open_socket(target: SocketAddr) -> std::io::Result<SeqPacket> {
        // On Linux the socket can become writable before L2CAP has assigned
        // the peer's channel ID. Sending a request then fails with ENOTCONN.
        let socket = Socket::new_seq_packet()?.connect(target).await?;
        while socket.peer_addr()?.cid == 0 {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        Ok(socket)
    }

    async fn connect(mac: &str) -> Result<Self, String> {
        let address: Address = mac.parse().map_err(|_| "Invalid AirPods address".to_string())?;
        let target = SocketAddr::new(address, AddressType::BrEdr, 0x001f);
        // A previous client can leave the AirPods' single ATT slot occupied
        // briefly. Never reconnect Bluetooth automatically while audio plays.
        for attempt in 0..5 {
            match tokio::time::timeout(Duration::from_secs(10), Self::open_socket(target)).await {
                Ok(Ok(socket)) => {
                    return Ok(Self {
                        socket,
                        operation: Arc::new(Mutex::new(())),
                        usable: AtomicBool::new(true),
                    });
                }
                Ok(Err(e))
                    if matches!(
                        e.kind(),
                        ErrorKind::ConnectionRefused
                            | ErrorKind::NotConnected
                            | ErrorKind::ConnectionReset
                    ) =>
                {
                    if attempt == 4 {
                        log::warn!("AirPods settings channel unavailable: {e}");
                        return Err("The AirPods settings connection is unavailable. Try reloading or reconnecting.".into());
                    }
                    tokio::time::sleep(Duration::from_millis(250 * (attempt + 1))).await;
                }
                Ok(Err(e)) => return Err(format!("Could not connect to AirPods settings: {e}")),
                Err(_) => return Err("The AirPods settings connection timed out.".into()),
            }
        }
        unreachable!()
    }

    async fn request(&self, pdu: &[u8], expected: u8) -> Result<Vec<u8>, String> {
        if !self.usable.load(Ordering::Acquire) {
            return Err("AirPods settings connection closed; reload to reconnect.".into());
        }
        self.socket.send(pdu).await.map_err(|e| {
            self.usable.store(false, Ordering::Release);
            format!("AirPods settings request failed: {e}")
        })?;
        let response = tokio::time::timeout(Duration::from_secs(5), async {
            let mut buf = [0u8; 1024];
            loop {
                let n = self.socket.recv(&mut buf).await.map_err(|e| {
                    self.usable.store(false, Ordering::Release);
                    format!("AirPods settings response failed: {e}")
                })?;
                if n == 0 {
                    self.usable.store(false, Ordering::Release);
                    return Err("AirPods closed the settings connection.".to_string());
                }
                match buf[0] {
                    0x1b | 0x1d => continue,
                    0x01 if n >= 5 && buf[1] == pdu[0] && buf[2..4] == pdu[1..3] => {
                        return Err(format!(
                            "AirPods rejected this setting (ATT error 0x{:02x}).",
                            buf[4]
                        ));
                    }
                    opcode if opcode == expected => return Ok(buf[1..n].to_vec()),
                    _ => {
                        self.usable.store(false, Ordering::Release);
                        return Err("AirPods returned an unexpected settings response.".to_string());
                    }
                }
            }
        })
        .await;
        match response {
            Ok(result) => result,
            Err(_) => {
                self.usable.store(false, Ordering::Release);
                Err("AirPods did not respond to the settings request; reload to reconnect.".into())
            }
        }
    }

    async fn read(&self, handle: u16) -> Result<Vec<u8>, String> {
        self.request(&[0x0a, handle as u8, (handle >> 8) as u8], 0x0b).await
    }
    async fn write(&self, handle: u16, data: &[u8]) -> Result<(), String> {
        let mut pdu = vec![0x12, handle as u8, (handle >> 8) as u8];
        pdu.extend_from_slice(data);
        self.request(&pdu, 0x13).await.map(|_| ())
    }
}

fn decode_loud(value: &[u8]) -> Result<bool, String> {
    match value.first() {
        Some(0) => Ok(false),
        Some(1) => Ok(true),
        _ => Err("AirPods returned an unrecognized loud sound reduction setting.".into()),
    }
}

/// Explicit user action only. BlueZ may hold the AirPods' only classic ATT
/// channel. Reconnecting releases it, but also briefly stops Bluetooth audio.
pub async fn reconnect_and_load(mac: &str) -> Result<Snapshot, String> {
    let addr: Address = mac.parse().map_err(|_| "Invalid AirPods address".to_string())?;
    let session = bluer::Session::new().await.map_err(|e| format!("Can't reach Bluetooth: {e}"))?;
    let adapter =
        session.default_adapter().await.map_err(|_| "No Bluetooth adapter found".to_string())?;
    let device = adapter.device(addr).map_err(|e| format!("Unknown device: {e}"))?;
    forget(mac).await;
    if device.is_connected().await.map_err(|e| format!("Can't check AirPods connection: {e}"))? {
        let result = tokio::time::timeout(Duration::from_secs(10), device.disconnect()).await;
        if !matches!(result, Ok(Ok(()))) && device.is_connected().await.unwrap_or(false) {
            return Err("Could not disconnect the AirPods. Try again when audio is idle.".into());
        }
        // Allow the controller to release the old link before reconnecting.
        tokio::time::sleep(Duration::from_millis(1200)).await;
    }
    super::discovery::connect_device(addr).await?;
    tokio::time::sleep(Duration::from_millis(800)).await;
    load(mac).await
}

pub async fn load(mac: &str) -> Result<Snapshot, String> {
    async fn profile(att: &Att, p: Profile) -> Result<Vec<u8>, String> {
        let data = att.read(p.handle()).await?;
        if data.len() < p.min_len() {
            return Err("AirPods returned an incomplete settings record.".into());
        }
        if p == Profile::Hearing && (data[0] != 0x02 || !matches!(data[1], 0x00 | 0x02)) {
            return Err("Unrecognized hearing settings format.".into());
        }
        Ok(data)
    }
    for attempt in 0..2 {
        let att = channel(mac).await?;
        let operation = att.operation.lock().await;
        let loud = att.read(0x1b).await.and_then(|v| decode_loud(&v));
        // Do not turn one closed connection into three misleading errors.
        if !att.usable.load(Ordering::Acquire) {
            let error = loud.err().unwrap_or_else(|| "AirPods settings connection closed.".into());
            drop(operation);
            forget_if_same(mac, &att).await;
            drop(att);
            log::warn!("Settings channel failed: {error}");
            if attempt == 0 {
                continue;
            }
            return Err(format!("{error} Disconnect and reconnect the AirPods, then reload."));
        }
        let transparency = profile(&att, Profile::Transparency).await;
        let hearing = if att.usable.load(Ordering::Acquire) {
            profile(&att, Profile::Hearing).await
        } else {
            Err(transparency
                .as_ref()
                .err()
                .cloned()
                .unwrap_or_else(|| "AirPods settings connection closed.".into()))
        };
        if !att.usable.load(Ordering::Acquire) {
            let error = transparency
                .as_ref()
                .err()
                .or_else(|| hearing.as_ref().err())
                .cloned()
                .unwrap_or_else(|| "AirPods settings connection closed.".into());
            drop(operation);
            forget_if_same(mac, &att).await;
            drop(att);
            log::warn!("Settings channel failed: {error}");
            if attempt == 0 {
                continue;
            }
            return Err(format!("{error} Disconnect and reconnect the AirPods, then reload."));
        }
        return Ok(Snapshot { loud, transparency, hearing });
    }
    unreachable!()
}

// A channel can expire while the user edits the equalizer. Retry a failed
// initial read once, keeping the transaction locked through readback. Never
// replay an unconfirmed write (the AirPods may already have accepted it).
async fn read_before_write(
    mac: &str,
    handle: u16,
) -> Result<(Arc<Att>, OwnedMutexGuard<()>, Vec<u8>), String> {
    let mut retried = false;
    loop {
        let att = channel(mac).await?;
        let operation = att.operation.clone().lock_owned().await;
        match att.read(handle).await {
            Ok(data) => return Ok((att, operation, data)),
            Err(error) if !retried && !att.usable.load(Ordering::Acquire) => {
                log::warn!("Reopening the AirPods settings channel before saving: {error}");
                forget_if_same(mac, &att).await;
                retried = true;
            }
            Err(error) => return Err(error),
        }
    }
}

pub async fn set_loud(mac: &str, enabled: bool) -> Result<bool, String> {
    let (att, _operation, data) = read_before_write(mac, 0x1b).await?;
    decode_loud(&data)?;
    att.write(0x1b, &[u8::from(enabled)]).await?;
    for _ in 0..3 {
        let actual = decode_loud(&att.read(0x1b).await?)?;
        if actual == enabled {
            return Ok(actual);
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    Err("AirPods did not confirm loud sound reduction; refresh to check its status.".into())
}

pub async fn set_fields(mac: &str, profile: Profile, changes: Changes) -> Result<Vec<u8>, String> {
    let (att, _operation, existing) = read_before_write(mac, profile.handle()).await?;
    let updated = update_fields(profile, existing.clone(), &changes)?;
    if matches_changes(&existing, &changes) {
        return Ok(existing);
    }
    att.write(profile.handle(), &updated).await?;
    for _ in 0..3 {
        let actual = att.read(profile.handle()).await?;
        if profile.editable(&actual) && matches_changes(&actual, &changes) {
            return Ok(actual);
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    Err("AirPods did not confirm every change. Reload to check what was saved.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update_field(
        profile: Profile,
        data: Vec<u8>,
        offset: usize,
        value: f32,
    ) -> Result<Vec<u8>, String> {
        update_fields(profile, data, &Changes::from([(offset, value)]))
    }

    #[test]
    fn equalizer_batch_preserves_unedited_bytes_and_checks_both_ears() {
        let data: Vec<u8> = (0..110).collect();
        let changes = Changes::from([(4, 8.5), (32, 50.0), (52, 18.0), (96, 0.25)]);
        let mut edited = update_fields(Profile::Transparency, data.clone(), &changes).unwrap();
        assert!(matches_changes(&edited, &changes));
        for offset in [0..4, 8..32, 36..52, 56..96, 100..110] {
            assert_eq!(edited[offset.clone()], data[offset]);
        }
        edited[52..56].copy_from_slice(&0.0f32.to_le_bytes());
        assert!(!matches_changes(&edited, &changes));
        let invalid = Changes::from([(4, 40.0), (52, 101.0)]);
        assert!(update_fields(Profile::Transparency, data, &invalid).is_err());
    }
    #[test]
    fn edits_only_requested_float_and_required_hearing_length() {
        let mut data = vec![0x55; 110];
        data[0..4].copy_from_slice(&[2, 2, 0x60, 0]);
        let result = update_field(Profile::Hearing, data.clone(), 36, 0.75).unwrap();
        data[2] = 0x64;
        data[36..40].copy_from_slice(&0.75f32.to_le_bytes());
        assert_eq!(result, data);
        assert_eq!(float_at(&result, 36), Some(0.75));
    }
    #[test]
    fn rejects_invalid_and_incomplete_values() {
        assert!(update_field(Profile::Hearing, vec![0; 104], 36, 0.5).is_err());
        assert!(update_field(Profile::Transparency, vec![0; 99], 36, 0.5).is_err());
        assert!(update_field(Profile::Transparency, vec![0; 100], 100, 0.5).is_err());
        assert!(update_field(Profile::Transparency, vec![0; 100], 36, f32::NAN).is_err());
        assert!(update_field(Profile::Transparency, vec![0; 100], 48, -0.1).is_err());
        assert!(decode_loud(&[2]).is_err());
    }
    #[test]
    fn transparency_edits_preserve_every_other_value() {
        let original: Vec<u8> = (0..104).collect();
        let changed = update_field(Profile::Transparency, original.clone(), 48, 0.5).unwrap();
        assert_eq!(&changed[..48], &original[..48]);
        assert_eq!(&changed[52..], &original[52..]);
        assert_eq!(float_at(&changed, 48), Some(0.5));
    }
    #[tokio::test]
    async fn unapplied_write_is_not_replayed() {
        let mac = "mock-lost-ack";
        let peer = mock_channel(mac).await;
        let airpods = async {
            let mut buf = [0u8; 128];
            let n = peer.recv(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], &[0x0a, 0x18, 0]);
            let mut reply = vec![0; 105];
            reply[0] = 0x0b;
            peer.send(&reply).await.unwrap();
            let n = peer.recv(&mut buf).await.unwrap();
            assert_eq!(n, 107);
            assert_eq!(&buf[..3], &[0x12, 0x18, 0]);
            let next = mock_channel(mac).await;
            peer.send(&[]).await.unwrap();
            next
        };
        let (result, next) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(set_fields(mac, Profile::Transparency, Changes::from([(8, 25.0)])), airpods)
        })
        .await
        .unwrap();
        assert!(result.is_err());
        assert_eq!(next.try_recv(&mut [0u8; 128]).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        forget(mac).await;
    }

    // Exercise the actual request/response code without writing a hearing
    // profile to physical headphones. A local packet pair keeps PDU boundaries.
    async fn mock_channel(mac: &str) -> tokio::net::UnixDatagram {
        use std::os::fd::IntoRawFd;
        let (client, peer) = std::os::unix::net::UnixDatagram::pair().unwrap();
        client.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        // SAFETY: a valid nonblocking packet socket is transferred exactly once.
        let socket = unsafe { SeqPacket::from_raw_fd(client.into_raw_fd()) }.unwrap();
        let att = Att { socket, operation: Arc::new(Mutex::new(())), usable: AtomicBool::new(true) };
        CHANNELS.lock().await.insert(mac.to_owned(), Arc::new(att));
        tokio::net::UnixDatagram::from_std(peer).unwrap()
    }

    #[tokio::test]
    async fn apply_recovers_stale_read_then_writes_once_and_verifies_all_bands() {
        let mac = "mock-equalizer";
        let stale = mock_channel(mac).await;
        let changes = Changes::from([(4, 30.0), (80, 12.5)]);
        let airpods = async {
            let mut buf = [0u8; 128];
            let n = stale.recv(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], &[0x0a, 0x18, 0]);
            let peer = mock_channel(mac).await;
            stale.send(&[]).await.unwrap();
            let n = peer.recv(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], &[0x0a, 0x18, 0]);
            let mut reply = vec![0; 105];
            reply[0] = 0x0b;
            // A setting changed on the device since the user opened the page.
            reply[37..41].copy_from_slice(&0.6f32.to_le_bytes());
            peer.send(&reply).await.unwrap();
            let n = peer.recv(&mut buf).await.unwrap();
            assert_eq!(n, 107);
            assert_eq!(&buf[..3], &[0x12, 0x18, 0]);
            assert_eq!(float_at(&buf[3..], 4), Some(30.0));
            assert_eq!(float_at(&buf[3..], 80), Some(12.5));
            assert_eq!(float_at(&buf[3..], 36), Some(0.6));
            peer.send(&[0x13]).await.unwrap();
            // First readback only confirms one band. Wait for the second.
            reply[5..9].copy_from_slice(&30f32.to_le_bytes());
            for right in [0.0f32, 12.5] {
                let n = peer.recv(&mut buf).await.unwrap();
                assert_eq!(&buf[..n], &[0x0a, 0x18, 0]);
                reply[81..85].copy_from_slice(&right.to_le_bytes());
                peer.send(&reply).await.unwrap();
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(set_fields(mac, Profile::Transparency, changes), airpods)
        })
        .await
        .unwrap();
        let saved = result.unwrap();
        assert_eq!(float_at(&saved, 80), Some(12.5));
        forget(mac).await;
    }

    #[tokio::test]
    #[ignore = "requires connected AirPods and opens a read-only ATT channel"]
    async fn live_read_only_probe() {
        let mac = std::env::var("LIBREPODS_TEST_MAC").expect("set LIBREPODS_TEST_MAC");
        let result = load(&mac).await.expect("ATT connection");
        println!(
            "loud: {:?}; transparency: {:?}; hearing: {:?}",
            result.loud.as_ref().map(|_| "read"),
            result.transparency.as_ref().map(|v| v.len()),
            result.hearing.as_ref().map(|v| v.len())
        );
        let att = channel(&mac).await.expect("ATT connection");
        let _operation = att.operation.lock().await;
        let raw = att.read(Profile::Hearing.handle()).await.expect("hearing read");
        println!("hearing record length: {}, header: {:02x?}", raw.len(), &raw[..raw.len().min(4)]);
        drop(_operation);
        // Reproduce a channel that died between UI operations: load must
        // discard it, reconnect and successfully read again.
        att.socket.shutdown(std::net::Shutdown::Both).expect("close test channel");
        drop(att);
        let recovered = load(&mac).await.expect("recover stale ATT channel");
        assert!(recovered.loud.is_ok());
        assert!(recovered.transparency.is_ok());
        assert!(recovered.hearing.is_ok());
        forget(&mac).await;
    }
}
