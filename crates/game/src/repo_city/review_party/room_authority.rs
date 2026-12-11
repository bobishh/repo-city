//! Proof and signature handling for one room authority. A transport supplies
//! the authenticated endpoint and retains session capabilities off the wire.
use super::{room_protocol::*, room_state::*};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest::{SHA256, digest},
    rand::SystemRandom,
    signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use serde::{Deserialize, Serialize};

const LEASE_DOMAIN: &[u8] = b"repo-city-room-lease/1\0";
const STATE_DOMAIN: &[u8] = b"repo-city-room-state/1\0";
const FRESH_MS: u64 = 15_000;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Signed {
    pub payload: String,
    pub signature: String,
}

pub(super) struct AuthorityKey(Ed25519KeyPair);

impl AuthorityKey {
    pub(super) fn generate() -> Result<Self, RoomError> {
        let pkcs8 =
            Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| RoomError::Invalid)?;
        Ed25519KeyPair::from_pkcs8(pkcs8.as_ref())
            .map(Self)
            .map_err(|_| RoomError::Invalid)
    }

    pub(super) fn public(&self) -> [u8; 32] {
        self.0
            .public_key()
            .as_ref()
            .try_into()
            .expect("Ed25519 key length")
    }

    pub(super) fn seal(&self, domain: &[u8], payload: &[u8]) -> Signed {
        let signature = self.0.sign(&[domain, payload].concat());
        Signed {
            payload: URL_SAFE_NO_PAD.encode(payload),
            signature: URL_SAFE_NO_PAD.encode(signature.as_ref()),
        }
    }
}

fn decode(value: &str, max_bytes: usize) -> Option<Vec<u8>> {
    if value.len() > (max_bytes * 4).div_ceil(3) {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(value).ok()?;
    (bytes.len() <= max_bytes && URL_SAFE_NO_PAD.encode(&bytes) == value).then_some(bytes)
}

fn open(domain: &[u8], signed: &Signed, key: &[u8; 32], max_bytes: usize) -> Option<Vec<u8>> {
    let payload = decode(&signed.payload, max_bytes)?;
    let signature = decode(&signed.signature, 64)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&[domain, &payload].concat(), &signature)
        .ok()?;
    Some(payload)
}

type StateTuple = (u8, String, String, String, u64, String, String, u64, u64);
type LeaseTuple = (
    u8,
    String,
    String,
    String,
    String,
    String,
    u64,
    String,
    String,
    u64,
    u64,
    u64,
);

pub(super) struct Authority {
    key: AuthorityKey,
    scope: Scope,
    pub room: Room,
}

impl Authority {
    pub(super) fn open(scope: Scope, endpoint: &str, now: u64) -> Result<Self, RoomError> {
        let room = Room::open(scope.clone(), endpoint, now)?;
        Ok(Self {
            key: AuthorityKey::generate()?,
            scope,
            room,
        })
    }

    pub(super) fn public_key(&self) -> [u8; 32] {
        self.key.public()
    }

    pub(super) fn room_id(&self) -> &str {
        &self.scope.room
    }

    pub(super) fn admit(
        &mut self,
        endpoint: &str,
        invite: &str,
        now: u64,
    ) -> Result<(Session, Signed), RoomError> {
        let member = self.room.admit(endpoint, invite, now)?;
        self.connect(endpoint, &member, now)
    }

    pub(super) fn connect(
        &mut self,
        endpoint: &str,
        member: &MemberKey,
        now: u64,
    ) -> Result<(Session, Signed), RoomError> {
        let (session, snapshot) = self.room.connect(endpoint, member, now)?;
        let lease = self.lease(&snapshot, member, now)?;
        Ok((session, lease))
    }

    pub(super) fn renew(&mut self, session: &Session, now: u64) -> Result<Signed, RoomError> {
        self.room.renew(session, now)?;
        self.lease(&self.room.snapshot(), session.member(), now)
    }

    pub(super) fn resume(
        &mut self,
        endpoint: &str,
        lease: &Signed,
        now: u64,
    ) -> Result<(Session, Signed), RoomError> {
        let bytes = open(LEASE_DOMAIN, lease, &self.public_key(), 2048).ok_or(RoomError::Access)?;
        let tuple: LeaseTuple = canonical(&bytes).ok_or(RoomError::Access)?;
        let (
            version,
            room,
            comparison,
            authority,
            member,
            account,
            generation,
            bound,
            role,
            cursor,
            issued,
            expiry,
        ) = tuple;
        if version != 1
            || room != self.scope.room
            || comparison != self.scope.comparison
            || authority != self.scope.authority
            || member != account
            || !account_id(&account)
            || bound != endpoint
            || !endpoint_id(endpoint)
            || generation == 0
            || generation > cursor.saturating_add(1)
            || cursor > MAX_SEQUENCE
            || expiry > MAX_SEQUENCE
            || !(issued..expiry).contains(&now)
            || expiry - issued > LEASE_MS
            || !matches!(role.as_str(), "host" | "member")
        {
            return Err(RoomError::Access);
        }
        self.connect(
            endpoint,
            &MemberKey {
                account,
                generation,
            },
            now,
        )
    }

    fn lease(
        &self,
        snapshot: &Snapshot,
        member: &MemberKey,
        now: u64,
    ) -> Result<Signed, RoomError> {
        let roster = snapshot
            .members
            .iter()
            .find(|row| row.key == *member)
            .ok_or(RoomError::Membership)?;
        let tuple: LeaseTuple = (
            1,
            self.scope.room.clone(),
            self.scope.comparison.clone(),
            self.scope.authority.clone(),
            member.account.clone(),
            member.account.clone(),
            member.generation,
            roster.endpoint.clone(),
            if snapshot.host == *member {
                "host"
            } else {
                "member"
            }
            .into(),
            snapshot.cursor,
            now,
            roster.expires_at,
        );
        Ok(self.key.seal(
            LEASE_DOMAIN,
            &serde_json::to_vec(&tuple).map_err(|_| RoomError::Invalid)?,
        ))
    }

    pub(super) fn signed_state(&self, now: u64) -> Result<(Snapshot, Signed), RoomError> {
        let snapshot = self.room.snapshot();
        let payload = state_payload(
            &snapshot,
            now,
            now.checked_add(FRESH_MS).ok_or(RoomError::Invalid)?,
        )?;
        Ok((snapshot, self.key.seal(STATE_DOMAIN, &payload)))
    }
}

fn canonical<T: for<'a> Deserialize<'a> + Serialize>(bytes: &[u8]) -> Option<T> {
    let decoded = serde_json::from_slice(bytes).ok()?;
    (serde_json::to_vec(&decoded).ok()? == bytes).then_some(decoded)
}

fn state_payload(snapshot: &Snapshot, issued: u64, expires: u64) -> Result<Vec<u8>, RoomError> {
    let roster = serde_json::to_vec(&snapshot.members).map_err(|_| RoomError::Invalid)?;
    let tuple: StateTuple = (
        1,
        snapshot.scope.room.clone(),
        snapshot.scope.comparison.clone(),
        snapshot.scope.authority.clone(),
        snapshot.cursor,
        URL_SAFE_NO_PAD.encode(digest(&SHA256, &roster)),
        URL_SAFE_NO_PAD.encode(digest(&SHA256, &snapshot.encode()?)),
        issued,
        expires,
    );
    serde_json::to_vec(&tuple).map_err(|_| RoomError::Invalid)
}

pub(super) fn verify_state(
    view: &mut RoomView,
    snapshot: Snapshot,
    signed: &Signed,
    key: &[u8; 32],
    now: u64,
) -> Result<(), RoomError> {
    let payload = open(STATE_DOMAIN, signed, key, 1024).ok_or(RoomError::Access)?;
    let (_, _, _, _, _, _, _, issued, expires): StateTuple =
        canonical(&payload).ok_or(RoomError::Access)?;
    if state_payload(&snapshot, issued, expires)? != payload {
        return Err(RoomError::Access);
    }
    view.install_verified(snapshot, issued, expires, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_state_binds_snapshot_and_freshness_to_the_invited_authority() {
        let key = AuthorityKey::generate().unwrap();
        let signed = key.seal(b"state", b"pinned-room");
        assert_eq!(
            open(b"state", &signed, &key.public(), 64).unwrap(),
            b"pinned-room"
        );
        assert!(open(b"lease", &signed, &key.public(), 64).is_none());
        assert!(
            open(
                b"state",
                &signed,
                &AuthorityKey::generate().unwrap().public(),
                64
            )
            .is_none()
        );
        let mut tampered = signed;
        tampered.payload = URL_SAFE_NO_PAD.encode(b"another-room");
        assert!(open(b"state", &tampered, &key.public(), 64).is_none());
    }
}
