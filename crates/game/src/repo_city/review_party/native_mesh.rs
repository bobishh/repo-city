//! Native adapter for the browser-compatible MetaMesh RPC lane at the pinned SDK revision.
use super::{
    room_authority::{Signed, verify_state},
    room_invite::{Invitation, WEB_ORIGIN, valid_relay},
    room_protocol::*,
    room_rpc::{Command, Gateway, Packet, pack, unpack},
    room_state::{Change, Event, RoomView, Snapshot},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl,
    endpoint::{Connection, presets},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const ALPN: &[u8] = b"match/sync/0";
const MAX_REPLY: usize = CONTROL_BYTES + HEADER_BYTES;
const DEADLINE: Duration = Duration::from_secs(8);

#[derive(Deserialize)]
struct Config {
    endpoint: EndpointId,
    relay: RelayUrl,
    #[serde(flatten)]
    scope: Scope,
    key: String,
}

#[derive(Deserialize)]
struct Session {
    member: MemberKey,
    ticket: String,
    lease: Signed,
}

pub(super) struct Client {
    runtime: tokio::runtime::Runtime,
    endpoint: Endpoint,
    link: Link,
    config: Config,
    session: Session,
    view: RoomView,
    snapshot: Option<Snapshot>,
    next_proof: u64,
    sequence: u64,
    signal_cursor: u64,
    members: BTreeMap<String, MemberKey>,
    local_member: Value,
    room: Value,
}

#[derive(Clone)]
enum Link {
    Host {
        gateway: Arc<Mutex<Gateway>>,
        endpoint: String,
    },
    Peer(Connection),
}

pub(super) fn host(comparison: Value) -> Result<(Value, Client), String> {
    let relay = std::env::var("REPO_CITY_MESH_RELAY").ok();
    host_at(comparison, relay.as_deref())
}

fn host_at(comparison: Value, relay: Option<&str>) -> Result<(Value, Client), String> {
    let (runtime, endpoint) = open_endpoint(relay)?;
    let relay = runtime.block_on(async {
        tokio::time::timeout(DEADLINE, endpoint.online())
            .await
            .map_err(|_| "Could not reach a MetaMesh relay.")?;
        endpoint
            .addr()
            .relay_urls()
            .next()
            .cloned()
            .ok_or("MetaMesh relay is unavailable.")
    })?;
    let endpoint_id = endpoint.id().to_string();
    let (gateway, admission) =
        Gateway::host(&endpoint_id, comparison, now_ms()).map_err(|error| format!("{error:?}"))?;
    let gateway = Arc::new(Mutex::new(gateway));
    let config = Config {
        scope: serde_json::from_value(admission["scope"].clone()).map_err(string)?,
        key: admission["key"]
            .as_str()
            .ok_or("Missing room host key.")?
            .into(),
        endpoint: endpoint.id(),
        relay,
    };
    runtime.spawn(serve(endpoint.clone(), gateway.clone()));
    let link = Link::Host {
        gateway,
        endpoint: endpoint_id,
    };
    Client::entered(
        runtime,
        endpoint,
        link,
        config,
        admission["session"].clone(),
    )
}

pub(super) fn join(link: &str) -> Result<(Value, Client), String> {
    let invite = Invitation::from_link(link)?;
    let (runtime, endpoint) = open_endpoint(Some(&invite.relay))?;
    let config = Config {
        scope: invite.scope,
        key: invite.key,
        endpoint: invite.endpoint.parse().map_err(string)?,
        relay: invite.relay.parse().map_err(string)?,
    };
    let link = dial(&runtime, &endpoint, &config)?;
    let admission = call(
        &runtime,
        &link,
        &config,
        None,
        Command::Admit {
            invite: invite.invite,
        },
    )
    .map_err(|error| {
        if error == "Access" {
            "Invitation is unavailable.".into()
        } else {
            error
        }
    })?;
    Client::entered(runtime, endpoint, link, config, admission)
}

fn open_endpoint(relay: Option<&str>) -> Result<(tokio::runtime::Runtime, Endpoint), String> {
    let relay_mode = match relay {
        Some(url) if valid_relay(url) => {
            RelayMode::custom([url.parse::<RelayUrl>().map_err(string)?])
        }
        Some(_) => return Err("Invalid MetaMesh relay URL.".into()),
        None => RelayMode::Default,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(string)?;
    let endpoint = runtime
        .block_on(
            Endpoint::builder(presets::Minimal)
                .alpns(vec![ALPN.to_vec()])
                .relay_mode(relay_mode)
                .bind(),
        )
        .map_err(string)?;
    Ok((runtime, endpoint))
}

async fn serve(endpoint: Endpoint, gateway: Arc<Mutex<Gateway>>) {
    let slots = Arc::new(tokio::sync::Semaphore::new(64));
    while let Some(incoming) = endpoint.accept().await {
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            incoming.refuse();
            continue;
        };
        let gateway = gateway.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let Ok(Ok(connection)) = tokio::time::timeout(DEADLINE, incoming).await else {
                return;
            };
            let peer = connection.remote_id().to_string();
            while let Ok(Ok((mut send, mut receive))) =
                tokio::time::timeout(DEADLINE, connection.accept_bi()).await
            {
                let request = tokio::time::timeout(DEADLINE, receive.read_to_end(MAX_REPLY)).await;
                let Ok(Ok(request)) = request else { break };
                let response = match gateway.lock() {
                    Ok(mut room) => room.exchange(&peer, &request, now_ms()),
                    Err(_) => break,
                };
                if !matches!(
                    tokio::time::timeout(DEADLINE, send.write_all(&response)).await,
                    Ok(Ok(()))
                ) {
                    break;
                }
                let _ = send.finish();
            }
        });
    }
}

fn dial(
    runtime: &tokio::runtime::Runtime,
    endpoint: &Endpoint,
    config: &Config,
) -> Result<Link, String> {
    let address = EndpointAddr::new(config.endpoint).with_relay_url(config.relay.clone());
    runtime.block_on(async {
        tokio::time::timeout(DEADLINE, endpoint.connect(address, ALPN))
            .await
            .map_err(string)?
            .map(Link::Peer)
            .map_err(string)
    })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn string(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn call(
    runtime: &tokio::runtime::Runtime,
    link: &Link,
    config: &Config,
    ticket: Option<&str>,
    command: Command,
) -> Result<Value, String> {
    let kind = command.kind();
    let bytes = pack(
        kind,
        Packet {
            room: config.scope.room.clone(),
            ticket: ticket.map(str::to_owned),
            command,
        },
    )
    .map_err(|error| format!("Invalid room request: {error:?}"))?;
    let response = match link {
        Link::Host { gateway, endpoint } => gateway
            .lock()
            .map_err(|_| "Room is unavailable.")?
            .exchange(endpoint, &bytes, now_ms()),
        Link::Peer(link) => runtime.block_on(async {
            tokio::time::timeout(DEADLINE, async {
                let (mut send, mut receive) = link.open_bi().await.map_err(string)?;
                send.write_all(&bytes).await.map_err(string)?;
                send.finish().map_err(string)?;
                receive.read_to_end(MAX_REPLY).await.map_err(string)
            })
            .await
            .map_err(|_| "MetaMesh room request timed out.".to_owned())?
        })?,
    };
    let (reply_kind, bytes) = unpack(&response).map_err(|_| "Invalid MetaMesh room response.")?;
    let value: Value = serde_json::from_slice(bytes).map_err(string)?;
    if let Some(error) = value["error"].as_str() {
        return Err(error.into());
    }
    if reply_kind != kind {
        return Err("Unexpected MetaMesh room response.".into());
    }
    Ok(value)
}

impl Client {
    fn call(&self, command: Command) -> Result<Value, String> {
        call(
            &self.runtime,
            &self.link,
            &self.config,
            Some(&self.session.ticket),
            command,
        )
    }

    fn entered(
        runtime: tokio::runtime::Runtime,
        endpoint: Endpoint,
        link: Link,
        config: Config,
        admission: Value,
    ) -> Result<(Value, Self), String> {
        let session: Session = serde_json::from_value(admission.clone()).map_err(string)?;
        let room = admission["room"].clone();
        let local_member =
            json!({"id":session.member.account,"login": label(&session.member.account)});
        let view = RoomView::new(config.scope.clone(), session.member.clone());
        let mut client = Self {
            runtime,
            endpoint,
            link,
            config,
            session,
            view,
            room,
            local_member,
            snapshot: None,
            next_proof: 0,
            sequence: 0,
            signal_cursor: 0,
            members: BTreeMap::new(),
        };
        let mut initial = client.poll(0)?;
        initial["member"] = client.local_member.clone();
        Ok((initial, client))
    }

    pub(super) fn renew(&mut self) -> Result<Value, String> {
        self.session.lease =
            serde_json::from_value(self.call(Command::Renew)?["lease"].clone()).map_err(string)?;
        self.next_proof = 0;
        Ok(json!({"member": self.local_member}))
    }

    pub(super) fn invite(&self) -> Result<Value, String> {
        let value = self.call(Command::Invite)?;
        let invitation = Invitation {
            version: 1,
            scope: self.config.scope.clone(),
            endpoint: self.config.endpoint.to_string(),
            relay: self.config.relay.to_string(),
            key: self.config.key.clone(),
            invite: value["invite"]
                .as_str()
                .ok_or("Room invitation is unavailable.")?
                .into(),
        };
        Ok(json!({"invite_url": invitation.to_link(WEB_ORIGIN)?}))
    }

    pub(super) fn revoke(&self, link: &str) -> Result<Value, String> {
        let invite = Invitation::from_link(link)?;
        if invite.scope != self.config.scope {
            return Err("Invitation is for another room.".into());
        }
        self.call(Command::RevokeInvite { id: invite.invite })
    }

    fn refresh(&mut self) -> Result<(), String> {
        let manifest = self.call(Command::State)?;
        let size = manifest["bytes"]
            .as_u64()
            .and_then(|size| usize::try_from(size).ok())
            .filter(|size| *size > 0 && *size <= SNAPSHOT_BYTES)
            .ok_or("Invalid room snapshot size.")?;
        let count = size.div_ceil(20 * 1024);
        let cursor = manifest["cursor"]
            .as_u64()
            .ok_or("Invalid room snapshot cursor.")?;
        if manifest["chunks"].as_u64() != Some(count as u64) {
            return Err("Invalid room snapshot chunk count.".into());
        }
        let mut bytes = Vec::with_capacity(size);
        for chunk in 0..count {
            let value = self.call(Command::ReadSnapshot { cursor, chunk })?;
            let encoded = value["data"]
                .as_str()
                .filter(|value| value.len() <= 28 * 1024)
                .ok_or("Invalid room snapshot chunk.")?;
            let decoded = URL_SAFE_NO_PAD.decode(encoded).map_err(string)?;
            if decoded.len() != (size - bytes.len()).min(20 * 1024) {
                return Err("Invalid room snapshot chunk size.".into());
            }
            bytes.extend_from_slice(&decoded);
        }
        let snapshot = Snapshot::decode(&bytes).map_err(|_| "Invalid room snapshot.")?;
        let signed: Signed = serde_json::from_value(manifest["proof"].clone()).map_err(string)?;
        let key = URL_SAFE_NO_PAD
            .decode(&self.config.key)
            .map_err(string)?
            .try_into()
            .map_err(|_| "Invalid room authority key.")?;
        verify_state(&mut self.view, snapshot.clone(), &signed, &key, now_ms())
            .map_err(|_| "The signed room state could not be verified.")?;
        self.next_proof = now_ms() + 5_000;
        self.snapshot = Some(snapshot);
        Ok(())
    }

    fn batch(&mut self, after: u64) -> Result<Value, String> {
        let mut events = Vec::new();
        if now_ms() >= self.next_proof {
            self.refresh()?;
        }
        let last = self.snapshot.as_ref().map_or(0, |snapshot| snapshot.cursor);
        let response = self.call(Command::Sync {
            after: after.min(last),
        })?;
        if response["snapshot_cursor"].is_u64()
            || response["events"].as_array().is_some_and(|events| {
                events
                    .iter()
                    .any(|event| event["cursor"].as_u64().is_some_and(|cursor| cursor > last))
            })
        {
            self.refresh()?;
        }
        let snapshot = self.snapshot.as_ref().ok_or("Room state is unavailable.")?;
        self.members = snapshot
            .members
            .iter()
            .map(|member| (member.key.account.clone(), member.key.clone()))
            .collect();
        let members: Vec<_> = snapshot
            .members
            .iter()
            .filter(|member| member.connected)
            .map(|row| {
                let login = if row.key == self.session.member {
                    self.local_member["login"].clone()
                } else {
                    json!(label(&row.key.account))
                };
                json!({"id":row.key.account,"generation":row.key.generation,"login":login,"focus":row.focus,"voice":row.voice})
            })
            .collect();
        events.extend(
            snapshot
                .chat
                .iter()
                .chain(&snapshot.cues)
                .chain(snapshot.sketch.as_ref())
                .filter(|event| event.cursor > after)
                .filter_map(shared),
        );
        let poses = self.call(Command::TakePoses)?;
        for packet in poses["poses"].as_array().into_iter().flatten() {
            let from: MemberKey = serde_json::from_value(packet["from"].clone()).map_err(string)?;
            if self.members.get(&from.account) == Some(&from) {
                events.push(
                    json!({"type":"pose","from":from.account,"generation":from.generation,"pose_seq":packet["pose"]["sequence"],
                    "position":packet["pose"]["position"],"forward":packet["pose"]["forward"]}),
                );
            }
        }
        if snapshot
            .members
            .iter()
            .any(|member| member.key == self.session.member && member.voice.enabled)
        {
            let signals = self.call(Command::Signals {
                after: self.signal_cursor,
            })?;
            for item in signals["signals"].as_array().into_iter().flatten() {
                self.signal_cursor = item["sequence"].as_u64().unwrap_or(self.signal_cursor);
                let from: MemberKey =
                    serde_json::from_value(item["from"].clone()).map_err(string)?;
                if self.members.get(&from.account) == Some(&from) {
                    events
                        .push(json!({"type":"signal","from":from.account,"signal":item["signal"]}));
                }
            }
        }
        Ok(
            json!({"room":self.room,"members":members,"events":events,"cursor":snapshot.cursor,"collaboration":snapshot.collaboration}),
        )
    }

    pub(super) fn poll(&mut self, after: u64) -> Result<Value, String> {
        match self.batch(after) {
            Ok(value) => Ok(value),
            Err(error) if error == "Stale" => {
                self.next_proof = 0;
                self.batch(after)
            }
            Err(error) if matches!(error.as_str(), "Access" | "Membership" | "Closed") => {
                Err("Room membership ended.".into())
            }
            Err(_) => {
                self.view.suspend();
                let link = match &self.link {
                    Link::Host { .. } => self.link.clone(),
                    Link::Peer(_) => dial(&self.runtime, &self.endpoint, &self.config)?,
                };
                let command = Command::Resume {
                    lease: self.session.lease.clone(),
                };
                self.session = serde_json::from_value(call(
                    &self.runtime,
                    &link,
                    &self.config,
                    None,
                    command,
                )?)
                .map_err(string)?;
                self.link = link;
                self.signal_cursor = 0;
                self.next_proof = 0;
                let mut value = self.batch(after)?;
                value["reconnected"] = json!(true);
                Ok(value)
            }
        }
    }

    pub(super) fn send(&mut self, event: Value) -> Result<Value, String> {
        let event_type = event["type"].as_str().unwrap_or_default();
        let command = match event_type {
            "pose" => Command::Pose { pose: serde_json::from_value(json!({"sequence":event["seq"],"position":event["position"],"forward":event["forward"]})).map_err(string)? },
            "signal" => {
                let key = event["to"].as_str().and_then(|id| self.members.get(id)).ok_or("Voice recipient is unavailable.")?;
                Command::Signal { to: key.clone(), signal: event["signal"].clone() }
            }
            "remove" => Command::Remove { account: event["member_id"].as_str().ok_or("Missing account to remove.")?.into() },
            "close" => Command::Close,
            "leave" => Command::Leave,
            "focus" | "cue" | "voice" | "chat" | "sketch" | "start_collaboration" | "publish_change" | "accept_changes" => {
                let control = match event_type {
                    "focus" | "cue" => json!({"type":event_type,"anchor":event[event_type]}),
                    "voice" => { let mut state = event.clone(); state.as_object_mut().unwrap().remove("type"); json!({"type":"voice","state":state}) }
                    _ => event.clone(),
                };
                self.sequence += 1;
                Command::Submit { sequence: self.sequence, control: serde_json::from_value(control).map_err(string)? }
            }
            _ => return Err("Unknown MetaMesh room event.".into()),
        };
        self.call(command)
    }
}

fn shared(event: &Event) -> Option<Value> {
    let Change::Shared { from, control } = &event.change else {
        return None;
    };
    let mut value = serde_json::to_value(control).ok()?;
    if control.validate() && value["type"] == "cue" {
        value["cue"] = value.as_object_mut()?.remove("anchor")?;
    }
    value["from"] = json!(from.account);
    value["seq"] = json!(event.cursor);
    Some(value)
}

fn label(id: &str) -> String {
    if id == "1" {
        "Host".into()
    } else {
        format!("Participant {id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "started by the mixed-client Playwright room test"]
    fn native_browser_room_fixture() {
        use std::{io::Write, time::Instant};

        let (_, mut client) = if let Ok(invitation) = std::env::var("REPO_CITY_TEST_BROWSER_INVITE")
        {
            join(&invitation).unwrap()
        } else {
            let relay = std::env::var("REPO_CITY_MESH_RELAY").unwrap();
            let room = host_at(Value::Null, Some(&relay)).unwrap();
            let invitation = room.1.invite().unwrap();
            println!("{}", invitation["invite_url"].as_str().unwrap());
            std::io::stdout().flush().unwrap();
            room
        };
        let started = Instant::now();
        let mut cursor = 0;
        while started.elapsed() < Duration::from_secs(30) {
            let batch = client.poll(cursor).unwrap();
            cursor = batch["cursor"].as_u64().unwrap();
            if batch["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event["text"] == "Hello from the browser")
            {
                client
                    .send(
                        json!({"type":"chat","id":"native-reply","text":"Hello from the desktop"}),
                    )
                    .unwrap();
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).unwrap();
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("native client did not receive the browser's room message");
    }

    #[test]
    #[ignore = "requires an isolated MetaMesh relay URL in REPO_CITY_MESH_RELAY"]
    fn native_host_shares_invite_and_guest_can_exchange_events() {
        let relay = std::env::var("REPO_CITY_MESH_RELAY").unwrap();
        let (_, mut host) = host_at(Value::Null, Some(&relay)).unwrap();
        let invitation = host.invite().unwrap();
        let link = invitation["invite_url"].as_str().unwrap();
        let (guest_state, mut guest) = join(link).unwrap();
        assert_eq!(
            join(link).err().as_deref(),
            Some("Invitation is unavailable.")
        );
        host.send(json!({"type":"chat","id":"desktop","text":"Native room control"}))
            .unwrap();
        let batch = guest.poll(0).unwrap();
        assert!(
            batch["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| event["text"] == "Native room control")
        );
        host.send(json!({"type":"remove","member_id":guest_state["member"]["id"]}))
            .unwrap();
        assert!(guest.poll(0).unwrap_err().contains("membership ended"));
    }
}
