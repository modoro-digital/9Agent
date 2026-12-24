//! Gives memory that nobody uses back to the computer.
//!
//! Loading a page takes a lot of memory for a moment. What is freed stays with the program, in case it wants it again,
//! which with a few pages open came to a fifth of all that 9Flow took. Windows has an allocator of its own and is left
//! to it.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// Scripts of a page go on for a while after it has loaded.
const QUIET: Duration = Duration::from_secs(2);

/// Say something here when a page has loaded or closed. It is dealt with once there was quiet for a moment.
pub fn start() -> Sender<()> {
    let (tell, told) = channel();
    // Beside the window, because looking through all of it takes a few frames.
    std::thread::spawn(move || tidy(&told));
    tell
}

fn tidy(told: &Receiver<()>) {
    while told.recv().is_ok() {
        loop {
            match told.recv_timeout(QUIET) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        give_back();
    }
}

/// Few arenas, because each keeps some free memory of its own, and a page has dozens of threads.
#[cfg(not(windows))]
#[unsafe(export_name = "_rjem_malloc_conf")]
pub static CONF: Option<&'static std::ffi::c_char> =
    // SAFETY: a text that ends in zero and is never freed.
    Some(unsafe { &*c"narenas:4,dirty_decay_ms:1000,muzzy_decay_ms:0".as_ptr() });

#[cfg(not(windows))]
fn give_back() {
    // SAFETY: a command without input or output. 4096 stands for all arenas.
    let failed = unsafe {
        tikv_jemalloc_sys::mallctl(
            c"arena.4096.purge".as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if failed != 0 {
        eprintln!("free memory was not given back: {failed}");
    }
}

#[cfg(windows)]
fn give_back() {}
