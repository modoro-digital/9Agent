//! Encrypts what bots keep on this computer: cookies, sign-ins and site data. The key is in the macOS Keychain, so a copy of
//! the folder, such as a backup or a stolen disk, is of no use without the person's login.
//!
//! Servo writes two kinds of files. Small JSON files go through `servo_base::SEAL`, and databases through SQLCipher, which
//! every connection in this program gets its key for when it opens.
//!
//! Left out: Windows and Linux, where files stay plain, and wiping the plain files from before, which a disk may keep in
//! unused space for a while.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rusqlite::{Connection, OpenFlags, auto_extension, ffi};

use crate::seal::{self, Key};

const MAGIC: &[u8] = b"9FLOW-1\n";
const PLAIN_DATABASE: &[u8] = b"SQLite format 3\0";
/// Added to files that this key does not open.
const ASIDE: &str = "unreadable";

static KEY: OnceLock<Key> = OnceLock::new();

/// Encrypts what is in these folders from before, and everything Servo writes from now on. Must come before Servo starts and
/// any database opens. Returns how many files were set aside because another key had encrypted them.
pub fn start(key: Key, folders: &[PathBuf]) -> Result<usize, String> {
    let mut aside = 0;
    for folder in folders {
        aside += encrypt(&key, folder)?;
    }
    KEY.set(key).map_err(|_| "it is set already")?;
    let seal = servo_base::Seal {
        seal: |name, bytes| seal(KEY.get().expect("set above"), name, bytes),
        open: |name, bytes| open(KEY.get().expect("set above"), name, &bytes),
    };
    servo_base::SEAL.set(seal).map_err(|_| "it is set already")?;
    // SAFETY: the handler opens and closes no database and leaves the list of handlers alone.
    unsafe { auto_extension::register_auto_extension(unlock) }.map_err(|e| e.to_string())?;
    Ok(aside)
}

unsafe extern "C" fn unlock(
    db: *mut ffi::sqlite3,
    error: *mut *mut std::ffi::c_char,
    _: *const ffi::sqlite3_api_routines,
) -> std::ffi::c_int {
    // SAFETY: SQLite calls this with a connection it has just opened.
    unsafe { auto_extension::init_auto_extension(db, error, |db| use_key(&db, KEY.get().expect("set before"))) }
}

fn use_key(db: &Connection, key: &Key) -> rusqlite::Result<()> {
    db.pragma_update(None, "key", raw(key))
}

/// The form in which SQLCipher takes a key as it is, instead of making one from a password.
fn raw(key: &Key) -> String {
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    format!("x'{hex}'")
}

fn open(key: &Key, name: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    seal::open(key, name, bytes.strip_prefix(MAGIC)?)
}

fn seal(key: &Key, name: &str, bytes: Vec<u8>) -> Vec<u8> {
    [MAGIC, &seal::seal(key, name, bytes)].concat()
}

fn encrypt(key: &Key, folder: &Path) -> Result<usize, String> {
    let say = |path: &Path, e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut aside = 0;
    for entry in std::fs::read_dir(folder).map_err(|e| say(folder, &e))? {
        let entry = entry.map_err(|e| say(folder, &e))?;
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        // Not through links: what is behind one is not ours.
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            aside += encrypt(key, &path)?;
        } else if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        } else if name.ends_with(".json") {
            let bytes = std::fs::read(&path).map_err(|e| say(&path, &e))?;
            if !bytes.starts_with(MAGIC) {
                replace(&path, |new| std::fs::write(new, seal(key, &name, bytes)).map_err(|e| e.to_string()))
                    .map_err(|e| say(&path, &e))?;
            } else if open(key, &name, &bytes).is_none() {
                set_aside(&path)?;
                aside += 1;
            }
        } else if name.ends_with(".sqlite") {
            let start = std::fs::read(&path).map_err(|e| say(&path, &e))?;
            if start.starts_with(PLAIN_DATABASE) {
                replace(&path, |new| encrypt_database(key, &path, new).map_err(|e| e.to_string()))
                    .map_err(|e| say(&path, &e))?;
            } else if !start.is_empty() && !opens(key, &path) {
                set_aside(&path)?;
                aside += 1;
            }
        }
    }
    Ok(aside)
}

/// Written beside it first, so that a crash leaves the old file or the new one.
fn replace(path: &Path, write: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let new = path.with_extension("new");
    let _ = std::fs::remove_file(&new);
    write(&new)?;
    std::fs::rename(&new, path).map_err(|e| e.to_string())
}

fn encrypt_database(key: &Key, from: &Path, to: &Path) -> rusqlite::Result<()> {
    let db = Connection::open(from)?;
    // Takes in what a crash left in the file beside it, which then goes away with the last connection.
    db.pragma_update(None, "journal_mode", "DELETE")?;
    db.execute("ATTACH DATABASE ?1 AS sealed KEY ?2", (to.to_string_lossy(), raw(key)))?;
    db.query_row("SELECT sqlcipher_export('sealed')", [], |_| Ok(()))?;
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    db.pragma_update(Some("sealed"), "user_version", version)?;
    db.execute("DETACH DATABASE sealed", [])?;
    db.close().map_err(|(_, e)| e)
}

fn opens(key: &Key, path: &Path) -> bool {
    let read = || {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        use_key(&db, key)?;
        db.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
    };
    // Only "not a database" means another key. Anything else, such as a full disk, is no reason to move it.
    !matches!(read(), Err(e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::NotADatabase))
}

fn set_aside(path: &Path) -> Result<(), String> {
    let to = path.with_added_extension(ASIDE);
    std::fs::rename(path, to).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_on_disk_tells_a_sign_in_without_the_key() {
        let home = std::env::temp_dir().join(format!("9flow-vault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("site")).unwrap();
        let (json, data) = (home.join("cookie_jar.json"), home.join("site/webstorage.sqlite"));
        std::fs::write(&json, "{\"login\": \"secret-cookie\"}").unwrap();
        // As after a crash: what was written last is only in the file beside it.
        let db = Connection::open(home.join("site/open")).unwrap();
        db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA user_version = 7; CREATE TABLE data (value TEXT); INSERT INTO data VALUES ('secret-token');")
            .unwrap();
        std::fs::copy(home.join("site/open"), &data).unwrap();
        std::fs::copy(home.join("site/open-wal"), home.join("site/webstorage.sqlite-wal")).unwrap();
        drop(db);
        std::fs::remove_file(home.join("site/open")).unwrap();

        let (key, other) = ([1; 32], [2; 32]);
        assert_eq!(encrypt(&key, &home).unwrap(), 0);
        for entry in std::fs::read_dir(&home).unwrap().chain(std::fs::read_dir(home.join("site")).unwrap()) {
            let path = entry.unwrap().path();
            if path.is_file() {
                let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
                assert!(!text.contains("secret"), "{}", path.display());
            }
        }

        let bytes = std::fs::read(&json).unwrap();
        assert!(open(&key, "cookie_jar.json", &bytes).unwrap().ends_with(b"\"secret-cookie\"}"));
        assert!(open(&key, "auth_cache.json", &bytes).is_none(), "one file must not pass for another");
        let db = Connection::open(&data).unwrap();
        use_key(&db, &key).unwrap();
        assert_eq!(db.query_row("SELECT value FROM data", [], |r| r.get::<_, String>(0)).unwrap(), "secret-token");
        assert_eq!(db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), 7);
        drop(db);

        assert_eq!(encrypt(&key, &home).unwrap(), 0, "the second start changes nothing");
        assert_eq!(std::fs::read(&json).unwrap(), bytes);
        assert_eq!(encrypt(&other, &home).unwrap(), 2);
        assert!(home.join("cookie_jar.json.unreadable").exists(), "kept, in case the key comes back");
        std::fs::remove_dir_all(home).unwrap();
    }
}
