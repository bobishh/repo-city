//! Agent session contract shared by the city and provider adapters.
//! Providers own authentication and wire protocols; views consume normalized state/events.
mod acp;
pub(crate) mod activity;
pub(super) mod audio;
mod codex;
mod codex_projection;
mod codex_protocol;
mod codex_transport;
mod isolation;
pub(super) mod models;
pub(super) mod opus_codec;
mod provider_executable;
mod registry;
pub(super) mod room_audio;
mod rtc;
pub(super) mod state;
#[cfg(all(test, unix))]
pub(crate) mod test_fixture;
pub(super) use acp::executable as acp_executable;
pub(super) use registry::{configuration_error, providers};

pub(super) use state::{Dialogue, Projection};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Capabilities {
    pub steer: bool,
    pub voice: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    pub capabilities: Capabilities,
    configuration: Option<&'static registry::Registration>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ApprovalMode {
    Ask,
    #[default]
    Automatic,
    Never,
    FullAccess,
}

pub(super) const CODEX: Provider = Provider {
    id: "codex",
    label: "Codex",
    capabilities: Capabilities {
        steer: true,
        voice: true,
    },
    configuration: None,
};

const TEXT_ONLY: Capabilities = Capabilities {
    steer: false,
    voice: false,
};
pub(super) const AGY: Provider = Provider {
    id: "agy",
    label: "Agy",
    capabilities: Capabilities {
        steer: true,
        voice: true,
    },
    configuration: None,
};
pub(super) const GROK: Provider = Provider {
    id: "grok",
    label: "Grok",
    capabilities: TEXT_ONLY,
    configuration: None,
};
pub(super) const MUSE: Provider = Provider {
    id: "muse",
    label: "Muse",
    capabilities: TEXT_ONLY,
    configuration: None,
};
pub(super) const PROVIDERS: [Provider; 4] = [CODEX, AGY, GROK, MUSE];

impl Default for Provider {
    fn default() -> Self {
        CODEX
    }
}

impl Provider {
    fn configured_command(self) -> Option<(&'static std::path::Path, &'static [String])> {
        let config = self.configuration?;
        Some((&config.executable, &config.args))
    }

    pub(super) fn require_role(self, role: RoleAccess) -> Result<(), String> {
        if role == RoleAccess::Work
            && self
                .configuration
                .is_some_and(|config| !config.construction)
        {
            return Err(format!(
                "{} is disabled for construction. Select a construction agent in Settings.",
                self.label
            ));
        }
        Ok(())
    }
}

pub(super) struct Start {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub root: PathBuf,
    pub conversation: Option<String>,
    pub approval_mode: ApprovalMode,
    pub speaking: Arc<AtomicBool>,
    pub diagnostics: Option<PathBuf>,
    pub role: RoleAccess,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RoleAccess {
    Chat,
    Review,
    Work,
}

pub(super) struct Prompt {
    pub id: String,
    pub text: String,
    pub context: String,
}

pub(super) enum Command {
    RefreshModels,
    SelectModel(String),
    SelectEffort(String),
    Send(Prompt),
    Steer(Prompt),
    Voice { id: String, context: String },
    StopVoice,
    Interrupt,
    Approval { token: String, accept: bool },
}

pub(super) struct Approval {
    pub token: String,
    pub summary: String,
    pub command: Option<String>,
}

impl Approval {
    pub fn description(&self) -> String {
        match &self.command {
            Some(command) => format!("{}\n\n{command}", self.summary),
            None => self.summary.clone(),
        }
    }
}

pub(super) enum Event {
    Models(Result<models::Catalog, String>),
    Connected(String),
    Replaced {
        conversation: String,
        writer_conflict: bool,
    },
    Delivery {
        id: String,
        result: Result<(), String>,
    },
    VoiceTerminal {
        id: String,
        conversation: String,
        model: Option<String>,
    },
    Changed {
        status: Option<String>,
    },
    Approval(Approval),
    Voice {
        id: String,
        active: bool,
    },
    VoiceWaiting {
        id: String,
    },
    VoiceStarting {
        id: String,
    },
    StopUnconfirmed(String),
    Error(String),
    VoiceError(String),
    Closed,
}

/// A provider updates the shared session projection, then emits UI-neutral lifecycle events.
/// Neither raw provider notifications nor authentication material cross this boundary.
pub(super) trait Engine: Send + Sync {
    fn provider(&self) -> Provider;
    fn send(&self, command: Command) -> Result<(), String>;
    fn poll(&self, state: &mut Projection) -> Vec<Event>;
    fn room_audio(&self) -> Option<Arc<room_audio::RoomAudio>> {
        None
    }
}

pub(super) fn connect(provider: Provider, start: Start) -> Result<Box<dyn Engine>, String> {
    provider.require_role(start.role)?;
    if provider == CODEX {
        Ok(Box::new(codex::Adapter::start(start)))
    } else {
        Ok(Box::new(acp::Adapter::start(provider, start)?))
    }
}

pub(super) fn fetch_catalog(
    provider: Provider,
    root: &std::path::Path,
) -> Result<models::Catalog, String> {
    if provider == CODEX {
        codex_transport::fetch_catalog(root)
    } else {
        acp::fetch_catalog(provider, root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrations_are_explicit_and_construction_is_opt_in() {
        let executable = std::env::current_exe().unwrap();
        let entries = serde_json::json!([
            {"id":"local-acp","label":"Local ACP","executable":executable,"args":["serve","two words"]},
            {"id":"worker-acp","label":"Worker ACP","executable":executable,"args":[],"construction":true}
        ]);
        let configured = registry::fixture(&serde_json::to_vec(&entries).unwrap());
        let (exe, args) = configured[0].configured_command().unwrap();
        assert_eq!(exe, executable);
        assert_eq!(args, ["serve", "two words"]);
        assert!(configured[0].require_role(RoleAccess::Review).is_ok());
        assert!(configured[0].require_role(RoleAccess::Work).is_err());
        assert!(configured[1].require_role(RoleAccess::Work).is_ok());
    }

    #[test]
    fn invalid_or_reserved_registration_is_rejected() {
        let absolute = std::env::current_exe().unwrap();
        for (id, executable) in [
            ("codex", absolute.as_path()),
            ("../acp", &absolute),
            ("custom", std::path::Path::new("relative/acp")),
        ] {
            let config =
                serde_json::json!([{"id":id,"label":"Custom","executable":executable,"args":[]}]);
            assert!(registry::parse(&serde_json::to_vec(&config).unwrap()).is_err());
        }
        let entry =
            serde_json::json!({"id":"custom","label":"Custom","executable":absolute,"args":[]});
        let duplicate = [entry.clone(), entry];
        assert!(registry::parse(&serde_json::to_vec(&duplicate).unwrap()).is_err());
    }

    #[test]
    fn antigravity_offers_live_voice_and_steering() {
        assert!(AGY.capabilities.voice);
        assert!(AGY.capabilities.steer);
        assert!(!GROK.capabilities.voice);
        assert!(!MUSE.capabilities.voice);
    }
}
