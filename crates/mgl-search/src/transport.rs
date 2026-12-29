//! Searches never forward credentials on redirects or include URLs in diagnostics.
use super::*;
use mgl_policy::network::is_non_public_ip;
use reqwest::{Client, RequestBuilder};
use std::{sync::Arc, time::Duration};

struct PublicOnly {
    proxy_host: Option<String>,
}
impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let proxy = self.proxy_host.as_deref() == Some(name.as_str());
        Box::pin(async move {
            let addrs: Vec<_> = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|a| proxy || !is_non_public_ip(a.ip()))
                .collect();
            if addrs.is_empty() {
                return Err("non-public indexer".into());
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

pub(super) fn client(custom: bool) -> Result<Client, Error> {
    build_client(custom, !custom)
}
fn build_client(custom: bool, shipped: bool) -> Result<Client, Error> {
    let mut builder = maglev_tls::client_builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("MGL Engine/0.1")
        .timeout(Duration::from_secs(60));
    let mut proxy_host = None;
    if let Some(path) = std::env::var_os("MGL_SEARCH_CA_FILE") {
        let pem = std::fs::read(path).map_err(|_| Error::InvalidRequest)?;
        let roots =
            reqwest::Certificate::from_pem_bundle(&pem).map_err(|_| Error::InvalidRequest)?;
        if roots.is_empty() {
            return Err(Error::InvalidRequest);
        }
        builder = builder.tls_certs_merge(roots);
    }
    // Only shipped origins can opt into the host's HTTPS proxy. No
    // credentials or URLs taken from a response are forwarded to it.
    if shipped
        && let Ok(value) = std::env::var("HTTPS_PROXY").or_else(|_| std::env::var("https_proxy"))
        && !value.trim().is_empty()
    {
        proxy_host = Url::parse(&value)
            .ok()
            .and_then(|u| u.host_str().map(String::from));
        let proxy = reqwest::Proxy::https(value)
            .map_err(|_| Error::InvalidRequest)?
            .no_proxy(reqwest::NoProxy::from_env());
        builder = builder.proxy(proxy)
    }
    if !custom {
        builder = builder
            .https_only(true)
            .dns_resolver(Arc::new(PublicOnly { proxy_host }))
    }
    builder.build().map_err(|_| Error::Network)
}

fn failure(e: reqwest::Error) -> Error {
    if e.is_timeout() {
        Error::Timeout
    } else {
        Error::Network
    }
}

async fn read(request: RequestBuilder, limit: usize) -> Result<Vec<u8>, Error> {
    let mut response = request.send().await.map_err(failure)?;
    match response.status().as_u16() {
        200..=299 => {}
        300..=399 | 401 | 403 | 429 => return Err(Error::Blocked),
        404 => return Err(Error::NotFound),
        500..=599 => return Err(Error::Network),
        _ => return Err(Error::Indexer),
    }
    if response
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err(Error::TooLarge);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failure)? {
        if chunk.len() > limit - bytes.len() {
            return Err(Error::TooLarge);
        }
        bytes.extend_from_slice(&chunk)
    }
    Ok(bytes)
}

async fn text(request: RequestBuilder) -> Result<String, Error> {
    let bytes = read(request, 4 * 1024 * 1024).await?;
    let body = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => encoding_rs::WINDOWS_1251
            .decode(e.as_bytes())
            .0
            .into_owned(),
    };
    if body.contains("cf-chl-")
        || body.contains("challenge-platform/")
        || body.contains("<title>Just a moment...")
    {
        return Err(Error::Blocked);
    }
    Ok(body.trim_start_matches('\u{feff}').to_owned())
}

pub(super) async fn fetch(client: &Client, req: Request) -> Result<String, Error> {
    let request = match req.body {
        Some(value) => client
            .post(req.url)
            .header("Content-Type", "application/json")
            .body(value.to_string()),
        None => client.get(req.url),
    };
    text(request.header("Accept","application/json, application/rss+xml, application/atom+xml, application/xml, text/xml, text/html, */*;q=0.5")).await
}
pub(super) async fn fetch_ajax(client: &Client, url: Url) -> Result<String, Error> {
    text(
        client
            .post(url)
            .header("X-Requested-With", "XMLHttpRequest")
            .header("Accept", "application/json")
            .body(""),
    )
    .await
}

pub(super) fn metadata_client(own: bool) -> Result<Client, Error> {
    build_client(own, false)
}
pub(super) async fn torrent_bytes(client: &Client, url: Url) -> Result<(String, Vec<u8>), Error> {
    let bytes = read(client.get(url), 10 * 1024 * 1024).await?;
    let hash = librqbit_core::torrent_metainfo::torrent_from_bytes(&bytes)
        .map_err(|_| Error::Parse)?
        .info_hash
        .as_string();
    Ok((hash, bytes))
}

pub(super) async fn torrent_hash(client: &Client, url: Url) -> Result<String, Error> {
    let (hash, bytes) = torrent_bytes(client, url).await?;
    let meta =
        librqbit_core::torrent_metainfo::torrent_from_bytes(&bytes).map_err(|_| Error::Parse)?;
    if meta.info.data.private {
        return Err(Error::Blocked);
    }
    Ok(hash)
}
pub(super) async fn fetch_form(client: &Client, url: Url, body: String) -> Result<String, Error> {
    text(
        client
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body),
    )
    .await
}
