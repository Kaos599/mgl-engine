//! Group in configured priority order, independently of arrival order.
use super::*;
use sha2::{Digest, Sha256};
use std::cmp::Reverse;

/// Metadata safe to present without printing tracker URLs, passkeys or signed links.
#[derive(Serialize, Debug)]
pub struct Hit {
    /// Normalized BTIH, or a provider-specific key for a direct or unresolved result.
    pub id: String,
    /// Recheck provider and privacy scope when selecting across CLI invocations.
    pub selection: String,
    pub name: String,
    pub provider: String,
    pub sources: Vec<String>,
    pub policy: Policy,
    pub seeders: Option<u64>,
    pub leechers: Option<u64>,
    pub size_bytes: Option<u64>,
    pub published_at: Option<i64>,
    pub category: Option<Category>,
    pub direct: bool,
    pub available: bool,
    pub warning: Option<&'static str>,
}

#[derive(Serialize)]
pub struct Response {
    results: Vec<Hit>,
    sources: Vec<Status>,
    #[serde(skip)]
    choices: HashMap<String, Choice>,
    #[serde(skip)]
    timeout: Duration,
}

struct Choice {
    id: String,
    base: String,
    adapter: Option<Adapter>,
    custom: bool,
    row: Row,
}

/// Sensitive download material. A private file must be passed to the torrent
/// engine with private discovery forced, even if its metadata is unmarked.
pub enum Download {
    Magnet(String),
    PrivateFile(Vec<u8>),
    Direct(String),
}

fn has_field(uri: &str, field: &str) -> bool {
    uri.split_once('?').is_some_and(|(_, query)| {
        url::form_urlencoded::parse(query.as_bytes()).any(|(k, _)| k.eq_ignore_ascii_case(field))
    })
}
fn rank(row: &Row) -> (Policy, u8, Option<u64>) {
    let own = if has_field(&row.magnet, "tr") {
        2
    } else if row.policy == Policy::Private && row.torrent_url.is_some() {
        1
    } else {
        0
    };
    (row.policy, own, row.seeders)
}

pub(super) fn merge(mut answers: Vec<Answer>, q: &Query) -> Response {
    let mut groups: Vec<Vec<(usize, Row)>> = vec![];
    let mut indices = HashMap::new();
    for (i, answer) in answers.iter_mut().enumerate() {
        for row in answer.rows.drain(..) {
            let idx = *indices.entry(row.info_hash.clone()).or_insert_with(|| {
                groups.push(vec![]);
                groups.len() - 1
            });
            groups[idx].push((i, row))
        }
    }
    // A deferred result can resolve to any restricted hash. Bind its
    // selection to the restrictions that were present when it was shown.
    let mut restricted: Vec<_> = groups
        .iter()
        .flatten()
        .filter(|(_, r)| r.policy >= Policy::Unknown)
        .map(|(i, r)| (&r.info_hash, r.policy, &answers[*i].status.id))
        .collect();
    restricted.sort_unstable();
    let scope = Sha256::digest(serde_json::to_vec(&restricted).unwrap());
    let mut choices = HashMap::new();
    let mut results = vec![];
    for mut group in groups {
        let mut sources = Vec::new();
        for (i, _) in &group {
            let id = &answers[*i].status.id;
            if sources.last() != Some(id) {
                sources.push(id.clone())
            }
        }
        let size = group.iter().find_map(|(_, row)| row.size_bytes);
        let seeders = group.iter().filter_map(|(_, row)| row.seeders).max();
        let leechers = group.iter().filter_map(|(_, row)| row.leechers).max();
        let published_at = group.iter().filter_map(|(_, row)| row.published_at).min();
        group.sort_by_key(|(_, r)| Reverse(rank(r)));
        let mut it = group.into_iter();
        let (winner, mut row) = it.next().unwrap();
        if row.policy == Policy::Public && row.torrent_url.is_none() {
            row.torrent_url = it.find_map(|(_, r)| r.torrent_url);
        }
        let answer = &answers[winner];
        let provider = answer.status.id.clone();
        let id = row.info_hash.clone();
        let size_bytes = row.size_bytes.or(size);
        let hidden = row.hidden
            || q.hide_dead && seeders == Some(0)
            || q.min_size
                .is_some_and(|min| size_bytes.is_some_and(|s| s < min))
            || q.max_size
                .is_some_and(|max| size_bytes.is_some_and(|s| s > max));
        if !hidden {
            let warning = PROVIDERS
                .iter()
                .find(|p| p.id == provider)
                .and_then(|p| p.warning);
            let mut digest = Sha256::new();
            digest.update(serde_json::to_vec(&(&id, &provider, row.policy, &answer.base)).unwrap());
            if row.magnet.is_empty() && row.direct_url.is_none() && row.policy == Policy::Public {
                digest.update(scope)
            }
            let selection = data_encoding::HEXLOWER.encode(&digest.finalize()[..16]);
            results.push(Hit {
                selection,
                id: id.clone(),
                provider: provider.clone(),
                sources,
                policy: row.policy,
                category: row.category,
                direct: row.direct_url.is_some(),
                available: row.policy != Policy::Private
                    || !row.magnet.is_empty()
                    || row.torrent_url.is_some(),
                name: decode(&row.name),
                size_bytes,
                seeders,
                leechers,
                published_at,
                warning,
            });
        }
        // Hidden restricted rows still take precedence after a detail-page lookup.
        if !hidden || row.policy >= Policy::Unknown {
            choices.insert(
                id,
                Choice {
                    id: provider,
                    base: answer.base.clone(),
                    adapter: answer.adapter,
                    custom: answer.custom,
                    row,
                },
            );
        }
    }
    ranking::sort(&mut results, q.sort, &q.text);
    Response {
        results,
        sources: answers.into_iter().map(|a| a.status).collect(),
        choices,
        timeout: q.timeout,
    }
}

impl Response {
    pub fn results(&self) -> &[Hit] {
        &self.results
    }
    pub fn sources(&self) -> &[Status] {
        &self.sources
    }

    /// Resolve a listed ID, including any required second request. Credentials
    /// and magnets remain outside the serializable search report.
    pub async fn resolve(&self, id: &str) -> Result<Download, Error> {
        if !self.results.iter().any(|r| r.id == id && r.available) {
            return Err(Error::Unavailable);
        }
        tokio::time::timeout(self.timeout, self.resolve_inner(id))
            .await
            .map_err(|_| Error::Timeout)?
    }

    async fn resolve_inner(&self, id: &str) -> Result<Download, Error> {
        let mut choice = self.choices.get(id).ok_or(Error::Unavailable)?;
        if let Some(url) = &choice.row.direct_url {
            let own_book =
                choice.custom && choice.id == "gutenberg" && same_origin(&choice.base, url).is_ok();
            if !own_book && !public_https(url) {
                return Err(Error::Blocked);
            }
            return Ok(Download::Direct(url.clone()));
        }
        let mut row = choice.row.clone();
        if row.magnet.is_empty() && row.policy == Policy::Public {
            let client = client(choice.custom)?;
            let ctx = Context {
                base: &choice.base,
                ..Default::default()
            };
            match choice.adapter {
                Some(Adapter::Rss) => rss::resolve(&choice.id, &ctx, &client, &mut row).await?,
                Some(Adapter::General) => {
                    general::resolve(&choice.id, &ctx, &client, &mut row).await?
                }
                Some(Adapter::Html | Adapter::Json) => {
                    html::resolve(&choice.id, &ctx, &client, &mut row).await?
                }
                _ => return Err(Error::Unavailable),
            }
            if let Some(restricted) = self
                .choices
                .get(&row.info_hash)
                .filter(|c| c.row.policy >= Policy::Unknown)
            {
                choice = restricted;
                row = choice.row.clone();
            }
        }
        if row.hidden {
            return Err(Error::Unavailable);
        }
        if row.policy == Policy::Private && row.magnet.is_empty() {
            let link = row.torrent_url.ok_or(Error::Unavailable)?;
            let url = endpoint(&link)?;
            let own = choice.custom && same_origin(&choice.base, &link).is_ok();
            if !own && !public_https(&link) {
                return Err(Error::Blocked);
            }
            let (hash, bytes) = torrent_bytes(&metadata_client(own)?, url).await?;
            if hash != row.info_hash {
                return Err(Error::Parse);
            }
            return Ok(Download::PrivateFile(bytes));
        }
        if magnet_hash(&row.magnet).as_ref() != Some(&row.info_hash) {
            return Err(Error::Parse);
        }
        if row.policy != Policy::Private
            && let Some(xs) = row.torrent_url.filter(|url| public_https(url))
            && !has_field(&row.magnet, "xs")
        {
            row.magnet.push_str("&xs=");
            row.magnet.push_str(&encode(&xs));
        }
        Ok(Download::Magnet(row.magnet))
    }
}
