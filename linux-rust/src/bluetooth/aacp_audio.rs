//! AACP framing for the AirPods proprietary hi-res microphone stream
//! (AAC-ELD @ 64 kHz, message_type 0x58 over L2CAP PSM 0x1001).

/// type-0x58 audio SDU layout: 22-byte header, then N x [ts:u32 LE][len:u8][au].
const TYPE58_HEADER_LEN: usize = 22;

#[inline]
fn u16le(b: &[u8], off: usize) -> u16 {
    (b[off] as u16) | ((b[off + 1] as u16) << 8)
}

/// Predicate for 0x58 *audio* frames (subtype 0x0001)
#[inline]
pub fn is_audio(sdu: &[u8]) -> bool {
    sdu.len() >= 8
        && sdu[0] == 0x04
        && sdu[2] == 0x04
        && u16le(sdu, 4) == 0x58
        && u16le(sdu, 6) == 0x0001
}

/// Walk the sub-frames of one 0x58 audio SDU, invoking `emit` per AAC-ELD AU.
/// Returns the number of AUs emitted
pub fn demux_type58(sdu: &[u8], mut emit: impl FnMut(&[u8])) -> usize {
    let mut off = TYPE58_HEADER_LEN;
    let mut n = 0;

    while off + 5 <= sdu.len() {
        let au_len = sdu[off + 4] as usize;
        let start = off + 5;
        let end = start + au_len;

        if end > sdu.len() {
            break;
        }
        emit(&sdu[start..end]);
        n += 1;
        off = end;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_and_demuxes_audio_without_reading_past_truncated_data() {
        let mut packet = vec![0; 22];
        packet[0] = 4; packet[2] = 4; packet[4] = 0x58; packet[6] = 1;
        packet.extend_from_slice(&[0, 0, 0, 0, 3, 1, 2, 3, 0, 0, 0, 0, 4, 9]);
        assert!(is_audio(&packet));
        let mut units = Vec::new();
        assert_eq!(demux_type58(&packet, |au| units.push(au.to_vec())), 1);
        assert_eq!(units, vec![vec![1, 2, 3]]);
        assert!(!is_audio(&packet[..7]));
        assert!(!is_audio(&[0, 0, 0, 0, 0x58, 0, 1, 0]));
    }
}
