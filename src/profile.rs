//! Where sign-ins and site data stay between starts: the `profile` folder, which only this user of the computer can open.
//! It is the main bot's; the others have theirs in `bots`, see `bots.rs`. Its lock counts for all of them.
//!
//! Servo writes its cookies there when 9Flow quits, and reads them when it starts. Two windows at once would overwrite
//! each other's, so only the first one gets the folder.
//!
//! Left out on purpose: encryption of our own. Its key would have to lie on the same computer for flows that run
//! unattended. FileVault protects the disk.

use std::fs::File;
use std::path::{Path, PathBuf};

pub struct Profile {
    pub dir: PathBuf,
    /// Held until 9Flow ends.
    _lock: File,
}

/// `None` if another window has it already.
pub fn open(home: &Path) -> Result<Option<Profile>, String> {
    let dir = home.join("profile");
    let say = |e: std::io::Error| format!("{}: {e}", dir.display());
    private_dir(&dir)?;
    no_link(&dir.join("lock"))?;
    let lock = File::options().write(true).create(true).truncate(false).open(dir.join("lock")).map_err(say)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(Profile { dir: std::path::absolute(&dir).map_err(say)?, _lock: lock })),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(say(e)),
    }
}

/// A folder no other account on this computer can look into.
pub fn private_dir(dir: &Path) -> Result<(), String> {
    let say = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(say)?;
    no_link(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(say)?;
    }
    Ok(())
}

/// A link could lead what is private somewhere others can read it.
fn no_link(path: &Path) -> Result<(), String> {
    match path.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
        true => Err(format!("{} is a link", path.display())),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_ins_belong_to_one_window_and_one_user() {
        let home = std::env::temp_dir().join(format!("9flow-profile-{}", std::process::id()));
        let first = open(&home).unwrap().unwrap();
        assert!(open(&home).unwrap().is_none(), "a second window would overwrite the first one's");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&first.dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
        drop(first);
        assert!(open(&home).unwrap().is_some());
        std::fs::remove_dir_all(home).unwrap();
    }
}
