//! Minimal client for the parts of the Cloudflare v4 API that dynflare needs.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};

const API_BASE: &str = "https://api.cloudflare.com/client/v4";
/// Records per list page.
const PAGE_SIZE: u32 = 100;
/// Free zones accept at most 200 record operations per batch call.
const BATCH_LIMIT: usize = 200;

pub struct Client {
    http: reqwest::Client,
    token: String,
    zone_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DnsRecord {
    pub id: String,
    pub name: String,
    pub content: String,
    #[serde(default)]
    pub proxied: bool,
}

#[derive(Deserialize)]
struct Envelope<T> {
    success: bool,
    #[serde(default)]
    errors: Vec<ApiMessage>,
    result: Option<T>,
    result_info: Option<ResultInfo>,
}

#[derive(Deserialize)]
struct ApiMessage {
    code: i64,
    message: String,
}

#[derive(Deserialize)]
struct ResultInfo {
    #[serde(default)]
    total_pages: u32,
}

/// Body of `POST /zones/{zone_id}/dns_records/batch`.
/// A patch only sends the fields that change, so TTL, proxy status,
/// comments and tags stay as they are.
#[derive(Serialize)]
struct Batch<'a> {
    patches: Vec<Patch<'a>>,
}

#[derive(Serialize)]
struct Patch<'a> {
    id: &'a str,
    content: &'a str,
}

impl Client {
    pub fn new(token: String, zone_id: String) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("dynflare/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(15))
            .build()?;
        Ok(Self { http, token, zone_id })
    }

    /// Lists every record of the given type (`A` or `AAAA`) in the zone.
    pub async fn list_records(&self, record_type: &str) -> Result<Vec<DnsRecord>> {
        let url = format!("{API_BASE}/zones/{}/dns_records", self.zone_id);
        let mut records = Vec::new();
        let mut page = 1;
        loop {
            let req = self.http.get(&url).query(&[
                ("type", record_type.to_string()),
                ("per_page", PAGE_SIZE.to_string()),
                ("page", page.to_string()),
            ]);
            let (batch, info): (Vec<DnsRecord>, _) = self.send(req).await?;
            records.extend(batch);
            let total_pages = info.map_or(1, |i| i.total_pages);
            if page >= total_pages {
                return Ok(records);
            }
            page += 1;
        }
    }

    /// Points every given record at `content`, using the batch endpoint.
    pub async fn set_content(&self, records: &[&DnsRecord], content: &str) -> Result<()> {
        let url = format!("{API_BASE}/zones/{}/dns_records/batch", self.zone_id);
        for chunk in records.chunks(BATCH_LIMIT) {
            let body = Batch {
                patches: chunk
                    .iter()
                    .map(|r| Patch { id: &r.id, content })
                    .collect(),
            };
            let req = self.http.post(&url).json(&body);
            let _: (IgnoredAny, _) = self.send(req).await?;
        }
        Ok(())
    }

    async fn send<T: DeserializeOwned>(
        &self,
        req: reqwest::RequestBuilder,
    ) -> Result<(T, Option<ResultInfo>)> {
        let resp = req
            .bearer_auth(&self.token)
            .send()
            .await
            .context("could not reach the Cloudflare API")?;
        let status = resp.status();
        let envelope: Envelope<T> = resp
            .json()
            .await
            .with_context(|| format!("unexpected response from Cloudflare (HTTP {status})"))?;

        if !envelope.success {
            let errors = envelope
                .errors
                .iter()
                .map(|e| format!("{} (code {})", e.message, e.code))
                .collect::<Vec<_>>()
                .join("; ");
            bail!("Cloudflare API error (HTTP {status}): {errors}");
        }
        let result = envelope
            .result
            .context("Cloudflare response had no result")?;
        Ok((result, envelope.result_info))
    }
}
