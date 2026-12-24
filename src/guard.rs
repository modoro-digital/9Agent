//! The way out to the network. Every page load goes through here, which looks up the real address and refuses the
//! ones on this computer and the local network, unless the person opened that address themself.
//!
//! This catches what the address as written does not show: a redirect to a private address, and a public name that
//! leads to one. It is a proxy on 127.0.0.1, because Servo has no other place to check an address before connecting.
//!
//! Not covered: WebSockets, which Servo opens without the proxy. `limits.rs` still checks their address as written.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use url::Url;

use crate::limits::is_private;

const HEAD_MAX: usize = 8 * 1024;
const CONNECT_MAX: Duration = Duration::from_secs(10);

/// `host:port` of the places that may be private: those the person opened, and local sites an agent was given.
/// The value is whether it led to a private address the first time. A name that was public then stays public, so that
/// its owner cannot point it at this computer later.
#[derive(Clone, Default)]
pub struct Opened(Arc<Mutex<HashMap<String, Option<bool>>>>);

impl Opened {
    pub fn add(&self, url: &Url) {
        if let Some(place) = place(url) {
            // Opening it again is a new decision.
            self.0.lock().expect("never held across a panic").insert(place, None);
        }
    }

    /// For what was not typed anew, so the first answer stands.
    pub fn add_new(&self, url: &Url) {
        if let Some(place) = place(url) {
            self.0.lock().expect("never held across a panic").entry(place).or_default();
        }
    }

    /// Whether `url` is on a private site the person opened. Such a page may use other private places, as an app on
    /// this computer uses its server; a page from the internet may not.
    pub fn is_private_site(&self, url: &Url) -> bool {
        place(url).is_some_and(|p| self.0.lock().expect("never held across a panic").get(&p) == Some(&Some(true)))
    }

    /// Whether `place` may be connected to, given whether its addresses are private. A name with both kinds counts as
    /// public, and its private ones are refused.
    fn allows(&self, place: &str, private: bool) -> bool {
        let mut all = self.0.lock().expect("never held across a panic");
        let known = all.get_mut(place).map(|first| *first.get_or_insert(private));
        // An opened place keeps to the side it was on.
        known.map_or(!private, |known| known == private)
    }
}

fn place(url: &Url) -> Option<String> {
    Some(format!("{}:{}", url.host_str()?, url.port_or_known_default()?))
}

/// Starts the guard and returns its address for Servo.
pub fn start(runtime: &Handle, opened: Opened) -> std::io::Result<String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let address = format!("http://{}", listener.local_addr()?);
    let listener = {
        let _inside = runtime.enter();
        TcpListener::from_std(listener)?
    };
    runtime.spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => drop(tokio::spawn(serve(stream, opened.clone()))),
                // Too many open files, for one, passes.
                Err(e) => {
                    eprintln!("network guard: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    });
    Ok(address)
}

/// One connection. Servo asks for a tunnel for plain http too, so CONNECT is all there is.
async fn serve(mut page: TcpStream, opened: Opened) {
    let Some(place) = asked_for(&mut page).await else { return };
    let mut site = match connect(&place, &opened).await {
        Ok(site) => site,
        Err(status) => {
            let _ = page.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes()).await;
            return;
        }
    };
    let _ = (page.set_nodelay(true), site.set_nodelay(true));
    if page.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.is_ok() {
        // Either side may simply go away.
        let _ = copy_bidirectional(&mut page, &mut site).await;
    }
}

/// Reads `CONNECT host:port HTTP/1.1` and its headers.
async fn asked_for(page: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        // Byte by byte, so that nothing after the head is swallowed. It is short.
        head.push(page.read_u8().await.ok()?);
        if head.len() > HEAD_MAX {
            return None;
        }
    }
    let line = std::str::from_utf8(&head).ok()?.lines().next()?;
    line.strip_prefix("CONNECT ")?.split(' ').next().map(str::to_owned)
}

async fn connect(place: &str, opened: &Opened) -> Result<TcpStream, &'static str> {
    let (host, port) = place.rsplit_once(':').ok_or("400 Bad Request")?;
    let port: u16 = port.parse().map_err(|_| "400 Bad Request")?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let found = tokio::net::lookup_host((host, port)).await.map_err(|_| "502 Bad Gateway")?;
    let found: Vec<_> = found.collect();
    let all_private = found.iter().all(|a| is_private(a.ip()));
    let mut answer = "502 Bad Gateway";
    // Connects to the very address that was checked, so a second lookup cannot give another one.
    for address in found {
        if is_private(address.ip()) != all_private || !opened.allows(place, all_private) {
            eprintln!("blocked {place}: it leads to {}, which it may not", address.ip());
            answer = "403 Forbidden";
            continue;
        }
        if let Ok(Ok(stream)) = tokio::time::timeout(CONNECT_MAX, TcpStream::connect(address)).await {
            return Ok(stream);
        }
    }
    Err(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_person_opened_may_be_private() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        runtime.block_on(async {
            let site = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = site.local_addr().unwrap().port();
            let opened = Opened::default();
            let guard = start(&Handle::current(), opened.clone()).unwrap();
            let guard = guard.strip_prefix("http://").unwrap().to_owned();
            let ask = |host: &str| {
                let (guard, head) = (guard.clone(), format!("CONNECT {host}:{port} HTTP/1.1\r\n\r\n"));
                async move {
                    let mut page = TcpStream::connect(guard).await.unwrap();
                    page.write_all(head.as_bytes()).await.unwrap();
                    let mut answer = [0; 12];
                    page.read_exact(&mut answer).await.unwrap();
                    String::from_utf8(answer.to_vec()).unwrap()
                }
            };
            // A name, not an address: what counts is where it leads.
            assert_eq!(ask("localhost").await, "HTTP/1.1 403");
            let url = Url::parse(&format!("http://localhost:{port}/x")).unwrap();
            opened.add(&url);
            assert!(!opened.is_private_site(&url), "not known before it is reached");
            assert_eq!(ask("localhost").await, "HTTP/1.1 200");
            assert!(opened.is_private_site(&url));
            assert_eq!(ask("127.0.0.1").await, "HTTP/1.1 403", "another name for it was not opened");

            opened.add(&Url::parse("https://a.com/").unwrap());
            assert!(opened.allows("a.com:443", false) && !opened.allows("a.com:443", true), "it moved here later");
        });
    }
}
