//! Transport-independent protocol for the host-owned room.
//! The MetaMesh interoperability fixture pins 643273a6a851408d0d38ead99ecd6f8965dff035.
//! Adapters authenticate endpoints and verify signatures before handing data to room state.

use serde::{Deserialize, Serialize};

const MAGIC: &[u8] = b"repo-city-room/1";
pub(super) const HEADER_BYTES: usize = MAGIC.len() + 5;
pub(super) const CONTROL_BYTES: usize = 32 * 1024;
pub(super) const SNAPSHOT_BYTES: usize = 768 * 1024;
pub(super) const MAX_SEQUENCE: u64 = (1 << 53) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum FrameKind {
    Admission = 1,
    Control = 2,
    Pose = 3,
    SnapshotChunk = 5,
}

impl FrameKind {
    /// Check the header and expected stream role before allocating its payload.
    pub(super) fn payload_len(self, header: &[u8]) -> Option<usize> {
        if header.len() != HEADER_BYTES
            || !header.starts_with(MAGIC)
            || header[MAGIC.len()] != self as u8
        {
            return None;
        }
        let length = u32::from_be_bytes(header[MAGIC.len() + 1..].try_into().ok()?) as usize;
        (length > 0 && length <= self.limit()).then_some(length)
    }

    pub(super) fn header(self, length: usize) -> Option<[u8; HEADER_BYTES]> {
        if length == 0 || length > self.limit() {
            return None;
        }
        let mut header = [0; HEADER_BYTES];
        header[..MAGIC.len()].copy_from_slice(MAGIC);
        header[MAGIC.len()] = self as u8;
        header[MAGIC.len() + 1..].copy_from_slice(&(length as u32).to_be_bytes());
        Some(header)
    }

    fn limit(self) -> usize {
        match self {
            Self::Admission | Self::Control | Self::SnapshotChunk => CONTROL_BYTES,
            Self::Pose => 256,
        }
    }
}

pub(super) fn identifier(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub(super) fn account_id(value: &str) -> bool {
    (1..=20).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn hex_id(value: &str, width: usize) -> bool {
    value.len() == width
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

pub(super) fn endpoint_id(value: &str) -> bool {
    hex_id(value, 64)
}

fn receipt_id(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-'))
}

pub(super) fn invite_id(value: &str) -> bool {
    receipt_id(value)
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Scope {
    pub room: String,
    pub comparison: String,
    pub authority: String,
}

impl Scope {
    pub(super) fn valid(&self) -> bool {
        receipt_id(&self.room) && receipt_id(&self.comparison) && receipt_id(&self.authority)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub(super) struct MemberKey {
    pub account: String,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Side {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Face {
    Source,
    Diff,
    Blame,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Anchor {
    pub path: String,
    pub side: Side,
    pub face: Face,
    pub line: Option<u32>,
    pub end_line: Option<u32>,
}

impl Anchor {
    fn valid(&self) -> bool {
        let valid_line = |line| (1..=10_000_000).contains(&line);
        self.path.len() <= 16_384
            && self.path.chars().count() <= 4096
            && !self
                .path
                .contains(|character: char| character.is_ascii_control() || character == '\\')
            && self
                .path
                .split('/')
                .all(|segment| !matches!(segment, "" | "." | ".."))
            && self.line.is_none_or(valid_line)
            && self
                .end_line
                .is_none_or(|end| valid_line(end) && self.line.is_some_and(|start| start <= end))
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Voice {
    pub enabled: bool,
    pub speaking: bool,
    pub agent_input: bool,
    pub share_with_agents: bool,
    #[serde(default)]
    pub agent_output: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum SketchFormat {
    Markdown,
    Mermaid,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Control {
    Focus {
        anchor: Option<Anchor>,
    },
    Cue {
        anchor: Anchor,
    },
    Voice {
        state: Voice,
    },
    Chat {
        id: String,
        text: String,
    },
    Sketch {
        title: String,
        source: String,
        format: SketchFormat,
    },
    StartCollaboration {
        branch: String,
        base: String,
    },
    PublishChange {
        branch: String,
        base: String,
        tip: String,
    },
    AcceptChanges {
        base: String,
        tip: String,
        included: Vec<String>,
    },
}

pub(super) fn commit_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && hex_id(value, value.len())
}

fn collaboration_branch(value: &str) -> bool {
    value.len() <= 160 && value.split('/').all(identifier) && !value.starts_with('-')
}

impl Control {
    pub(super) fn validate(&self) -> bool {
        match self {
            Self::Focus { anchor } => anchor.as_ref().is_none_or(Anchor::valid),
            Self::Cue { anchor } => anchor.valid() && anchor.line.is_some(),
            Self::Voice { state } => state.enabled || !(state.speaking || state.agent_output),
            Self::Chat { id, text } => {
                identifier(id) && text.len() <= 4096 && !text.trim().is_empty()
            }
            Self::Sketch { title, source, .. } => {
                title.len() <= 240
                    && !title.trim().is_empty()
                    && !title.contains(['\n', '\r'])
                    && source.len() <= 16_384
                    && !source.trim().is_empty()
            }
            Self::StartCollaboration { branch, base } => {
                collaboration_branch(branch) && commit_id(base)
            }
            Self::PublishChange { branch, base, tip } => {
                collaboration_branch(branch) && commit_id(base) && commit_id(tip) && base != tip
            }
            Self::AcceptChanges {
                base,
                tip,
                included,
            } => {
                commit_id(base)
                    && commit_id(tip)
                    && base != tip
                    && !included.is_empty()
                    && included.len() <= 32
                    && included.iter().all(|tip| commit_id(tip))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Pose {
    pub sequence: u64,
    pub position: [f32; 3],
    pub forward: [f32; 3],
}

impl Pose {
    pub(super) fn valid(&self) -> bool {
        self.sequence <= MAX_SEQUENCE
            && self
                .position
                .into_iter()
                .chain(self.forward)
                .all(|coordinate| coordinate.abs() <= 100_000_000.)
    }
}
