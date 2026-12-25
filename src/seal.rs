//! Encrypts a file's content with AES-256-GCM, so that it can neither be read nor changed without the key.

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};

pub type Key = [u8; 32];

/// What the content is, such as the file's name, must be the same again to open it. So no file can stand in for another.
pub fn seal(key: &Key, what: &str, mut bytes: Vec<u8>) -> Vec<u8> {
    let key = RandomizedNonceKey::new(&AES_256_GCM, key).expect("the key has the right length");
    let nonce = key.seal_in_place_append_tag(Aad::from(what), &mut bytes).expect("a file is short enough");
    [&nonce.as_ref()[..], &bytes].concat()
}

/// `None` if it was sealed with another key, as something else, or changed since.
pub fn open(key: &Key, what: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = bytes.split_at_checked(NONCE_LEN)?;
    let key = RandomizedNonceKey::new(&AES_256_GCM, key).expect("the key has the right length");
    let nonce = Nonce::try_assume_unique_for_key(nonce).expect("it was cut to this length");
    let mut sealed = sealed.to_vec();
    let length = key.open_in_place(nonce, Aad::from(what), &mut sealed).ok()?.len();
    sealed.truncate(length);
    Some(sealed)
}
