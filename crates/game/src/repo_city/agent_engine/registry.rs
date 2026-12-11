use super::{PROVIDERS, Provider, TEXT_ONLY};
use serde::Deserialize;
use std::{collections::HashSet, fs, path::PathBuf, sync::OnceLock};

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Registration {
    id: String,
    label: String,
    pub executable: PathBuf,
    pub args: Vec<String>,
    #[serde(default)]
    pub construction: bool,
}

impl Registration {
    fn provider(&'static self) -> Provider {
        Provider {
            id: &self.id,
            label: &self.label,
            capabilities: TEXT_ONLY,
            configuration: Some(self),
        }
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Vec<Registration>, String> {
    let registrations: Vec<Registration> =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let mut ids: HashSet<_> = PROVIDERS.iter().map(|provider| provider.id).collect();
    for entry in &registrations {
        if entry.id.is_empty()
            || entry.id.len() > 40
            || !entry.id.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
            })
            || !ids.insert(&entry.id)
        {
            return Err(format!("Invalid or duplicate agent ID {:?}.", entry.id));
        }
        if entry.label.trim().is_empty()
            || entry.label.chars().count() > 60
            || entry.label.chars().any(char::is_control)
        {
            return Err(format!("Enter a display label for agent {:?}.", entry.id));
        }
        if !entry.executable.is_absolute()
            || entry.executable.to_string_lossy().contains('\0')
            || entry.args.iter().any(|arg| arg.contains('\0'))
        {
            return Err(format!(
                "Agent {:?} needs an absolute executable path and valid arguments.",
                entry.id
            ));
        }
    }
    Ok(registrations)
}

fn configured() -> &'static Result<Vec<Registration>, String> {
    static REGISTRY: OnceLock<Result<Vec<Registration>, String>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let Some(path) = crate::repository_picker::settings_file()
            .map(|path| path.with_file_name("agent-providers.json"))
        else {
            return Ok(Vec::new());
        };
        match fs::read(&path) {
            Ok(bytes) => parse(&bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error.to_string()),
        }
        .map_err(|error| format!("Could not load {}: {error}", path.display()))
    })
}

#[cfg(test)]
pub(super) fn fixture(bytes: &[u8]) -> Vec<Provider> {
    let registrations = Box::leak(parse(bytes).unwrap().into_boxed_slice());
    registrations.iter().map(Registration::provider).collect()
}

pub(crate) fn providers() -> impl Iterator<Item = Provider> {
    PROVIDERS
        .into_iter()
        .chain(configured().iter().flatten().map(Registration::provider))
}

pub(crate) fn configuration_error() -> Option<&'static str> {
    configured().as_ref().err().map(String::as_str)
}
