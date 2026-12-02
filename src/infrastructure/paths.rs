use crate::Result;
use std::{
    fs::{self, OpenOptions},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};

pub fn data_dir() -> Result<PathBuf> {
    let path = match std::env::var_os("COVE_DATA_DIR") {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?)
            .join("Library/Application Support/Cove"),
    };
    if !path.is_absolute() {
        return Err("COVE_DATA_DIR must be absolute".into());
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&path)?;
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.permissions().mode() & 0o077 != 0
    {
        return Err("Cove data directory must be owned by you and have permissions 700".into());
    }
    Ok(path)
}

pub fn private_file(path: &Path) -> Result<()> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.nlink() != 1
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.permissions().mode() & 0o077 != 0
    {
        return Err("Cove state must be a private regular file owned by you".into());
    }
    Ok(())
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn lock_desktop(directory: &Path) -> Result<fs::File> {
    let path = directory.join("desktop.lock");
    private_file(&path)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(
            "Cove is already running for this data directory; use its menu bar item".into(),
        );
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_state_rejects_symlinks_and_shared_permissions() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target");
        private_file(&target).unwrap();
        let link = directory.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(private_file(&link).is_err());
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(private_file(&target).is_err());
    }

    #[test]
    fn only_one_desktop_can_own_a_data_directory() {
        let directory = tempfile::tempdir().unwrap();
        let lock = lock_desktop(directory.path()).unwrap();
        assert!(lock_desktop(directory.path()).is_err());
        drop(lock);
        assert!(lock_desktop(directory.path()).is_ok());
    }
}
