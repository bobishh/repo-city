use super::*;
use axum::{Router, handler::Handler};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tokio::{net::TcpListener, task::JoinHandle};

const SITE: &str = "https://repo-city.example";
const TOKEN: &str = "ghu_test-only";

struct Mock(Url, JoinHandle<()>);
impl Drop for Mock {
    fn drop(&mut self) {
        self.1.abort();
    }
}

async fn mock<T: 'static>(handler: impl Handler<T, ()>) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = Router::new().fallback(handler);
    Mock(
        Url::parse(&format!("http://{address}")).unwrap(),
        tokio::spawn(async move {
            axum::serve(listener, server).await.unwrap();
        }),
    )
}

fn github(mock: &Mock) -> GitHub {
    let mut github = GitHub::new(
        SITE,
        "test-id".into(),
        "test-secret".into(),
        "repo-city-viewer".into(),
    )
    .unwrap();
    github.upstream_override = Some(mock.0.clone());
    github
}

fn request(
    method: Method,
    path: &str,
    cookie: Option<&str>,
    origin: Option<&str>,
    payload: Option<Value>,
) -> Request {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    if let Some(origin) = origin {
        request = request.header(header::ORIGIN, origin);
    }
    let body = match payload {
        Some(payload) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(payload.to_string())
        }
        None => Body::empty(),
    };
    request.body(body).unwrap()
}

fn get(path: &str, cookie: Option<&str>) -> Request {
    request(Method::GET, path, cookie, None, None)
}

fn session_cookie(github: &GitHub) -> String {
    github
        .seal(
            SESSION,
            &Session {
                token: TOKEN.into(),
                login: "owner".into(),
            },
            3600,
        )
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .into()
}

fn cookie_pair(response: &Response, name: &str) -> String {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .find_map(|value| {
            let value = value.to_str().unwrap();
            value
                .starts_with(&format!("{name}="))
                .then(|| value.split(';').next().unwrap().to_owned())
        })
        .unwrap()
}

async fn body(response: Response) -> Value {
    serde_json::from_slice(
        &to_bytes(response.into_body(), 32 * 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap()
}

fn assert_token(request: &Request) {
    assert_eq!(
        header_text(request.headers(), "authorization"),
        Some("Bearer ghu_test-only")
    );
}

#[test]
fn sign_in_returns_to_a_city_but_never_to_a_service_endpoint() {
    let github = GitHub::new(SITE, String::new(), String::new(), String::new()).unwrap();
    for path in ["/github/docs", "/owner/repo/pull/12?file=src%2Flib.rs"] {
        assert_eq!(github.return_path(Some(path)), path);
    }
    for path in ["/github/login", "//outside.example/a/b", "/assets/og.jpg"] {
        assert_eq!(github.return_path(Some(path)), "/");
    }
}

#[tokio::test]
async fn oauth_preserves_pkce_cookie_security_and_picker_return_path() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let remote = mock({
        let (challenge, calls) = (challenge.clone(), calls.clone());
        move |request: Request| {
            let (challenge, calls) = (challenge.clone(), calls.clone());
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                match request.uri().path() {
                    "/login/oauth/access_token" => {
                        assert_eq!(request.method(), Method::POST);
                        let data = to_bytes(request.into_body(), 4096).await.unwrap();
                        let params: Vec<_> = url::form_urlencoded::parse(&data).collect();
                        let verify = query_value(&params, "code_verifier").unwrap();
                        assert_eq!(
                            URL_SAFE_NO_PAD.encode(Sha256::digest(verify)),
                            *challenge.lock().unwrap()
                        );
                        assert_eq!(query_value(&params, "code"), Some("example"));
                        assert_eq!(
                            query_value(&params, "redirect_uri"),
                            Some("https://repo-city.example/github/callback")
                        );
                        Json(json!({ "access_token": TOKEN, "expires_in": 3600 }))
                    }
                    "/user" => {
                        assert_token(&request);
                        Json(json!({ "login": "owner" }))
                    }
                    path => panic!("unexpected upstream {path}"),
                }
            }
        }
    })
    .await;
    let github = github(&remote);
    let login = github
        .handle(get("/github/login?return=%2F%3Fpicker%3D1", None))
        .await;
    assert_eq!(login.status(), StatusCode::SEE_OTHER);
    let authorization = Url::parse(header_text(login.headers(), "location").unwrap()).unwrap();
    assert_eq!(authorization.host_str(), Some("github.com"));
    let params: Vec<_> = authorization.query_pairs().collect();
    assert_eq!(query_value(&params, "code_challenge_method"), Some("S256"));
    *challenge.lock().unwrap() = query_value(&params, "code_challenge").unwrap().into();
    let state = query_value(&params, "state").unwrap();
    let flow = cookie_pair(&login, FLOW);

    let bad = github
        .handle(get("/github/callback?code=example&state=bad", Some(&flow)))
        .await;
    assert_eq!(bad.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        header_text(bad.headers(), "location"),
        Some("/?picker=1&github=failed")
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    let callback = github
        .handle(get(
            &format!("/github/callback?code=example&state={state}"),
            Some(&flow),
        ))
        .await;
    assert_eq!(
        header_text(callback.headers(), "location"),
        Some("/?picker=1&github=connected")
    );
    let cookies: Vec<_> = callback
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap())
        .collect();
    assert_eq!(cookies.len(), 2);
    assert!(cookies[0].ends_with("Max-Age=0"));
    assert!(cookies[1].contains("Secure; HttpOnly; SameSite=Lax; Max-Age=3600"));
    assert!(!cookies[1].contains(TOKEN));
    let session = cookie_pair(&callback, SESSION);
    assert_eq!(
        body(github.handle(get("/github/session", Some(&session))).await).await,
        json!({
            "enabled": true, "login": "owner", "installUrl": "https://github.com/apps/repo-city-viewer/installations/new",
        })
    );
    let tampered = format!("{session}A");
    assert!(
        body(github.handle(get("/github/session", Some(&tampered))).await).await["login"].is_null()
    );
    let session_renamed = session.replace(SESSION, FLOW);
    assert!(
        github
            .read_cookie::<Session>(get("/", Some(&session_renamed)).headers(), FLOW)
            .is_none()
    );
    assert!(github.return_path(Some("/\\outside.example/")) == "/");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn oauth_optional_and_non_success_exchange_clears_the_flow() {
    let disabled = GitHub::new(SITE, String::new(), String::new(), String::new()).unwrap();
    assert_eq!(
        body(disabled.handle(get("/github/session", None)).await).await["enabled"],
        false
    );
    let remote = mock(|request: Request| async move {
        assert_eq!(request.uri().path(), "/login/oauth/access_token");
        (
            StatusCode::FOUND,
            [(header::LOCATION, "https://outside.example/")],
            Json(json!({ "access_token": TOKEN })),
        )
    })
    .await;
    let github = github(&remote);
    assert_eq!(
        github
            .handle(get("/github/api/repos/owner/private", None))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        github.handle(get("/github/blame", None)).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let login = github
        .handle(get(
            "/github/login?return=%2F%3Fpicker%3D1%26repo%3Downer%252Fproject",
            None,
        ))
        .await;
    let authorization = Url::parse(header_text(login.headers(), "location").unwrap()).unwrap();
    let state = authorization
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1;
    let flow = cookie_pair(&login, FLOW);
    let check = |response: Response| {
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            header_text(response.headers(), "location"),
            Some("/?picker=1&repo=owner%2Fproject&github=failed")
        );
        assert!(
            header_text(response.headers(), "set-cookie")
                .unwrap()
                .ends_with("Max-Age=0")
        );
    };
    let callback = format!("/github/callback?code=example&state={state}");
    check(github.handle(get(&callback, Some(&flow))).await);
    drop(remote);
    check(github.handle(get(&callback, Some(&flow))).await);
}

#[tokio::test]
async fn authenticated_proxy_enforces_the_allowlist_and_redirect_boundary() {
    let hits = Arc::new(Mutex::new(Vec::new()));
    let remote = mock({
        let hits = hits.clone();
        move |request: Request| {
            let hits = hits.clone();
            async move {
                assert_token(&request);
                let target = header_text(request.headers(), "x-test-target")
                    .unwrap()
                    .to_owned();
                hits.lock().unwrap().push(target);
                match request.uri().path() {
                    "/repos/owner/private/branches" => {
                        assert_eq!(request.uri().query(), Some("per_page=100"));
                        (
                            [(
                                header::LINK,
                                "<https://api.github.com/example?page=2>; rel=\"next\"",
                            )],
                            Json(json!([{ "name": "private-branch" }])),
                        )
                            .into_response()
                    }
                    "/repos/owner/private/pulls" => {
                        assert_eq!(request.uri().query(), Some("state=all&per_page=50&page=2"));
                        Json(json!([{ "number": 1, "state": "closed" }])).into_response()
                    }
                    "/search/commits" => {
                        let params: Vec<_> =
                            url::form_urlencoded::parse(request.uri().query().unwrap().as_bytes())
                                .collect();
                        assert_eq!(
                            query_value(&params, "q"),
                            Some("repo:owner/private \"robot\" \"motor\"")
                        );
                        assert_eq!(query_value(&params, "per_page"), Some("8"));
                        Json(json!({ "items": [] })).into_response()
                    }
                    "/repos/owner/old-name" => (
                        StatusCode::MOVED_PERMANENTLY,
                        [(header::LOCATION, "https://api.github.com/repositories/123")],
                    )
                        .into_response(),
                    "/repositories/123" => (
                        StatusCode::FOUND,
                        [(header::LOCATION, "https://outside.example/")],
                    )
                        .into_response(),
                    "/repos/owner/expired" => StatusCode::UNAUTHORIZED.into_response(),
                    path => panic!("unexpected upstream {path}"),
                }
            }
        }
    })
    .await;
    let github = github(&remote);
    let session = session_cookie(&github);
    let request = |path| get(path, Some(&session));
    let branches = github
        .handle(request(
            "/github/api/repos/owner/private/branches?per_page=100",
        ))
        .await;
    assert_eq!(
        header_text(branches.headers(), "cache-control"),
        Some("private, no-store")
    );
    assert!(branches.headers().contains_key(header::LINK));
    assert_eq!(body(branches).await[0]["name"], "private-branch");
    let pulls = github
        .handle(request(
            "/github/api/repos/owner/private/pulls?state=all&per_page=50&page=2",
        ))
        .await;
    assert_eq!(
        body(pulls).await,
        json!([{ "number": 1, "state": "closed" }])
    );
    assert_eq!(github.handle(request("/github/api/search/commits?q=repo%3Aowner%2Fprivate+%22robot%22+%22motor%22&per_page=100")).await.status(), StatusCode::OK);
    assert_eq!(
        github
            .handle(request("/github/api/repos/owner/old-name"))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let denied = [
        "/github/api/repos/owner/private/pulls?state=invalid",
        "/github/api/search/commits?q=repo:owner/private+repo:another/project+%22robot%22",
        "/github/api/repos/owner/private/commits/..%2F..%2F..%2Fuser",
        "/github/api/user/emails",
    ];
    for path in denied {
        assert_eq!(
            github.handle(request(path)).await.status(),
            StatusCode::NOT_FOUND
        );
    }
    let expired = github
        .handle(request("/github/api/repos/owner/expired"))
        .await;
    assert!(
        header_text(expired.headers(), "set-cookie")
            .unwrap()
            .ends_with("Max-Age=0")
    );
    assert_eq!(
        github
            .handle(super::tests::request(
                Method::POST,
                "/github/api/repos/owner/private",
                Some(&session),
                Some(SITE),
                None
            ))
            .await
            .status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    let logout = |origin| {
        super::tests::request(Method::POST, "/github/logout", Some(&session), origin, None)
    };
    assert_eq!(
        github.handle(logout(None)).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        github.handle(logout(Some(SITE))).await.status(),
        StatusCode::NO_CONTENT
    );
    let hits = hits.lock().unwrap();
    assert_eq!(hits.len(), 6);
    assert_eq!(hits[3], "https://api.github.com/repos/owner/old-name");
    assert_eq!(hits[4], "https://api.github.com/repositories/123");
}

#[tokio::test]
async fn blame_review_threads_and_reactions_are_scoped() {
    let reaction_status = Arc::new(AtomicUsize::new(201));
    let wrong_pr = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let remote = mock({
        let (reaction_status, wrong_pr) = (reaction_status.clone(), wrong_pr.clone());
        move |request: Request| {
            let (reaction_status, wrong_pr) = (reaction_status.clone(), wrong_pr.clone());
            async move {
                assert_token(&request);
                match request.uri().path() {
                    "/graphql" => {
                        assert_eq!(request.method(), Method::POST);
                        let value: Value = serde_json::from_slice(&to_bytes(request.into_body(), 4096).await.unwrap()).unwrap();
                        let query = value["query"].as_str().unwrap();
                        if query.contains("CityBlame") {
                            assert!(query.contains("blame(path: $path)"));
                            assert_eq!(value["variables"], json!({ "owner": "owner", "name": "private", "oid": "a".repeat(40), "path": "src/hello [draft].rs" }));
                            Json(json!({ "data": { "repository": { "object": { "blame": { "ranges": [] } } } } })).into_response()
                        } else {
                            assert!(query.contains("reviewThreads(first: 50"));
                            assert!(query.contains("reactionGroups { content viewerHasReacted }"));
                            assert_eq!(value["variables"], json!({ "owner": "owner", "repo": "private", "number": 123, "cursor": null }));
                            Json(json!({ "data": { "repository": { "pullRequest": { "reviewThreads": { "nodes": [] } } } } })).into_response()
                        }
                    }
                    "/repos/owner/private/pulls/comments/456" => {
                        assert_eq!(request.method(), Method::GET);
                        let pull = if wrong_pr.load(Ordering::SeqCst) { 124 } else { 123 };
                        Json(json!({ "pull_request_url": format!("{API}/repos/owner/private/pulls/{pull}") })).into_response()
                    }
                    "/repos/owner/private/pulls/comments/456/reactions" => {
                        assert_eq!(request.method(), Method::POST);
                        let value: Value = serde_json::from_slice(&to_bytes(request.into_body(), 4096).await.unwrap()).unwrap();
                        assert_eq!(value, json!({ "content": "eyes" }));
                        (StatusCode::from_u16(reaction_status.load(Ordering::SeqCst) as u16).unwrap(), Json(json!({
                            "content": "eyes", "user": { "login": "Owner" },
                        }))).into_response()
                    }
                    path => panic!("unexpected upstream {path}"),
                }
            }
        }
    }).await;
    let github = github(&remote);
    let session = session_cookie(&github);
    let blame = format!(
        "/github/blame?owner=owner&repo=private&sha={}&path=src%2Fhello+%5Bdraft%5D.rs",
        "a".repeat(40)
    );
    let response = github.handle(get(&blame, Some(&session))).await;
    assert_eq!(
        header_text(response.headers(), "cache-control"),
        Some("private, no-store")
    );
    assert_eq!(body(response).await, json!({ "ranges": [] }));
    let rejected = blame.replace("src%2Fhello+%5Bdraft%5D.rs", "..%2Fsomewhere");
    assert_eq!(
        github.handle(get(&rejected, Some(&session))).await.status(),
        StatusCode::BAD_REQUEST
    );
    let review = "/github/review/owner/private/123";
    assert_eq!(
        body(github.handle(get(review, Some(&session))).await).await["reviewThreads"]["nodes"],
        json!([])
    );
    assert_eq!(
        github
            .handle(request(Method::POST, review, Some(&session), None, None))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let payload = Some(json!({ "path": "../bad" }));
    assert_eq!(
        github
            .handle(request(
                Method::POST,
                review,
                Some(&session),
                Some(SITE),
                payload
            ))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    let eyes = format!("{review}/comments/456/eyes");
    let react = |origin| request(Method::POST, &eyes, Some(&session), Some(origin), None);
    assert_eq!(
        github
            .handle(react("https://outside.example"))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        github.handle(react(SITE)).await.status(),
        StatusCode::NOT_FOUND
    );
    wrong_pr.store(false, Ordering::SeqCst);
    for status in [201, 200, 403] {
        reaction_status.store(status, Ordering::SeqCst);
        let response = github.handle(react(SITE)).await;
        assert_eq!(
            response.status().as_u16(),
            if status == 403 { 403 } else { 200 }
        );
        if status != 403 {
            assert_eq!(body(response).await, json!({ "viewed": true }));
        }
    }
}

#[test]
fn session_accepts_the_existing_aes_gcm_cookie_format() {
    // Independently generated with CryptoKit using the Worker key derivation, IV, and cookie name.
    let vector = "__Host-repo-city=AAECAwQFBgcICQoL.OX9JxdO5i7vOPz8F5u595FLNjESmNDKdHmv9E6XI2eL-441Ort0rXXdzRJ5yWnz3Qlw_V-FYnlVWEPwKLcDQ0z9MqtAkjXnOE-9ibGiXpZ_S";
    let github = GitHub::new(SITE, "test-id".into(), "test-secret".into(), String::new()).unwrap();
    let request = get("/github/session", Some(vector));
    let session = github
        .read_cookie::<Session>(request.headers(), SESSION)
        .unwrap();
    assert_eq!(session.token, TOKEN);
    assert_eq!(session.login, "owner");
}

fn blob(repo: &str) -> String {
    format!(
        "/github/public/repos/owner/{repo}/git/blobs/{}",
        "a".repeat(40)
    )
}

fn public_blob(value: &str) -> Response {
    (
        [
            (header::ETAG, "\"public-v1\""),
            (header::CACHE_CONTROL, "public, max-age=60"),
        ],
        Json(json!({ "content": value })),
    )
        .into_response()
}

#[tokio::test]
async fn public_cache_shares_in_flight_reads_then_revalidates_without_client_credentials() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let remote = mock({
        let seen = seen.clone();
        move |request: Request| {
            let seen = seen.clone();
            async move {
                assert_eq!(
                    request.uri().path(),
                    format!("/repos/owner/visible/git/blobs/{}", "a".repeat(40))
                );
                assert!(header_text(request.headers(), "authorization").is_none());
                assert!(header_text(request.headers(), "cookie").is_none());
                let first = {
                    let mut seen = seen.lock().unwrap();
                    seen.push(header_text(request.headers(), "if-none-match").map(str::to_owned));
                    seen.len() == 1
                };
                if first {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    public_blob("published data")
                } else {
                    (
                        StatusCode::NOT_MODIFIED,
                        [(header::CACHE_CONTROL, "public, max-age=60")],
                    )
                        .into_response()
                }
            }
        }
    })
    .await;
    let github = GitHub::new(SITE, String::new(), String::new(), String::new())
        .map(|mut github| {
            github.upstream_override = Some(remote.0.clone());
            github
        })
        .unwrap();
    let path = blob("visible");
    let load = || {
        Request::builder()
            .uri(&path)
            .header(header::COOKIE, "__Host-repo-city=untrusted-cookie")
            .header(header::AUTHORIZATION, "Bearer untrusted-token")
            .header(header::IF_NONE_MATCH, "\"untrusted-validator\"")
            .body(Body::empty())
            .unwrap()
    };
    let (left, right) = tokio::join!(github.handle(load()), github.handle(load()));
    for response in [left, right] {
        assert_eq!(
            header_text(response.headers(), "x-repo-city-cache"),
            Some("MISS")
        );
        assert_eq!(
            header_text(response.headers(), "cache-control"),
            Some("no-store")
        );
        assert_eq!(body(response).await["content"], "published data");
    }
    assert_eq!(*seen.lock().unwrap(), [None]);
    let revalidated = github.handle(load()).await;
    assert_eq!(
        header_text(revalidated.headers(), "x-repo-city-cache"),
        Some("REVALIDATED")
    );
    assert_eq!(body(revalidated).await["content"], "published data");
    assert_eq!(*seen.lock().unwrap(), [None, Some("\"public-v1\"".into())]);
}

#[tokio::test]
async fn public_cache_evicts_unverified_objects_and_isolates_repositories() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let visibility = Arc::new(AtomicUsize::new(200));
    let remote = mock({
        let (seen, visibility) = (seen.clone(), visibility.clone());
        move |request: Request| {
            let (seen, visibility) = (seen.clone(), visibility.clone());
            async move {
                seen.lock()
                    .unwrap()
                    .push(header_text(request.headers(), "if-none-match").map(str::to_owned));
                if request.uri().path().contains("/other/")
                    || visibility.load(Ordering::SeqCst) == 404
                {
                    return (
                        StatusCode::NOT_FOUND,
                        Json(json!({ "internal": "private error details" })),
                    )
                        .into_response();
                }
                if visibility.load(Ordering::SeqCst) == 503 {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                public_blob("published data")
            }
        }
    })
    .await;
    let github = github(&remote);
    let load = |repo| github.handle(get(&blob(repo), None));
    assert_eq!(load("revoked").await.status(), StatusCode::OK);
    assert_eq!(load("other").await.status(), StatusCode::NOT_FOUND);
    visibility.store(404, Ordering::SeqCst);
    let denied = load("revoked").await;
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        body(denied).await,
        json!({ "error": "Public Git object unavailable." })
    );
    visibility.store(200, Ordering::SeqCst);
    assert_eq!(load("revoked").await.status(), StatusCode::OK);
    visibility.store(503, Ordering::SeqCst);
    assert_eq!(
        load("revoked").await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    visibility.store(200, Ordering::SeqCst);
    assert_eq!(load("revoked").await.status(), StatusCode::OK);
    let validator = Some("\"public-v1\"".into());
    assert_eq!(
        *seen.lock().unwrap(),
        [None, None, validator.clone(), None, validator, None]
    );
}

#[tokio::test]
async fn public_cache_rejects_nonpublic_responses_and_paths_and_pauses_after_quota() {
    let count = Arc::new(AtomicUsize::new(0));
    let remote = mock({
        let count = count.clone();
        move |request: Request| {
            let count = count.clone();
            async move {
                let step = count.fetch_add(1, Ordering::SeqCst);
                if step < 4 {
                    assert!(header_text(request.headers(), "if-none-match").is_none());
                }
                match step {
                    0 => (
                        [
                            (header::ETAG, "\"private\""),
                            (header::CACHE_CONTROL, "private, max-age=60"),
                        ],
                        Json(json!({ "content": "private response" })),
                    )
                        .into_response(),
                    1 => (
                        StatusCode::MOVED_PERMANENTLY,
                        [(header::LOCATION, "https://api.github.com/repositories/42")],
                    )
                        .into_response(),
                    2 => (
                        [
                            (header::ETAG, "\"cookie\""),
                            (header::CACHE_CONTROL, "public"),
                            (header::SET_COOKIE, "never-share=1"),
                        ],
                        Json(json!({ "content": "private response" })),
                    )
                        .into_response(),
                    3 => public_blob("published"),
                    4 => {
                        assert_eq!(
                            header_text(request.headers(), "if-none-match"),
                            Some("\"public-v1\"")
                        );
                        (StatusCode::FORBIDDEN, [("x-ratelimit-remaining", "0")]).into_response()
                    }
                    _ => panic!("request should be blocked by quota"),
                }
            }
        }
    })
    .await;
    let github = github(&remote);
    let path = blob("guarded");
    for _ in 0..3 {
        let response = github.handle(get(&path, None)).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            body(response).await,
            json!({ "error": "Public Git object unavailable." })
        );
    }
    for invalid in [
        format!("{path}?recursive=1"),
        "/github/public/user/starred".into(),
        "/github/public/repos/owner/guarded/pulls/1".into(),
    ] {
        assert_eq!(
            github.handle(get(&invalid, None)).await.status(),
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        github.handle(get(&path, None)).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        github.handle(get(&path, None)).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        github.handle(get(&path, None)).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(count.load(Ordering::SeqCst), 5);
}

const PATCH: &str =
    "@@ -2,3 +2,4 @@\n context\n-old\n+new\n+another\n after\n@@ -18 +19 @@\n-other\n+next";
const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const NEXT_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn draft() -> Value {
    json!({
        "id": "f20ca9be-aeb0-4238-b3e7-a40af23486ba", "revision": SHA, "path": "src/lib.rs",
        "before": false, "start": 2, "end": 4, "preset": "tests", "text": "Test both outcomes."
    })
}

#[derive(Default)]
struct Publication {
    written: Option<Value>,
    writes: usize,
    moved: bool,
    uncertain: bool,
    merged: bool,
}

async fn review_remote(state: Arc<Mutex<Publication>>) -> Mock {
    mock(move |request: Request| {
        let state = state.clone();
        async move {
            assert_token(&request);
            match (request.method().clone(), request.uri().path()) {
                (Method::GET, "/repos/owner/repo/pulls/5/comments") => {
                    assert_eq!(request.uri().query(), Some("sort=created&direction=desc&per_page=100&page=1"));
                    let publication = state.lock().unwrap();
                    Json(publication.written.iter().cloned().collect::<Vec<_>>()).into_response()
                }
                (Method::GET, "/repos/owner/repo/pulls/5") => {
                    let publication = state.lock().unwrap();
                    Json(json!({ "state": "closed", "merged": publication.merged, "head": { "sha": if publication.moved { NEXT_SHA } else { SHA } } })).into_response()
                }
                (Method::GET, "/repos/owner/repo/pulls/5/files") => {
                    assert_eq!(request.uri().query(), Some("per_page=100&page=1"));
                    Json(json!([{ "filename": "src/lib.rs", "previous_filename": "src/old.rs", "patch": PATCH }])).into_response()
                }
                (Method::POST, "/repos/owner/repo/pulls/5/comments") => {
                    let mut payload: Value = serde_json::from_slice(&to_bytes(request.into_body(), 32 * 1024).await.unwrap()).unwrap();
                    payload["id"] = json!(42);
                    payload["user"] = json!({ "login": "owner" });
                    payload["html_url"] = json!("https://github.com/owner/repo/pull/5#discussion_r42");
                    payload["original_commit_id"] = payload["commit_id"].clone();
                    payload["original_start_line"] = payload["start_line"].clone();
                    payload["original_line"] = payload["line"].clone();
                    let mut publication = state.lock().unwrap();
                    publication.writes += 1;
                    publication.written = Some(payload.clone());
                    if publication.uncertain {
                        StatusCode::SERVICE_UNAVAILABLE.into_response()
                    } else {
                        (StatusCode::CREATED, Json(payload)).into_response()
                    }
                }
                (method, path) => panic!("unexpected {method} {path}"),
            }
        }
    }).await
}

async fn publish(github: &GitHub, session: &str, draft: Value) -> Response {
    github
        .handle(request(
            Method::POST,
            "/github/review/owner/repo/5",
            Some(session),
            Some(SITE),
            Some(draft),
        ))
        .await
}

#[tokio::test]
async fn review_retries_only_accept_existing_text_revision_and_anchor() {
    let state = Arc::new(Mutex::new(Publication {
        uncertain: true,
        ..Default::default()
    }));
    let remote = review_remote(state.clone()).await;
    let github = github(&remote);
    let session = session_cookie(&github);

    let mut outside = draft();
    outside["end"] = json!(19);
    let response = publish(&github, &session, outside).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body(response).await["fileLevel"], true);
    assert_eq!(state.lock().unwrap().writes, 0);

    let response = publish(&github, &session, draft()).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    {
        let mut state = state.lock().unwrap();
        let posted = state.written.as_mut().unwrap();
        assert_eq!(posted["path"], "src/lib.rs");
        assert_eq!(posted["side"], "RIGHT");
        assert_eq!(posted["line"], 4);
        assert_eq!(posted["start_side"], "RIGHT");
        assert_eq!(posted["start_line"], 2);
        assert!(
            posted["body"]
                .as_str()
                .unwrap()
                .starts_with("Test both outcomes.\n\n<!-- repo-city:v1:")
        );
        posted["commit_id"] = json!(NEXT_SHA);
        posted["line"] = json!(8);
        posted["start_line"] = json!(6);
        state.moved = true;
    }
    let response = publish(&github, &session, draft()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await["comment"]["html_url"],
        "https://github.com/owner/repo/pull/5#discussion_r42"
    );
    for (field, value) in [
        ("text", json!("Try a third outcome.")),
        ("preset", json!("logic")),
        ("replacement", json!("test();")),
        ("revision", json!(NEXT_SHA)),
        ("path", json!("src/other.rs")),
        ("before", json!(true)),
        ("start", json!(3)),
        ("end", json!(5)),
        ("fileLevel", json!(true)),
        ("id", json!("e20ca9be-aeb0-4238-b3e7-a40af23486ba")),
    ] {
        let mut edited = draft();
        edited[field] = value;
        let response = publish(&github, &session, edited).await;
        assert_eq!(response.status(), StatusCode::CONFLICT, "{field}");
        assert!(body(response).await["comment"].is_null());
    }
    assert_eq!(state.lock().unwrap().writes, 1);
}

#[tokio::test]
async fn review_preserves_closed_pulls_suggestions_renames_and_file_comments() {
    for (field, value, merged) in [
        ("text", json!("Same draft"), false),
        ("replacement", json!("    new_code();\n    // ```"), true),
        ("path", json!("src/old.rs"), false),
        ("fileLevel", json!(true), true),
    ] {
        let state = Arc::new(Mutex::new(Publication {
            merged,
            ..Default::default()
        }));
        let remote = review_remote(state.clone()).await;
        let github = github(&remote);
        let session = session_cookie(&github);
        let mut draft = draft();
        draft[field] = value;
        if field == "path" {
            draft["before"] = json!(true);
        }
        if field == "replacement" {
            draft["text"] = json!("");
        }
        let response = publish(&github, &session, draft.clone()).await;
        assert_eq!(response.status(), StatusCode::CREATED, "{field}");
        let comment = body(response).await["comment"].clone();
        if field == "replacement" {
            assert!(
                comment["body"]
                    .as_str()
                    .unwrap()
                    .starts_with("````suggestion\n    new_code();\n    // ```\n````")
            );
        }
        if field == "fileLevel" {
            assert_eq!(comment["subject_type"], "file");
            assert!(comment["line"].is_null());
        }
        assert_eq!(comment["commit_id"], SHA);
        assert_eq!(comment["path"], "src/lib.rs");
        let response = publish(&github, &session, draft).await;
        assert_eq!(response.status(), StatusCode::OK, "{field}");
        assert_eq!(body(response).await["comment"], comment);
        assert_eq!(state.lock().unwrap().writes, 1);
    }
}

#[tokio::test]
async fn invalid_review_drafts_do_not_reach_github() {
    async fn unexpected() -> Response {
        panic!("Invalid input reached GitHub")
    }
    let remote = mock(unexpected).await;
    let github = github(&remote);
    let session = session_cookie(&github);
    for (field, value) in [
        ("id", json!("not-a-note-id")),
        ("revision", json!("not-a-commit")),
        ("preset", json!("has spaces")),
        ("path", json!("../outside.rs")),
        ("path", json!("/absolute.rs")),
        ("path", json!("a\0.rs")),
        ("before", json!("false")),
        ("start", json!(0)),
        ("start", json!(1.5)),
        ("end", json!(1)),
        ("end", json!(9_007_199_254_740_992u64)),
        ("fileLevel", json!("true")),
        ("text", json!("   ")),
        ("text", json!("x".repeat(6001))),
        ("text", Value::Null),
    ] {
        let mut draft = draft();
        draft[field] = value;
        let response = publish(&github, &session, draft).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{field}");
        assert_eq!(body(response).await["error"], "Invalid draft comment.");
    }
    for field in ["before", "fileLevel"] {
        let mut draft = draft();
        draft[field] = json!(true);
        draft["replacement"] = json!("valid replacement");
        assert_eq!(
            publish(&github, &session, draft).await.status(),
            StatusCode::BAD_REQUEST,
            "{field}"
        );
    }
}
