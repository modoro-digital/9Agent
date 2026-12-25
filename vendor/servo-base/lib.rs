/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![deny(unsafe_code)]

//! A crate to hold very common types in Servo.
//!
//! You should almost never need to add a data type to this crate. Instead look for
//! a more shared crate that has fewer dependents.

pub mod cross_process_instant;
pub mod generic_channel;
#[macro_use]
pub mod id;
pub mod print_tree;
mod rope;
pub mod text;
pub mod threadboost;
pub mod threadpool;
mod unicode_block;

use std::path::Path;
use std::sync::OnceLock;

use log::{trace, warn};
use malloc_size_of_derive::MallocSizeOf;
pub use rope::{Rope, RopeChars, RopeIndex, RopeMovement, RopeSlice};
use serde::{Deserialize, Serialize};
use webrender_api::Epoch as WebRenderEpoch;

pub struct ReadJSONFromFileError;

/// 9Flow: how files with cookies and sign-ins are encrypted. Both take the file's name, so that no file can stand in for
/// another one.
pub struct Seal {
    pub seal: fn(&str, Vec<u8>) -> Vec<u8>,
    /// `None` for a file that is not sealed or was sealed with another key.
    pub open: fn(&str, Vec<u8>) -> Option<Vec<u8>>,
}

/// 9Flow: set it before Servo starts. Without it the files are plain.
pub static SEAL: OnceLock<Seal> = OnceLock::new();

pub fn read_json_from_file<T>(config_dir: &Path, filename: &str) -> Result<T, ReadJSONFromFileError>
where
    T: for<'de> Deserialize<'de>,
{
    let path = config_dir.join(filename);
    let display = path.display();

    let mut bytes = match std::fs::read(&path) {
        Err(why) => {
            warn!("couldn't open {}: {}", display, why);
            return Err(ReadJSONFromFileError);
        },
        Ok(bytes) => bytes,
    };
    // 9Flow: see `SEAL`.
    if let Some(seal) = SEAL.get() {
        bytes = (seal.open)(filename, bytes).ok_or_else(|| {
            warn!("{display} is not sealed with this key");
            ReadJSONFromFileError
        })?;
    }

    match serde_json::from_slice(&bytes) {
        Ok(decoded_buffer) => Ok(decoded_buffer),
        Err(why) => {
            warn!("Could not deserialize file {}", why);
            Err(ReadJSONFromFileError)
        },
    }
}

pub fn write_json_to_file<T>(data: &T, config_dir: &Path, filename: &str)
where
    T: Serialize,
{
    let path = config_dir.join(filename);
    let display = path.display();

    let mut bytes = serde_json::to_vec_pretty(data).expect("Could not serialize to file");
    // 9Flow: see `SEAL`.
    if let Some(seal) = SEAL.get() {
        bytes = (seal.seal)(filename, bytes);
    }
    if let Err(why) = std::fs::write(&path, bytes) {
        panic!("couldn't create {}: {}", display, why);
    }
    trace!("successfully wrote to {display}");
}

/// A struct for denoting the age of messages; prevents race conditions.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Deserialize,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
    Serialize,
    MallocSizeOf,
)]
pub struct Epoch(pub u32);

impl Epoch {
    pub fn next(&self) -> Self {
        Self(self.0 + 1)
    }
}

impl From<Epoch> for WebRenderEpoch {
    fn from(val: Epoch) -> Self {
        WebRenderEpoch(val.0)
    }
}

pub trait WebRenderEpochToU16 {
    fn as_u16(&self) -> u16;
}

impl WebRenderEpochToU16 for WebRenderEpoch {
    /// The value of this [`Epoch`] as a u16 value. Note that if this Epoch's
    /// value is more than u16::MAX, then the return value will be modulo
    /// u16::MAX.
    fn as_u16(&self) -> u16 {
        (self.0 % u16::MAX as u32) as u16
    }
}
