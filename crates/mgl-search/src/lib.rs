//! Concurrent, opt-in indexer queries and privacy-aware result selection.
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    #[default]
    All,
    Movies,
    Tv,
    Anime,
    Music,
    Apps,
    Games,
    Books,
    Other,
    Adult,
}
#[derive(Clone, Copy, Default, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    #[default]
    Public,
    Supplied,
    Unknown,
    Private,
}

#[derive(Default, Clone)]
struct Row {
    name: String,
    info_hash: String,
    magnet: String,
    policy: Policy,
    size_bytes: Option<u64>,
    seeders: Option<u64>,
    leechers: Option<u64>,
    published_at: Option<i64>,
    category: Option<Category>,
    detail_url: Option<String>,
    torrent_url: Option<String>,
    direct_url: Option<String>,
    hidden: bool,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, thiserror::Error)]
#[serde(rename_all = "snake_case")]
#[error("{self:?}")]
pub enum Error {
    InvalidRequest,
    Parse,
    Indexer,
    NotFound,
    Network,
    Timeout,
    Blocked,
    TooLarge,
    Unavailable,
}
struct Request {
    url: Url,
    body: Option<serde_json::Value>,
}
impl Request {
    fn get(url: Url) -> Self {
        Self { url, body: None }
    }
}
#[derive(Default)]
struct Context<'a> {
    base: &'a str,
    query: &'a str,
    category: Category,
    page: usize,
    limit: usize,
    hide_adult: bool,
    trusted_only: bool,
    after: Option<u64>,
}

mod helpers;
mod maglev_tls;
mod transport;
use helpers::*;
use transport::*;
mod json;
mod rss;
mod torznab;

mod aggregate;
mod providers;
mod ranking;
pub use aggregate::{Download, Hit, Response};
use providers::Adapter;
pub use providers::{PROVIDERS, Provider};
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Default, Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Best,
    Seeders,
    Newest,
    Size,
    Name,
}

/// A shipped provider, a user-selected mirror, or a named Torznab endpoint.
/// Deliberately neither Debug nor Serialize. The endpoint can contain secrets.
#[derive(Clone)]
pub struct Indexer {
    id: String,
    provider: Option<&'static Provider>,
    base: Option<String>,
    key: String,
    categories: Vec<Category>,
}
impl Indexer {
    pub fn builtin(id: &str) -> Result<Self, Error> {
        let p = PROVIDERS
            .iter()
            .find(|p| p.id == id)
            .ok_or(Error::InvalidRequest)?;
        Ok(Self {
            id: id.into(),
            provider: Some(p),
            base: None,
            key: String::new(),
            categories: p.categories.to_vec(),
        })
    }
    pub fn mirror(id: &str, base: &str) -> Result<Self, Error> {
        let mut provider = Self::builtin(id)?;
        let url = endpoint(base)?;
        if url.query().is_some() || url.fragment().is_some() {
            return Err(Error::InvalidRequest);
        }
        provider.base = Some(url.as_str().trim_end_matches('/').into());
        Ok(provider)
    }
    pub fn torznab(id: &str, base: &str, key: &str) -> Result<Self, Error> {
        let id = id.strip_prefix("torznab:").unwrap_or(id);
        if id.is_empty()
            || id.len() > 64
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err(Error::InvalidRequest);
        }
        endpoint(base)?;
        use Category::*;
        Ok(Self {
            id: format!("torznab:{id}"),
            provider: None,
            base: Some(torznab::address(base)?),
            key: key.into(),
            categories: vec![Movies, Tv, Anime, Music, Apps, Games, Books, Other, Adult],
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn categories(mut self, categories: &[Category]) -> Self {
        self.categories.retain(|c| categories.contains(c));
        self
    }
    fn eligible(&self, q: &Query) -> bool {
        if self.provider.is_some_and(|p| p.adult)
            && !(q.adult && (q.category != Category::All || q.adult_in_all))
        {
            return false;
        }
        self.categories.iter().any(|&c| {
            (c != Category::Adult || q.adult) && (q.category == Category::All || c == q.category)
        })
    }
}
fn endpoint(base: &str) -> Result<Url, Error> {
    let url = Url::parse(base.trim()).map_err(|_| Error::InvalidRequest)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::InvalidRequest);
    }
    Ok(url)
}

/// Limits and page are per source. Size bounds are inclusive bytes.
pub struct Query {
    pub text: String,
    pub indexers: Vec<Indexer>,
    pub category: Category,
    pub sort: Sort,
    pub page: usize,
    pub limit: usize,
    pub after: Option<u64>,
    pub timeout: Duration,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub hide_dead: bool,
    pub adult: bool,
    pub adult_in_all: bool,
    pub trusted_only: bool,
}
impl Query {
    pub fn new(text: impl Into<String>, indexers: Vec<Indexer>) -> Self {
        Self {
            text: text.into(),
            indexers,
            category: Category::All,
            sort: Sort::Best,
            page: 1,
            limit: 50,
            after: None,
            timeout: Duration::from_secs(8),
            min_size: None,
            max_size: None,
            hide_dead: true,
            adult: false,
            adult_in_all: false,
            trusted_only: false,
        }
    }
    /// Explicitly select Maglev's shipped default providers.
    pub fn defaults(text: impl Into<String>) -> Self {
        Self::new(
            text,
            PROVIDERS
                .iter()
                .filter(|p| p.enabled_by_default)
                .map(|p| Indexer::builtin(p.id).unwrap())
                .collect(),
        )
    }
    fn context<'a>(&'a self, base: &'a str) -> Context<'a> {
        Context {
            query: self.text.trim(),
            base,
            category: self.category,
            page: self.page,
            limit: self.limit,
            hide_adult: !self.adult || (self.category == Category::All && !self.adult_in_all),
            trusted_only: self.trusted_only,
            after: self.after,
        }
    }
}

#[derive(Serialize, Debug)]
pub struct Status {
    pub id: String,
    pub count: usize,
    pub elapsed_ms: u128,
    pub error: Option<Error>,
    pub next_cursor: Option<u64>,
}
struct Answer {
    status: Status,
    base: String,
    rows: Vec<Row>,
    custom: bool,
    adapter: Option<Adapter>,
}

/// Reuse across searches for connection pooling and Maglev's per-source cooldown.
pub struct Search {
    public: reqwest::Client,
    custom: reqwest::Client,
    failures: Mutex<HashMap<String, (u8, Instant)>>,
}
impl Search {
    pub fn new() -> Result<Self, Error> {
        Ok(Self {
            public: client(false)?,
            custom: client(true)?,
            failures: Mutex::default(),
        })
    }
    pub async fn search(&self, q: &Query) -> Result<Response, Error> {
        self.search_with_progress(q, |_| {}).await
    }
    /// Receives each status as it settles. Only the final merged results may be
    /// resolved so a late private duplicate can still constrain a public match.
    pub async fn search_with_progress(
        &self,
        q: &Query,
        progress: impl Fn(&Status),
    ) -> Result<Response, Error> {
        let mut ids = HashSet::new();
        if q.text.trim().is_empty()
            || q.text.len() > 1024
            || !(1..=100).contains(&q.limit)
            || !(1..=1000000).contains(&q.page)
            || q.timeout.is_zero()
            || q.timeout > Duration::from_secs(60)
            || q.min_size.zip(q.max_size).is_some_and(|(a, b)| a > b)
            || q.indexers.len() > 64
            || q.indexers.iter().any(|p| !ids.insert(p.id()))
        {
            return Err(Error::InvalidRequest);
        }
        let jobs = q.indexers.iter().filter(|p| p.eligible(q)).map(|p| async {
            let answer = self.run(p, q).await;
            progress(&answer.status);
            answer
        });
        let answers = futures::future::join_all(jobs).await;
        if answers.is_empty() {
            return Err(Error::InvalidRequest);
        }
        Ok(aggregate::merge(answers, q))
    }
    async fn run(&self, p: &Indexer, q: &Query) -> Answer {
        let start = Instant::now();
        let custom = p.base.is_some();
        let client = if custom { &self.custom } else { &self.public };
        let adapter = p.provider.map(|p| p.adapter);
        let paused = self
            .failures
            .lock()
            .unwrap()
            .get(&p.id)
            .is_some_and(|(count, at)| *count >= 3 && at.elapsed() < Duration::from_secs(300));
        let query = async {
            let mut last = Error::Unavailable;
            let bases = p.base.as_deref();
            let bases = if custom {
                bases.as_slice()
            } else {
                p.provider.unwrap().mirrors
            };
            for &base in bases.iter().take(2) {
                let ctx = q.context(base);
                let response = match adapter {
                    None => {
                        let text = fetch(client, torznab::request(&ctx, &p.key)?).await?;
                        torznab::parse(&ctx, &text).map(|rows| (rows, None))
                    }
                    Some(Adapter::Json) => json::search(&p.id, &ctx, client).await,
                    Some(Adapter::Rss) => rss::search(&p.id, &ctx, client).await.map(|r| (r, None)),
                    Some(Adapter::Html) => {
                        html::search(&p.id, &ctx, client).await.map(|r| (r, None))
                    }
                    Some(Adapter::General) => general::search(&p.id, &ctx, client)
                        .await
                        .map(|r| (r, None)),
                };
                match response {
                    Ok((mut rows, cursor)) => {
                        rows.retain_mut(|r| {
                            r.hidden = ctx.hide_adult
                                && !matches!(r.category, Some(Category::Movies | Category::Tv))
                                && (r.category == Some(Category::Adult) || ranking::adult(&r.name));
                            r.policy >= Policy::Unknown
                                || (!r.hidden && (!q.hide_dead || r.seeders != Some(0)))
                        });
                        rows.truncate(q.limit);
                        return Ok((base.to_owned(), rows, cursor));
                    }
                    Err(e @ Error::Network) => last = e,
                    Err(e) => return Err(e),
                }
            }
            Err(last)
        };
        let result = if paused {
            Err(Error::Unavailable)
        } else {
            tokio::time::timeout(q.timeout, query)
                .await
                .unwrap_or(Err(Error::Timeout))
        };
        let error = result.as_ref().err().copied();
        let (base, rows, next_cursor) = result.unwrap_or_default();
        if !paused {
            let mut failures = self.failures.lock().unwrap();
            if error.is_none() {
                failures.remove(&p.id);
            } else if error != Some(Error::Blocked) {
                let count = failures
                    .get(&p.id)
                    .map_or(0, |(c, _)| if *c >= 3 { 0 } else { *c });
                failures.insert(p.id.clone(), (count + 1, Instant::now()));
            }
        }
        let count = rows.len();
        Answer {
            base,
            rows,
            custom,
            adapter,
            status: Status {
                id: p.id.clone(),
                count,
                elapsed_ms: start.elapsed().as_millis(),
                error,
                next_cursor,
            },
        }
    }
}
mod general;
mod html;
#[cfg(test)]
mod tests;
