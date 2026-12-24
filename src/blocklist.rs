//! Keeps pages from loading known ads and trackers, if the person turned it on.
//!
//! Uses the public lists of easylist.to. They are fetched by each 9Flow and not shipped with it, because their licence
//! differs from ours. Left out on purpose: rules for parts of a site and for hiding boxes in a page. Whole tracker
//! hosts are most of the traffic, and need one look into a set.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use url::Url;

const FILE: &str = "blocklist.txt";
const LISTS: [&str; 2] = ["https://easylist.to/easylist/easylist.txt", "https://easylist.to/easylist/easyprivacy.txt"];
/// What the lists themselves ask for.
const FRESH: Duration = Duration::from_secs(4 * 24 * 3600);
/// Fewer means that something else came back, such as the sign-in page of a café.
const HOSTS_MIN: usize = 1000;
/// Rules that only name kinds of files count as rules for the whole host.
const KINDS: [&str; 10] =
    ["third-party", "script", "image", "xmlhttprequest", "subdocument", "ping", "stylesheet", "font", "media", "other"];

#[derive(Default)]
pub struct Blocklist {
    pub on: Cell<bool>,
    hosts: RefCell<HashSet<String>>,
}

impl Blocklist {
    pub fn set(&self, hosts: HashSet<String>) {
        *self.hosts.borrow_mut() = hosts;
    }

    pub fn is_empty(&self) -> bool {
        self.hosts.borrow().is_empty()
    }

    /// Whether `page` may not load `url`. A site always gets its own files, even an advertiser's.
    pub fn blocks(&self, url: &Url, page: Option<&Url>) -> bool {
        let (true, Some(host)) = (self.on.get(), url.host_str()) else { return false };
        let hosts = self.hosts.borrow();
        let listed = up(host).find(|h| hosts.contains(*h));
        listed.is_some_and(|l| !page.and_then(Url::host_str).is_some_and(|p| up(p).any(|h| h == l)))
    }
}

/// `a.b.com`, `b.com`, `com`.
fn up(host: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(host), |h| h.split_once('.').map(|(_, rest)| rest))
}

/// The hosts that a list in the format of Adblock Plus blocks as a whole.
fn hosts(lists: &str) -> HashSet<String> {
    let rule = |line: &str| {
        let (host, rest) = line.strip_prefix("||")?.split_once('^')?;
        let plain = host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c));
        plain.then(|| (host.to_owned(), rest.to_owned()))
    };
    let whole = |rest: &str| {
        rest.is_empty() || rest.strip_prefix('$').is_some_and(|o| o.split(',').all(|o| KINDS.contains(&o)))
    };
    let mut out: HashSet<_> = lists.lines().filter_map(rule).filter(|(_, r)| whole(r)).map(|(h, _)| h).collect();
    // An exception for one page counts for all: a tracker too many does less harm than a broken page.
    for (host, _) in lists.lines().filter_map(|l| rule(l.strip_prefix("@@")?)) {
        for host in up(&host) {
            out.remove(host);
        }
    }
    out
}

/// The list on this computer, and whether it is time for a new one.
pub fn load(home: &Path) -> (HashSet<String>, bool) {
    let file = home.join(FILE);
    let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let hosts: HashSet<_> = text.lines().map(str::to_owned).collect();
    let old = hosts.is_empty() || age.is_none_or(|a| a > FRESH);
    (hosts, old)
}

/// Gets both lists and keeps what is used of them.
pub async fn fetch(home: &Path) -> Result<HashSet<String>, String> {
    let client = crate::sends::client()?;
    let mut all = String::new();
    for list in LISTS {
        let answer = client.get(list).send().await.and_then(|a| a.error_for_status()).map_err(|e| e.to_string())?;
        all += &answer.text().await.map_err(|e| e.to_string())?;
        all.push('\n');
    }
    let hosts = hosts(&all);
    if hosts.len() < HOSTS_MIN {
        return Err("easylist.to did not send its lists".into());
    }
    let text = hosts.iter().map(String::as_str).collect::<Vec<_>>().join("\n");
    std::fs::write(home.join(FILE), text).map_err(|e| format!("{FILE}: {e}"))?;
    Ok(hosts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "[Adblock Plus 2.0]\n! x\n||ads.example^\n||stats.example^$third-party,script\n\
        ||shop.example^$popup\n||news.example^$domain=a.com\n||site.example/ads/*\n###banner\n||kept.example^\n\
        @@||kept.example^$script,domain=a.com\n@@||cdn.ads2.example^\n||ads2.example^";

    fn blocks(url: &str, page: &str) -> bool {
        let list = Blocklist::default();
        list.on.set(true);
        list.set(hosts(LIST));
        list.blocks(&Url::parse(url).unwrap(), Some(&Url::parse(page).unwrap()))
    }

    #[test]
    fn only_rules_for_a_whole_host_count() {
        let mut found: Vec<_> = hosts(LIST).into_iter().collect();
        found.sort();
        assert_eq!(found, ["ads.example", "stats.example"], "a broken page is worse than one tracker");
    }

    #[test]
    fn a_host_is_blocked_with_all_below_it_but_not_on_its_own_pages() {
        assert!(blocks("https://ads.example/x.js", "https://a.com/"));
        assert!(blocks("https://eu.ads.example/x.js", "https://a.com/"));
        assert!(!blocks("https://notads.example/x.js", "https://a.com/"));
        assert!(!blocks("https://cdn.ads.example/x.js", "https://www.ads.example/"));
    }
}
