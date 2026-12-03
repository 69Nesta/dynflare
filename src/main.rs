mod cloudflare;
mod ip;

use std::net::IpAddr;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Parser;
use tokio::time::MissedTickBehavior;
use tracing::{debug, error, info, warn};
use tracing_subscriber::EnvFilter;

use cloudflare::{Client, DnsRecord};
use ip::Family;

/// Keep Cloudflare DNS records pointed at this machine's public IP.
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Cloudflare API token with Zone > DNS > Edit permission.
    #[arg(long, env = "CF_API_TOKEN", hide_env_values = true)]
    token: Option<String>,

    /// ID of the zone to update (Overview page of the domain in the dashboard).
    #[arg(long, env = "CF_ZONE_ID")]
    zone: Option<String>,

    /// Only update these records (full names, comma-separated).
    /// By default every A record of the zone is updated.
    #[arg(long, env = "CF_RECORDS", value_delimiter = ',')]
    records: Vec<String>,

    /// Also update AAAA records with the public IPv6 address.
    #[arg(long, env = "CF_IPV6")]
    ipv6: bool,

    /// Do not update A records (use with --ipv6 for IPv6-only hosts).
    #[arg(long, env = "CF_NO_IPV4")]
    no_ipv4: bool,

    /// Seconds between two IP checks.
    #[arg(long, env = "CF_INTERVAL", default_value_t = 60,
          value_parser = clap::value_parser!(u64).range(10..))]
    interval: u64,

    /// Check once, update if needed, then exit (for cron or systemd timers).
    #[arg(long)]
    once: bool,

    /// Show what would change without touching any record.
    #[arg(long)]
    dry_run: bool,
}

struct Watch {
    family: Family,
    last_synced: Option<IpAddr>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("dynflare=info")),
        )
        .with_target(false)
        .init();

    let mut args = Args::parse();
    args.records.retain(|r| !r.trim().is_empty());

    // API_KEY and ZONE are the variable names of the old Node.js version.
    let token = args
        .token
        .clone()
        .or_else(|| std::env::var("API_KEY").ok())
        .context("missing API token: set CF_API_TOKEN or pass --token")?;
    let zone = args
        .zone
        .clone()
        .or_else(|| std::env::var("ZONE").ok())
        .context("missing zone ID: set CF_ZONE_ID or pass --zone")?;

    let mut watches: Vec<Watch> = [(!args.no_ipv4, Family::V4), (args.ipv6, Family::V6)]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, family)| Watch { family, last_synced: None })
        .collect();
    if watches.is_empty() {
        bail!("nothing to do: --no-ipv4 needs --ipv6");
    }

    let cf = Client::new(token, zone)?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;

    if args.dry_run {
        info!("dry run: no record will be changed");
    }

    let mut ticker = tokio::time::interval(Duration::from_secs(args.interval));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let shutdown = shutdown_signal();
    tokio::pin!(shutdown);

    loop {
        let mut all_ok = true;
        tokio::select! {
            _ = &mut shutdown => {
                info!("shutting down");
                return Ok(());
            }
            _ = async {
                ticker.tick().await;
                for watch in &mut watches {
                    if let Err(e) = check(&cf, &http, &args, watch).await {
                        error!("{e:#}");
                        all_ok = false;
                    }
                }
            } => {}
        }
        if args.once {
            return if all_ok { Ok(()) } else { bail!("update failed") };
        }
    }
}

/// Detects the public address and syncs the records if it changed.
async fn check(cf: &Client, http: &reqwest::Client, args: &Args, watch: &mut Watch) -> Result<()> {
    let ip = ip::detect(http, watch.family).await?;
    if watch.last_synced == Some(ip) {
        debug!(%ip, "public {} address unchanged", watch.family.record_type());
        return Ok(());
    }
    info!(%ip, "public {} address", watch.family.record_type());
    sync(cf, args, watch.family, ip).await?;
    // Only remembered once Cloudflare accepted it, so a failure is retried next tick.
    watch.last_synced = Some(ip);
    Ok(())
}

async fn sync(cf: &Client, args: &Args, family: Family, ip: IpAddr) -> Result<()> {
    let record_type = family.record_type();
    let records = cf
        .list_records(record_type)
        .await
        .with_context(|| format!("could not list {record_type} records"))?;

    let wanted = |r: &DnsRecord| {
        args.records.is_empty() || args.records.iter().any(|n| n.eq_ignore_ascii_case(&r.name))
    };
    let selected: Vec<&DnsRecord> = records.iter().filter(|r| wanted(r)).collect();

    for name in &args.records {
        if !records.iter().any(|r| r.name.eq_ignore_ascii_case(name)) {
            warn!("no {record_type} record named {name} in this zone");
        }
    }

    // Compare as addresses: Cloudflare may write IPv6 in another form.
    let stale: Vec<&DnsRecord> = selected
        .iter()
        .copied()
        .filter(|r| r.content.parse::<IpAddr>().ok() != Some(ip))
        .collect();

    if stale.is_empty() {
        info!("{} {record_type} record(s) already point to {ip}", selected.len());
        return Ok(());
    }

    for r in &stale {
        info!(proxied = r.proxied, "{}: {} -> {ip}", r.name, r.content);
    }
    if args.dry_run {
        return Ok(());
    }

    cf.set_content(&stale, &ip.to_string())
        .await
        .with_context(|| format!("could not update {record_type} records"))?;
    info!("updated {} {record_type} record(s)", stale.len());
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
