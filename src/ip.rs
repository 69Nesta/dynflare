//! Public IP detection.

use std::net::IpAddr;

use anyhow::{Result, anyhow, bail};
use tracing::debug;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
}

impl Family {
    /// The DNS record type that holds an address of this family.
    pub fn record_type(self) -> &'static str {
        match self {
            Family::V4 => "A",
            Family::V6 => "AAAA",
        }
    }

    /// Services that answer with the caller's address. Each one is only
    /// reachable over its own family, so the answer can't be the wrong kind.
    fn providers(self) -> &'static [&'static str] {
        match self {
            Family::V4 => &["https://api.ipify.org", "https://1.1.1.1/cdn-cgi/trace"],
            Family::V6 => &[
                "https://api6.ipify.org",
                "https://[2606:4700:4700::1111]/cdn-cgi/trace",
            ],
        }
    }

    fn matches(self, ip: &IpAddr) -> bool {
        matches!((self, ip), (Family::V4, IpAddr::V4(_)) | (Family::V6, IpAddr::V6(_)))
    }
}

/// Returns the current public address of the given family, trying each
/// provider in turn.
pub async fn detect(http: &reqwest::Client, family: Family) -> Result<IpAddr> {
    let mut last_err = anyhow!("no provider configured");
    for url in family.providers() {
        match fetch(http, url, family).await {
            Ok(ip) => return Ok(ip),
            Err(e) => {
                debug!(provider = url, error = %e, "IP provider failed");
                last_err = e;
            }
        }
    }
    Err(last_err.context(format!(
        "could not detect the public {} address",
        family.record_type()
    )))
}

async fn fetch(http: &reqwest::Client, url: &str, family: Family) -> Result<IpAddr> {
    let body = http.get(url).send().await?.error_for_status()?.text().await?;
    let ip = parse(&body)?;
    if !family.matches(&ip) {
        bail!("{url} answered with {ip}, which is the wrong address family");
    }
    Ok(ip)
}

/// Accepts a bare address (ipify) or a Cloudflare trace (`ip=...` line).
fn parse(body: &str) -> Result<IpAddr> {
    let raw = body
        .lines()
        .find_map(|l| l.strip_prefix("ip="))
        .unwrap_or(body)
        .trim();
    raw.parse()
        .map_err(|_| anyhow!("not an IP address: {raw:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_body() {
        assert_eq!(parse("203.0.113.7\n").unwrap(), "203.0.113.7".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn parses_cloudflare_trace() {
        let trace = "fl=1f1\nh=1.1.1.1\nip=2001:db8::1\nts=1.0\n";
        assert_eq!(parse(trace).unwrap(), "2001:db8::1".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("<html>").is_err());
    }
}
