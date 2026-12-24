//! What an agent's tab may reach and do. Enforced in code, because websites can steer the model.
//!
//! Left out on purpose: limits on where a page's own pictures and scripts come from. Most sites load those from
//! elsewhere, so `sites` decides which pages open, not every request they make.

use std::net::IpAddr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::approvals::Approvals;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Asks the person before steps such as buy, send or delete, unless they chose otherwise in `approvals.rs`.
    #[default]
    Ask,
    /// Refuses those steps, and typing anywhere but in a search box. For runs nobody watches.
    Read,
}

impl Access {
    /// As written in a flow file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Read => "read",
        }
    }
}

/// Whether `text` contains one of `words` as whole words.
pub fn mentions(text: &str, words: &[&str]) -> bool {
    let split: Vec<_> = text.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(str::to_owned).collect();
    let text = format!(" {} ", split.join(" "));
    words.iter().any(|w| text.contains(&format!(" {w} ")))
}

/// Set by the person, per flow or for all agents outside 9Agent.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Permissions {
    pub access: Access,
    /// The only sites whose pages may open, with their subdomains. Empty means any public site.
    pub sites: Vec<String>,
}

impl Permissions {
    /// The narrower of the two, for a flow started by an agent that has limits of its own.
    pub fn within(mut self, outer: &Self) -> Result<Self, String> {
        if outer.access == Access::Read {
            self.access = Access::Read;
        }
        if self.sites.is_empty() {
            self.sites = outer.sites.clone();
        } else if !outer.sites.is_empty() {
            let inside = |s: &String| outer.sites.iter().any(|o| s == o || s.ends_with(&format!(".{o}")));
            self.sites.retain(inside);
            // An empty list would mean any site.
            if self.sites.is_empty() {
                return Err(format!("This flow needs other sites than {}.", outer.sites.join(", ")));
            }
        }
        Ok(self)
    }

    pub fn check(&self) -> Result<(), String> {
        for site in &self.sites {
            // Only the bare name, so that nobody expects a path or a star to mean something.
            if site.contains('*') || url::Host::parse(site).map(|h| h.to_string()).as_ref() != Ok(site) {
                return Err(format!("\"{site}\" must be a site name in small letters, such as example.com"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct Limits {
    /// Local sites it may open all the same, for testing your own software.
    pub local: Vec<Url>,
    pub permissions: Permissions,
    pub approvals: Approvals,
}

pub type Shared = Arc<Limits>;

impl Limits {
    /// Whether the tab may load `url` at all, as a page or as part of one. Judged by the address as written;
    /// `guard.rs` checks where a name really leads.
    pub fn may_load(&self, url: &Url) -> bool {
        // Without a host it stays inside the page. file: does not.
        let Some(host) = url.host() else { return matches!(url.scheme(), "about" | "data" | "blob") };
        !is_local(&host) || self.may_be_private(url)
    }

    /// Whether `url` is a local site the agent was given. A public name never is, even as the page it starts on: that
    /// name could lead to a private address.
    pub fn may_be_private(&self, url: &Url) -> bool {
        url.host().is_some_and(|h| is_local(&h)) && self.local.iter().any(|a| a.origin() == url.origin())
    }

    /// Whether the tab may show `url` as its page. The error is for the model and the person.
    pub fn may_visit(&self, url: &Url) -> Result<(), String> {
        if !self.may_load(url) {
            return Err("Agents may not open or read local or private addresses.".into());
        }
        let sites = &self.permissions.sites;
        let host = url.host_str().unwrap_or_default().trim_end_matches('.');
        let listed = |s: &String| host == s || host.strip_suffix(s.as_str()).is_some_and(|rest| rest.ends_with('.'));
        // Empty pages have no host; there is nothing on them.
        if sites.is_empty() || url.scheme() == "about" || sites.iter().any(listed) {
            return Ok(());
        }
        Err(format!("This agent may only open {}.", sites.join(", ")))
    }
}

fn is_local(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Domain(name) => {
            let name = name.trim_end_matches('.');
            !name.contains('.') || [".localhost", ".local", ".internal"].iter().any(|s| name.ends_with(s))
        }
        url::Host::Ipv4(ip) => is_private(IpAddr::V4(*ip)),
        url::Host::Ipv6(ip) => is_private(IpAddr::V6(*ip)),
    }
}

/// This computer, the local network, and addresses that belong to neither the internet nor a single machine.
pub fn is_private(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let shared = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
            let other = ip.octets()[0] == 0 || ip.is_multicast() || ip.is_broadcast();
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || shared || other
        }
        IpAddr::V6(ip) => {
            // 64:ff9b::/96 carries an IPv4 address across an IPv6 network.
            if let [0x64, 0xff9b, 0, 0, 0, 0, a, b] = ip.segments() {
                return is_private(IpAddr::V4(((u32::from(a) << 16) | u32::from(b)).into()));
            }
            let local = ip.is_unique_local() || ip.is_unicast_link_local();
            ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || local
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn an_agent_cannot_reach_the_local_network() {
        let limits = Limits { local: vec![url("https://example.com/")], ..Default::default() };
        for text in [
            "http://localhost:3000/",
            "http://127.0.0.1/",
            "http://2130706433/",
            "http://192.168.1.1/",
            "http://10.0.0.5/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[::ffff:192.168.1.1]/",
            "http://[64:ff9b::c0a8:101]/",
            "http://[fd00::1]/",
            "http://printer.local/",
            "http://router/",
            "http://localhost./",
            "file:///etc/passwd",
        ] {
            assert!(!limits.may_load(&url(text)), "{text}");
            assert!(limits.may_visit(&url(text)).is_err(), "{text}");
        }
        assert!(limits.may_load(&url("https://www.google.com/")));
        assert!(!limits.may_be_private(&url("https://example.com/")), "its name may lead to this computer");
    }

    #[test]
    fn a_flow_may_test_the_local_site_it_starts_on_and_nothing_else_there() {
        let limits = Limits { local: vec![url("http://localhost:3000/")], ..Default::default() };
        assert!(limits.may_load(&url("http://localhost:3000/login")));
        assert!(!limits.may_load(&url("http://localhost:9200/")));
    }

    #[test]
    fn an_agent_with_a_list_of_sites_stays_on_them() {
        let permissions = Permissions { sites: vec!["shop.com".into()], ..Default::default() };
        let limits = Limits { permissions, ..Default::default() };
        for text in ["https://shop.com/a", "https://www.shop.com/", "https://shop.com./", "about:blank"] {
            assert!(limits.may_visit(&url(text)).is_ok(), "{text}");
        }
        for text in
            ["https://evilshop.com/", "https://shop.com.evil.net/", "https://evil.net/?shop.com", "data:text/html,x"]
        {
            assert!(limits.may_visit(&url(text)).is_err(), "{text}");
        }
        assert!(limits.may_load(&url("https://cdn.net/a.js")), "its pages still need their scripts");
    }

    #[test]
    fn a_flow_cannot_widen_the_limits_of_the_agent_that_starts_it() {
        let of = |access, sites: &[&str]| Permissions { access, sites: sites.iter().map(|s| s.to_string()).collect() };
        let outer = of(Access::Read, &["a.com"]);
        assert_eq!(of(Access::Ask, &[]).within(&outer), Ok(outer.clone()));
        assert_eq!(of(Access::Ask, &["x.a.com", "b.com"]).within(&outer), Ok(of(Access::Read, &["x.a.com"])));
        assert!(of(Access::Ask, &["b.com"]).within(&outer).is_err());
        assert_eq!(of(Access::Ask, &["b.com"]).within(&Permissions::default()), Ok(of(Access::Ask, &["b.com"])));
    }

    #[test]
    fn a_site_that_would_never_match_is_refused() {
        for site in ["https://shop.com", "shop.com/a", "*.shop.com", "Shop.com", ""] {
            let permissions = Permissions { sites: vec![site.into()], ..Default::default() };
            assert!(permissions.check().is_err(), "{site}");
        }
        assert!(Permissions { sites: vec!["shop.com".into()], ..Default::default() }.check().is_ok());
    }
}
