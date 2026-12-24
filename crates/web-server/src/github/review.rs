use super::{API, GitHub, SESSION, Session, cookie, error, github_headers, json_response, url};
use axum::{
    http::{Method, StatusCode, header},
    response::Response,
};
use regex::Regex;
use serde_json::{Value, json};
use std::{sync::LazyLock, time::Duration};

const UNMATCHED: &str =
    "An existing GitHub comment could not be matched to this draft. Your draft is still saved.";
const MAX_LINE: u64 = (1 << 53) - 1;

static NOTE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i-u)^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$").unwrap());
static PRESET_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i-u)^[a-z0-9-]{1,80}$").unwrap());
static METADATA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i-u)\n\n<!-- repo-city:v1:([a-f0-9-]{36}):[a-z0-9-]{1,80} -->$").unwrap()
});
static HUNK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^@@ -([0-9]+)(?:,([0-9]+))? \+([0-9]+)(?:,([0-9]+))? @@").unwrap()
});

struct Draft<'a> {
    id: &'a str,
    revision: &'a str,
    path: &'a str,
    before: bool,
    start: u64,
    end: u64,
    preset: &'a str,
    text: &'a str,
    file_level: bool,
    replacement: Option<&'a str>,
}

impl<'a> Draft<'a> {
    fn parse(value: &'a Value) -> Option<Self> {
        let draft = Self {
            id: value["id"].as_str()?,
            revision: value["revision"].as_str()?,
            path: value["path"].as_str()?,
            before: value["before"].as_bool()?,
            start: number(&value["start"])?,
            end: number(&value["end"])?,
            preset: value["preset"].as_str()?,
            text: value["text"].as_str()?,
            file_level: value.get("fileLevel").map_or(Some(false), Value::as_bool)?,
            replacement: value["replacement"].as_str(),
        };
        (NOTE_ID.is_match(draft.id)
            && crate::inventory::valid_oid(draft.revision, 40, 40)
            && PRESET_ID.is_match(draft.preset)
            && valid_path(draft.path)
            && draft.start >= 1
            && draft.end >= draft.start
            && draft.text.encode_utf16().count() <= 6000
            && (value.get("replacement").is_some() || !draft.text.trim().is_empty()))
        .then_some(draft)
    }

    fn side(&self) -> &'static str {
        if self.before { "LEFT" } else { "RIGHT" }
    }

    fn body(&self) -> String {
        let mut body = Vec::with_capacity(3);
        let text = self.text.trim();
        if !text.is_empty() {
            body.push(text.to_owned());
        }
        if let Some(replacement) = self.replacement {
            let longest_run = replacement
                .split(|character| character != '`')
                .map(str::len)
                .max()
                .unwrap_or(0);
            let fence = "`".repeat(3.max(longest_run + 1));
            let linebreak = if replacement.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            body.push(format!(
                "{fence}suggestion\n{replacement}{linebreak}{fence}"
            ));
        }
        body.push(format!("<!-- repo-city:v1:{}:{} -->", self.id, self.preset));
        body.join("\n\n")
    }

    fn matches(&self, existing: &Value, body: &str) -> bool {
        let same_anchor = if self.file_level {
            existing["subject_type"] == "file"
        } else {
            let line = number(&existing["original_line"]).or_else(|| number(&existing["line"]));
            let start = number(&existing["original_start_line"])
                .or_else(|| number(&existing["start_line"]))
                .or(line);
            existing["subject_type"].as_str().unwrap_or("line") == "line"
                && existing["side"] == self.side()
                && line == Some(self.end)
                && start == Some(self.start)
                && (self.start == self.end || existing["start_side"] == self.side())
        };
        same_anchor
            && existing["body"] == body
            && existing["original_commit_id"]
                .as_str()
                .or_else(|| existing["commit_id"].as_str())
                == Some(self.revision)
    }
}

fn number(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| {
            let number = value.as_f64()?;
            (number.fract() == 0.0 && (0.0..=MAX_LINE as f64).contains(&number))
                .then_some(number as u64)
        })
        .filter(|&number| number <= MAX_LINE)
}

pub(super) fn valid_path(value: &str) -> bool {
    value.encode_utf16().count() <= 4096
        && !value.bytes().any(|byte| byte < 32)
        && value
            .split('/')
            .all(|part| !part.is_empty() && !matches!(part, "." | ".."))
}

fn contains_range(patch: &str, before: bool, start: u64, end: u64) -> bool {
    let (mut line, mut count, mut matched) = (0, 0, 0);
    for row in patch.split('\n') {
        if let Some(hunk) = HUNK.captures(row) {
            let side = if before { 1 } else { 3 };
            line = hunk[side].parse::<u64>().unwrap_or_default();
            count = hunk
                .get(side + 1)
                .map_or(1, |value| value.as_str().parse::<u64>().unwrap_or_default());
            matched = 0;
        } else if count > 0
            && (row.starts_with(' ') || row.starts_with(if before { '-' } else { '+' }))
        {
            if line == start + matched {
                matched += 1;
                if line == end {
                    return true;
                }
            }
            line = line.saturating_add(1);
            count -= 1;
        }
    }
    false
}

pub(super) async fn publish(
    github: &GitHub,
    base: &str,
    session: Session,
    input: Value,
) -> Result<Response, reqwest::Error> {
    let Some(draft) = Draft::parse(&input) else {
        return Ok(error(StatusCode::BAD_REQUEST, "Invalid draft comment."));
    };
    let suggestion = input.get("replacement").is_some();
    if suggestion
        && (draft.file_level
            || draft.before
            || draft
                .replacement
                .is_none_or(|value| value.is_empty() || value.encode_utf16().count() > 8000))
    {
        return Ok(error(
            StatusCode::BAD_REQUEST,
            "A suggestion needs replacement code and lines on the current side of the diff.",
        ));
    }
    let body = draft.body();
    let conflict = || error(StatusCode::CONFLICT, UNMATCHED);
    let mut existing = None;
    for page in 1..=12 {
        let response = request(
            github,
            base,
            &session.token,
            &format!("/comments?sort=created&direction=desc&per_page=100&page={page}"),
            None,
        )
        .await?;
        if !response.status().is_success() {
            return Ok(access_error(response.status()));
        }
        let has_next = has_next(&response);
        let comments: Vec<Value> = response.json().await?;
        existing = comments.into_iter().find(|item| {
            item["user"]["login"] == session.login
                && item["body"]
                    .as_str()
                    .and_then(|body| METADATA.captures(body))
                    .is_some_and(|captures| captures[1] == *draft.id)
        });
        if let Some(comment) = &existing {
            if !draft.matches(comment, &body) {
                return Ok(conflict());
            }
            if comment["path"] == draft.path {
                return Ok(success(StatusCode::OK, comment));
            }
            if !draft.before {
                return Ok(conflict());
            }
            // GitHub stores the current filename for left-side comments on a rename.
            break;
        }
        if !has_next {
            break;
        }
        if page == 12 {
            return Ok(error(
                StatusCode::CONFLICT,
                "Too many comments to check safely. Check GitHub before retrying.",
            ));
        }
    }
    let pull = request(github, base, &session.token, "", None).await?;
    if !pull.status().is_success() {
        return Ok(access_error(pull.status()));
    }
    let snapshot: Value = pull.json().await?;
    if snapshot["head"]["sha"] != draft.revision {
        return Ok(if existing.is_some() {
            conflict()
        } else {
            error(
                StatusCode::CONFLICT,
                "The pull request changed. Open the current revision and reselect the lines.",
            )
        });
    }
    let mut file = None;
    for page in 1..=30 {
        let response = request(
            github,
            base,
            &session.token,
            &format!("/files?per_page=100&page={page}"),
            None,
        )
        .await?;
        if !response.status().is_success() {
            return Ok(access_error(response.status()));
        }
        let has_next = has_next(&response);
        let files: Vec<Value> = response.json().await?;
        file = files.into_iter().find(|item| {
            item["filename"] == draft.path
                || draft.before && item["previous_filename"] == draft.path
        });
        if file.is_some() || !has_next {
            break;
        }
    }
    if let Some(comment) = existing {
        return Ok(
            if file.as_ref().is_some_and(|file| {
                file["filename"] == comment["path"] && file["filename"].is_string()
            }) {
                success(StatusCode::OK, &comment)
            } else {
                conflict()
            },
        );
    }
    let Some(file) = file else {
        return Ok(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "That file is not in the current GitHub diff. Keep your draft or reselect a changed file.",
        ));
    };
    if !draft.file_level
        && !file["patch"]
            .as_str()
            .is_some_and(|patch| contains_range(patch, draft.before, draft.start, draft.end))
    {
        return Ok(if suggestion {
            error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Select lines within one GitHub diff hunk. Your suggestion is still saved.",
            )
        } else {
            json_response(
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({
                    "error": "That range is outside a single GitHub diff hunk. Keep it private, reselect the lines, or publish at file level.",
                    "fileLevel": true,
                }),
            )
        });
    }
    let mut payload =
        json!({ "body": body, "commit_id": draft.revision, "path": file["filename"] });
    if draft.file_level {
        payload["subject_type"] = json!("file");
    } else {
        payload["line"] = json!(draft.end);
        payload["side"] = json!(draft.side());
        if draft.start != draft.end {
            payload["start_line"] = json!(draft.start);
            payload["start_side"] = json!(draft.side());
        }
    }
    let response = match request(github, base, &session.token, "/comments", Some(payload)).await {
        Ok(response) => response,
        Err(_) => {
            return Ok(error(
                StatusCode::BAD_GATEWAY,
                "GitHub did not confirm the write. Retry to check for the existing comment.",
            ));
        }
    };
    if response.status() == StatusCode::UNPROCESSABLE_ENTITY {
        return Ok(json_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({
                "error": "GitHub rejected the anchor. Your draft is still saved.", "fileLevel": !draft.file_level && !suggestion,
            }),
        ));
    }
    if !response.status().is_success() {
        return Ok(access_error(response.status()));
    }
    Ok(success(StatusCode::CREATED, &response.json().await?))
}

async fn request(
    github: &GitHub,
    base: &str,
    token: &str,
    suffix: &str,
    body: Option<Value>,
) -> Result<reqwest::Response, reqwest::Error> {
    let method = if body.is_some() {
        Method::POST
    } else {
        Method::GET
    };
    let request = github
        .request(method, url(API, &format!("{base}{suffix}")))
        .headers(github_headers(Some(token)))
        .timeout(Duration::from_secs(12));
    match body {
        Some(body) => request.json(&body).send().await,
        None => request.send().await,
    }
}

fn success(status: StatusCode, comment: &Value) -> Response {
    json_response(status, json!({ "comment": comment }))
}

fn has_next(response: &reqwest::Response) -> bool {
    crate::header_text(response.headers(), "link").is_some_and(|link| link.contains("rel=\"next\""))
}

fn access_error(status: StatusCode) -> Response {
    match status {
        StatusCode::UNAUTHORIZED => {
            let mut response = error(status, "Sign in with GitHub again to publish.");
            response
                .headers_mut()
                .insert(header::SET_COOKIE, cookie(SESSION, "", 0));
            response
        }
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => error(
            StatusCode::FORBIDDEN,
            "Publishing needs access to this repository and Pull requests: write on the Repo City GitHub App.",
        ),
        StatusCode::TOO_MANY_REQUESTS => error(
            status,
            "GitHub rate limit reached. Your draft is still saved.",
        ),
        _ => error(
            StatusCode::BAD_GATEWAY,
            "GitHub did not confirm the request. Your draft is still saved.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_must_be_inclusive_and_within_a_single_hunk_on_the_selected_side() {
        let patch =
            "@@ -2,3 +2,4 @@\n context\n-old\n+new\n+another\n after\n@@ -18 +19 @@\n-other\n+next";
        assert!(contains_range(patch, false, 2, 5));
        assert!(contains_range(patch, true, 2, 4));
        assert!(!contains_range(patch, true, 2, 5));
        assert!(!contains_range(patch, false, 4, 19));
        assert!(!contains_range("something else", false, 2, 2));
    }
}
