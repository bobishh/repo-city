mod public;
mod review;

use crate::{
    decode_path, header_text,
    inventory::{valid_name, valid_oid},
};
use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, Payload},
};
use axum::{
    Json,
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use public::PublicObjects;
use regex::Regex;
use reqwest::{Client, RequestBuilder, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    io,
    sync::LazyLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use url::Url;

const API: &str = "https://api.github.com";
const GITHUB: &str = "https://github.com";
const SESSION: &str = "__Host-repo-city";
const FLOW: &str = "__Host-repo-city-oauth";
const SESSION_MAX_SECONDS: u64 = 28_800;

static REVIEW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^/github/review/([A-Za-z0-9_.-]{1,100})/([A-Za-z0-9_.-]{1,100})/([1-9][0-9]{0,14})(?:/comments/([1-9][0-9]{0,15})/eyes)?$",
).unwrap()
});
static REPO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i-u)^/repos/[a-z0-9_.-]+/[a-z0-9_.-]+(?:/(?:branches|tags|commits|commits/[a-z0-9_.%~-]+|compare/[a-z0-9_.%~:-]+|pulls(?:/[1-9][0-9]{0,14}(?:/comments)?)?|git/(?:trees|blobs)/[a-f0-9]{40,64}))?$",
).unwrap()
});
static ACCOUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^/(?:user/(?:starred|installations(?:/[0-9]+/repositories)?)|users/[A-Za-z0-9_-]+/repos)$",
).unwrap()
});
static SEARCH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^repo:[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+(?: "[\p{L}\p{N}_-]+"){1,8}$"#).unwrap()
});
static RENAMED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/repositories/[0-9]+(?:/|$)").unwrap());

#[derive(Deserialize, Serialize)]
struct Session {
    token: String,
    login: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Flow {
    verifier: String,
    state: String,
    return_to: String,
}

#[derive(Deserialize, Serialize)]
struct Envelope<T> {
    #[serde(flatten)]
    content: T,
    expires: u64,
}

pub struct GitHub {
    client: Client,
    origin: Url,
    origin_string: String,
    id: String,
    secret: String,
    install_url: Option<String>,
    public: PublicObjects,
    cipher: Aes256Gcm,
    #[cfg(test)]
    upstream_override: Option<Url>,
}

impl GitHub {
    pub fn new(
        origin: &str,
        id: String,
        secret: String,
        slug: String,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let origin = Url::parse(origin)?;
        if !matches!(origin.scheme(), "https" | "http")
            || origin.host().is_none()
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.path() != "/"
            || origin.query().is_some()
            || origin.fragment().is_some()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "PUBLIC_ORIGIN must be an HTTP or HTTPS origin",
            )
            .into());
        }
        let origin_string = origin.origin().ascii_serialization();
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(15))
            .build()?;
        let install_url = (!slug.is_empty()
            && slug
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'))
        .then(|| format!("{GITHUB}/apps/{slug}/installations/new"));
        let key = Sha256::digest(format!("repo-city:github:v1:{secret}"));
        Ok(Self {
            client,
            origin,
            origin_string,
            id,
            secret,
            install_url,
            public: PublicObjects::default(),
            cipher: Aes256Gcm::new(&key),
            #[cfg(test)]
            upstream_override: None,
        })
    }

    fn request(&self, method: Method, target: Url) -> RequestBuilder {
        #[cfg(test)]
        if let Some(upstream) = &self.upstream_override {
            let mut mock = upstream.clone();
            mock.set_path(target.path());
            mock.set_query(target.query());
            return self
                .client
                .request(method, mock)
                .header("x-test-target", target.as_str());
        }
        self.client.request(method, target)
    }

    pub async fn handle(&self, request: Request) -> Response {
        let path = request.uri().path();
        if path.starts_with("/github/public/") {
            return self
                .public
                .handle(self, request.method(), request.uri())
                .await;
        }
        self.authenticate(request)
            .await
            .unwrap_or_else(|_| error(StatusCode::BAD_GATEWAY, "Could not reach GitHub."))
    }

    async fn authenticate(
        &self,
        request: Request,
    ) -> Result<Response, Box<dyn std::error::Error + Send + Sync>> {
        let uri = request.uri();
        let path = uri.path();
        let method = request.method();
        let headers = request.headers();
        let enabled = !self.id.is_empty() && !self.secret.is_empty();
        let session = || self.read_cookie::<Session>(headers, SESSION);
        let same_origin = || header_text(headers, "origin") == Some(self.origin_string.as_str());
        if path == "/github/session" && *method == Method::GET {
            let login = enabled.then(session).flatten().map(|session| session.login);
            return Ok(json_response(
                StatusCode::OK,
                json!({ "enabled": enabled, "login": login, "installUrl": self.install_url }),
            ));
        }
        if !enabled {
            return Ok(error(
                StatusCode::SERVICE_UNAVAILABLE,
                "GitHub sign-in is unavailable.",
            ));
        }
        let query: Vec<_> =
            url::form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes()).collect();
        let param = |name| query_value(&query, name);
        if path == "/github/blame" && *method == Method::GET {
            let Some(session) = session() else {
                return Ok(sign_in("Sign in with GitHub."));
            };
            let (Some(owner), Some(name), Some(oid), Some(file)) =
                (param("owner"), param("repo"), param("sha"), param("path"))
            else {
                return Ok(error(StatusCode::BAD_REQUEST, "Invalid blame target."));
            };
            if !valid_name(owner)
                || !valid_name(name)
                || !valid_oid(oid, 40, 40)
                || !review::valid_path(file)
            {
                return Ok(error(StatusCode::BAD_REQUEST, "Invalid blame target."));
            }
            let variables = json!({ "owner": owner, "name": name, "oid": oid, "path": file });
            let response = self.graphql(&session.token, BLAME_QUERY, variables).await?;
            if response.status() == StatusCode::UNAUTHORIZED {
                return Ok(relay(response));
            }
            if !response.status().is_success() {
                let status = if response.status() == StatusCode::FORBIDDEN {
                    StatusCode::FORBIDDEN
                } else {
                    StatusCode::BAD_GATEWAY
                };
                return Ok(error(status, "Line history unavailable."));
            }
            let value: Value = response.json().await?;
            return Ok(
                match value
                    .pointer("/data/repository/object/blame/ranges")
                    .filter(|value| value.is_array())
                {
                    Some(ranges) => json_response(StatusCode::OK, json!({ "ranges": ranges })),
                    None => error(StatusCode::NOT_FOUND, "Line history unavailable."),
                },
            );
        }
        if path == "/github/logout" && *method == Method::POST {
            if !same_origin() {
                return Ok(invalid_origin());
            }
            let mut response = StatusCode::NO_CONTENT.into_response();
            no_store(response.headers_mut());
            response
                .headers_mut()
                .insert(header::SET_COOKIE, cookie(SESSION, "", 0));
            return Ok(response);
        }
        if let Some(review) = REVIEW.captures(path) {
            let (owner, repo, number) = (&review[1], &review[2], &review[3]);
            if !valid_name(owner) || !valid_name(repo) {
                return Ok(error(StatusCode::NOT_FOUND, "Unknown GitHub route."));
            }
            if *method == Method::POST {
                if !same_origin() {
                    return Ok(invalid_origin());
                }
                if let Some(comment) = review.get(4) {
                    let Some(session) = session() else {
                        return Ok(sign_in("Sign in with GitHub to mark a comment viewed."));
                    };
                    return self
                        .react(&session, owner, repo, number, comment.as_str())
                        .await;
                }
                let Some(session) = session() else {
                    return Ok(sign_in("Sign in with GitHub to publish."));
                };
                let base = format!("/repos/{owner}/{repo}/pulls/{number}");
                let input = small_json(request).await;
                return Ok(review::publish(self, &base, session, input).await?);
            }
            if *method == Method::GET && review.get(4).is_none() {
                let Some(session) = session() else {
                    return Ok(sign_in("Sign in with GitHub."));
                };
                let cursor = param("cursor");
                let number = number.parse::<i32>();
                if number.is_err()
                    || cursor.is_some_and(|cursor| {
                        cursor.len() > 300
                            || !cursor.bytes().all(|byte| {
                                byte.is_ascii_alphanumeric() || b"_+/=-".contains(&byte)
                            })
                    })
                {
                    return Ok(error(StatusCode::BAD_REQUEST, "Invalid review request."));
                }
                let variables = json!({ "owner": owner, "repo": repo, "number": number.unwrap(), "cursor": cursor });
                let response = self
                    .graphql(&session.token, REVIEW_QUERY, variables)
                    .await?;
                if !response.status().is_success() {
                    return Ok(relay(response));
                }
                let value: Value = response.json().await?;
                return Ok(
                    match value
                        .pointer("/data/repository/pullRequest")
                        .filter(|pull| !pull["reviewThreads"].is_null())
                    {
                        Some(pull) => json_response(StatusCode::OK, pull),
                        None => error(StatusCode::NOT_FOUND, "Thread status unavailable."),
                    },
                );
            }
        }
        if *method != Method::GET {
            return Ok(error(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed."));
        }

        if path == "/github/login" {
            let verifier = random()?;
            let state = random()?;
            let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
            let mut authorization = url(GITHUB, "/login/oauth/authorize");
            authorization.query_pairs_mut().extend_pairs([
                ("client_id", self.id.as_str()),
                ("redirect_uri", self.callback_url().as_str()),
                ("state", &state),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ]);
            let flow = Flow {
                verifier,
                state,
                return_to: self.return_path(param("return")),
            };
            return Ok(redirect(
                authorization.as_str(),
                [self.seal(FLOW, &flow, 600)?],
            ));
        }
        if path == "/github/callback" {
            let flow = self.read_cookie::<Flow>(headers, FLOW);
            let return_to = self.return_path(flow.as_ref().map(|flow| flow.return_to.as_str()));
            let clear = cookie(FLOW, "", 0);
            let failed = || redirect(&self.return_url(&return_to, "failed"), [clear.clone()]);
            let Some(flow) = flow.filter(|flow| param("state") == Some(flow.state.as_str())) else {
                return Ok(failed());
            };
            let Some(code) = param("code").filter(|code| !code.is_empty()) else {
                return Ok(failed());
            };
            return Ok(match self.exchange(code, flow).await {
                Ok(cookie) => redirect(&self.return_url(&return_to, "connected"), [clear, cookie]),
                Err(_) => failed(),
            });
        }

        let Some(target) = endpoint(uri, &query) else {
            return Ok(error(StatusCode::NOT_FOUND, "Unknown GitHub route."));
        };
        let Some(session) = session() else {
            return Ok(sign_in("Sign in with GitHub."));
        };
        let response = self
            .request(Method::GET, target)
            .headers(github_headers(Some(&session.token)))
            .send()
            .await?;
        if response.status().is_redirection() {
            let next = header_text(response.headers(), "location")
                .and_then(|location| url(API, "/").join(location).ok());
            let Some(next) = next.filter(|next| {
                next.origin() == url(API, "/").origin()
                    && RENAMED.is_match(next.path())
                    && next.username().is_empty()
                    && next.password().is_none()
            }) else {
                return Ok(error(
                    StatusCode::NOT_FOUND,
                    "GitHub redirected this request.",
                ));
            };
            let renamed = self
                .request(Method::GET, next)
                .headers(github_headers(Some(&session.token)))
                .send()
                .await?;
            if renamed.status().is_redirection() {
                return Ok(error(
                    StatusCode::NOT_FOUND,
                    "GitHub redirected this request.",
                ));
            }
            return Ok(relay(renamed));
        }
        Ok(relay(response))
    }

    async fn graphql(
        &self,
        token: &str,
        query: &str,
        variables: Value,
    ) -> Result<reqwest::Response, reqwest::Error> {
        self.request(Method::POST, url(API, "/graphql"))
            .headers(github_headers(Some(token)))
            .json(&json!({ "query": query, "variables": variables }))
            .timeout(Duration::from_secs(12))
            .send()
            .await
    }

    async fn react(
        &self,
        session: &Session,
        owner: &str,
        repo: &str,
        number: &str,
        comment: &str,
    ) -> Result<Response, Box<dyn std::error::Error + Send + Sync>> {
        let base = format!("/repos/{owner}/{repo}/pulls");
        let target = format!("{base}/comments/{comment}");
        let response = self
            .request(Method::GET, url(API, &target))
            .headers(github_headers(Some(&session.token)))
            .timeout(Duration::from_secs(12))
            .send()
            .await?;
        if !response.status().is_success() {
            return Ok(relay(response));
        }
        let value: Value = response.json().await?;
        let pull = format!("{API}{base}/{number}");
        if !value["pull_request_url"]
            .as_str()
            .is_some_and(|url| url.eq_ignore_ascii_case(&pull))
        {
            return Ok(error(
                StatusCode::NOT_FOUND,
                "This comment is outside the selected pull request.",
            ));
        }
        let response = self
            .request(Method::POST, url(API, &format!("{target}/reactions")))
            .headers(github_headers(Some(&session.token)))
            .timeout(Duration::from_secs(12))
            .json(&json!({ "content": "eyes" }))
            .send()
            .await?;
        if response.status() == StatusCode::FORBIDDEN {
            return Ok(error(
                StatusCode::FORBIDDEN,
                "Marking viewed needs Pull requests: write.",
            ));
        }
        if !response.status().is_success() {
            return Ok(relay(response));
        }
        let value: Value = response.json().await?;
        if value["content"] != "eyes"
            || !value["user"]["login"]
                .as_str()
                .is_some_and(|login| login.eq_ignore_ascii_case(&session.login))
        {
            return Ok(error(
                StatusCode::BAD_GATEWAY,
                "GitHub did not confirm your reaction.",
            ));
        }
        Ok(json_response(StatusCode::OK, json!({ "viewed": true })))
    }

    fn callback_url(&self) -> String {
        format!("{}/github/callback", self.origin_string)
    }

    fn return_path(&self, value: Option<&str>) -> String {
        value
            .filter(|value| {
                value.starts_with('/')
                    && !value.starts_with("//")
                    && value.encode_utf16().count() <= 1200
            })
            .and_then(|value| self.origin.join(value).ok())
            .filter(|url| {
                url.origin() == self.origin.origin()
                    && (url.path() == "/" || super::city_path(url.path()))
            })
            .map(path_and_query)
            .unwrap_or_else(|| "/".into())
    }

    fn return_url(&self, return_to: &str, outcome: &str) -> String {
        let mut url = self.origin.join(return_to).unwrap();
        let params: Vec<_> = url
            .query_pairs()
            .filter(|(key, _)| key != "github")
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        url.query_pairs_mut()
            .clear()
            .extend_pairs(params)
            .append_pair("github", outcome);
        path_and_query(url)
    }

    async fn exchange(
        &self,
        code: &str,
        flow: Flow,
    ) -> Result<HeaderValue, Box<dyn std::error::Error + Send + Sync>> {
        let rejected = || io::Error::other("GitHub sign-in was rejected");
        let response = self
            .request(Method::POST, url(GITHUB, "/login/oauth/access_token"))
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.id.as_str()),
                ("client_secret", self.secret.as_str()),
                ("code", code),
                ("redirect_uri", self.callback_url().as_str()),
                ("code_verifier", flow.verifier.as_str()),
            ])
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(rejected().into());
        }
        let exchange: Value = response.json().await?;
        let token = exchange["access_token"]
            .as_str()
            .filter(|token| token.starts_with("ghu_"))
            .ok_or_else(rejected)?;
        let response = self
            .request(Method::GET, url(API, "/user"))
            .headers(github_headers(Some(token)))
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(rejected().into());
        }
        let profile: Value = response.json().await?;
        let login = profile["login"]
            .as_str()
            .filter(|login| {
                !login.is_empty()
                    && login
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            })
            .ok_or_else(rejected)?;
        let expires = &exchange["expires_in"];
        let seconds = expires
            .as_f64()
            .or_else(|| expires.as_str()?.parse().ok())
            .filter(|&seconds| seconds != 0.0 && !seconds.is_nan())
            .unwrap_or(SESSION_MAX_SECONDS as f64)
            .clamp(1.0, SESSION_MAX_SECONDS as f64) as u64;
        self.seal(
            SESSION,
            &Session {
                token: token.into(),
                login: login.into(),
            },
            seconds,
        )
    }

    fn seal(
        &self,
        name: &str,
        value: &impl Serialize,
        age: u64,
    ) -> Result<HeaderValue, Box<dyn std::error::Error + Send + Sync>> {
        let mut iv = [0; 12];
        getrandom::fill(&mut iv)?;
        let value = serde_json::to_vec(&Envelope {
            content: value,
            expires: now() + age * 1000,
        })?;
        let encrypted = self
            .cipher
            .encrypt(
                &iv.into(),
                Payload {
                    msg: &value,
                    aad: name.as_bytes(),
                },
            )
            .map_err(|_| io::Error::other("Could not encrypt GitHub session"))?;
        Ok(cookie(
            name,
            &format!(
                "{}.{}",
                URL_SAFE_NO_PAD.encode(iv),
                URL_SAFE_NO_PAD.encode(encrypted)
            ),
            age,
        ))
    }

    fn read_cookie<T: DeserializeOwned>(&self, headers: &HeaderMap, name: &str) -> Option<T> {
        let value = header_text(headers, "cookie")?
            .split(';')
            .find_map(|cookie| {
                let (key, value) = cookie.trim().split_once('=')?;
                (key == name).then_some(value)
            })?;
        if value.len() > 3600 {
            return None;
        }
        let (iv, encrypted) = value.split_once('.')?;
        let iv: [u8; 12] = URL_SAFE_NO_PAD.decode(iv).ok()?.try_into().ok()?;
        let encrypted = URL_SAFE_NO_PAD.decode(encrypted).ok()?;
        let plaintext = self
            .cipher
            .decrypt(
                &iv.into(),
                Payload {
                    msg: &encrypted,
                    aad: name.as_bytes(),
                },
            )
            .ok()?;
        let envelope: Envelope<T> = serde_json::from_slice(&plaintext).ok()?;
        (now() < envelope.expires).then_some(envelope.content)
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn random() -> Result<String, getrandom::Error> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn cookie(name: &str, value: &str, age: u64) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age={age}"
    ))
    .unwrap()
}

fn no_store(headers: &mut HeaderMap) {
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
}

fn json_response(status: StatusCode, value: impl Serialize) -> Response {
    let mut response = (status, Json(value)).into_response();
    no_store(response.headers_mut());
    response
}

fn error(status: StatusCode, message: &str) -> Response {
    json_response(status, json!({ "error": message }))
}

fn sign_in(message: &str) -> Response {
    error(StatusCode::UNAUTHORIZED, message)
}

fn invalid_origin() -> Response {
    error(StatusCode::FORBIDDEN, "Invalid origin.")
}

fn redirect(location: &str, cookies: impl IntoIterator<Item = HeaderValue>) -> Response {
    let mut response = StatusCode::SEE_OTHER.into_response();
    no_store(response.headers_mut());
    response
        .headers_mut()
        .insert(header::LOCATION, HeaderValue::from_str(location).unwrap());
    for cookie in cookies {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
}

fn relay(response: reqwest::Response) -> Response {
    let (status, link) = (
        response.status(),
        response.headers().get(header::LINK).cloned(),
    );
    let body = if status == StatusCode::NO_CONTENT || status == StatusCode::NOT_MODIFIED {
        Body::empty()
    } else {
        Body::from_stream(response.bytes_stream())
    };
    let mut relayed = (status, body).into_response();
    let headers = relayed.headers_mut();
    no_store(headers);
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Some(link) = link {
        headers.insert(header::LINK, link);
    }
    if status == StatusCode::UNAUTHORIZED {
        headers.insert(header::SET_COOKIE, cookie(SESSION, "", 0));
    }
    relayed
}

fn github_headers(token: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::ACCEPT,
        HeaderValue::from_static("application/vnd.github+json"),
    );
    headers.insert(header::USER_AGENT, HeaderValue::from_static("Repo City"));
    headers.insert(
        "x-github-api-version",
        HeaderValue::from_static("2022-11-28"),
    );
    if let Some(mut authorization) =
        token.and_then(|token| HeaderValue::from_str(&format!("Bearer {token}")).ok())
    {
        authorization.set_sensitive(true);
        headers.insert(header::AUTHORIZATION, authorization);
    }
    headers
}

fn query_value<'q>(params: &'q [(Cow<'_, str>, Cow<'_, str>)], name: &str) -> Option<&'q str> {
    params
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_ref())
}

fn url(origin: &str, path: &str) -> Url {
    Url::parse(&format!("{origin}{path}")).expect("fixed GitHub URL and validated path")
}

fn path_and_query(url: Url) -> String {
    url.query().map_or_else(
        || url.path().into(),
        |query| format!("{}?{query}", url.path()),
    )
}

fn endpoint(uri: &Uri, query: &[(Cow<'_, str>, Cow<'_, str>)]) -> Option<Url> {
    let path = uri.path().strip_prefix("/github/api/")?;
    let path = format!("/{path}");
    if path == "/search/commits" {
        let q = query_value(query, "q")?;
        if q.encode_utf16().count() > 220 || !SEARCH.is_match(q) {
            return None;
        }
        let mut target = url(API, &path);
        target
            .query_pairs_mut()
            .extend_pairs([("q", q), ("per_page", "8")]);
        return Some(target);
    }
    if !REPO.is_match(&path) && !ACCOUNT.is_match(&path) {
        return None;
    }
    let decoded = decode_path(&path)?;
    if decoded.contains('\\') || decoded.split('/').any(|part| matches!(part, "." | "..")) {
        return None;
    }
    let mut target = url(API, &path);
    if path.ends_with("/pulls")
        && let Some(state) = query_value(query, "state")
    {
        if !matches!(state, "open" | "closed" | "all") {
            return None;
        }
        target.query_pairs_mut().append_pair("state", state);
    }
    for name in ["per_page", "page", "recursive", "sort"] {
        if let Some(value) = query_value(query, name) {
            let valid = if name == "sort" {
                value == "pushed"
            } else {
                (1..=3).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
            };
            if !valid {
                return None;
            }
            target.query_pairs_mut().append_pair(name, value);
        }
    }
    Some(target)
}

async fn small_json(request: Request) -> Value {
    if !header_text(request.headers(), "content-type")
        .is_some_and(|value| value.to_ascii_lowercase().starts_with("application/json"))
    {
        return Value::Null;
    }
    match to_bytes(request.into_body(), 96 * 1024).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Value::Null,
    }
}

const BLAME_QUERY: &str = r#"query CityBlame($owner: String!, $name: String!, $oid: GitObjectID!, $path: String!) {
  repository(owner: $owner, name: $name) {
    object(oid: $oid) {
      ... on Commit {
        blame(path: $path) {
          ranges { startingLine endingLine commit { abbreviatedOid committedDate author { name user { login } } } }
        }
      }
    }
  }
}"#;

const REVIEW_QUERY: &str = r#"query CityReviewThreads($owner: String!, $repo: String!, $number: Int!, $cursor: String) {
  repository(owner: $owner, name: $repo) {
    pullRequest(number: $number) {
      headRefOid
      reviewThreads(first: 50, after: $cursor) {
        pageInfo { endCursor hasNextPage }
        nodes { isOutdated isResolved path line startLine originalLine originalStartLine diffSide startDiffSide
          comments(first: 50) { nodes { id reactionGroups { content viewerHasReacted } } }
        }
      }
    }
  }
}"#;

#[cfg(test)]
mod tests;
