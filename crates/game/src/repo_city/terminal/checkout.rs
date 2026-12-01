use std::path::{Path, PathBuf};

use super::super::{Repository, native_github};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Checkout {
    Local(PathBuf),
    GitHub {
        cache: PathBuf,
        revision: String,
        label: String,
    },
}

impl Checkout {
    pub(super) fn for_repository(
        repo: &Repository,
        target: Option<&native_github::Target>,
    ) -> Self {
        let cached_target = target
            .is_none()
            .then(|| native_github::Target::from_cache(&repo.root))
            .flatten();
        match target.or(cached_target.as_ref()) {
            Some(target) => Self::GitHub {
                cache: repo.root.clone(),
                revision: repo.revision.clone(),
                label: target.label(),
            },
            None => Self::Local(repo.root.clone()),
        }
    }

    pub(super) fn root(&self) -> &Path {
        match self {
            Self::Local(path) => path,
            Self::GitHub { cache, .. } => cache,
        }
    }

    pub(super) fn title(&self) -> String {
        match self {
            Self::Local(path) => path
                .file_name()
                .map_or_else(|| "Repository".into(), |name| name.to_string_lossy().into()),
            Self::GitHub {
                label, revision, ..
            } => {
                format!("{label} · {}", revision.get(..7).unwrap_or(revision))
            }
        }
    }

    pub(super) fn directory(&self) -> Result<PathBuf, String> {
        match self {
            Self::Local(path) if path.as_os_str().is_empty() => {
                Err("Open a repository to use its terminal.".into())
            }
            Self::Local(path) => Ok(path.clone()),
            Self::GitHub {
                cache, revision, ..
            } => native_github::shell_worktree(cache, revision),
        }
    }
}
