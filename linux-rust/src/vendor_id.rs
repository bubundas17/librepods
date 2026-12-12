//! System-wide BlueZ DeviceID setting. Changes require administrator approval.
use std::process::Command;

const CONFIG: &str = "/etc/bluetooth/main.conf";
const APPLE_ID: &str = "bluetooth:004c:0000:0000";
const HELPER: &str = include_str!("vendor_id.py");

fn parse_status(content: &str) -> Result<bool, String> {
    let mut general = false;
    let mut found_general = false;
    let mut value = None;
    for line in content.lines().map(str::trim) {
        if line.starts_with('#') || line.starts_with(';') || line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            let section = line.split_once(']').map(|(s, _)| &s[1..]);
            general = section == Some("General");
            if general && std::mem::replace(&mut found_general, true) {
                return Err("Multiple [General] sections in Bluetooth configuration".into());
            }
        } else if general && let Some((key, id)) = line.split_once('=') && key.trim() == "DeviceID" {
            if value.replace(id.trim()).is_some() {
                return Err("Multiple DeviceID settings in Bluetooth configuration".into());
            }
        }
    }
    if !found_general {
        return Err("Bluetooth configuration has no [General] section".into());
    }
    Ok(value.is_some_and(|id| id.eq_ignore_ascii_case(APPLE_ID)))
}

pub fn status() -> Result<bool, String> {
    let content = std::fs::read_to_string(CONFIG)
        .map_err(|e| format!("Cannot read Bluetooth configuration: {e}"))?;
    parse_status(&content)
}

pub fn apply(enabled: bool) -> Result<bool, String> {
    let output = Command::new("/usr/bin/pkexec")
        .args(["/usr/bin/python3", "-I", "-c", HELPER, if enabled { "enable" } else { "disable" }])
        .output()
        .map_err(|e| format!("Could not request administrator authorization: {e}"))?;
    if !output.status.success() {
        let details = String::from_utf8_lossy(&output.stderr);
        let details = details.trim();
        return Err(if output.status.code() == Some(126) || details.is_empty() {
            "Administrator authorization was cancelled or denied.".into()
        } else {
            format!("Could not change Bluetooth Device ID: {details}")
        });
    }
    let actual = status()?;
    if actual != enabled {
        return Err("Bluetooth Device ID did not change as requested.".into());
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_general_device_id() {
        assert_eq!(parse_status("[General]\n#DeviceID = bluetooth:004C:0000:0000\n[Other]\nDeviceID=bluetooth:004C:0000:0000\n"), Ok(false));
        assert_eq!(parse_status("[General]\nDeviceID = bluetooth:004C:0000:0000\n"), Ok(true));
        assert_eq!(parse_status("[General]\nDeviceID = usb:1234:5678:0000\n"), Ok(false));
        assert!(parse_status("[General]\nDeviceID=x\nDeviceID=y\n").is_err());
        assert!(parse_status("[Other]\n").is_err());
    }
}
