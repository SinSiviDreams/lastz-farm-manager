//! Finds the decoder key in the game client itself, so a game update that changes it needs nothing from the user.
//!
//! The key is a constant in the client's code. Its value is listed in `global-metadata.dat`, which il2cpp ships with every
//! Unity game: a table of field names, and a table of default values that points at them.

use crate::adb::{Device, PACKAGE};
use anyhow::{bail, Context, Result};

const FIELD: &[u8] = b"ObfuscationKey";
const METADATA: &str = "assets/bin/Data/Managed/Metadata/global-metadata.dat";

/// Reads the key out of the game installed on this VM.
pub fn from_device(dev: &Device) -> Result<String> {
    // `pm path` lists the split packages too; the base package holds the metadata.
    let cmd = format!("p=$(pm path {PACKAGE} | grep base.apk); unzip -p ${{p#package:}} {METADATA}");
    find(&dev.read_file(&cmd)?).context("The decoder key was not found in this version of the game")
}

fn find(d: &[u8]) -> Result<String> {
    let int = |at: usize| -> Result<usize> {
        let b = d.get(at..at + 4).context("the file is cut short")?;
        Ok(i32::from_le_bytes(b.try_into().expect("four bytes")) as usize)
    };
    let version = int(4)?;
    if int(0)? as u32 != 0xFAB1_1BAF || !(29..=31).contains(&version) {
        bail!("unknown metadata version {version}");
    }
    // The header is a list of (offset, size) pairs; these are the ones needed here.
    let (names, defaults, defaults_size, values, fields) = (int(24)?, int(64)?, int(68)?, int(72)?, int(96)?);
    for i in 0..defaults_size / 12 {
        let at = defaults + i * 12; // field number, type, offset of the value
        let name = names.wrapping_add(int(fields.wrapping_add(int(at)?.wrapping_mul(12)))?);
        if d.get(name..).is_none_or(|n| !n.starts_with(FIELD) || n.get(FIELD.len()) != Some(&0)) {
            continue;
        }
        let text = d.get(values.wrapping_add(int(at + 8)?)..).context("the file is cut short")?;
        let (len, skip) = match *text {
            [a, ..] if a & 0x80 == 0 => (a as usize, 1),
            [a, b, ..] if a & 0x40 == 0 => ((a as usize & 0x3f) << 8 | b as usize, 2),
            _ => continue,
        };
        let key = text.get(skip..skip + len / 2).context("the file is cut short")?; // lengths are stored doubled
        if key.len() >= 16 && key.iter().all(u8::is_ascii_graphic) {
            return Ok(String::from_utf8(key.to_vec()).expect("checked above"));
        }
    }
    bail!("no such constant")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_constant_by_name() {
        let key = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFG=";
        let mut d = vec![0u8; 256];
        let mut put = |at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0xFAB1_1BAF);
        put(4, 31);
        put(24, 256); // names
        put(64, 400); // defaults
        put(68, 24);
        put(72, 500); // values
        put(96, 300); // fields
        d.resize(600, 0);
        d[256..264].copy_from_slice(b"\0Other\0\0");
        d[264..279].copy_from_slice(b"ObfuscationKey\0");
        d[300..304].copy_from_slice(&1u32.to_le_bytes()); // field 0: Other
        d[312..316].copy_from_slice(&8u32.to_le_bytes()); // field 1: ObfuscationKey
        d[412..416].copy_from_slice(&1u32.to_le_bytes()); // second default: field 1
        d[420..424].copy_from_slice(&10u32.to_le_bytes()); // its value
        d[510] = 88;
        d[511..555].copy_from_slice(key.as_bytes());
        assert_eq!(find(&d).unwrap(), key);
        assert!(find(&d[..500]).is_err() && find(b"").is_err());
        d[4] = 27;
        assert!(find(&d).is_err());
    }

    /// The PC client has the same constant; only runs where it is installed.
    #[test]
    fn reads_the_installed_pc_client() {
        let Some(dir) = dirs::data_local_dir() else { return };
        let file = dir.join("Last Z/Game/Survival_Data/il2cpp_data/Metadata/global-metadata.dat");
        if let Ok(d) = std::fs::read(file) {
            assert_eq!(find(&d).unwrap().len(), 44);
        }
    }
}
