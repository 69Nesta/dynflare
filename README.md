# dynflare

Dynamic DNS for Cloudflare. `dynflare` watches your machine's public IP and updates your Cloudflare DNS records when it changes. It's a single small binary with no runtime.

- Updates **A** records, and **AAAA** records too with `--ipv6`
- Updates **every A record** in the zone, or **only the ones you list**
- Only changes a record's address. TTL, proxy status, comments and tags stay as they are
- Sends all changes in one call to Cloudflare's [batch DNS endpoint](https://developers.cloudflare.com/dns/manage-dns-records/how-to/batch-record-changes/)
- Calls the Cloudflare API only when your IP changes. Checking the IP is a cheap request to a public IP service
- Uses a backup IP service if the first one fails, and tries again on the next check if an update fails
- Runs as a daemon (the default) or one-shot (`--once`) for cron or systemd timers
- Has a `--dry-run` mode that shows what would change

## Install

You need a [Rust toolchain](https://rustup.rs).

```bash
cargo install --path .
# or just build it
cargo build --release   # -> target/release/dynflare
```

## Setup

1. **Create an API token** at *Cloudflare dashboard → My Profile → API Tokens → Create Token*. Use the **Edit zone DNS** template and limit it to the zone you want to update. Use a scoped token, not your Global API Key.
2. **Find your zone ID**: open the domain's *Overview* page and look in the right-hand column, under *API*.
3. **Configure** by copying `.env.example` to `.env` and filling it in:

```bash
cp .env.example .env
```

```dotenv
CF_API_TOKEN=your-api-token
CF_ZONE_ID=your-zone-id
CF_RECORDS=example.com,home.example.com   # optional
```

## Usage

```bash
dynflare                         # check every 60 s, forever
dynflare --dry-run --once        # see what would change, then exit
dynflare --records home.example.com --ipv6 --interval 300
```

```
2026-12-03T02:23:37Z  INFO public A address ip=203.0.113.7
2026-12-03T02:23:37Z  INFO home.example.com: 198.51.100.4 -> 203.0.113.7 proxied=true
2026-12-03T02:23:38Z  INFO updated 1 A record(s)
```

Every option can be set as a flag or an environment variable (a `.env` file in the working directory is read automatically):

| Flag            | Variable       | Default         | Description                                          |
|-----------------|----------------|-----------------|------------------------------------------------------|
| `--token`       | `CF_API_TOKEN` | *required*      | API token with *Zone → DNS → Edit*                   |
| `--zone`        | `CF_ZONE_ID`   | *required*      | Zone ID                                              |
| `--records`     | `CF_RECORDS`   | all A records   | Full record names to update, comma-separated         |
| `--ipv6`        | `CF_IPV6`      | off             | Also update AAAA records                             |
| `--no-ipv4`     | `CF_NO_IPV4`   | off             | Skip A records (for IPv6-only hosts)                 |
| `--interval`    | `CF_INTERVAL`  | `60`            | Seconds between checks (minimum 10)                  |
| `--once`        |                |                 | Check once and exit. The exit code is non-zero if the update failed |
| `--dry-run`     |                |                 | Show changes without applying them                   |

For more logs, set `RUST_LOG=dynflare=debug`.

> **Note:** if you don't set `--records`, every A record in the zone is pointed at this machine. If some records point at other servers, list the ones you want to update with `CF_RECORDS`.

## Running as a service

### systemd

The Makefile does it for you:

```bash
make                          # build (as your user)
sudo make install-service     # binary in /usr/local/bin, unit, /etc/dynflare.env
sudoedit /etc/dynflare.env    # set CF_API_TOKEN and CF_ZONE_ID
sudo make enable              # start now and on boot
make logs                     # follow the logs
```

Use `PREFIX=/usr` to install to `/usr/bin`, `sudo make install` for the binary only, and `sudo make uninstall` to remove it (your `/etc/dynflare.env` is kept). Run `make help` for every target.

Or set it up by hand:

```ini
# /etc/systemd/system/dynflare.service
[Unit]
Description=Cloudflare dynamic DNS
Wants=network-online.target
After=network-online.target

[Service]
ExecStart=/usr/local/bin/dynflare
EnvironmentFile=/etc/dynflare.env
DynamicUser=yes
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl enable --now dynflare
```

### cron

```cron
*/5 * * * * CF_API_TOKEN=... CF_ZONE_ID=... /usr/local/bin/dynflare --once
```

## How it works

1. Gets the public IP from `api.ipify.org`. If that fails, it uses Cloudflare's `1.1.1.1/cdn-cgi/trace`. For IPv6 it uses `api6.ipify.org`, then `[2606:4700:4700::1111]`.
2. If the IP is the same as the last one it synced, it does nothing.
3. Otherwise it lists the zone's `A`/`AAAA` records (`GET /zones/{zone_id}/dns_records`) and finds the ones that don't point at the new IP yet.
4. It updates those with one `POST /zones/{zone_id}/dns_records/batch` call that changes only `content`. On free zones a batch holds up to 200 records, so larger updates are split into several calls.

## Upgrading from CloudflareNewIp (Node.js)

The old `API_KEY` and `ZONE` variables still work. Rename them to `CF_API_TOKEN` and `CF_ZONE_ID` when you can. `DEBUG` has been replaced by `RUST_LOG`.

The old version also updated every record whose content looked like an IP, including AAAA records, which it filled with an IPv4 address. Now A records get the IPv4 address and AAAA records get the IPv6 address.

## Author

- [@69Nesta](https://github.com/69Nesta)

## License

[MIT](LICENSE.md)
