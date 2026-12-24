use super::{API, GitHub, github_headers, url};
use crate::{
    header_text,
    inventory::{valid_name, valid_oid},
};
use axum::{
    Json,
    body::Bytes,
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use reqwest::RequestBuilder;
use serde_json::json;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, watch};
use url::Url;

const OBJECT_LIMIT: usize = 4 * 1024 * 1024;
const CACHE_LIMIT: usize = 24 * 1024 * 1024;
const ENTRY_LIMIT: usize = 128;
const REQUEST_LIMIT: usize = 8;
const RETENTION: Duration = Duration::from_secs(15 * 60);

#[derive(Clone)]
struct Saved {
    bytes: Bytes,
    etag: HeaderValue,
    expires: Instant,
}

type Result = std::result::Result<(Bytes, &'static str), StatusCode>;
type Pending = watch::Receiver<Option<Result>>;

#[derive(Default)]
struct Cache {
    entries: VecDeque<(String, Saved)>,
    in_flight: HashMap<String, Pending>,
    cached_bytes: usize,
    paused_until: Option<Instant>,
}

impl Cache {
    fn remove(&mut self, key: &str) {
        if let Some(index) = self.entries.iter().position(|(entry, _)| entry == key) {
            self.cached_bytes -= self.entries.remove(index).unwrap().1.bytes.len();
        }
    }

    fn store(&mut self, key: String, bytes: Bytes, etag: HeaderValue) {
        while self.entries.len() >= ENTRY_LIMIT || self.cached_bytes + bytes.len() > CACHE_LIMIT {
            self.cached_bytes -= self.entries.pop_front().unwrap().1.bytes.len();
        }
        self.cached_bytes += bytes.len();
        self.entries.push_back((
            key,
            Saved {
                bytes,
                etag,
                expires: Instant::now() + RETENTION,
            },
        ));
    }
}

#[derive(Default)]
pub(super) struct PublicObjects(Arc<Mutex<Cache>>);

impl PublicObjects {
    pub async fn handle(&self, github: &GitHub, method: &Method, uri: &Uri) -> Response {
        if *method != Method::GET {
            return error(StatusCode::METHOD_NOT_ALLOWED);
        }
        let Some(target) = target(uri) else {
            return error(StatusCode::NOT_FOUND);
        };
        let key = target.to_string();
        let mut pending = {
            let mut cache = self.0.lock().await;
            if cache
                .paused_until
                .is_some_and(|until| Instant::now() < until)
            {
                return error(StatusCode::TOO_MANY_REQUESTS);
            }
            if let Some(pending) = cache.in_flight.get(&key) {
                pending.clone()
            } else {
                if cache.in_flight.len() >= REQUEST_LIMIT {
                    return error(StatusCode::SERVICE_UNAVAILABLE);
                }
                let (send, receive) = watch::channel(None);
                cache.in_flight.insert(key.clone(), receive.clone());
                let saved = cache
                    .entries
                    .iter()
                    .find(|(entry, _)| entry == &key)
                    .map(|(_, entry)| entry)
                    .filter(|entry| entry.expires > Instant::now())
                    .cloned();
                let request = github
                    .request(Method::GET, target)
                    .headers(github_headers(None))
                    .header(header::CACHE_CONTROL, "no-cache")
                    .timeout(Duration::from_secs(8));
                let cache = self.0.clone();
                tokio::spawn(async move {
                    let (result, etag, pause) = fetch(request, saved).await;
                    let mut cache = cache.lock().await;
                    cache.remove(&key);
                    if let (Ok((bytes, _)), Some(etag)) = (&result, etag) {
                        cache.store(key.clone(), bytes.clone(), etag);
                    }
                    cache.paused_until = cache.paused_until.max(pause);
                    cache.in_flight.remove(&key);
                    send.send_replace(Some(result));
                });
                receive
            }
        };
        let result = match pending.wait_for(|value| value.is_some()).await {
            Ok(value) => value.as_ref().unwrap().clone(),
            Err(_) => Err(StatusCode::SERVICE_UNAVAILABLE),
        };
        match result {
            Ok((bytes, cache)) => (
                [
                    (header::CACHE_CONTROL, "no-store"),
                    (header::CONTENT_TYPE, "application/json"),
                    (header::HeaderName::from_static("x-repo-city-cache"), cache),
                ],
                bytes,
            )
                .into_response(),
            Err(status) => error(status),
        }
    }
}

fn error(status: StatusCode) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "error": "Public Git object unavailable." })),
    )
        .into_response()
}

fn target(uri: &Uri) -> Option<Url> {
    let path = uri
        .path()
        .strip_prefix("/github/public")?
        .to_ascii_lowercase();
    let parts: Vec<_> = path.split('/').collect();
    let [
        "",
        "repos",
        owner,
        repo,
        "git",
        kind @ ("blobs" | "trees"),
        oid,
    ] = parts.as_slice()
    else {
        return None;
    };
    if !valid_name(owner) || !valid_name(repo) || !valid_oid(oid, 40, 64) {
        return None;
    }
    let mut target = url(API, &path);
    if let Some(query) = uri.query().filter(|query| !query.is_empty()) {
        if *kind != "trees" || query != "recursive=1" {
            return None;
        }
        target.set_query(Some(query));
    }
    Some(target)
}

fn is_public(headers: &HeaderMap) -> bool {
    let mut public = false;
    for directive in headers
        .get_all(header::CACHE_CONTROL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|value| value.trim().split('=').next().unwrap())
    {
        if directive.eq_ignore_ascii_case("public") {
            public = true;
        }
        if directive.eq_ignore_ascii_case("private") || directive.eq_ignore_ascii_case("no-store") {
            return false;
        }
    }
    public && !headers.contains_key(header::SET_COOKIE)
}

fn valid_etag(value: &HeaderValue) -> bool {
    let raw = value.as_bytes();
    let raw = raw.strip_prefix(b"W/").unwrap_or(raw);
    let [b'"', inner @ .., b'"'] = raw else {
        return false;
    };
    (1..=256).contains(&inner.len())
        && inner
            .iter()
            .all(|&byte| byte == 0x21 || (0x23..=0x7e).contains(&byte))
}

fn quota_pause(status: StatusCode, headers: &HeaderMap) -> Option<Instant> {
    let exhausted = status == StatusCode::FORBIDDEN
        && header_text(headers, "x-ratelimit-remaining") == Some("0");
    if status != StatusCode::TOO_MANY_REQUESTS && !exhausted {
        return None;
    }
    let retry = header_text(headers, "retry-after")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let reset = header_text(headers, "x-ratelimit-reset")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Instant::now()
        .checked_add(Duration::from_secs(
            60.max(retry).max(reset.saturating_sub(unix)),
        ))
        .or_else(|| Some(Instant::now() + Duration::from_secs(60)))
}

async fn fetch(
    mut request: RequestBuilder,
    saved: Option<Saved>,
) -> (Result, Option<HeaderValue>, Option<Instant>) {
    if let Some(saved) = &saved {
        request = request.header(header::IF_NONE_MATCH, saved.etag.clone());
    }
    let unavailable = (Err(StatusCode::SERVICE_UNAVAILABLE), None, None);
    let Ok(mut response) = request.send().await else {
        return unavailable;
    };
    let status = response.status();
    let headers = response.headers();
    let public = is_public(headers);
    let etag = headers.get(header::ETAG).cloned();
    if status == StatusCode::NOT_MODIFIED
        && public
        && let Some(saved) = saved
        && etag.as_ref().is_none_or(|etag| *etag == saved.etag)
    {
        return (Ok((saved.bytes, "REVALIDATED")), Some(saved.etag), None);
    }
    let pause = quota_pause(status, headers);
    let json = header_text(headers, "content-type").is_some_and(|value| {
        matches!(
            value
                .split(';')
                .next()
                .unwrap()
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "application/json" | "application/vnd.github+json"
        )
    });
    if status != StatusCode::OK || !public || !json {
        let status = if matches!(status.as_u16(), 403 | 404 | 429 | 503) {
            status
        } else {
            StatusCode::NOT_FOUND
        };
        return (Err(status), None, pause);
    }
    let too_large = (Err(StatusCode::PAYLOAD_TOO_LARGE), None, pause);
    if response
        .content_length()
        .is_some_and(|size| size > OBJECT_LIMIT as u64)
    {
        return too_large;
    }
    let mut bytes = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if bytes.len() + chunk.len() <= OBJECT_LIMIT => {
                bytes.extend_from_slice(&chunk)
            }
            Ok(Some(_)) => return too_large,
            Ok(None) => return (Ok((bytes.into(), "MISS")), etag.filter(valid_etag), pause),
            Err(_) => return unavailable,
        }
    }
}
