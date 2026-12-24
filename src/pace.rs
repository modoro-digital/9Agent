//! Keeps agents from opening pages of one site too fast, however many tabs they work in.
//!
//! Left out on purpose: clicks, which already take a person's time, and what a page loads by itself.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use url::Url;

/// How long to stay away after each time a site says there were too many requests. Then the step fails.
pub const WAITS: [Duration; 3] = [Duration::from_secs(30), Duration::from_secs(60), Duration::from_secs(120)];

#[derive(Default)]
pub struct Pace {
    pub gap: Cell<Duration>,
    /// When the next page of each site may open.
    free: RefCell<HashMap<String, Instant>>,
}

impl Pace {
    /// Books the next turn at the site of `url`. The page may open then, not before.
    pub fn book(&self, url: &Url, now: Instant) -> Instant {
        let mut free = self.free.borrow_mut();
        free.retain(|_, at| *at > now);
        let at = free.get(&site(url)).copied().unwrap_or(now);
        free.insert(site(url), at + self.gap.get());
        at
    }

    /// Nobody opens a page of this site before `until`.
    pub fn hold(&self, url: &Url, until: Instant) {
        let mut free = self.free.borrow_mut();
        let at = free.entry(site(url)).or_insert(until);
        *at = until.max(*at);
    }
}

fn site(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(url: &str) -> Url {
        Url::parse(url).unwrap()
    }

    #[test]
    fn tabs_take_turns_at_one_site_and_not_at_others() {
        let (pace, now, gap) = (Pace::default(), Instant::now(), Duration::from_secs(2));
        pace.gap.set(gap);
        assert_eq!(pace.book(&at("https://shop.example/a"), now), now);
        assert_eq!(pace.book(&at("https://www.shop.example/b"), now), now + gap);
        assert_eq!(pace.book(&at("https://shop.example/c"), now), now + gap * 2);
        assert_eq!(pace.book(&at("https://other.example/"), now), now);
        assert_eq!(pace.book(&at("https://shop.example/d"), now + gap * 9), now + gap * 9);
    }

    #[test]
    fn a_busy_site_is_left_alone_by_every_tab() {
        let (pace, now) = (Pace::default(), Instant::now());
        let url = at("https://shop.example/");
        pace.hold(&url, now + WAITS[1]);
        pace.hold(&url, now + WAITS[0]);
        assert_eq!(pace.book(&url, now), now + WAITS[1], "a shorter wait does not cut a longer one");
    }
}
