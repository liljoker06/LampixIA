//! Keeps [`Web::fetch`](crate::Web::fetch) on the public internet.
//!
//! The model decides which URLs to read, and a page may try to make it read
//! `http://192.168.1.1/admin` or a cloud metadata address. Three locks, all on the
//! fetch client only:
//!
//! - before sending, a URL whose host is a literal IP (`127.0.0.1`, `[::1]`, but also
//!   `2130706433` or `0x7f.1`, which the URL parser turns into `127.0.0.1`) must be
//!   public, and the scheme must be `http` or `https`;
//! - every redirect goes through the same check ([`redirect_policy`]), at most
//!   [`MAX_REDIRECTS`](crate::MAX_REDIRECTS) times;
//! - host names are resolved by [`PublicResolver`], which drops every non-public
//!   address it gets back, so a name pointing at the local network (or changing its
//!   answer between two lookups) never connects there.
//!
//! The fetch client uses no proxy, otherwise the resolver would only see the proxy.

use std::{
    error::Error as StdError,
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::{Host, Url};

/// Whether `ip` is an ordinary public internet address, the only kind `fetch` reaches.
pub(crate) fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let reserved = a == 0 // "this network", 0.0.0.0
        || a == 10 // private
        || a == 127 // loopback
        || (a == 100 && (64..128).contains(&b)) // shared address space (CGNAT), 100.64/10
        || (a == 169 && b == 254) // link-local, cloud metadata
        || (a == 172 && (16..32).contains(&b)) // private
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 192 && b == 0 && c == 2) // documentation (TEST-NET-1)
        || (a == 192 && b == 88 && c == 99) // 6to4 relay anycast
        || (a == 192 && b == 168) // private
        || (a == 198 && (b == 18 || b == 19)) // benchmarking
        || (a == 198 && b == 51 && c == 100) // documentation (TEST-NET-2)
        || (a == 203 && b == 0 && c == 113) // documentation (TEST-NET-3)
        || a >= 224; // multicast, reserved, broadcast
    !reserved
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let embedded = |high: u16, low: u16| Ipv4Addr::from((u32::from(high) << 16) | u32::from(low));
    // Forms that carry an IPv4 address are judged by that address.
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4); // ::ffff:a.b.c.d
    }
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return is_public_v4(embedded(s[6], s[7])); // NAT64, 64:ff9b::/96
    }
    if s[0] == 0x2002 {
        return is_public_v4(embedded(s[1], s[2])); // 6to4, 2002::/16
    }
    // Only global unicast (2000::/3) is routed on the internet. This leaves out the
    // unspecified and loopback addresses, IPv4-compatible ::/96, discard-only 100::/64,
    // unique-local fc00::/7, link-local fe80::/10, site-local fec0::/10, multicast ff00::/8…
    if s[0] & 0xe000 != 0x2000 {
        return false;
    }
    let reserved = (s[0] == 0x2001 && s[1] < 0x0200) // IETF protocol assignments (Teredo, ORCHID, benchmarking…), 2001::/23
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation, 2001:db8::/32
        || (s[0] == 0x3fff && s[1] < 0x1000); // documentation, 3fff::/20
    !reserved
}

/// Why the guard stopped a request; travels inside reqwest's errors, then becomes
/// the matching [`Error`](crate::Error).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    Scheme(String),
    Address(String),
    TooManyRedirects,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scheme(scheme) => write!(f, "scheme {scheme}: refused"),
            Self::Address(host) => write!(f, "{host}: not a public internet address"),
            Self::TooManyRedirects => f.write_str("too many redirects"),
        }
    }
}

impl StdError for Refusal {}

impl From<Refusal> for crate::Error {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Scheme(scheme) => Self::Scheme { scheme },
            Refusal::Address(host) => Self::Blocked { host },
            Refusal::TooManyRedirects => Self::TooManyRedirects,
        }
    }
}

/// Finds the guard's refusal in an error's cause chain.
pub(crate) fn refusal_in(error: &(dyn StdError + 'static)) -> Option<Refusal> {
    let mut current = Some(error);
    while let Some(error) = current {
        if let Some(refusal) = error.downcast_ref::<Refusal>() {
            return Some(refusal.clone());
        }
        current = error.source();
    }
    None
}

/// The checks made on a URL before sending it, and on each redirect: `http` or
/// `https`, and a public host when the host is an IP address. Names are left to
/// [`PublicResolver`]. `allowed` lists the private addresses tests may reach.
pub(crate) fn check_url(url: &Url, allowed: &[IpAddr]) -> Result<(), Refusal> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Refusal::Scheme(url.scheme().to_owned()));
    }
    let ip = match url.host() {
        None => return Err(Refusal::Address(String::new())),
        Some(Host::Domain(_)) => return Ok(()),
        Some(Host::Ipv4(ip)) => IpAddr::V4(ip),
        Some(Host::Ipv6(ip)) => IpAddr::V6(ip),
    };
    if is_public(ip) || allowed.contains(&ip) {
        Ok(())
    } else {
        Err(Refusal::Address(url.host_str().unwrap_or_default().to_owned()))
    }
}

/// Follows at most `max` redirects, each one checked like the first URL.
pub(crate) fn redirect_policy(allowed: Vec<IpAddr>, max: usize) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > max {
            return attempt.error(Refusal::TooManyRedirects);
        }
        match check_url(attempt.url(), &allowed) {
            Ok(()) => attempt.follow(),
            Err(refusal) => attempt.error(refusal),
        }
    })
}

/// Resolves names with the system resolver, then keeps only public addresses: the
/// connection is made to what this returns, so DNS answers pointing at the local
/// network, or changing between two lookups (DNS rebinding), never get through.
pub(crate) struct PublicResolver;

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let public: Vec<SocketAddr> = found.filter(|addr| is_public(addr.ip())).collect();
            if public.is_empty() {
                return Err(Box::new(Refusal::Address(host)) as Box<dyn StdError + Send + Sync>);
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    fn public(ip: &str) -> bool {
        is_public(IpAddr::from_str(ip).unwrap())
    }

    #[test]
    fn ipv4_ranges() {
        for ip in [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "10.255.255.255",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "127.1.2.3",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.8",
            "192.0.2.10",
            "192.88.99.1",
            "192.168.0.1",
            "192.168.255.255",
            "198.18.0.1",
            "198.19.255.255",
            "198.51.100.7",
            "203.0.113.9",
            "224.0.0.1",
            "239.255.255.250",
            "240.0.0.1",
            "255.255.255.255",
        ] {
            assert!(!public(ip), "{ip} must be refused");
        }
        for ip in [
            "1.1.1.1",
            "8.8.8.8",
            "9.9.9.9",
            "93.184.215.14",
            "100.63.255.255",
            "100.128.0.1",
            "172.15.255.255",
            "172.32.0.1",
            "192.0.1.1",
            "192.167.1.1",
            "198.17.1.1",
            "198.20.1.1",
            "223.255.255.254",
        ] {
            assert!(public(ip), "{ip} is public");
        }
    }

    #[test]
    fn ipv6_ranges_and_embedded_ipv4() {
        for ip in [
            "::",
            "::1",
            "::127.0.0.1",
            "::8.8.8.8",
            "::ffff:127.0.0.1",
            "::ffff:10.1.2.3",
            "::ffff:169.254.169.254",
            "::ffff:7f00:1",
            "64:ff9b::7f00:1",
            "64:ff9b::a00:1",
            "64:ff9b:1::1",
            "100::1",
            "2001::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
            "2001:2::1",
            "2001:10::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "2002:c0a8:101::1",
            "3fff::1",
            "3fff:fff::1",
            "5f00::1",
            "fc00::1",
            "fd12:3456:789a::1",
            "fe80::1",
            "febf::1",
            "fec0::1",
            "ff02::1",
            "ff05::1:3",
        ] {
            assert!(!public(ip), "{ip} must be refused");
        }
        for ip in [
            "2606:4700:4700::1111",
            "2a00:1450:4007:80e::200e",
            "2001:4860:4860::8888",
            "2620:fe::fe",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "2002:808:808::1",
            "3fff:1000::1",
        ] {
            assert!(public(ip), "{ip} is public");
        }
    }

    fn check(url: &str) -> Result<(), Refusal> {
        check_url(&Url::parse(url).unwrap(), &[])
    }

    #[test]
    fn urls_with_private_literal_addresses_are_refused() {
        for url in [
            "http://127.0.0.1/",
            "http://127.0.0.1:8080/admin",
            "http://[::1]/",
            "https://[::ffff:192.168.1.1]/",
            "http://[fe80::1]/",
            "http://169.254.169.254/latest/meta-data/",
            // Spelled differently, parsed to the same addresses.
            "http://2130706433/",
            "http://0x7f.1/",
            "http://0177.0.0.1/",
            "http://127.1/",
            "http://0/",
        ] {
            assert!(matches!(check(url), Err(Refusal::Address(_))), "{url}");
        }
        assert_eq!(check("http://2130706433/"), Err(Refusal::Address("127.0.0.1".into())));
        assert_eq!(check("ftp://example.com/"), Err(Refusal::Scheme("ftp".into())));
        assert_eq!(check("file:///etc/passwd"), Err(Refusal::Scheme("file".into())));
        assert_eq!(check("javascript:alert(1)"), Err(Refusal::Scheme("javascript".into())));
        // Names are checked when they are resolved.
        assert_eq!(check("https://example.com/"), Ok(()));
        assert_eq!(check("http://localhost:3000/"), Ok(()));
        assert_eq!(check("http://8.8.8.8/"), Ok(()));
        assert_eq!(check("http://[2606:4700:4700::1111]/"), Ok(()));
        // Tests may allow their own local server, and only it.
        let allowed = [IpAddr::from([127, 0, 0, 1])];
        assert_eq!(check_url(&Url::parse("http://127.0.0.1:9/").unwrap(), &allowed), Ok(()));
        assert!(check_url(&Url::parse("http://127.0.0.2:9/").unwrap(), &allowed).is_err());
    }

    #[tokio::test]
    async fn the_resolver_drops_private_answers() {
        for host in ["localhost", "127.0.0.1", "::1"] {
            let name = Name::from_str(host).unwrap();
            let error = match PublicResolver.resolve(name).await {
                Ok(addrs) => panic!("{host} resolved to {:?}", addrs.collect::<Vec<_>>()),
                Err(error) => error,
            };
            assert_eq!(refusal_in(error.as_ref()), Some(Refusal::Address(host.into())), "{host}: {error}");
        }
    }

    #[test]
    fn refusals_are_found_in_cause_chains() {
        #[derive(Debug)]
        struct Wrapper(Refusal);
        impl fmt::Display for Wrapper {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("wrapped")
            }
        }
        impl StdError for Wrapper {
            fn source(&self) -> Option<&(dyn StdError + 'static)> {
                Some(&self.0)
            }
        }
        let error = Wrapper(Refusal::TooManyRedirects);
        assert_eq!(refusal_in(&error), Some(Refusal::TooManyRedirects));
        assert_eq!(refusal_in(&std::io::Error::other("x")), None);
    }
}
