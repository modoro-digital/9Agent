//! Keeps the Claude API key in the macOS Keychain, only when the person asks for it.
//!
//! Left out on purpose: any other place to save a key, such as a file. Elsewhere the key is kept until you quit.

use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

const SERVICE: &str = "9Agent";
const ACCOUNT: &str = "Claude API key";
/// errSecItemNotFound
const NOT_FOUND: i32 = -25300;

pub fn save(key: &str) -> Result<(), String> {
    save_as(ACCOUNT, key)
}

/// `None` if nothing was saved. macOS may ask the person first, for example after 9Agent was rebuilt.
pub fn load() -> Result<Option<String>, String> {
    load_as(ACCOUNT)
}

pub fn forget() -> Result<(), String> {
    forget_as(ACCOUNT)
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
