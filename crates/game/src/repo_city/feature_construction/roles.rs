//! Per-role provider, model, and effort assignments for Features, plus live catalog caching.
use super::*;
use agent_engine::models::Catalog;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    thread,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FeatureRole {
    #[default]
    Architect,
    Foreman,
    Worker,
}

impl FeatureRole {
    pub(super) const ALL: [Self; 3] = [Self::Architect, Self::Foreman, Self::Worker];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Architect => "Architect",
            Self::Foreman => "Foreman",
            Self::Worker => "Worker",
        }
    }

    pub(super) fn short(self) -> &'static str {
        match self {
            Self::Architect => "A",
            Self::Foreman => "F",
            Self::Worker => "W",
        }
    }

    pub(super) fn access(self) -> agent_engine::RoleAccess {
        match self {
            Self::Architect | Self::Foreman => agent_engine::RoleAccess::Review,
            Self::Worker => agent_engine::RoleAccess::Work,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct RoleAssignment {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl RoleAssignment {
    pub(super) fn is_default(&self) -> bool {
        self.provider.is_none() && self.model.is_none() && self.effort.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Config {
    pub architect: RoleAssignment,
    pub foreman: RoleAssignment,
    pub worker: RoleAssignment,
}

impl Config {
    pub(super) fn get(&self, role: FeatureRole) -> &RoleAssignment {
        match role {
            FeatureRole::Architect => &self.architect,
            FeatureRole::Foreman => &self.foreman,
            FeatureRole::Worker => &self.worker,
        }
    }

    pub(super) fn get_mut(&mut self, role: FeatureRole) -> &mut RoleAssignment {
        match role {
            FeatureRole::Architect => &mut self.architect,
            FeatureRole::Foreman => &mut self.foreman,
            FeatureRole::Worker => &mut self.worker,
        }
    }

    pub(super) fn load() -> Result<Self, String> {
        let Some(path) = preferences() else {
            return Ok(Self::default());
        };
        load_at(&path)
    }

    pub(super) fn save(&self) -> Result<(), String> {
        let path = preferences().ok_or("Could not locate feature role settings.")?;
        save_at(&path, self)
    }

    pub(super) fn resolved_provider(
        &self,
        role: FeatureRole,
        agent: &agent_session::Session,
    ) -> Result<agent_engine::Provider, String> {
        let assignment = self.get(role);
        if let Some(id) = assignment.provider.as_deref() {
            agent_engine::providers()
                .find(|provider| provider.id == id)
                .ok_or_else(|| {
                    format!(
                        "{} agent {:?} is unavailable. Choose another provider in Features.",
                        role.label(),
                        id
                    )
                })
        } else {
            agent.selected_provider()
        }
    }

    pub(super) fn resolve(
        &self,
        role: FeatureRole,
        agent: &agent_session::Session,
    ) -> Result<run::RoleTarget, String> {
        let assignment = self.get(role);
        if let Some(id) = assignment.provider.as_deref() {
            let provider = agent_engine::providers()
                .find(|provider| provider.id == id)
                .ok_or_else(|| {
                    format!(
                        "{} agent {:?} is unavailable. Choose another provider in Features.",
                        role.label(),
                        id
                    )
                })?;
            provider
                .require_role(role.access())
                .map_err(|error| format!("{}: {error}", role.label()))?;
            let (preferred_model, preferred_effort) = agent.preferred_for(provider)?;
            let model = assignment.model.clone().or(preferred_model);
            let effort = if assignment.effort.is_some() {
                assignment.effort.clone()
            } else if assignment.model.is_none() {
                preferred_effort
            } else {
                None
            };
            Ok(run::RoleTarget {
                provider,
                model,
                effort,
            })
        } else {
            let (provider, model, effort, _) = agent
                .feature_settings(role.access())
                .map_err(|error| format!("{}: {error}", role.label()))?;
            Ok(run::RoleTarget {
                provider,
                model,
                effort,
            })
        }
    }

    pub(super) fn role_summary(
        &self,
        role: FeatureRole,
        agent: &agent_session::Session,
        catalogs: &CatalogCache,
    ) -> String {
        let assignment = self.get(role);
        if assignment.is_default() {
            return match agent.selected_provider() {
                Ok(provider) => format!("{} (default)", provider.label),
                Err(_) => "Settings default".into(),
            };
        }
        let provider_label = assignment
            .provider
            .as_deref()
            .and_then(|id| agent_engine::providers().find(|p| p.id == id))
            .map(|p| p.label.to_owned())
            .or_else(|| assignment.provider.clone())
            .unwrap_or_else(|| "Settings".into());
        let catalog = assignment
            .provider
            .as_deref()
            .and_then(|id| catalogs.catalog(id));
        let model_label = assignment.model.as_deref().map(|id| {
            catalog
                .and_then(|c| c.choices.iter().find(|m| m.id == id))
                .map_or(id, |m| m.name.as_str())
        });
        let effort_label = assignment.effort.as_deref().map(|id| {
            catalog
                .and_then(|c| {
                    c.available_efforts_for(assignment.model.as_deref())
                        .iter()
                        .find(|e| e.id == id)
                })
                .map_or(id, |e| e.name.as_str())
        });
        match (model_label, effort_label) {
            (Some(model), Some(effort)) => format!("{provider_label} · {model} · {effort}"),
            (Some(model), None) => format!("{provider_label} · {model}"),
            (None, Some(effort)) => format!("{provider_label} · {effort}"),
            (None, None) => provider_label,
        }
    }
}

fn preferences() -> Option<PathBuf> {
    repository_picker::settings_file().map(|path| path.with_file_name("feature-roles.json"))
}

fn load_at(path: &Path) -> Result<Config, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("Could not read feature role settings: {error}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(error) => Err(format!("Could not read feature role settings: {error}")),
    }
}

fn save_at(path: &Path, config: &Config) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(config).map_err(|error| error.to_string())?;
    agent_session::write_state(path, &bytes)
}

#[derive(Default)]
pub(super) struct CatalogCache {
    entries: HashMap<String, Result<Catalog, String>>,
    loading: HashSet<String>,
    pending: Mutex<Vec<(String, mpsc::Receiver<Result<Catalog, String>>)>>,
}

impl CatalogCache {
    pub(super) fn sync_from_session(&mut self, agent: &agent_session::Session) -> bool {
        let Some((provider, catalog)) = agent.active_catalog() else {
            return false;
        };
        if self
            .entries
            .get(provider.id)
            .is_some_and(|existing| existing.as_ref().ok() == Some(catalog))
        {
            return false;
        }
        self.entries
            .insert(provider.id.to_owned(), Ok(catalog.clone()));
        true
    }

    pub(super) fn poll(&mut self) -> bool {
        let mut changed = false;
        let Ok(mut pending) = self.pending.lock() else {
            return false;
        };
        let mut remaining = Vec::with_capacity(pending.len());
        for (provider_id, receiver) in pending.drain(..) {
            match receiver.try_recv() {
                Ok(result) => {
                    self.loading.remove(&provider_id);
                    self.entries.insert(provider_id, result);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => remaining.push((provider_id, receiver)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading.remove(&provider_id);
                    self.entries.insert(
                        provider_id,
                        Err("Model lookup ended before returning a catalog.".into()),
                    );
                    changed = true;
                }
            }
        }
        *pending = remaining;
        changed
    }

    pub(super) fn request_fetch(&mut self, provider: agent_engine::Provider, root: PathBuf) {
        if !self.loading.insert(provider.id.to_owned()) {
            return;
        }
        let (send, receive) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let _ = send.send(agent_engine::fetch_catalog(provider, &root));
        });
        if let Ok(mut pending) = self.pending.lock() {
            pending.push((provider.id.to_owned(), receive));
        }
    }

    pub(super) fn ensure_loaded(&mut self, provider: agent_engine::Provider, root: &Path) {
        if !self.entries.contains_key(provider.id) && !self.loading.contains(provider.id) {
            self.request_fetch(provider, root.to_path_buf());
        }
    }

    pub(super) fn is_loading(&self, provider_id: &str) -> bool {
        self.loading.contains(provider_id)
    }

    pub(super) fn catalog(&self, provider_id: &str) -> Option<&Catalog> {
        self.entries.get(provider_id)?.as_ref().ok()
    }

    pub(super) fn error(&self, provider_id: &str) -> Option<&str> {
        self.entries
            .get(provider_id)?
            .as_ref()
            .err()
            .map(String::as_str)
    }

    #[cfg(test)]
    pub(super) fn insert_for_test(&mut self, provider_id: &str, result: Result<Catalog, String>) {
        self.loading.remove(provider_id);
        self.entries.insert(provider_id.to_owned(), result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_config_round_trips_and_rejects_corrupt_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("feature-roles.json");
        assert_eq!(load_at(&path).unwrap(), Config::default());

        let config = Config {
            architect: RoleAssignment {
                provider: Some("codex".into()),
                model: Some("gpt-6.3-astra".into()),
                effort: Some("high".into()),
            },
            foreman: RoleAssignment {
                provider: Some("agy".into()),
                model: Some("gemini-4-neon-high".into()),
                effort: None,
            },
            worker: RoleAssignment {
                provider: Some("codex".into()),
                model: Some("gpt-6.2-astra".into()),
                effort: Some("medium".into()),
            },
        };
        save_at(&path, &config).unwrap();
        assert_eq!(load_at(&path).unwrap(), config);

        std::fs::write(&path, "not-json").unwrap();
        assert!(load_at(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not-json");
    }

    #[test]
    fn role_resolution_respects_per_role_overrides_and_construction_permissions() {
        let session = agent_session::Session::default();
        let mut config = Config::default();
        config.architect = RoleAssignment {
            provider: Some("agy".into()),
            model: Some("gemini-4-neon-xhigh".into()),
            effort: None,
        };
        config.worker = RoleAssignment {
            provider: Some("codex".into()),
            model: Some("gpt-6.3-astra".into()),
            effort: Some("medium".into()),
        };

        let architect = config.resolve(FeatureRole::Architect, &session).unwrap();
        assert_eq!(architect.provider, agent_engine::AGY);
        assert_eq!(architect.model.as_deref(), Some("gemini-4-neon-xhigh"));
        assert_eq!(architect.effort, None);

        let worker = config.resolve(FeatureRole::Worker, &session).unwrap();
        assert_eq!(worker.provider, agent_engine::CODEX);
        assert_eq!(worker.model.as_deref(), Some("gpt-6.3-astra"));
        assert_eq!(worker.effort.as_deref(), Some("medium"));

        config.foreman = RoleAssignment {
            provider: Some("missing-provider".into()),
            model: None,
            effort: None,
        };
        assert!(
            config
                .resolve(FeatureRole::Foreman, &session)
                .unwrap_err()
                .contains("Foreman agent")
        );
    }
}
