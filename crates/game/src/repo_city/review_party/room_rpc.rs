//! Commands carried by the MetaMesh room transport. The SDK supplies the
//! verified remote endpoint. A caller never supplies its own sender identity.
use super::{room_authority::*, room_protocol::*, room_state::*};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

const CHUNK_BYTES: usize = 20 * 1024;
const SIGNAL_TTL_MS: u64 = 8_000;
const SESSION_IDLE_MS: u64 = 15_000;
const SIGNAL_QUEUE_BYTES: usize = 256 * 1024;

pub(super) struct Gateway {
    pub authority: Authority,
    sessions: BTreeMap<String, Connected>,
    signals: VecDeque<Signal>,
    signal_sequence: u64,
    next_member: u64,
    comparison: Value,
    budget_window: u64,
    budgets: BTreeMap<String, u16>,
}

struct Connected {
    ticket: String,
    session: Session,
    last_seen: u64,
}

#[derive(Serialize)]
struct Signal {
    sequence: u64,
    from: MemberKey,
    to: MemberKey,
    signal: Value,
    #[serde(skip)]
    expires: u64,
    #[serde(skip)]
    bytes: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Packet {
    pub room: String,
    pub ticket: Option<String>,
    pub command: Command,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Admit { invite: String },
    Resume { lease: Signed },
    Renew,
    Invite,
    RevokeInvite { id: String },
    Submit { sequence: u64, control: Control },
    Sync { after: u64 },
    State,
    ReadSnapshot { cursor: u64, chunk: usize },
    Pose { pose: Pose },
    TakePoses,
    Signal { to: MemberKey, signal: Value },
    Signals { after: u64 },
    Remove { account: String },
    Leave,
    Close,
}

impl Command {
    pub(super) fn kind(&self) -> FrameKind {
        match self {
            Self::Admit { .. } | Self::Resume { .. } | Self::Renew => FrameKind::Admission,
            Self::Pose { .. } => FrameKind::Pose,
            Self::ReadSnapshot { .. } => FrameKind::SnapshotChunk,
            _ => FrameKind::Control,
        }
    }
}

pub(super) fn pack(kind: FrameKind, payload: impl Serialize) -> Result<Vec<u8>, RoomError> {
    let payload = serde_json::to_vec(&payload).map_err(|_| RoomError::Invalid)?;
    let header = kind.header(payload.len()).ok_or(RoomError::Capacity)?;
    Ok([header.as_slice(), &payload].concat())
}

pub(super) fn unpack(frame: &[u8]) -> Result<(FrameKind, &[u8]), RoomError> {
    let (header, bytes) = frame
        .split_at_checked(HEADER_BYTES)
        .ok_or(RoomError::Invalid)?;
    let kind = [
        FrameKind::Admission,
        FrameKind::Control,
        FrameKind::Pose,
        FrameKind::SnapshotChunk,
    ]
    .into_iter()
    .find(|kind| kind.payload_len(header) == Some(bytes.len()))
    .ok_or(RoomError::Invalid)?;
    Ok((kind, bytes))
}

impl Gateway {
    pub(super) fn host(
        endpoint: &str,
        comparison: Value,
        now: u64,
    ) -> Result<(Self, Value), RoomError> {
        let scope = Scope {
            room: random_token::<16>()?,
            comparison: if comparison.is_null() {
                "none".into()
            } else {
                random_token::<16>()?
            },
            authority: random_token::<16>()?,
        };
        let authority = Authority::open(scope.clone(), endpoint, now)?;
        let public_key = URL_SAFE_NO_PAD.encode(authority.public_key());
        let mut gateway = Self {
            authority,
            sessions: BTreeMap::new(),
            signals: VecDeque::new(),
            signal_sequence: 0,
            next_member: 1,
            comparison,
            budget_window: now / 1000,
            budgets: BTreeMap::new(),
        };
        let host = gateway.authority.room.host().clone();
        let (session, lease) = gateway.authority.connect(endpoint, &host, now)?;
        let session = gateway.grant(endpoint, session, lease, now)?;
        Ok((
            gateway,
            json!({"scope": scope, "key": public_key, "session": session}),
        ))
    }

    pub(super) fn exchange(&mut self, endpoint: &str, frame: &[u8], now: u64) -> Vec<u8> {
        self.request(endpoint, frame, now).unwrap_or_else(|error| {
            pack(FrameKind::Control, json!({"error": format!("{error:?}")}))
                .expect("a room error fits in a control frame")
        })
    }

    pub(super) fn request(
        &mut self,
        endpoint: &str,
        frame: &[u8],
        now: u64,
    ) -> Result<Vec<u8>, RoomError> {
        let (kind, payload) = unpack(frame)?;
        let packet: Packet = serde_json::from_slice(payload).map_err(|_| RoomError::Invalid)?;
        if packet.command.kind() != kind
            || !endpoint_id(endpoint)
            || packet.room != self.authority.room_id()
        {
            return Err(RoomError::Invalid);
        }
        let window = now / 1000;
        if window != self.budget_window {
            self.budget_window = window;
            self.budgets.clear();
        }
        if self.budgets.len() >= 512 && !self.budgets.contains_key(endpoint) {
            return Err(RoomError::Capacity);
        }
        let requests = self.budgets.entry(endpoint.into()).or_default();
        if *requests >= 120 {
            return Err(RoomError::Capacity);
        }
        *requests += 1;
        self.tick(now)?;
        let result = self.dispatch(endpoint, packet, now)?;
        pack(kind, result)
    }

    fn grant(
        &mut self,
        endpoint: &str,
        session: Session,
        lease: Signed,
        now: u64,
    ) -> Result<Value, RoomError> {
        let ticket = random_token::<16>()?;
        let member = session.member().clone();
        self.sessions
            .retain(|_, entry| entry.session.member().account != member.account);
        self.signals.retain(|signal| {
            signal.from.account != member.account && signal.to.account != member.account
        });
        self.sessions.insert(
            endpoint.into(),
            Connected {
                ticket: ticket.clone(),
                session,
                last_seen: now,
            },
        );
        let room = json!({"id": self.authority.room_id(), "comparison": self.comparison,
            "host_id": self.authority.room.host().account});
        Ok(json!({"ticket": ticket, "lease": lease, "member": member, "room": room}))
    }

    pub(super) fn tick(&mut self, now: u64) -> Result<(), RoomError> {
        self.authority.room.advance(now)?;
        let expired: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, entry)| now.saturating_sub(entry.last_seen) >= SESSION_IDLE_MS)
            .map(|(endpoint, _)| endpoint.clone())
            .collect();
        for endpoint in expired {
            if let Some(entry) = self.sessions.remove(&endpoint) {
                let _ = self.authority.room.disconnect(&entry.session, now);
                self.signals.retain(|signal| {
                    &signal.from != entry.session.member() && &signal.to != entry.session.member()
                });
            }
        }
        Ok(())
    }

    fn dispatch(&mut self, endpoint: &str, packet: Packet, now: u64) -> Result<Value, RoomError> {
        match packet.command {
            Command::Admit { invite } => {
                let (session, lease) = self.authority.admit(endpoint, &invite, now)?;
                return self.grant(endpoint, session, lease, now);
            }
            Command::Resume { lease } => {
                let (session, lease) = self.authority.resume(endpoint, &lease, now)?;
                return self.grant(endpoint, session, lease, now);
            }
            _ => {}
        }

        let connection = self
            .sessions
            .get_mut(endpoint)
            .filter(|entry| Some(entry.ticket.as_str()) == packet.ticket.as_deref())
            .ok_or(RoomError::Membership)?;
        connection.last_seen = now;
        let session = connection.session.clone();
        self.authority.room.advance(now)?;
        let snapshot = self.authority.room.snapshot();
        self.sessions.retain(|_, entry| {
            snapshot
                .members
                .iter()
                .any(|member| &member.key == entry.session.member())
        });
        self.signals.retain(|signal| {
            signal.expires > now
                && [&signal.from, &signal.to].into_iter().all(|key| {
                    snapshot.members.iter().any(|member| {
                        &member.key == key && member.connected && member.voice.enabled
                    })
                })
        });
        // Check the connected generation even for reads that don't advance the cursor.
        if !self.sessions.contains_key(endpoint) {
            return Err(RoomError::Membership);
        }
        match packet.command {
            Command::Admit { .. } | Command::Resume { .. } => unreachable!(),
            Command::Renew => Ok(json!({"lease": self.authority.renew(&session, now)?})),
            Command::Invite => {
                let invite = random_token::<32>()?;
                let member = self.next_member + 1;
                self.authority
                    .room
                    .invite(&session, &invite, &member.to_string(), now)?;
                self.next_member = member;
                Ok(json!({"invite": invite}))
            }
            Command::RevokeInvite { id } => {
                self.authority.room.revoke_invite(&session, &id, now)?;
                Ok(json!({"ok": true}))
            }
            Command::Submit { sequence, control } => {
                Ok(json!({"cursor": self.authority.room.submit(&session, sequence, control, now)?}))
            }
            Command::Sync { after } => match self.authority.room.sync(&session, after, now)? {
                Sync::Events(events) => {
                    let mut batch = Vec::new();
                    let mut bytes = 32;
                    for event in events {
                        bytes += serde_json::to_vec(&event)
                            .map_err(|_| RoomError::Invalid)?
                            .len()
                            + 1;
                        if bytes > CONTROL_BYTES {
                            break;
                        }
                        batch.push(event);
                    }
                    Ok(json!({"events": batch}))
                }
                Sync::Snapshot(snapshot) => Ok(json!({"snapshot_cursor": snapshot.cursor})),
            },
            Command::State => {
                self.authority.room.sync(&session, snapshot.cursor, now)?;
                let (snapshot, signature) = self.authority.signed_state(now)?;
                let size = snapshot.encode()?.len();
                Ok(
                    json!({"cursor": snapshot.cursor, "bytes": size, "chunks": size.div_ceil(CHUNK_BYTES), "proof": signature}),
                )
            }
            Command::ReadSnapshot { cursor, chunk } => {
                self.authority.room.sync(&session, cursor, now)?;
                if cursor != snapshot.cursor {
                    return Err(RoomError::Stale);
                }
                let bytes = snapshot.encode()?;
                let chunk = bytes
                    .chunks(CHUNK_BYTES)
                    .nth(chunk)
                    .ok_or(RoomError::Invalid)?;
                Ok(json!({"data": URL_SAFE_NO_PAD.encode(chunk)}))
            }
            Command::Pose { pose } => {
                self.authority.room.submit_pose(&session, pose, now)?;
                Ok(json!({"ok": true}))
            }
            Command::TakePoses => {
                Ok(json!({"poses": self.authority.room.take_poses(&session, now)?}))
            }
            Command::Signal { to, signal } => {
                if session.member() == &to
                    || ![session.member(), &to].into_iter().all(|key| {
                        snapshot.members.iter().any(|member| {
                            &member.key == key && member.connected && member.voice.enabled
                        })
                    })
                    || !valid_signal(&signal)
                {
                    return Err(RoomError::Invalid);
                }
                let bytes = serde_json::to_vec(&signal)
                    .map_err(|_| RoomError::Invalid)?
                    .len()
                    + 256;
                let pending = self.signals.iter().filter(|item| item.to == to);
                if pending.clone().count() >= 64
                    || pending.map(|item| item.bytes).sum::<usize>() + bytes > SIGNAL_QUEUE_BYTES
                {
                    return Err(RoomError::Capacity);
                }
                self.signal_sequence = self
                    .signal_sequence
                    .checked_add(1)
                    .filter(|value| *value <= MAX_SEQUENCE)
                    .ok_or(RoomError::Capacity)?;
                self.signals.push_back(Signal {
                    sequence: self.signal_sequence,
                    from: session.member().clone(),
                    to,
                    signal,
                    expires: now + SIGNAL_TTL_MS,
                    bytes,
                });
                Ok(json!({"ok": true}))
            }
            Command::Signals { after } => {
                if after > self.signal_sequence {
                    return Err(RoomError::Invalid);
                }
                self.signals
                    .retain(|signal| &signal.to != session.member() || signal.sequence > after);
                let mut bytes = 32;
                let batch: Vec<_> = self
                    .signals
                    .iter()
                    .filter(|signal| &signal.to == session.member())
                    .take_while(|signal| {
                        bytes += signal.bytes;
                        bytes <= CONTROL_BYTES
                    })
                    .collect();
                Ok(json!({"signals": batch}))
            }
            Command::Remove { account } => {
                self.authority.room.remove(&session, &account, now)?;
                self.sessions
                    .retain(|_, entry| entry.session.member().account != account);
                Ok(json!({"ok": true}))
            }
            Command::Leave => {
                self.authority.room.leave(&session, now)?;
                self.sessions.remove(endpoint);
                Ok(json!({"ok": true}))
            }
            Command::Close => {
                self.authority.room.close(&session, now)?;
                self.sessions.clear();
                Ok(json!({"ok": true}))
            }
        }
    }
}

fn random_token<const N: usize>() -> Result<String, RoomError> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| RoomError::Invalid)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn valid_signal(signal: &Value) -> bool {
    let Some(fields) = signal.as_object() else {
        return false;
    };
    if fields.len() != 2 {
        return false;
    }
    match signal["type"].as_str() {
        Some("offer" | "answer") => signal["sdp"].as_str().is_some_and(|sdp| {
            sdp.starts_with("v=0") && !sdp.contains('\0') && sdp.len() <= 24 * 1024
        }),
        Some("ice") => {
            let candidate = &signal["candidate"];
            candidate.is_null()
                || candidate["candidate"]
                    .as_str()
                    .is_some_and(|value| value.len() <= 2048)
                    && serde_json::to_vec(candidate).is_ok_and(|bytes| bytes.len() <= 4096)
        }
        _ => false,
    }
}
