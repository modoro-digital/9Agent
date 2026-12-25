//! Keeps keys in the macOS Keychain: the API keys for Claude and Composio, only when the person asks for it, and the key that
//! encrypts sign-ins on this computer, which 9Flow makes itself.
//!
//! Left out on purpose: any other place to save a key, such as a file. Elsewhere the key is kept until you quit.

use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

const SERVICE: &str = "9Flow";
const ACCOUNT: &str = "Claude API key";
const COMPOSIO: &str = "Composio API key";
const SIGN_INS: &str = "Key for sign-ins";
/// errSecItemNotFound
const NOT_FOUND: i32 = -25300;

pub fn save(key: &str) -> Result<(), String> {
    save_as(ACCOUNT, key)
}

/// `None` if nothing was saved. macOS may ask the person first, for example after 9Flow was rebuilt.
pub fn load() -> Result<Option<String>, String> {
    load_as(ACCOUNT)
}

pub fn forget() -> Result<(), String> {
    forget_as(ACCOUNT)
}

pub fn save_composio(key: &str) -> Result<(), String> {
    save_as(COMPOSIO, key)
}

pub fn load_composio() -> Result<Option<String>, String> {
    load_as(COMPOSIO)
}

/// The key for sign-ins, made the first time.
pub fn sign_ins_key() -> Result<[u8; 32], String> {
    let load = || match get_generic_password(SERVICE, SIGN_INS) {
        Ok(bytes) => <[u8; 32]>::try_from(bytes).map(Some).map_err(|_| "it is not 32 bytes long".to_owned()),
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(e.to_string()),
    };
    if let Some(key) = load()? {
        return Ok(key);
    }
    let mut key = [0; 32];
    aws_lc_rs::rand::fill(&mut key).map_err(|_| "no random numbers")?;
    set_generic_password(SERVICE, SIGN_INS, &key).map_err(|e| e.to_string())?;
    // A key that cannot be read back would lock the sign-ins away at the next start.
    load()?.filter(|k| *k == key).ok_or("it was not kept".into())
}

fn save_as(account: &str, key: &str) -> Result<(), String> {
    set_generic_password(SERVICE, account, key.as_bytes()).map_err(|e| e.to_string())
}

fn load_as(account: &str) -> Result<Option<String>, String> {
    match get_generic_password(SERVICE, account) {
        Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| "the saved key is not text".into()),
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn forget_as(account: &str) -> Result<(), String> {
    match delete_generic_password(SERVICE, account) {
        Err(e) if e.code() != NOT_FOUND => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "writes to the login Keychain, which a build server may not have"]
    fn a_key_survives_until_it_is_removed() {
        // Its own entry, so a real saved key is never touched.
        let account = format!("test {}", std::process::id());
        assert_eq!(load_as(&account), Ok(None));
        save_as(&account, "first").unwrap();
        save_as(&account, "not a real key").unwrap();
        let loaded = load_as(&account);
        forget_as(&account).unwrap();
        assert_eq!(loaded, Ok(Some("not a real key".into())));
        assert_eq!(load_as(&account), Ok(None));
        assert_eq!(forget_as(&account), Ok(()));
    }
}
