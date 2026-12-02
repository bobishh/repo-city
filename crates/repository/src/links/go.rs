//! Go imports resolve to packages in the current repository snapshot.
use super::{
    Destination, FileLinks, Link, MAX_LINKS, MAX_TARGET_FILES, Parsed, Snapshot, join, parent,
};

pub(super) fn inspect(
    snapshot: &Snapshot,
    path: &str,
    parse: &mut impl FnMut(&str) -> Result<Parsed, String>,
) -> Result<FileLinks, String> {
    let source = parse(path)?;
    let module = module(snapshot, path)?;
    let mut result = FileLinks {
        path: path.into(),
        supported: true,
        partial: source.partial,
        ..Default::default()
    };
    let mut remaining = MAX_TARGET_FILES;
    let mut pending = false;
    for import in &source.imports {
        if result.links.len() >= MAX_LINKS {
            result.truncated = true;
            break;
        }
        let base = Link {
            line: import.line,
            last_line: import.last_line,
            import: import.path.clone(),
            symbol: None,
            destination: None,
            reason: None,
            package: None,
        };
        let Some(directory) = module.as_ref().and_then(|(root, name)| {
            let suffix = if import.path == *name {
                ""
            } else {
                import.path.strip_prefix(name)?.strip_prefix('/')?
            };
            if suffix.split('/').any(|part| part == "." || part == "..") {
                return None;
            }
            Some(if suffix.is_empty() {
                root.clone()
            } else {
                join(root, suffix)
            })
        }) else {
            result.links.push(Link {
                reason: Some("Package is outside the containing Go module.".into()),
                ..base
            });
            continue;
        };
        let members = package_files(snapshot, &directory, remaining + 1);
        if members.is_empty() {
            result.links.push(Link {
                reason: Some("No package source in this snapshot.".into()),
                ..base
            });
            continue;
        }
        let display = if directory.is_empty() {
            "(repository root)"
        } else {
            &directory
        };
        let mut package_link = Link {
            reason: Some(format!("Go package · {display}")),
            package: Some(directory.clone()),
            ..base.clone()
        };
        if members.len() > remaining {
            result.truncated = true;
            result.links.push(package_link);
            continue;
        }
        remaining -= members.len();
        let mut files = Vec::new();
        let mut incomplete = false;
        for member in members {
            match parse(member) {
                Ok(parsed) if !parsed.partial && parsed.package.is_some() => {
                    files.push((member, parsed))
                }
                Err(error) if error.starts_with("Loading ") => {
                    pending = true;
                    incomplete = true;
                }
                _ => incomplete = true,
            }
        }
        if incomplete {
            package_link.reason = Some(format!("Go package · {display} · source unavailable"));
            result.links.push(package_link);
            continue;
        }
        let Some(alias) = import.symbol.as_deref().or_else(|| {
            files
                .first()
                .and_then(|(_, parsed)| parsed.package.as_deref())
        }) else {
            result.links.push(package_link);
            continue;
        };
        if files
            .iter()
            .skip(1)
            .any(|(_, parsed)| parsed.package != files[0].1.package)
        {
            package_link.reason = Some(format!("Go package · {display} · multiple package names"));
            result.links.push(package_link);
            continue;
        }
        let mut symbols = source
            .references
            .get(alias)
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        symbols.sort_unstable();
        let start = result.links.len();
        for symbol in symbols {
            let mut locations = files.iter().flat_map(|(path, parsed)| {
                parsed
                    .definitions
                    .get(symbol)
                    .into_iter()
                    .flatten()
                    .map(move |line| (*path, *line))
            });
            if let Some((path, line)) = locations.next()
                && locations.next().is_none()
            {
                result.links.push(Link {
                    symbol: Some(symbol.clone()),
                    destination: Some(Destination {
                        path: path.into(),
                        line,
                        exact: true,
                    }),
                    reason: Some(format!("Go package · {display} · static declaration match")),
                    ..base.clone()
                });
            }
            if result.links.len() >= MAX_LINKS {
                result.truncated = true;
                break;
            }
        }
        if result.links.len() == start {
            if let [(path, _)] = files.as_slice() {
                package_link.destination = Some(Destination {
                    path: (*path).into(),
                    line: 1,
                    exact: false,
                });
            }
            result.links.push(package_link);
        }
    }
    if pending {
        Err("Loading Go package sources…".into())
    } else {
        Ok(result)
    }
}

fn module(snapshot: &Snapshot, path: &str) -> Result<Option<(String, String)>, String> {
    let mut directory = parent(path);
    loop {
        let manifest = join(directory, "go.mod");
        if snapshot.find(&manifest).is_some() {
            let source = snapshot.source(&manifest)?;
            let name = source.lines().find_map(|line| {
                let mut words = line.split_whitespace();
                (words.next()? == "module").then(|| words.next()).flatten()
            });
            return Ok(name.map(|name| (directory.into(), name.trim_matches('"').into())));
        }
        if directory.is_empty() {
            return Ok(None);
        }
        directory = parent(directory);
    }
}

fn package_files<'a>(snapshot: &'a Snapshot, directory: &str, limit: usize) -> Vec<&'a str> {
    let prefix = if directory.is_empty() {
        String::new()
    } else {
        format!("{directory}/")
    };
    let files = &snapshot.repo.files;
    files[files.partition_point(|file| file.path.as_str() < prefix.as_str())..]
        .iter()
        .take_while(|file| file.path.starts_with(&prefix))
        .filter(|file| {
            parent(&file.path) == directory
                && snapshot.blob(file).is_some()
                && file.path.ends_with(".go")
                && !file.path.ends_with("_test.go")
        })
        .take(limit)
        .map(|file| file.path.as_str())
        .collect()
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use crate::{Repository, links::Index};

    #[test]
    fn go_import_reaches_a_unique_symbol_in_a_local_package_under_its_declared_name() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::create_dir(root.join("internal")).unwrap();
        for (file, source) in [
            ("go.mod", "module example.com/city\n"),
            (
                "main.go",
                "package main\nimport \"example.com/city/internal\"\nfunc main(){ landmarks.Visit() }\n",
            ),
            (
                "internal/visit.go",
                "package landmarks\n\nfunc Visit() {}\n",
            ),
            ("internal/map.go", "package landmarks\nfunc Map() {}\n"),
            (
                "internal/visit_test.go",
                "package landmarks\nfunc Visit() {}\n",
            ),
        ] {
            std::fs::write(root.join(file), source).unwrap();
        }
        crate::git(root, &["init", "-q"]).unwrap();
        crate::git(root, &["add", "."]).unwrap();
        crate::git(
            root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "fixture",
            ],
        )
        .unwrap();
        let repo = Repository::open(root, "HEAD").unwrap();
        let entry = repo
            .files
            .iter()
            .position(|file| file.path == "main.go")
            .unwrap();
        let links = Index::default().inspect(&repo, entry, false).unwrap();
        let link = links
            .links
            .iter()
            .find(|link| link.symbol.as_deref() == Some("Visit"))
            .unwrap_or_else(|| panic!("{:?}", links.links));
        assert_eq!(link.line, 2);
        let destination = link.destination.as_ref().unwrap();
        assert_eq!(
            (
                destination.path.as_str(),
                destination.line,
                destination.exact
            ),
            ("internal/visit.go", 3, true)
        );
    }
}
