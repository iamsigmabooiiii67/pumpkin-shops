use serde::{Serialize, de::DeserializeOwned};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub fn load<T: DeserializeOwned>(filename: &str) -> Result<Option<T>, String> {
    read(&Path::new("data").join(filename))
}

pub fn save<T: Serialize>(filename: &str, value: &T) -> Result<(), String> {
    write(&Path::new("data").join(filename), value)
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Cannot open {}: {e}", path.display())),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("{} exceeds 16 MiB", path.display()));
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("Invalid {}: {e}", path.display()))
}

fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("{} would exceed 16 MiB", path.display()));
    }
    let temp = path.with_extension("tmp");
    let save = || -> std::io::Result<()> {
        let mut file = File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    };
    save().map_err(|e| format!("Cannot save {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_live_data_if_staging_fails() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("ps-store-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("shops.json");
        assert_eq!(read::<u64>(&path)?, None);
        write(&path, &75)?;
        write(&path, &99)?;
        fs::create_dir(path.with_extension("tmp")).unwrap();
        assert!(write(&path, &12).is_err());
        assert_eq!(read::<u64>(&path)?, Some(99));
        fs::write(&path, "{").unwrap();
        assert!(read::<u64>(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
        Ok(())
    }
}
