//! Manage the per-user WirePlumber rules needed for the AACP microphone.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::io::Write;

static POLICY_LOCK: Mutex<()> = Mutex::new(());
const HEADER: &str = "# Keep this AirPods pair on A2DP when its high-resolution microphone is used.\n";

fn config_path() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .ok_or("Cannot find the user configuration directory")?;
    Ok(base.join("wireplumber/wireplumber.conf.d/52-librepods-hires.conf"))
}

fn rules(addr: bluer::Address) -> String {
    let addr = addr.to_string();
    let card = addr.replace(':', "_");
    format!("{HEADER}monitor.bluez.rules = [\n  {{\n    matches = [ {{ device.name = \"bluez_card.{card}\" }} ]\n    actions = {{ update-props = {{ bluetooth.disable-autoswitch = true }} }}\n  }}\n  {{\n    matches = [ {{ node.name = \"bluez_input.{addr}\" }} ]\n    actions = {{ update-props = {{ media.class = \"Audio/Source/Hidden\" }} }}\n  }}\n]\n")
}

// Only replace or remove files matching the precise format LibrePods writes.
fn is_ours(content: &str) -> bool {
    let Some(tail) = content.strip_prefix(HEADER) else { return false; };
    let Some((_, tail)) = tail.split_once("device.name = \"bluez_card.") else { return false; };
    let Some((card, _)) = tail.split_once('"') else { return false; };
    card.replace('_', ":").parse::<bluer::Address>()
        .is_ok_and(|addr| rules(addr) == content)
}

fn active() -> bool {
    Command::new("systemctl").args(["--user", "is-active", "--quiet", "wireplumber.service"])
        .status().is_ok_and(|s| s.success())
}

fn restart() -> Result<(), String> {
    if !active() { return Ok(()); }
    let status = Command::new("systemctl").args(["--user", "restart", "wireplumber.service"])
        .status().map_err(|e| format!("Could not restart WirePlumber: {e}"))?;
    if status.success() { Ok(()) } else { Err("Could not restart WirePlumber to apply microphone settings".into()) }
}

pub fn install(address: &str) -> Result<(), String> {
    let _guard = POLICY_LOCK.lock().map_err(|e| e.to_string())?;
    if !active() { return Ok(()); }
    let addr = address.parse::<bluer::Address>().map_err(|_| "Invalid Bluetooth address")?;
    let path = config_path()?;
    if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_file()) {
        return Err(format!("Refusing to replace {}", path.display()));
    }
    let old = match std::fs::read_to_string(&path) {
        Ok(content) if is_ours(&content) => Some(content),
        Ok(_) => return Err(format!("Refusing to replace unrecognized {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };
    let content = rules(addr);
    if old.as_deref() == Some(&content) { return Ok(()); }
    let dir = path.parent().ok_or("Invalid WirePlumber configuration path")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".librepods-hires-{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e| e.to_string())?;
    if let Err(e) = file.write_all(content.as_bytes()) { let _ = std::fs::remove_file(&tmp); return Err(e.to_string()); }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    if let Err(e) = restart() {
        if let Some(old) = old { let _ = std::fs::write(&path, old); } else { let _ = std::fs::remove_file(&path); }
        return Err(e);
    }
    Ok(())
}

pub fn remove() -> Result<(), String> {
    let _guard = POLICY_LOCK.lock().map_err(|e| e.to_string())?;
    let path = config_path()?;
    if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_file()) {
        return Err(format!("Refusing to remove {}", path.display()));
    }
    let old = match std::fs::read_to_string(&path) {
        Ok(content) if is_ours(&content) => content,
        Ok(_) => return Err(format!("Refusing to remove unrecognized {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    if let Err(e) = restart() { let _ = std::fs::write(&path, old); return Err(e); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rules_are_scoped_and_only_unchanged_generated_files_are_owned() {
        let config = rules("02:00:00:00:00:AB".parse().unwrap());
        assert!(config.contains("bluez_card.02_00_00_00_00_AB"));
        assert!(config.contains("bluez_input.02:00:00:00:00:AB"));
        assert!(is_ours(&config));
        assert!(!is_ours(&(config + "# user changes\n")));
        assert!(!is_ours("unrelated config"));
    }
}
