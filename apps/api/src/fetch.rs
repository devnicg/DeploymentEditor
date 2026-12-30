//! Outbound downloads with request-forgery protection: https only, public
//! addresses only, every redirect checked again.

use std::net::{IpAddr, SocketAddr};
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use reqwest::Url;
use tokio::io::AsyncWriteExt;

pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (b == 18 || b == 19))
                || (a == 192 && b == 0))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_public(IpAddr::V4(v4)),
            // Only global unicast (2000::/3), without documentation and tunnel ranges.
            None => {
                let s = v6.segments();
                s[0] & 0xe000 == 0x2000 && s[0] != 0x2002 && !(s[0] == 0x2001 && (s[1] == 0x0db8 || s[1] == 0))
            }
        },
    }
}

/// Download `url` into `target`, stopping after `limit` bytes. `progress` gets
/// the bytes so far and the expected total (0 when unknown) and returns `false`
/// to cancel.
pub async fn download(url: &str, target: &Path, limit: u64, progress: impl Fn(u64, u64) -> bool) -> Result<()> {
    let mut url = Url::parse(url).context("The download address is not valid.")?;
    for _ in 0..6 {
        if url.scheme() != "https" {
            bail!("Only https downloads are allowed.");
        }
        let host = url.host_str().ok_or_else(|| anyhow!("The download address has no host."))?.to_string();
        let port = url.port_or_known_default().unwrap_or(443);
        let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host.trim_matches(['[', ']']), port))
            .await
            .with_context(|| format!("{host} can't be resolved"))?
            .collect();
        if addresses.is_empty() || !addresses.iter().all(|a| is_public(a.ip())) {
            bail!("{host} is not a public address.");
        }
        // Connect to exactly the addresses that were checked, without a proxy.
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(&host, &addresses)
            .no_proxy()
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(60))
            .user_agent("DeploymentEditor")
            .build()?;
        let response = client.get(url.clone()).send().await.context("The download failed.")?;
        if response.status().is_redirection() {
            let next = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| anyhow!("Redirect without a target."))?;
            url = url.join(next)?;
            continue;
        }
        let response = response.error_for_status().context("The server refused the download.")?;
        let total = response.content_length().unwrap_or(0);
        if total > limit {
            bail!("The download is larger than allowed.");
        }
        let mut file = tokio::fs::File::create(target).await?;
        let mut done = 0u64;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.context("The download was interrupted.")?;
            done += chunk.len() as u64;
            if done > limit {
                bail!("The download is larger than allowed.");
            }
            file.write_all(&chunk).await?;
            if !progress(done, total) {
                bail!("Cancelled.");
            }
        }
        file.flush().await?;
        return Ok(());
    }
    bail!("Too many redirects.")
}

#[cfg(test)]
mod tests {
    use super::is_public;

    #[test]
    fn internal_addresses_are_refused() {
        for ip in [
            "10.0.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.9",
            "192.168.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "2002:a00:1::",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_public("93.184.216.34".parse().unwrap()));
        assert!(is_public("2606:4700::6810:84e5".parse().unwrap()));
    }
}
