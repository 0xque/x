//! Read battery metadata from the kernel power supply class.

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;

const ROOT: &str = "/sys/class/power_supply";
const MAX_SUPPLIES: usize = 64;
const MAX_ATTRIBUTE: u64 = 64;

fn attribute(supply: &Path, name: &str) -> Result<Option<String>, String> {
    let file = match File::open(supply.join(name)) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(format!("Could not read battery {name}")),
    };
    let mut text = String::new();
    file.take(MAX_ATTRIBUTE + 1)
        .read_to_string(&mut text)
        .map_err(|_| format!("Invalid battery {name}"))?;
    if text.len() as u64 > MAX_ATTRIBUTE {
        return Err(format!("Invalid battery {name}"));
    }
    Ok(Some(text.trim().to_owned()))
}

fn report(root: &Path) -> Result<String, String> {
    let entries = fs::read_dir(root).map_err(|_| "Linux power supply metadata is unavailable")?;
    let mut observations = Vec::new();
    for (index, entry) in entries.take(MAX_SUPPLIES + 1).enumerate() {
        if index == MAX_SUPPLIES {
            return Err("Linux power supply list exceeds the supported limit".into());
        }
        let entry = entry.map_err(|_| "Could not read Linux power supply list")?;
        let path = entry.path();
        if attribute(&path, "type")?.as_deref() != Some("Battery")
            || attribute(&path, "scope")?.as_deref() == Some("Device")
        {
            continue;
        }
        match attribute(&path, "present")?.as_deref() {
            Some("0") => continue,
            Some("1") | None => {}
            Some(_) => return Err("Invalid battery presence".into()),
        }
        let name = entry.file_name();
        let name = name
            .to_str()
            .filter(|name| {
                !name.is_empty()
                    && name.len() <= 48
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            })
            .ok_or("Invalid battery identity")?;
        let percentage = attribute(&path, "capacity")?
            .and_then(|value| value.parse::<u8>().ok())
            .filter(|value| *value <= 100)
            .ok_or("Battery capacity is missing or outside 0–100%")?;
        let status = match attribute(&path, "status")?.as_deref() {
            Some("Charging") => "charging",
            Some("Discharging") => "discharging",
            Some("Full") => "full",
            Some("Not charging") => "not charging",
            Some("Unknown") | None => "charge state unknown",
            Some(_) => return Err("Invalid battery charge state".into()),
        };
        observations.push(format!("{name}: {percentage}% ({status})"));
    }
    if observations.is_empty() {
        return Err("No system battery was reported by Linux".into());
    }
    observations.sort_unstable();
    Ok(observations.join(", "))
}

pub(super) fn read() -> Result<String, String> {
    report(Path::new(ROOT))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supply(root: &Path, name: &str, fields: &[(&str, &str)]) {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        for (field, value) in fields {
            fs::write(path.join(field), value).unwrap();
        }
    }

    #[test]
    fn reports_each_present_system_battery_in_stable_order() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        supply(
            root,
            "BAT1",
            &[
                ("type", "Battery\n"),
                ("capacity", "61\n"),
                ("status", "Discharging\n"),
            ],
        );
        supply(root, "mouse", &[("type", "Battery"), ("scope", "Device")]);
        supply(root, "AC", &[("type", "Mains")]);
        supply(
            root,
            "BAT0",
            &[
                ("type", "Battery"),
                ("present", "1"),
                ("capacity", "100"),
                ("status", "Full"),
            ],
        );
        supply(root, "BAT2", &[("type", "Battery"), ("present", "0")]);
        assert_eq!(
            report(root).unwrap(),
            "BAT0: 100% (full), BAT1: 61% (discharging)"
        );
    }

    #[test]
    fn refuses_absent_and_malformed_battery_evidence() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        assert!(report(root).unwrap_err().contains("No system battery"));
        supply(root, "BAT0", &[("type", "Battery"), ("capacity", "101")]);
        assert!(report(root).unwrap_err().contains("outside"));
        fs::write(root.join("BAT0/capacity"), "8".repeat(65)).unwrap();
        assert!(
            report(root)
                .unwrap_err()
                .contains("Invalid battery capacity")
        );
        fs::write(root.join("BAT0/capacity"), "8").unwrap();
        fs::write(root.join("BAT0/status"), "unexpected").unwrap();
        assert!(
            report(root)
                .unwrap_err()
                .contains("Invalid battery charge state")
        );
    }
}
