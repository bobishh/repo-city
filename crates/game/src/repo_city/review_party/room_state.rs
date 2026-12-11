//! Single in-memory authority for one review room, shared by native and WASM.
//! All commands run serially against the authority clock. A transport owns
//! signature verification, timers, ingress limits, and in-flight frames.

use super::room_protocol::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

const ROOM_MS: u64 = 86_400_000;
pub(super) const LEASE_MS: u64 = 300_000;
const HOST_GRACE_MS: u64 = 60_000;
const POSE_INTERVAL_MS: u64 = 50;
const MEMBER_LIMIT: usize = 16;
const ADMISSION_LIMIT: usize = 256;
const INVITATION_MS: u64 = 10 * 60 * 1000;
const SHARED_LIMIT: usize = 32;
// Each retained lane has its own budget. Together with the member cap and
// anchor/sketch bounds, their encoded snapshot fits within SNAPSHOT_BYTES.
const SHARED_BYTES: usize = 192 * 1024;
const REPLAY_LIMIT: usize = 64;
const REPLAY_BYTES: usize = 256 * 1024;
const AUTHORITY_FRESH_MS: u64 = 15_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RoomError {
    Access,
    Closed,
    HostOnly,
    Membership,
    Invalid,
    Capacity,
    Stale,
    Conflict,
}

/// Local capability for a single authenticated connection. Never sent over the wire.
#[derive(Clone, Debug)]
pub(super) struct Session {
    scope: Scope,
    member: MemberKey,
    connection: u64,
}

impl Session {
    pub(super) fn member(&self) -> &MemberKey {
        &self.member
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct RosterMember {
    pub key: MemberKey,
    pub endpoint: String,
    pub expires_at: u64,
    pub connected: bool,
    pub focus: Option<Anchor>,
    pub voice: Voice,
    pub voice_session: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Change {
    Member { member: RosterMember },
    Removed { member: MemberKey },
    Shared { from: MemberKey, control: Control },
    Closed,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Event {
    pub cursor: u64,
    pub change: Change,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    pub scope: Scope,
    pub host: MemberKey,
    pub cursor: u64,
    pub expires_at: u64,
    pub closed: bool,
    pub members: Vec<RosterMember>,
    pub chat: Vec<Event>,
    pub cues: Vec<Event>,
    pub sketch: Option<Event>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collaboration: Option<Collaboration>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Collaboration {
    pub branch: String,
    pub accepted: String,
    pub changes: Vec<PublishedChange>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct PublishedChange {
    pub from: MemberKey,
    pub branch: String,
    pub base: String,
    pub tip: String,
}

impl Snapshot {
    pub(super) fn encode(&self) -> Result<Vec<u8>, RoomError> {
        let bytes = serde_json::to_vec(self).map_err(|_| RoomError::Invalid)?;
        if bytes.len() > SNAPSHOT_BYTES {
            return Err(RoomError::Capacity);
        }
        Ok(bytes)
    }

    /// The transport bounds chunk assembly before calling this parser.
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, RoomError> {
        if bytes.len() > SNAPSHOT_BYTES {
            return Err(RoomError::Capacity);
        }
        serde_json::from_slice(bytes).map_err(|_| RoomError::Invalid)
    }
}

pub(super) enum Sync {
    Events(Vec<Event>),
    Snapshot(Snapshot),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct PeerPose {
    pub from: MemberKey,
    pub pose: Pose,
}

#[derive(Default)]
struct PoseSlot {
    waiting: Option<Pose>,
    next_send: u64,
}

struct Member {
    roster: RosterMember,
    connection: Option<u64>,
    last_pose: Option<u64>,
    poses: BTreeMap<MemberKey, PoseSlot>,
    submissions: VecDeque<(u64, u64)>,
}

impl Member {
    fn new(key: MemberKey, endpoint: String, expires_at: u64) -> Self {
        Self {
            roster: RosterMember {
                key,
                endpoint,
                expires_at,
                connected: false,
                focus: None,
                voice: Voice::default(),
                voice_session: 0,
            },
            connection: None,
            last_pose: None,
            poses: BTreeMap::new(),
            submissions: VecDeque::new(),
        }
    }

    fn mute(&mut self, voice_session: u64) {
        self.roster.voice = Voice::default();
        self.roster.voice_session = voice_session;
    }
}

struct Invitation {
    account: String,
    expires_at: u64,
}

#[derive(Default)]
struct EventHistory {
    events: VecDeque<(usize, Event)>,
    bytes: usize,
}

impl EventHistory {
    fn push(&mut self, event: Event, bytes: usize, count_limit: usize, byte_limit: usize) {
        self.bytes += bytes;
        self.events.push_back((bytes, event));
        while self.events.len() > count_limit || self.bytes > byte_limit {
            self.bytes -= self.events.pop_front().unwrap().0;
        }
    }

    fn iter(&self) -> impl Iterator<Item = &Event> {
        self.events.iter().map(|(_, event)| event)
    }
}

pub(super) struct Room {
    scope: Scope,
    host: MemberKey,
    now: u64,
    expires_at: u64,
    host_deadline: Option<u64>,
    closed: bool,
    cursor: u64,
    members: BTreeMap<String, Member>,
    invites: BTreeMap<String, Invitation>,
    replay: EventHistory,
    chat: EventHistory,
    cues: EventHistory,
    sketch: Option<Event>,
    collaboration: Option<Collaboration>,
}

impl Room {
    pub(super) fn open(scope: Scope, endpoint: &str, now: u64) -> Result<Self, RoomError> {
        if now > MAX_SEQUENCE - ROOM_MS || !scope.valid() || !endpoint_id(endpoint) {
            return Err(RoomError::Invalid);
        }
        let host = MemberKey {
            account: "1".into(),
            generation: 1,
        };
        let member = Member::new(host.clone(), endpoint.into(), now + LEASE_MS);
        Ok(Self {
            scope,
            host: host.clone(),
            now,
            expires_at: now + ROOM_MS,
            host_deadline: Some(now + HOST_GRACE_MS),
            closed: false,
            cursor: 0,
            members: BTreeMap::from([(host.account, member)]),
            invites: BTreeMap::new(),
            replay: EventHistory::default(),
            chat: EventHistory::default(),
            cues: EventHistory::default(),
            sketch: None,
            collaboration: None,
        })
    }

    pub(super) fn host(&self) -> &MemberKey {
        &self.host
    }

    pub(super) fn invite(
        &mut self,
        actor: &Session,
        invite: &str,
        account: &str,
        now: u64,
    ) -> Result<(), RoomError> {
        self.require_host(actor, now)?;
        if !invite_id(invite) || !account_id(account) || self.host.account == account {
            return Err(RoomError::Invalid);
        }
        if self.invites.contains_key(invite) {
            return Err(RoomError::Conflict);
        }
        if self.invites.len() >= ADMISSION_LIMIT {
            return Err(RoomError::Capacity);
        }
        self.invites.insert(
            invite.into(),
            Invitation {
                account: account.into(),
                expires_at: (now + INVITATION_MS).min(self.expires_at),
            },
        );
        Ok(())
    }

    pub(super) fn revoke_invite(
        &mut self,
        actor: &Session,
        invite: &str,
        now: u64,
    ) -> Result<(), RoomError> {
        self.require_host(actor, now)?;
        self.invites.remove(invite);
        Ok(())
    }

    pub(super) fn admit(
        &mut self,
        endpoint: &str,
        invite: &str,
        now: u64,
    ) -> Result<MemberKey, RoomError> {
        self.advance(now)?;
        let invitation = self.invites.get(invite).ok_or(RoomError::Access)?;
        let account = invitation.account.clone();
        if !endpoint_id(endpoint)
            || self
                .members
                .values()
                .any(|member| member.roster.endpoint == endpoint)
        {
            return Err(RoomError::Access);
        }
        if self.members.len() >= MEMBER_LIMIT && !self.members.contains_key(&account) {
            return Err(RoomError::Capacity);
        }
        self.invites.remove(invite);
        self.remove_member(&account);
        let key = MemberKey {
            account: account.clone(),
            generation: self.cursor + 1,
        };
        let member = Member::new(key.clone(), endpoint.into(), self.lease_expiry());
        self.members.insert(account, member);
        self.publish_member(&key.account);
        Ok(key)
    }

    pub(super) fn renew(&mut self, actor: &Session, now: u64) -> Result<(), RoomError> {
        self.advance(now)?;
        let expires_at = self.lease_expiry();
        self.member_mut(actor)?.roster.expires_at = expires_at;
        self.publish_member(&actor.member.account);
        Ok(())
    }

    /// Reauthenticate the transport endpoint before calling. Admitted members
    /// keep one generation and replace their old connection with each resume.
    pub(super) fn connect(
        &mut self,
        endpoint: &str,
        key: &MemberKey,
        now: u64,
    ) -> Result<(Session, Snapshot), RoomError> {
        self.advance(now)?;
        let connection = self.cursor + 1;
        let member = self
            .members
            .get_mut(&key.account)
            .ok_or(RoomError::Membership)?;
        if member.roster.endpoint != endpoint || &member.roster.key != key {
            return Err(RoomError::Membership);
        }
        member.connection = Some(connection);
        member.roster.connected = true;
        member.mute(connection);
        self.clear_poses(key);
        if key == &self.host {
            self.host_deadline = None;
        }
        self.publish_member(&key.account);
        let session = Session {
            scope: self.scope.clone(),
            member: key.clone(),
            connection,
        };
        Ok((session, self.snapshot()))
    }

    pub(super) fn disconnect(&mut self, actor: &Session, now: u64) -> Result<(), RoomError> {
        self.advance(now)?;
        let cursor = self.cursor + 1;
        let member = self.member_mut(actor)?;
        member.connection = None;
        member.roster.connected = false;
        member.mute(cursor);
        self.clear_poses(&actor.member);
        if actor.member == self.host {
            self.host_deadline = Some(now + HOST_GRACE_MS);
        }
        self.publish_member(&actor.member.account);
        Ok(())
    }

    pub(super) fn remove(
        &mut self,
        actor: &Session,
        account: &str,
        now: u64,
    ) -> Result<(), RoomError> {
        self.require_host(actor, now)?;
        if account == self.host.account || !account_id(account) {
            return Err(RoomError::Invalid);
        }
        self.remove_member(account);
        Ok(())
    }

    pub(super) fn leave(&mut self, actor: &Session, now: u64) -> Result<(), RoomError> {
        self.advance(now)?;
        self.member(actor)?;
        if actor.member == self.host {
            self.close_room();
        } else {
            self.remove_member(&actor.member.account);
        }
        Ok(())
    }

    pub(super) fn close(&mut self, actor: &Session, now: u64) -> Result<(), RoomError> {
        self.require_host(actor, now)?;
        self.close_room();
        Ok(())
    }

    /// Run on adapter timer ticks as well as before processing each command.
    pub(super) fn advance(&mut self, now: u64) -> Result<(), RoomError> {
        if self.closed {
            return Err(RoomError::Closed);
        }
        if now < self.now {
            return Err(RoomError::Invalid);
        }
        self.now = now;
        if now >= self.expires_at
            || self.host_deadline.is_some_and(|deadline| now >= deadline)
            || self.members[&self.host.account].roster.expires_at <= now
        {
            self.close_room();
            return Err(RoomError::Closed);
        }
        let expired = self
            .members
            .iter()
            .filter(|(_, member)| member.roster.expires_at <= now)
            .map(|(account, _)| account.clone())
            .collect::<Vec<_>>();
        for account in expired {
            self.remove_member(&account);
        }
        self.invites.retain(|_, invite| invite.expires_at > now);
        Ok(())
    }

    pub(super) fn submit(
        &mut self,
        actor: &Session,
        sequence: u64,
        control: Control,
        now: u64,
    ) -> Result<u64, RoomError> {
        self.advance(now)?;
        let member = self.member(actor)?;
        if let Some((_, cursor)) = member
            .submissions
            .iter()
            .find(|(prior, _)| *prior == sequence)
        {
            return Ok(*cursor);
        }
        if member
            .submissions
            .back()
            .is_some_and(|(prior, _)| sequence <= *prior)
        {
            return Err(RoomError::Stale);
        }
        if sequence > MAX_SEQUENCE || !control.validate() {
            return Err(RoomError::Invalid);
        }

        let cursor = match control {
            Control::Focus { anchor } => {
                self.member_mut(actor)?.roster.focus = anchor;
                self.publish_member(&actor.member.account)
            }
            Control::Voice { state } => {
                let cursor = self.cursor + 1;
                let member = self.member_mut(actor)?;
                if state != member.roster.voice {
                    member.mute(cursor);
                    member.roster.voice = state;
                }
                self.publish_member(&actor.member.account)
            }
            Control::Sketch { .. } if actor.member != self.host => return Err(RoomError::HostOnly),
            Control::StartCollaboration { .. } | Control::AcceptChanges { .. }
                if actor.member != self.host =>
            {
                return Err(RoomError::HostOnly);
            }
            Control::StartCollaboration {
                ref branch,
                ref base,
            } => {
                if self.collaboration.is_some() {
                    return Err(RoomError::Conflict);
                }
                self.collaboration = Some(Collaboration {
                    branch: branch.clone(),
                    accepted: base.clone(),
                    changes: vec![],
                });
                self.share(&actor.member, control)?
            }
            Control::PublishChange {
                ref branch,
                ref base,
                ref tip,
            } => {
                let collaboration = self.collaboration.as_mut().ok_or(RoomError::Invalid)?;
                if branch != &format!("{}-{}", collaboration.branch, actor.member.account) {
                    return Err(RoomError::Conflict);
                }
                collaboration
                    .changes
                    .retain(|change| change.from.account != actor.member.account);
                collaboration.changes.push(PublishedChange {
                    from: actor.member.clone(),
                    branch: branch.clone(),
                    base: base.clone(),
                    tip: tip.clone(),
                });
                self.share(&actor.member, control)?
            }
            Control::AcceptChanges {
                ref base,
                ref tip,
                ref included,
            } => {
                let collaboration = self.collaboration.as_mut().ok_or(RoomError::Invalid)?;
                if base != &collaboration.accepted
                    || !included.iter().all(|tip| {
                        collaboration
                            .changes
                            .iter()
                            .any(|change| &change.tip == tip)
                    })
                {
                    return Err(RoomError::Stale);
                }
                collaboration.accepted = tip.clone();
                collaboration
                    .changes
                    .retain(|change| !included.contains(&change.tip));
                self.share(&actor.member, control)?
            }
            control => self.share(&actor.member, control)?,
        };
        let submissions = &mut self.member_mut(actor)?.submissions;
        submissions.push_back((sequence, cursor));
        if submissions.len() > REPLAY_LIMIT {
            submissions.pop_front();
        }
        Ok(cursor)
    }

    pub(super) fn submit_pose(
        &mut self,
        actor: &Session,
        pose: Pose,
        now: u64,
    ) -> Result<(), RoomError> {
        self.advance(now)?;
        let member = self.member_mut(actor)?;
        if !pose.valid() {
            return Err(RoomError::Invalid);
        }
        if member
            .last_pose
            .is_some_and(|previous| pose.sequence <= previous)
        {
            return Err(RoomError::Stale);
        }
        member.last_pose = Some(pose.sequence);
        for recipient in self.members.values_mut() {
            if recipient.roster.connected && recipient.roster.key != actor.member {
                recipient
                    .poses
                    .entry(actor.member.clone())
                    .or_default()
                    .waiting = Some(pose);
            }
        }
        Ok(())
    }

    /// Adapters call only when the independent pose lane can accept frames.
    /// Each recipient retains one waiting sample per sender.
    pub(super) fn take_poses(
        &mut self,
        actor: &Session,
        now: u64,
    ) -> Result<Vec<PeerPose>, RoomError> {
        self.advance(now)?;
        let member = self.member_mut(actor)?;
        Ok(member
            .poses
            .iter_mut()
            .filter_map(|(from, slot)| {
                if slot.next_send > now {
                    return None;
                }
                let pose = slot.waiting.take()?;
                slot.next_send = now + POSE_INTERVAL_MS;
                Some(PeerPose {
                    from: from.clone(),
                    pose,
                })
            })
            .collect())
    }

    /// Resume ordered control. If the contiguous replay window has expired,
    /// replace it with a finite snapshot at the current cursor.
    pub(super) fn sync(
        &mut self,
        actor: &Session,
        after: u64,
        now: u64,
    ) -> Result<Sync, RoomError> {
        self.advance(now)?;
        self.member(actor)?;
        if after > self.cursor {
            return Err(RoomError::Invalid);
        }
        let first = self
            .replay
            .iter()
            .next()
            .map_or(self.cursor + 1, |event| event.cursor);
        if after + 1 < first {
            return Ok(Sync::Snapshot(self.snapshot()));
        }
        Ok(Sync::Events(
            self.replay
                .iter()
                .filter(|event| event.cursor > after)
                .cloned()
                .collect(),
        ))
    }

    /// Internal authority projection. Remote readers must use connect or sync.
    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot {
            scope: self.scope.clone(),
            host: self.host.clone(),
            cursor: self.cursor,
            expires_at: self.expires_at,
            closed: self.closed,
            members: self
                .members
                .values()
                .map(|member| member.roster.clone())
                .collect(),
            chat: self.chat.iter().cloned().collect(),
            cues: self.cues.iter().cloned().collect(),
            sketch: self.sketch.clone(),
            collaboration: self.collaboration.clone(),
        }
    }

    fn lease_expiry(&self) -> u64 {
        (self.now + LEASE_MS).min(self.expires_at)
    }

    fn member(&self, actor: &Session) -> Result<&Member, RoomError> {
        self.members
            .get(&actor.member.account)
            .filter(|member| {
                actor.scope == self.scope
                    && actor.member == member.roster.key
                    && member.connection == Some(actor.connection)
            })
            .ok_or(RoomError::Membership)
    }

    fn member_mut(&mut self, actor: &Session) -> Result<&mut Member, RoomError> {
        self.member(actor)?;
        Ok(self.members.get_mut(&actor.member.account).unwrap())
    }

    fn require_host(&mut self, actor: &Session, now: u64) -> Result<(), RoomError> {
        self.advance(now)?;
        self.member(actor)?;
        if actor.member != self.host {
            return Err(RoomError::HostOnly);
        }
        Ok(())
    }

    fn clear_poses(&mut self, key: &MemberKey) {
        if let Some(member) = self.members.get_mut(&key.account) {
            member.poses.clear();
        }
        for member in self.members.values_mut() {
            member.poses.remove(key);
        }
    }

    fn remove_member(&mut self, account: &str) {
        if let Some(member) = self.members.remove(account) {
            self.clear_poses(&member.roster.key);
            self.publish(Change::Removed {
                member: member.roster.key,
            });
        }
        self.invites.retain(|_, invite| invite.account != account);
    }

    fn close_room(&mut self) {
        self.closed = true;
        self.members.clear();
        self.invites.clear();
        self.replay = EventHistory::default();
        self.chat = EventHistory::default();
        self.cues = EventHistory::default();
        self.sketch = None;
        self.collaboration = None;
        self.publish(Change::Closed);
    }

    fn publish_member(&mut self, account: &str) -> u64 {
        self.publish(Change::Member {
            member: self.members[account].roster.clone(),
        })
    }

    fn publish(&mut self, change: Change) -> u64 {
        let event = Event {
            cursor: self.cursor + 1,
            change,
        };
        let bytes = encoded_size(&event);
        debug_assert!(bytes <= CONTROL_BYTES);
        self.record(event, bytes)
    }

    fn record(&mut self, event: Event, bytes: usize) -> u64 {
        self.cursor = event.cursor;
        self.replay
            .push(event, bytes + 1, REPLAY_LIMIT, REPLAY_BYTES - 2);
        self.cursor
    }

    fn share(&mut self, from: &MemberKey, control: Control) -> Result<u64, RoomError> {
        if let Control::Chat { id, text } = &control
            && let Some((event, old_text)) =
                self.chat.iter().find_map(|event| match &event.change {
                    Change::Shared {
                        from: sender,
                        control: Control::Chat { id: previous, text },
                    } if sender.account == from.account && previous == id => Some((event, text)),
                    _ => None,
                })
        {
            return if text == old_text {
                Ok(event.cursor)
            } else {
                Err(RoomError::Conflict)
            };
        }
        let event = Event {
            cursor: self.cursor + 1,
            change: Change::Shared {
                from: from.clone(),
                control,
            },
        };
        let bytes = encoded_size(&event);
        if bytes > CONTROL_BYTES {
            return Err(RoomError::Invalid);
        }
        match &event.change {
            Change::Shared {
                control: Control::Chat { .. },
                ..
            } => self
                .chat
                .push(event.clone(), bytes + 1, SHARED_LIMIT, SHARED_BYTES),
            Change::Shared {
                control: Control::Cue { .. },
                ..
            } => self
                .cues
                .push(event.clone(), bytes + 1, SHARED_LIMIT, SHARED_BYTES),
            Change::Shared {
                control: Control::Sketch { .. },
                ..
            } => self.sketch = Some(event.clone()),
            Change::Shared {
                control:
                    Control::StartCollaboration { .. }
                    | Control::PublishChange { .. }
                    | Control::AcceptChanges { .. },
                ..
            } => {}
            _ => unreachable!("only shared board events are retained"),
        }
        Ok(self.record(event, bytes))
    }
}

fn encoded_size(event: &Event) -> usize {
    serde_json::to_vec(event)
        .expect("room events serialize")
        .len()
}

/// A recipient's view of an authenticated authority snapshot. Route changes
/// retain pose order for the same membership generation.
pub(super) struct RoomView {
    scope: Scope,
    local: MemberKey,
    current: Option<Snapshot>,
    issued_at: u64,
    valid_until: u64,
    last_poses: BTreeMap<MemberKey, u64>,
}

impl RoomView {
    pub(super) fn new(scope: Scope, local: MemberKey) -> Self {
        Self {
            scope,
            local,
            current: None,
            issued_at: 0,
            valid_until: 0,
            last_poses: BTreeMap::new(),
        }
    }

    /// The adapter first verifies the authority signature over scope, cursor,
    /// roster digest and the freshness interval. Call with the matching snapshot.
    pub(super) fn install_verified(
        &mut self,
        snapshot: Snapshot,
        issued_at: u64,
        expires_at: u64,
        now: u64,
    ) -> Result<(), RoomError> {
        if snapshot.scope != self.scope
            || snapshot.members.len() > MEMBER_LIMIT
            || snapshot.cursor > MAX_SEQUENCE
            || expires_at > MAX_SEQUENCE
            || expires_at.saturating_sub(issued_at) > AUTHORITY_FRESH_MS
            || !(issued_at..expires_at).contains(&now)
        {
            return Err(RoomError::Invalid);
        }
        if issued_at < self.issued_at
            || self.current.as_ref().is_some_and(|prior| {
                prior.closed
                    || snapshot.cursor < prior.cursor
                    || (snapshot.cursor == prior.cursor && &snapshot != prior)
            })
        {
            return Err(RoomError::Stale);
        }
        self.last_poses
            .retain(|key, _| snapshot.members.iter().any(|member| &member.key == key));
        self.issued_at = issued_at;
        let host_expires_at = snapshot
            .members
            .iter()
            .find(|member| member.key == snapshot.host)
            .map_or(0, |host| host.expires_at);
        self.valid_until = expires_at.min(snapshot.expires_at).min(host_expires_at);
        self.current = Some(snapshot);
        Ok(())
    }

    /// Drop authorization on disconnect. The pose high-water mark survives.
    pub(super) fn suspend(&mut self) {
        self.valid_until = 0;
    }

    pub(super) fn accepts(&self, endpoint: &str, from: &MemberKey, now: u64) -> bool {
        let Some(snapshot) = &self.current else {
            return false;
        };
        if snapshot.closed || !(self.issued_at..self.valid_until).contains(&now) {
            return false;
        }
        let live = |member: &RosterMember| member.connected && now < member.expires_at;
        snapshot
            .members
            .iter()
            .any(|member| live(member) && member.key == self.local)
            && snapshot
                .members
                .iter()
                .any(|member| live(member) && &member.key == from && member.endpoint == endpoint)
    }

    /// The endpoint identity comes from the direct transport or an authenticated
    /// attribution by the authority when it relays a sample.
    pub(super) fn accept_pose(
        &mut self,
        endpoint: &str,
        packet: &PeerPose,
        now: u64,
    ) -> Result<(), RoomError> {
        if !self.accepts(endpoint, &packet.from, now) {
            return Err(RoomError::Membership);
        }
        if !packet.pose.valid() {
            return Err(RoomError::Invalid);
        }
        if self
            .last_poses
            .get(&packet.from)
            .is_some_and(|prior| packet.pose.sequence <= *prior)
        {
            return Err(RoomError::Stale);
        }
        self.last_poses
            .insert(packet.from.clone(), packet.pose.sequence);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
