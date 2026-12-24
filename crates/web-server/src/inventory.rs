use axum::{
    Json,
    http::{Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::{collections::HashMap, env, path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, sync::Semaphore, time::timeout};

const DEADLINE: Duration = Duration::from_secs(16);
const BYTE_LIMIT: usize = 32 * 1024 * 1024;

pub struct Inventory(Semaphore);

impl Default for Inventory {
    fn default() -> Self {
        Self(Semaphore::new(4))
    }
}

impl Inventory {
    pub async fn handle(&self, method: &Method, uri: &Uri) -> Response {
        if *method != Method::GET {
            return error(StatusCode::METHOD_NOT_ALLOWED, "Git inventory unavailable.");
        }
        let Some((owner, repo, head, base)) = target(uri) else {
            return error(StatusCode::BAD_REQUEST, "Invalid repository or revision.");
        };
        let Ok(_permit) = self.0.try_acquire() else {
            return error(StatusCode::SERVICE_UNAVAILABLE, "Git inventory is busy.");
        };
        let result = timeout(DEADLINE, fetch_tree(owner, repo, &head, base.as_deref())).await;
        match result {
            Ok(Ok(bytes)) => (
                [
                    (header::CACHE_CONTROL, "no-store"),
                    (header::CONTENT_TYPE, "application/json"),
                ],
                bytes,
            )
                .into_response(),
            Ok(Err(StatusCode::PAYLOAD_TOO_LARGE)) => {
                error(StatusCode::PAYLOAD_TOO_LARGE, "Git inventory is too large.")
            }
            Ok(Err(status)) => error(status, "Git inventory unavailable."),
            Err(_) => error(StatusCode::GATEWAY_TIMEOUT, "Git inventory unavailable."),
        }
    }
}

fn error(status: StatusCode, message: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "error": message })),
    )
        .into_response()
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !matches!(name, "." | "..")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

pub fn valid_oid(id: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn target(uri: &Uri) -> Option<(&str, &str, String, Option<String>)> {
    let (owner, repo) = uri
        .path()
        .strip_prefix("/github/inventory/")?
        .split_once('/')?;
    if !valid_name(owner) || !valid_name(repo) {
        return None;
    }
    let query: Vec<_> =
        url::form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes()).collect();
    let revision = |name: &str| {
        query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.to_ascii_lowercase())
    };
    let head = revision("head")?;
    let base = revision("base");
    let valid = |value: &str| matches!(value.len(), 40 | 64) && valid_oid(value, 40, 64);
    (valid(&head) && base.as_deref().is_none_or(valid)).then_some((owner, repo, head, base))
}

async fn git(directory: &Path, args: &[&str]) -> Result<Vec<u8>, StatusCode> {
    let unavailable = |_| StatusCode::NOT_FOUND;
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .args(args)
        .env_clear()
        .envs(env::var_os("PATH").map(|path| ("PATH", path)))
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ASKPASS", "/bin/false")
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(unavailable)?;
    let mut stdout = child.stdout.take().unwrap().take((BYTE_LIMIT + 1) as u64);
    let mut stderr = child.stderr.take().unwrap().take((BYTE_LIMIT + 1) as u64);
    let output = async {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).await.map_err(unavailable)?;
        if bytes.len() > BYTE_LIMIT {
            Err(StatusCode::PAYLOAD_TOO_LARGE)
        } else {
            Ok(bytes)
        }
    };
    let errors = async {
        let mut sink = tokio::io::sink();
        let size = tokio::io::copy(&mut stderr, &mut sink)
            .await
            .map_err(unavailable)?;
        if size > BYTE_LIMIT as u64 {
            Err(StatusCode::PAYLOAD_TOO_LARGE)
        } else {
            Ok(())
        }
    };
    let (bytes, ()) = tokio::try_join!(output, errors)?;
    if !child.wait().await.map_err(unavailable)?.success() {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(bytes)
}

async fn fetch_tree(
    owner: &str,
    repo: &str,
    head: &str,
    base: Option<&str>,
) -> Result<Vec<u8>, StatusCode> {
    let checkout = tempfile::Builder::new()
        .prefix("repo-city-tree-")
        .tempdir()
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let directory = checkout.path();
    git(directory, &["init", "--quiet", "--bare"]).await?;
    let remote = format!("https://github.com/{owner}/{repo}.git");
    let mut fetch = vec![
        "-c",
        "protocol.version=2",
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-auto-maintenance",
        "--filter=blob:none",
        "--depth=1",
        &remote,
        head,
    ];
    fetch.extend(base.filter(|base| *base != head));
    git(directory, &fetch).await?;
    let after = git(directory, &["ls-tree", "-r", "-z", head]).await?;
    let before = match base {
        Some(base) => git(directory, &["ls-tree", "-r", "-z", base]).await?,
        None => Vec::new(),
    };
    inventory(
        head,
        base,
        &String::from_utf8_lossy(&after),
        &String::from_utf8_lossy(&before),
    )
}

fn tree(raw: &str) -> Vec<(&str, &str, &str)> {
    raw.split('\0')
        .filter_map(|row| {
            let (attributes, path) = row.split_once('\t')?;
            let (mode, oid) = attributes.split_once(" blob ")?;
            (mode.len() == 6
                && mode.bytes().all(|byte| byte.is_ascii_digit())
                && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
                && !oid.is_empty()
                && !path.is_empty())
            .then_some((path, oid, mode))
        })
        .collect()
}

fn inventory(
    head: &str,
    base: Option<&str>,
    after: &str,
    before: &str,
) -> Result<Vec<u8>, StatusCode> {
    let after = tree(after);
    let before = tree(before);
    let after_files: HashMap<_, _> = after
        .iter()
        .map(|&(path, oid, mode)| (path, (oid, mode)))
        .collect();
    let before_files: HashMap<_, _> = before
        .iter()
        .map(|&(path, oid, mode)| (path, (oid, mode)))
        .collect();
    let before_changes = before
        .iter()
        .filter(|&&(path, oid, mode)| after_files.get(path) != Some(&(oid, mode)))
        .collect::<Vec<_>>();
    let absent_from_base = after
        .iter()
        .filter_map(|&(path, _, _)| {
            (base.is_some() && !before_files.contains_key(path)).then_some(path)
        })
        .collect::<Vec<_>>();

    #[derive(serde::Serialize)]
    struct Result<'a> {
        head: &'a str,
        base: Option<&'a str>,
        after: &'a [(&'a str, &'a str, &'a str)],
        before_changes: Vec<&'a (&'a str, &'a str, &'a str)>,
        absent_from_base: Vec<&'a str>,
    }

    let body = serde_json::to_vec(&Result {
        head,
        base,
        after: &after,
        before_changes,
        absent_from_base,
    })
    .map_err(|_| StatusCode::NOT_FOUND)?;
    if body.len() > BYTE_LIMIT {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_submodules_and_reports_content_mode_and_path_changes() {
        let after = concat!(
            "100644 blob 111\tsame\0",
            "100644 blob 222\tcontent\0",
            "100755 blob 333\tmode\nline\0",
            "100644 blob 555\tnew\0",
            "160000 commit 666\tnested\0",
        );
        let before = concat!(
            "100644 blob 111\tsame\0",
            "100644 blob 999\tcontent\0",
            "100644 blob 333\tmode\nline\0",
            "100644 blob 444\tremoved\0",
        );
        let value: serde_json::Value =
            serde_json::from_slice(&inventory("head", Some("base"), after, before).unwrap())
                .unwrap();
        assert_eq!(
            value,
            json!({
                "head": "head", "base": "base",
                "after": [["same", "111", "100644"], ["content", "222", "100644"], ["mode\nline", "333", "100755"], ["new", "555", "100644"]],
                "before_changes": [["content", "999", "100644"], ["mode\nline", "333", "100644"], ["removed", "444", "100644"]],
                "absent_from_base": ["new"]
            })
        );
        let value: serde_json::Value =
            serde_json::from_slice(&inventory("head", None, after, "").unwrap()).unwrap();
        assert_eq!(value["absent_from_base"], json!([]));
    }

    #[tokio::test]
    async fn invalid_paths_and_busy_inventory_skip_git() {
        let service = Inventory::default();
        let _busy = service.0.acquire_many(4).await.unwrap();
        let sha = "A".repeat(40);
        for invalid in [
            format!("/github/inventory/../repo?head={sha}"),
            "/github/inventory/owner/repo?head=main".to_owned(),
            format!("/github/inventory/owner/repo?head={sha}&base="),
        ] {
            assert_eq!(
                service
                    .handle(&Method::GET, &invalid.parse().unwrap())
                    .await
                    .status(),
                StatusCode::BAD_REQUEST
            );
        }
        let uri = format!("/github/inventory/owner/repo?head={sha}")
            .parse()
            .unwrap();
        assert_eq!(target(&uri).unwrap().2, sha.to_lowercase());
        assert_eq!(
            service.handle(&Method::GET, &uri).await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn inventories_real_git_tree_output_in_an_isolated_checkout() {
        let checkout = tempfile::tempdir().unwrap();
        let root = checkout.path();
        git(root, &["init", "--quiet"]).await.unwrap();
        let commit = [
            "-c",
            "user.name=Inventory Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "Fixture",
        ];
        tokio::fs::write(root.join("old.rs"), "fn old() {}\n")
            .await
            .unwrap();
        git(root, &["add", "--", "old.rs"]).await.unwrap();
        git(root, &commit).await.unwrap();
        tokio::fs::rename(root.join("old.rs"), root.join("new.rs"))
            .await
            .unwrap();
        git(root, &["add", "-A"]).await.unwrap();
        git(root, &commit).await.unwrap();
        let before = git(root, &["ls-tree", "-r", "-z", "HEAD^"]).await.unwrap();
        let after = git(root, &["ls-tree", "-r", "-z", "HEAD"]).await.unwrap();
        let body = inventory(
            "head",
            Some("base"),
            std::str::from_utf8(&after).unwrap(),
            std::str::from_utf8(&before).unwrap(),
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["absent_from_base"], json!(["new.rs"]));
        assert_eq!(value["before_changes"][0][0], "old.rs");
        assert_eq!(value["after"][0][1], value["before_changes"][0][1]);
    }
}
