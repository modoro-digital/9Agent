/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! 9Flow: more than one set of cookies, caches and site data at a time. Each profile is a folder with threads of its own,
//! like those Servo starts for its own folder. A WebView without a profile uses Servo's.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use log::warn;
use net_traits::{CoreResourceMsg, ResourceThreads};
use rustc_hash::FxHashMap;
use servo_base::generic_channel::{self, GenericSend, GenericSender, SendResult};
use servo_base::id::WebViewId;
use storage_traits::StorageThreads;
use storage_traits::cache_storage::CacheStorageThreadMessage;
use storage_traits::client_storage::ClientStorageThreadMessage;
use storage_traits::indexeddb::{IndexedDBThreadMsg, SyncOperation};
use storage_traits::webstorage_thread::WebStorageThreadMsg;

/// Servo always starts a public and a private set. Pages get the public one; the other has to be kept and ended too.
pub struct ProfileThreads {
    pub public_resource: ResourceThreads,
    pub private_resource: ResourceThreads,
    pub storage: [StorageThreads; 2],
}

/// Shared between the embedder, which sets it, and the constellation, which starts the pages.
#[derive(Clone, Default)]
pub struct Profiles(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    folders: FxHashMap<WebViewId, PathBuf>,
    threads: FxHashMap<PathBuf, ProfileThreads>,
}

impl Profiles {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Must come before the WebView loads anything.
    pub fn assign(&self, webview_id: WebViewId, folder: &Path, start: impl FnOnce() -> ProfileThreads) {
        let mut inner = self.inner();
        inner
            .threads
            .entry(folder.to_owned())
            .or_insert_with(start);
        inner.folders.insert(webview_id, folder.to_owned());
    }

    pub(crate) fn folder(&self, webview_id: WebViewId) -> Option<PathBuf> {
        self.inner().folders.get(&webview_id).cloned()
    }

    /// For the pages of a WebView: network and storage. `None` stands for Servo's own.
    pub(crate) fn threads(&self, webview_id: WebViewId) -> Option<(ResourceThreads, StorageThreads)> {
        let inner = self.inner();
        let threads = inner.threads.get(inner.folders.get(&webview_id)?)?;
        Some((threads.public_resource.clone(), threads.storage[0].clone()))
    }

    /// A page that a WebView still starts after its profile was closed must not get another profile's cookies.
    pub(crate) fn is_closed(&self, webview_id: WebViewId) -> bool {
        let inner = self.inner();
        inner
            .folders
            .get(&webview_id)
            .is_some_and(|folder| !inner.threads.contains_key(folder))
    }

    /// Writes what the profile keeps on disk and ends its threads. Its WebViews must be closed.
    pub fn close(&self, folder: &Path) {
        let threads = self.inner().threads.remove(folder);
        if let Some(threads) = threads {
            threads.exit();
        }
    }

    pub(crate) fn close_all(&self) {
        let threads = std::mem::take(&mut self.inner().threads);
        for (_, threads) in threads {
            threads.exit();
        }
    }
}

/// Asks a thread to end and waits until it has, because it may still write to disk.
fn wait(what: &str, ask: impl FnOnce(GenericSender<()>) -> SendResult) {
    let Some((sender, receiver)) = generic_channel::channel() else {
        return;
    };
    if let Err(error) = ask(sender) {
        return warn!("Could not end the {what} thread of a profile ({error})");
    }
    if receiver.recv().is_err() {
        warn!("The {what} thread of a profile ended without a word");
    }
}

impl ProfileThreads {
    fn exit(self) {
        if let Some((sender, receiver)) = generic_channel::oneshot() &&
            self.public_resource
                .send(CoreResourceMsg::Exit(sender))
                .is_ok()
        {
            let _ = receiver.recv();
        }
        for storage in &self.storage {
            wait("client storage", |sender| {
                GenericSend::send(storage, ClientStorageThreadMessage::Exit(sender))
            });
            wait("cache storage", |sender| {
                GenericSend::send(storage, CacheStorageThreadMessage::Exit(sender))
            });
            wait("database", |sender| {
                GenericSend::send(storage, IndexedDBThreadMsg::Sync(SyncOperation::Exit(sender)))
            });
            wait("web storage", |sender| {
                GenericSend::send(storage, WebStorageThreadMsg::Exit(sender))
            });
        }
    }
}
