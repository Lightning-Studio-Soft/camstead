//! Where relayed bytes are read from.
//!
//! - [`CloudflareAnalytics`]: the GraphQL Analytics API's
//!   `callsTurnUsageAdaptiveGroups`, summing `egressBytes` (what Cloudflare
//!   bills: bytes sent to TURN clients) over the month so far. Docs checked
//!   2026-12-14: usage shows up within 30 seconds; the default quota is 300
//!   queries per 5 minutes per token.
//!   - [`UsageSource::account`]: one request for the whole account, the
//!     total and every `customIdentifier`'s sum, heaviest first
//!     ([`PAGE_ROWS`] rows). Adaptive sampling can make a row slightly off.
//!   - [`UsageSource::egress_bytes`]: one hub alone, exact, as Cloudflare
//!     advises for billing.
//! - [`FileUsage`]: a JSON map `{hubId: bytes}` re-read on every poll
//!   (env `RELAY_USAGE_FILE`), so local QA can push a home over its limit.
//! - [`FakeUsage`]: in memory (tests).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use camstead_platform::error::ApiError;
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};

pub const CLOUDFLARE_GRAPHQL_URL: &str = "https://api.cloudflare.com/client/v4/graphql";

/// Identifiers one [`UsageSource::account`] read returns at most.
pub const PAGE_ROWS: usize = 10_000;

/// Cloudflare's `customIdentifier` for a hub (at most 32 ASCII characters):
/// its id without the dashes, or a hash of an id written another way, so
/// two hub ids never share one.
pub fn tag(hub_id: &str) -> String {
    match uuid::Uuid::parse_str(hub_id) {
        Ok(id) if id.to_string() == hub_id => id.simple().to_string(),
        _ => camstead_platform::ids::sha256_hex(hub_id.as_bytes())
            .chars()
            .take(32)
            .collect(),
    }
}

/// Every identifier a hub's usage may stand under: [`tag`], the whole id
/// and its first 32 characters (credentials issued before [`tag`]).
pub fn tags(hub_id: &str) -> Vec<String> {
    let mut out = vec![tag(hub_id), hub_id.to_string()];
    let cut: String = hub_id.chars().take(32).collect();
    if !out.contains(&cut) {
        out.push(cut);
    }
    out
}

/// The hub id a [`tag`] (or a whole id) stands for, when it says so.
pub fn hub_of(identifier: &str) -> Option<String> {
    uuid::Uuid::parse_str(identifier)
        .ok()
        .map(|id| id.to_string())
}

/// What the whole account relayed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountUsage {
    /// Everything relayed, whoever it was tagged with.
    pub total_bytes: u64,
    /// Identifier → bytes.
    pub by_identifier: HashMap<String, u64>,
    /// Every identifier with usage is in `by_identifier`. When not, the
    /// missing ones used at most as much as the smallest one there.
    pub complete: bool,
}

impl AccountUsage {
    /// What a hub relayed, or `None` when the read can't tell.
    pub fn hub(&self, hub_id: &str) -> Option<u64> {
        let mut found = None;
        for t in tags(hub_id) {
            if let Some(bytes) = self.by_identifier.get(&t) {
                found = Some(found.unwrap_or(0u64).saturating_add(*bytes));
            }
        }
        found.or(self.complete.then_some(0))
    }
}

#[async_trait]
pub trait UsageSource: Send + Sync {
    /// Bytes relayed to TURN clients by the whole account between `from`
    /// (inclusive) and `to` (exclusive), in one read.
    async fn account(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<AccountUsage, ApiError>;

    /// Bytes relayed to TURN clients for credentials tagged `hub_id`
    /// between `from` (inclusive) and `to` (exclusive).
    async fn egress_bytes(
        &self,
        hub_id: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<u64, ApiError>;
}

/// The query for one hub: a single group (no dimensions), so the answer
/// is one sum.
pub const USAGE_QUERY: &str = "query RelayUsage($accountTag: string!, $customIdentifiers: [string!]!, $from: Time!, $to: Time!) {
  viewer {
    accounts(filter: { accountTag: $accountTag }) {
      callsTurnUsageAdaptiveGroups(
        limit: 1
        filter: { customIdentifier_in: $customIdentifiers, datetimeMinute_geq: $from, datetimeMinute_lt: $to }
      ) {
        sum { egressBytes }
      }
    }
  }
}";

/// The query for the account: the total (no dimensions), and each
/// identifier's sum, heaviest first.
pub const ACCOUNT_QUERY: &str =
    "query RelayAccountUsage($accountTag: string!, $rows: Int!, $from: Time!, $to: Time!) {
  viewer {
    accounts(filter: { accountTag: $accountTag }) {
      total: callsTurnUsageAdaptiveGroups(
        limit: 1
        filter: { datetimeMinute_geq: $from, datetimeMinute_lt: $to }
      ) {
        sum { egressBytes }
      }
      hubs: callsTurnUsageAdaptiveGroups(
        limit: $rows
        orderBy: [sum_egressBytes_DESC]
        filter: { datetimeMinute_geq: $from, datetimeMinute_lt: $to }
      ) {
        dimensions { customIdentifier }
        sum { egressBytes }
      }
    }
  }
}";

pub struct CloudflareAnalytics {
    http: reqwest::Client,
    endpoint: String,
    account_id: String,
    token: String,
}

impl std::fmt::Debug for CloudflareAnalytics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudflareAnalytics")
            .field("endpoint", &self.endpoint)
            .field("account_id", &self.account_id)
            .field("token", &"<redacted>")
            .finish()
    }
}

impl CloudflareAnalytics {
    pub fn new(account_id: impl Into<String>, token: impl Into<String>) -> Result<Self, ApiError> {
        Self::with_endpoint(account_id, token, CLOUDFLARE_GRAPHQL_URL)
    }

    /// With another GraphQL endpoint (tests point it at a mock server).
    pub fn with_endpoint(
        account_id: impl Into<String>,
        token: impl Into<String>,
        endpoint: &str,
    ) -> Result<Self, ApiError> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(ApiError::internal)?,
            endpoint: endpoint.to_string(),
            account_id: account_id.into(),
            token: token.into(),
        })
    }

    async fn post(&self, body: &Value) -> Result<Value, ApiError> {
        let resp = self
            .http
            .post(&self.endpoint)
            .bearer_auth(&self.token)
            .json(body)
            .send()
            .await
            .map_err(|e| ApiError::provider(format!("cloudflare analytics: {e}")))?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(ApiError::provider(format!(
                "cloudflare analytics {status}: {}",
                truncate(&body)
            )));
        }
        serde_json::from_str(&body)
            .map_err(|e| ApiError::provider(format!("cloudflare analytics answer: {e}")))
    }

    /// The request body for the account.
    pub fn account_request(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Value {
        json!({
            "query": ACCOUNT_QUERY,
            "variables": {
                "accountTag": self.account_id,
                "rows": PAGE_ROWS,
                "from": time(from),
                "to": time(to),
            },
        })
    }

    /// The request body for one hub.
    pub fn request(&self, hub_id: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Value {
        json!({
            "query": USAGE_QUERY,
            "variables": {
                "accountTag": self.account_id,
                "customIdentifiers": tags(hub_id),
                "from": time(from),
                "to": time(to),
            },
        })
    }
}

fn time(d: DateTime<Utc>) -> String {
    d.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// The account's node of a GraphQL answer.
fn account_of(v: &Value) -> Result<&Value, String> {
    if let Some(errors) = v["errors"].as_array()
        && !errors.is_empty()
    {
        let first = errors[0]["message"].as_str().unwrap_or("unknown error");
        return Err(format!("graphql: {first}"));
    }
    let accounts = v["data"]["viewer"]["accounts"]
        .as_array()
        .ok_or("graphql: no accounts in the answer")?;
    accounts
        .first()
        .ok_or_else(|| "graphql: account not found".into())
}

/// A row's `sum.egressBytes`: an answer without it is an error, never 0.
fn row_bytes(row: &Value) -> Result<u64, String> {
    row["sum"]["egressBytes"]
        .as_u64()
        .ok_or_else(|| "graphql: a row without egressBytes".into())
}

fn rows<'a>(account: &'a Value, node: &str) -> Result<&'a Vec<Value>, String> {
    account[node]
        .as_array()
        .ok_or_else(|| format!("graphql: no {node}"))
}

/// `egressBytes` from a GraphQL answer: no rows = nothing relayed.
pub fn parse_egress(v: &Value) -> Result<u64, String> {
    rows(account_of(v)?, "callsTurnUsageAdaptiveGroups")?
        .iter()
        .map(row_bytes)
        .try_fold(0u64, |sum, b| Ok(sum.saturating_add(b?)))
}

/// [`ACCOUNT_QUERY`]'s answer; `page` is the row limit it asked with. The
/// total is never below what the rows add up to.
pub fn parse_account(v: &Value, page: usize) -> Result<AccountUsage, String> {
    let account = account_of(v)?;
    let mut total_bytes = 0u64;
    for row in rows(account, "total")? {
        total_bytes = total_bytes.saturating_add(row_bytes(row)?);
    }
    let hubs = rows(account, "hubs")?;
    let mut by_identifier: HashMap<String, u64> = HashMap::with_capacity(hubs.len());
    let mut sum = 0u64;
    for row in hubs {
        let bytes = row_bytes(row)?;
        sum = sum.saturating_add(bytes);
        let id = row["dimensions"]["customIdentifier"]
            .as_str()
            .unwrap_or_default();
        let slot = by_identifier.entry(id.to_string()).or_insert(0);
        *slot = slot.saturating_add(bytes);
    }
    Ok(AccountUsage {
        total_bytes: total_bytes.max(sum),
        by_identifier,
        complete: hubs.len() < page,
    })
}

#[async_trait]
impl UsageSource for CloudflareAnalytics {
    async fn account(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<AccountUsage, ApiError> {
        let v = self.post(&self.account_request(from, to)).await?;
        parse_account(&v, PAGE_ROWS).map_err(ApiError::provider)
    }

    async fn egress_bytes(
        &self,
        hub_id: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<u64, ApiError> {
        let v = self.post(&self.request(hub_id, from, to)).await?;
        parse_egress(&v).map_err(ApiError::provider)
    }
}

pub(crate) fn truncate(s: &str) -> &str {
    let mut end = s.len().min(300);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// `{hubId: bytes}` from a JSON file, read on every call. A missing file
/// or hub reads as 0.
pub struct FileUsage {
    path: PathBuf,
}

impl FileUsage {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    async fn read(&self) -> Result<HashMap<String, u64>, ApiError> {
        let raw = match tokio::fs::read_to_string(&self.path).await {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
            Err(e) => {
                return Err(ApiError::internal(format!("{}: {e}", self.path.display())));
            }
        };
        serde_json::from_str(&raw)
            .map_err(|e| ApiError::internal(format!("{}: {e}", self.path.display())))
    }
}

/// A whole account from a map of it.
fn account_from(map: HashMap<String, u64>) -> AccountUsage {
    AccountUsage {
        total_bytes: map.values().fold(0u64, |a, b| a.saturating_add(*b)),
        by_identifier: map,
        complete: true,
    }
}

#[async_trait]
impl UsageSource for FileUsage {
    async fn account(
        &self,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
    ) -> Result<AccountUsage, ApiError> {
        Ok(account_from(self.read().await?))
    }

    async fn egress_bytes(
        &self,
        hub_id: &str,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
    ) -> Result<u64, ApiError> {
        Ok(self.read().await?.get(hub_id).copied().unwrap_or(0))
    }
}

/// Nothing relayed, ever (a provider without a usage source).
pub struct NoUsage;

#[async_trait]
impl UsageSource for NoUsage {
    async fn account(
        &self,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
    ) -> Result<AccountUsage, ApiError> {
        Ok(account_from(HashMap::new()))
    }

    async fn egress_bytes(
        &self,
        _hub_id: &str,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
    ) -> Result<u64, ApiError> {
        Ok(0)
    }
}

/// `(hub, from, to)` of one read.
pub type UsageCall = (String, DateTime<Utc>, DateTime<Utc>);

/// Set by tests; hubs listed in `failing` answer an error.
#[derive(Default)]
pub struct FakeUsage {
    /// The account read fails.
    no_account: AtomicBool,
    /// Rows the account read returns at most (0: all).
    page: AtomicUsize,
    accounts: AtomicUsize,
    bytes: Mutex<HashMap<String, u64>>,
    failing: Mutex<Vec<String>>,
    calls: Mutex<Vec<UsageCall>>,
}

impl FakeUsage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, hub_id: &str, bytes: u64) {
        if let Ok(mut m) = self.bytes.lock() {
            m.insert(hub_id.to_string(), bytes);
        }
    }

    pub fn fail(&self, hub_id: &str) {
        if let Ok(mut f) = self.failing.lock() {
            f.push(hub_id.to_string());
        }
    }

    /// Makes the account read fail, as in an analytics outage.
    pub fn fail_account(&self, failing: bool) {
        self.no_account.store(failing, Ordering::Relaxed);
    }

    /// Caps the account read at its `rows` heaviest identifiers.
    pub fn page(&self, rows: usize) {
        self.page.store(rows, Ordering::Relaxed);
    }

    /// Account reads so far.
    pub fn account_reads(&self) -> usize {
        self.accounts.load(Ordering::Relaxed)
    }

    /// `(hub, from, to)` of every read of one hub so far.
    pub fn calls(&self) -> Vec<UsageCall> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

#[async_trait]
impl UsageSource for FakeUsage {
    async fn account(
        &self,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
    ) -> Result<AccountUsage, ApiError> {
        self.accounts.fetch_add(1, Ordering::Relaxed);
        if self.no_account.load(Ordering::Relaxed) {
            return Err(ApiError::provider("fake usage failure"));
        }
        let map = self.bytes.lock().map(|m| m.clone()).unwrap_or_default();
        let mut out = account_from(map);
        let page = self.page.load(Ordering::Relaxed);
        if page > 0 && out.by_identifier.len() >= page {
            let mut rows: Vec<(String, u64)> = out.by_identifier.drain().collect();
            rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            rows.truncate(page);
            out.by_identifier = rows.into_iter().collect();
            out.complete = false;
        }
        Ok(out)
    }

    async fn egress_bytes(
        &self,
        hub_id: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<u64, ApiError> {
        if let Ok(mut c) = self.calls.lock() {
            c.push((hub_id.to_string(), from, to));
        }
        if self
            .failing
            .lock()
            .map(|f| f.iter().any(|h| h == hub_id))
            .unwrap_or(false)
        {
            return Err(ApiError::provider("fake usage failure"));
        }
        Ok(self
            .bytes
            .lock()
            .map(|m| m.get(hub_id).copied().unwrap_or(0))
            .unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[tokio::test]
    async fn cloudflare_sums_one_hub_for_the_month() {
        let server = MockServer::start().await;
        let hub = "0192a8f0-0000-7000-8000-0000000000a1";
        Mock::given(method("POST"))
            .and(path("/client/v4/graphql"))
            .and(header("authorization", "Bearer analytics-token"))
            .and(body_partial_json(json!({ "variables": {
                "accountTag": "acc123",
                "customIdentifiers": [
                    "0192a8f00000700080000000000000a1",
                    hub,
                    "0192a8f0-0000-7000-8000-00000000",
                ],
                "from": "2026-10-01T00:00:00Z",
                "to": "2026-10-09T12:00:00Z",
            }})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": { "viewer": { "accounts": [
                    { "callsTurnUsageAdaptiveGroups": [ { "sum": { "egressBytes": 162641324 } } ] }
                ] } },
                "errors": null
            })))
            .expect(1)
            .mount(&server)
            .await;
        let cf = CloudflareAnalytics::with_endpoint(
            "acc123",
            "analytics-token",
            &format!("{}/client/v4/graphql", server.uri()),
        )
        .unwrap();
        let bytes = cf
            .egress_bytes(hub, at("2026-10-01T00:00:00Z"), at("2026-10-09T12:00:00Z"))
            .await
            .unwrap();
        assert_eq!(bytes, 162_641_324);
        assert!(!format!("{cf:?}").contains("analytics-token"));

        let req = cf.request(hub, at("2026-10-01T00:00:00Z"), at("2026-10-02T00:00:00Z"));
        let q = req["query"].as_str().unwrap();
        for part in [
            "callsTurnUsageAdaptiveGroups",
            "customIdentifier_in: $customIdentifiers",
            "datetimeMinute_geq: $from",
            "datetimeMinute_lt: $to",
            "accountTag: $accountTag",
            "sum { egressBytes }",
            "limit: 1",
        ] {
            assert!(q.contains(part), "{part} in {q}");
        }
    }

    #[test]
    fn a_hub_has_one_tag_of_32_characters() {
        let hub = "0192a8f0-0000-7000-8000-0000000000a1";
        assert_eq!(tag(hub), "0192a8f00000700080000000000000a1");
        assert_eq!(hub_of(&tag(hub)).as_deref(), Some(hub));
        assert_eq!(
            tags(hub),
            vec![tag(hub), hub.to_string(), hub[..32].to_string()]
        );
        // The same UUID written another way is another hub id.
        for other in [hub.to_uppercase(), tag(hub), format!("{{{hub}}}")] {
            assert_eq!(tag(&other).len(), 32);
            assert_ne!(tag(&other), tag(hub), "{other}");
        }
    }

    #[tokio::test]
    async fn cloudflare_reads_the_whole_account_in_one_request() {
        let server = MockServer::start().await;
        let row = |id: &str, n: u64| json!({ "dimensions": { "customIdentifier": id }, "sum": { "egressBytes": n } });
        let hub = "0192a8f0-0000-7000-8000-0000000000a1";
        Mock::given(method("POST"))
            .and(body_partial_json(json!({ "variables": {
                "accountTag": "acc123",
                "rows": 10_000,
                "from": "2026-10-01T00:00:00Z",
                "to": "2026-10-09T12:00:00Z",
            }})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": { "viewer": { "accounts": [{
                    "total": [{ "sum": { "egressBytes": 5_000 } }],
                    "hubs": [row(&tag(hub), 3_000), row(hub, 400), row("someone", 50)]
                }] } },
                "errors": null
            })))
            .expect(1)
            .mount(&server)
            .await;
        let cf = CloudflareAnalytics::with_endpoint("acc123", "t", &server.uri()).unwrap();
        let u = cf
            .account(at("2026-10-01T00:00:00Z"), at("2026-10-09T12:00:00Z"))
            .await
            .unwrap();
        assert_eq!(u.total_bytes, 5_000);
        assert_eq!(u.hub(hub), Some(3_400), "before and after the tag");
        assert_eq!(u.hub("0192a8f0-0000-7000-8000-0000000000a2"), Some(0));
        assert!(u.complete);
        for part in ["orderBy: [sum_egressBytes_DESC]", "limit: $rows"] {
            assert!(ACCOUNT_QUERY.contains(part), "{part}");
        }
    }

    #[test]
    fn a_full_page_doesnt_speak_for_the_hubs_it_leaves_out() {
        let v = json!({ "data": { "viewer": { "accounts": [{
            "total": [{ "sum": { "egressBytes": 10 } }],
            "hubs": [
                { "dimensions": { "customIdentifier": "a" }, "sum": { "egressBytes": 9 } },
                { "dimensions": { "customIdentifier": "b" }, "sum": { "egressBytes": 8 } },
            ]
        }] } } });
        let u = parse_account(&v, 2).unwrap();
        assert!(!u.complete);
        assert_eq!((u.hub("a"), u.hub("c")), (Some(9), None));
        assert_eq!(u.total_bytes, 17, "never below its rows");
        // A changed answer is an error, never zero usage.
        let broken = json!({ "data": { "viewer": { "accounts": [{
            "total": [{ "sum": {} }], "hubs": [] }] } } });
        assert!(parse_account(&broken, 2).is_err());
        assert!(
            parse_account(
                &json!({ "data": { "viewer": { "accounts": [{ "total": [] }] } } }),
                2
            )
            .is_err()
        );
    }

    #[tokio::test]
    async fn cloudflare_errors_are_errors() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(429).set_body_string("slow down"))
            .mount(&server)
            .await;
        let cf = CloudflareAnalytics::with_endpoint("a", "t", &server.uri()).unwrap();
        let now = at("2026-10-09T12:00:00Z");
        assert!(cf.egress_bytes("h", now, now).await.is_err());
    }

    #[test]
    fn graphql_answers() {
        assert_eq!(
            parse_egress(&json!({ "data": { "viewer": { "accounts": [
                { "callsTurnUsageAdaptiveGroups": [] } ] } }, "errors": null })),
            Ok(0)
        );
        assert!(
            parse_egress(&json!({ "data": null, "errors": [{ "message": "not authorized" }] }))
                .unwrap_err()
                .contains("not authorized")
        );
        assert!(parse_egress(&json!({ "data": { "viewer": { "accounts": [] } } })).is_err());
    }

    #[tokio::test]
    async fn the_file_source_reads_a_map_each_time() {
        let dir = std::env::temp_dir().join(format!("camstead-usage-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("usage.json");
        let src = FileUsage::new(&file);
        let now = at("2026-10-09T12:00:00Z");
        assert_eq!(src.egress_bytes("h1", now, now).await.unwrap(), 0);
        std::fs::write(&file, r#"{"h1": 1104000000}"#).unwrap();
        assert_eq!(
            src.egress_bytes("h1", now, now).await.unwrap(),
            1_104_000_000
        );
        assert_eq!(src.egress_bytes("h2", now, now).await.unwrap(), 0);
        std::fs::write(&file, "not json").unwrap();
        assert!(src.egress_bytes("h1", now, now).await.is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
