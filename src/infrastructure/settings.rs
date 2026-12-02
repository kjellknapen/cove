use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub cairn_root: Option<PathBuf>,
    pub cairn_port: u16,
    pub notifications: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cairn_root: None,
            cairn_port: 4317,
            notifications: true,
        }
    }
}

impl Settings {
    pub fn suggested_cairn_root(home: &Path) -> Option<PathBuf> {
        let root = home.join("code/cairn");
        root.join(".cairn/host-token").is_file().then_some(root)
    }

    pub fn load(directory: &Path) -> Result<Self> {
        let path = directory.join("settings.json");
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        super::paths::private_file(&path)?;
        if fs::metadata(&path)?.len() > 8192 {
            return Err("Settings file is too large".into());
        }
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }

    pub fn save(&self, directory: &Path) -> Result<()> {
        if self.cairn_port == 0 {
            return Err("Cairn port must be between 1 and 65535".into());
        }
        if let Some(root) = &self.cairn_root {
            if !root.is_absolute() || !root.is_dir() {
                return Err("Choose an absolute Cairn library directory".into());
            }
            if !root.join(".cairn/host-token").is_file() {
                return Err("No Cairn host token found in this library".into());
            }
        }
        let path = directory.join("settings.json");
        super::paths::private_file(&path)?;
        let temporary = directory.join("settings.pending");
        super::paths::private_file(&temporary)?;
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        fs::File::open(&temporary)?.sync_all()?;
        fs::rename(temporary, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_the_standard_library_only_when_a_host_token_exists() {
        let home = tempfile::tempdir().unwrap();
        assert!(Settings::suggested_cairn_root(home.path()).is_none());
        let state = home.path().join("code/cairn/.cairn");
        fs::create_dir_all(&state).unwrap();
        fs::write(state.join("host-token"), "fixture").unwrap();
        assert_eq!(
            Settings::suggested_cairn_root(home.path()),
            Some(home.path().join("code/cairn"))
        );
    }
}
