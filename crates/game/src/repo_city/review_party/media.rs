//! Native room media. Room-authorized SDP/ICE travels through the room adapter.
//! Audio capture opens only after Enable; push-to-talk gates every outgoing frame.
use super::super::agent_engine::{audio, opus_codec, room_audio::RoomAudio};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use webrtc::{
    api::{
        APIBuilder,
        interceptor_registry::register_default_interceptors,
        media_engine::{MIME_TYPE_OPUS, MediaEngine},
    },
    ice_transport::{ice_candidate::RTCIceCandidateInit, ice_server::RTCIceServer},
    interceptor::registry::Registry,
    media::Sample,
    peer_connection::{
        RTCPeerConnection, configuration::RTCConfiguration,
        peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription,
    },
    rtp_transceiver::rtp_codec::{RTCRtpCodecCapability, RTCRtpCodecParameters, RTPCodecType},
    track::track_local::{TrackLocal, track_local_static_sample::TrackLocalStaticSample},
};

const AGENT_TRACK: &str = "repo-city-agent-voice";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Microphone,
    Agent,
}

type RemoteFrame = (String, Source, Vec<i16>);

pub(super) enum Command {
    Enable { id: String, ice: Vec<Value> },
    Members(Vec<Value>),
    Signal { from: String, signal: Value },
    Talk(bool),
    Mute { peer: String, muted: bool },
    AgentVolume { peer: String, percent: u8 },
    Agent(Option<Arc<RoomAudio>>),
    Stop,
}
pub(super) enum Event {
    Send(Value),
    Ready,
    Error(String),
}
pub(super) struct Client {
    send: mpsc::SyncSender<Command>,
    receive: Mutex<mpsc::Receiver<Event>>,
    active: Arc<AtomicBool>,
    talking: Arc<AtomicBool>,
}
impl Client {
    pub fn start() -> Result<Self, String> {
        let (send, receive) = mpsc::sync_channel(64);
        let (events, output) = mpsc::sync_channel(128);
        let active = Arc::new(AtomicBool::new(true));
        let talking = Arc::new(AtomicBool::new(false));
        let alive = active.clone();
        let held = talking.clone();
        std::thread::Builder::new()
            .name("review-party-media".into())
            .spawn(move || {
                if let Err(error) = run(receive, events.clone(), alive, held) {
                    let _ = events.try_send(Event::Error(error));
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            send,
            receive: Mutex::new(output),
            active,
            talking,
        })
    }
    pub fn command(&self, command: Command) {
        if let Command::Talk(held) = command {
            self.talking.store(held, Ordering::Release);
        } else {
            let _ = self.send.try_send(command);
        }
    }
    pub fn events(&self) -> Vec<Event> {
        self.receive
            .lock()
            .map(|receiver| receiver.try_iter().take(128).collect())
            .unwrap_or_default()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.talking.store(false, Ordering::Release);
        self.active.store(false, Ordering::Release);
        let _ = self.send.try_send(Command::Stop);
    }
}

struct Peer {
    connection: Arc<RTCPeerConnection>,
    track: Arc<TrackLocalStaticSample>,
    agent_track: Arc<TrackLocalStaticSample>,
    pending: Vec<RTCIceCandidateInit>,
}
impl Peer {
    async fn new(
        id: &str,
        ice: Vec<RTCIceServer>,
        events: mpsc::SyncSender<Event>,
        samples: mpsc::SyncSender<RemoteFrame>,
    ) -> Result<Self, String> {
        let mut engine = MediaEngine::default();
        let capability = RTCRtpCodecCapability {
            mime_type: MIME_TYPE_OPUS.into(),
            clock_rate: 48_000,
            channels: 2,
            sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
            ..Default::default()
        };
        engine
            .register_codec(
                RTCRtpCodecParameters {
                    capability: capability.clone(),
                    payload_type: 111,
                    ..Default::default()
                },
                RTPCodecType::Audio,
            )
            .map_err(|error| error.to_string())?;
        let registry = register_default_interceptors(Registry::new(), &mut engine)
            .map_err(|error| error.to_string())?;
        let api = APIBuilder::new()
            .with_media_engine(engine)
            .with_interceptor_registry(registry)
            .build();
        let connection = Arc::new(
            api.new_peer_connection(RTCConfiguration {
                ice_servers: ice,
                ..Default::default()
            })
            .await
            .map_err(|error| error.to_string())?,
        );
        let recipient = id.to_owned();
        let health_events = events.clone();
        connection.on_peer_connection_state_change(Box::new(move |state| {
            let events = health_events.clone();
            Box::pin(async move {
                if state == RTCPeerConnectionState::Failed {
                    let _ = events.try_send(Event::Error("Peer voice connection failed. Check TURN configuration and enable voice again.".into()));
                }
            })
        }));
        connection.on_ice_candidate(Box::new(move |candidate| {
            let events = events.clone(); let recipient = recipient.clone();
            Box::pin(async move {
                let candidate = candidate.and_then(|candidate| candidate.to_json().ok()).and_then(|value| serde_json::to_value(value).ok());
                let _ = events.try_send(Event::Send(json!({"type":"signal","to":recipient,"signal":{"type":"ice","candidate":candidate}})));
            })
        }));
        let sender = id.to_owned();
        connection.on_track(Box::new(move |track, _, _| {
            let samples = samples.clone();
            let sender = sender.clone();
            Box::pin(async move {
                if !track
                    .codec()
                    .capability
                    .mime_type
                    .eq_ignore_ascii_case(MIME_TYPE_OPUS)
                {
                    return;
                }
                let Ok(mut playout) = opus_codec::Playout::new() else {
                    return;
                };
                let source = if track.id() == AGENT_TRACK || track.stream_id() == AGENT_TRACK {
                    Source::Agent
                } else {
                    Source::Microphone
                };
                loop {
                    match tokio::time::timeout(Duration::from_millis(10), track.read_rtp()).await {
                        Ok(Ok((packet, _))) => playout.push(
                            packet.header.sequence_number,
                            packet.payload.to_vec(),
                            std::time::Instant::now(),
                        ),
                        Ok(Err(_)) => break,
                        Err(_) => {}
                    }
                    for pcm in playout.drain(std::time::Instant::now()) {
                        let _ = samples.try_send((sender.clone(), source, pcm));
                    }
                }
            })
        }));
        let track = Arc::new(TrackLocalStaticSample::new(
            capability.clone(),
            "microphone".into(),
            "vibe-city-party".into(),
        ));
        let rtp = connection
            .add_track(track.clone() as Arc<dyn TrackLocal + Send + Sync>)
            .await
            .map_err(|error| error.to_string())?;
        tokio::spawn(async move { while rtp.read_rtcp().await.is_ok() {} });
        let agent_track = Arc::new(TrackLocalStaticSample::new(
            capability,
            AGENT_TRACK.into(),
            AGENT_TRACK.into(),
        ));
        let rtp = connection
            .add_track(agent_track.clone() as Arc<dyn TrackLocal + Send + Sync>)
            .await
            .map_err(|error| error.to_string())?;
        tokio::spawn(async move { while rtp.read_rtcp().await.is_ok() {} });
        Ok(Self {
            connection,
            track,
            agent_track,
            pending: vec![],
        })
    }
    async fn offer(&self) -> Result<Value, String> {
        offer(&self.connection).await
    }

    async fn signal(&mut self, value: Value) -> Result<Option<Value>, String> {
        signal(&self.connection, &mut self.pending, value).await
    }
}

pub(super) async fn offer(connection: &RTCPeerConnection) -> Result<Value, String> {
    let offer = connection
        .create_offer(None)
        .await
        .map_err(|error| error.to_string())?;
    connection
        .set_local_description(offer.clone())
        .await
        .map_err(|error| error.to_string())?;
    Ok(json!({"type":"offer","sdp":offer.sdp}))
}
pub(super) async fn signal(
    connection: &RTCPeerConnection,
    pending: &mut Vec<RTCIceCandidateInit>,
    value: Value,
) -> Result<Option<Value>, String> {
    match value["type"].as_str() {
        Some("ice") => {
            if value["candidate"].is_null() {
                return Ok(None);
            }
            let candidate: RTCIceCandidateInit = serde_json::from_value(value["candidate"].clone())
                .map_err(|error| error.to_string())?;
            if connection.remote_description().await.is_some() {
                connection
                    .add_ice_candidate(candidate)
                    .await
                    .map_err(|error| error.to_string())?;
            } else if pending.len() < 64 {
                pending.push(candidate);
            }
            Ok(None)
        }
        Some(kind @ ("offer" | "answer")) => {
            let sdp = value["sdp"]
                .as_str()
                .ok_or("Invalid peer session description.")?
                .to_owned();
            let description = if kind == "offer" {
                RTCSessionDescription::offer(sdp)
            } else {
                RTCSessionDescription::answer(sdp)
            }
            .map_err(|error| error.to_string())?;
            connection
                .set_remote_description(description)
                .await
                .map_err(|error| error.to_string())?;
            for candidate in pending.drain(..) {
                connection
                    .add_ice_candidate(candidate)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            if kind == "offer" {
                let answer = connection
                    .create_answer(None)
                    .await
                    .map_err(|error| error.to_string())?;
                connection
                    .set_local_description(answer.clone())
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(Some(json!({"type":"answer","sdp":answer.sdp})))
            } else {
                Ok(None)
            }
        }
        _ => Err("Unsupported room media signal.".into()),
    }
}

pub(super) fn ice_servers(values: Vec<Value>) -> Vec<RTCIceServer> {
    values
        .into_iter()
        .filter_map(|value| {
            let urls = if let Some(url) = value["urls"].as_str() {
                vec![url.to_owned()]
            } else {
                value["urls"]
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            };
            Some(RTCIceServer {
                urls,
                username: value["username"].as_str().unwrap_or("").into(),
                credential: value["credential"].as_str().unwrap_or("").into(),
            })
        })
        .collect()
}

fn run(
    commands: mpsc::Receiver<Command>,
    events: mpsc::SyncSender<Event>,
    active: Arc<AtomicBool>,
    talking: Arc<AtomicBool>,
) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let (samples, incoming) = mpsc::sync_channel(128);
    let mut id = String::new();
    let mut ice = vec![];
    let mut peers: HashMap<String, Peer> = HashMap::new();
    let mut muted = HashSet::new();
    let mut allowed = HashSet::new();
    let mut agent_volume = HashMap::<String, u8>::new();
    let mut consenting = HashSet::new();
    let mut agent_sharing = HashSet::new();
    let mut room_audio: Option<Arc<RoomAudio>> = None;
    let mut playback: HashMap<(String, Source), std::collections::VecDeque<Vec<i16>>> =
        HashMap::new();
    let mut next_playback = std::time::Instant::now();
    let gate = Arc::new(AtomicBool::new(false));
    let mut opening = None::<audio::Opening>;
    let mut devices = None::<audio::Devices>;
    let mut encoder = opus_codec::Encoder::new()?;
    let mut agent_encoder = opus_codec::Encoder::new()?;
    while active.load(Ordering::Acquire) {
        match commands.recv_timeout(Duration::from_millis(5)) {
            Err(mpsc::RecvTimeoutError::Disconnected) | Ok(Command::Stop) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(Command::Enable {
                id: local,
                ice: servers,
            }) => {
                id = local;
                ice = ice_servers(servers);
                opening = Some(audio::Opening::start(gate.clone()));
            }
            Ok(Command::Talk(held)) => talking.store(held, Ordering::Release),
            Ok(Command::Mute { peer, muted: value }) => {
                if value {
                    muted.insert(peer);
                } else {
                    muted.remove(&peer);
                }
            }
            Ok(Command::AgentVolume { peer, percent }) => {
                agent_volume.insert(peer, percent.min(100));
            }
            Ok(Command::Agent(audio)) => {
                if let Some(old) = &room_audio {
                    old.set_room_playback(None);
                }
                room_audio = audio;
                if let Some(audio) = &room_audio {
                    audio.set_room_playback(Some(gate.clone()));
                }
            }
            Ok(Command::Members(members)) => {
                allowed = members
                    .iter()
                    .filter(|member| member["voice"]["enabled"] == true)
                    .filter_map(|member| member["id"].as_str())
                    .filter(|peer| *peer != id)
                    .map(str::to_owned)
                    .collect();
                let consenting_now = voice_members(&members, "share_with_agents");
                if !consenting.is_subset(&consenting_now)
                    && let Some(audio) = &room_audio
                {
                    audio.clear_room_input();
                }
                consenting = consenting_now;
                agent_sharing = voice_members(&members, "agent_output");
                let removed = peers
                    .keys()
                    .filter(|peer| !allowed.contains(*peer))
                    .cloned()
                    .collect::<Vec<_>>();
                for peer in removed {
                    if let Some(peer) = peers.remove(&peer) {
                        let _ = runtime.block_on(peer.connection.close());
                    }
                }
                for peer in &allowed {
                    if peers.contains_key(peer) || devices.is_none() || id.as_str() > peer.as_str()
                    {
                        continue;
                    }
                    let connection = runtime.block_on(Peer::new(
                        peer,
                        ice.clone(),
                        events.clone(),
                        samples.clone(),
                    ))?;
                    let offer = runtime.block_on(connection.offer())?;
                    let _ = events.try_send(Event::Send(
                        json!({"type":"signal","to":peer,"signal":offer}),
                    ));
                    peers.insert(peer.clone(), connection);
                }
            }
            Ok(Command::Signal { from, signal }) => {
                if !allowed.contains(&from) || devices.is_none() {
                    continue;
                }
                if !peers.contains_key(&from) {
                    let connection = runtime.block_on(Peer::new(
                        &from,
                        ice.clone(),
                        events.clone(),
                        samples.clone(),
                    ))?;
                    peers.insert(from.clone(), connection);
                }
                if let Some(peer) = peers.get_mut(&from) {
                    if let Some(answer) = runtime.block_on(peer.signal(signal))? {
                        let _ = events.try_send(Event::Send(
                            json!({"type":"signal","to":from,"signal":answer}),
                        ));
                    }
                }
            }
        }
        if let Some(result) = opening.as_mut().and_then(audio::Opening::poll) {
            opening = None;
            devices = Some(result?);
            let _ = events.try_send(Event::Ready);
        }
        if let Some(devices) = devices.as_mut() {
            if !devices.healthy() {
                return Err("Room audio device stopped. Disable and enable voice to retry.".into());
            }
            while let Some(frame) = devices.capture() {
                if !talking.load(Ordering::Acquire) || !active.load(Ordering::Acquire) {
                    continue;
                }
                if room_audio
                    .as_ref()
                    .is_none_or(|audio| !audio.agent_playing.load(Ordering::Acquire))
                {
                    send_audio(
                        &runtime,
                        &mut encoder,
                        &frame,
                        peers.values().map(|peer| &peer.track),
                    )?;
                }
            }
            for (peer, source, pcm) in incoming.try_iter().take(128) {
                if allowed.contains(&peer)
                    && (source == Source::Microphone || agent_sharing.contains(&peer))
                {
                    let frames = playback.entry((peer, source)).or_default();
                    if frames.len() >= 5 {
                        frames.pop_front();
                    }
                    frames.push_back(pcm);
                }
            }
            playback.retain(|(peer, source), _| {
                allowed.contains(peer)
                    && (*source == Source::Microphone || agent_sharing.contains(peer))
            });
            if std::time::Instant::now() >= next_playback {
                next_playback = std::time::Instant::now() + Duration::from_millis(20);
                if let Some(audio) = &room_audio
                    && let Some(frame) = audio.agent_frame()
                {
                    send_audio(
                        &runtime,
                        &mut agent_encoder,
                        &frame,
                        peers.values().map(|peer| &peer.agent_track),
                    )?;
                }
                let mut speakers = Mix::default();
                let mut agent = Mix::default();
                for ((peer, source), queue) in &mut playback {
                    let Some(frame) = queue.pop_front() else {
                        continue;
                    };
                    match source {
                        Source::Microphone => {
                            if consenting.contains(peer) {
                                agent.add(&frame, 100);
                            }
                            if !muted.contains(peer) {
                                speakers.add(&frame, 100);
                            }
                        }
                        Source::Agent => {
                            speakers.add(&frame, *agent_volume.get(peer).unwrap_or(&100))
                        }
                    }
                }
                if let Some(frame) = speakers.finish() {
                    devices.append(&frame);
                }
                if let (Some(audio), Some(frame)) = (&room_audio, agent.finish()) {
                    audio.publish_room(frame);
                }
            }
        }
    }
    talking.store(false, Ordering::Release);
    gate.store(true, Ordering::Release);
    if let Some(audio) = room_audio {
        audio.set_room_playback(None);
    }
    for peer in peers.into_values() {
        let _ = runtime.block_on(peer.connection.close());
    }
    Ok(())
}

fn voice_members(members: &[Value], property: &str) -> HashSet<String> {
    members
        .iter()
        .filter(|member| member["voice"][property] == true)
        .filter_map(|member| member["id"].as_str().map(str::to_owned))
        .collect()
}

fn send_audio<'a>(
    runtime: &tokio::runtime::Runtime,
    encoder: &mut opus_codec::Encoder,
    pcm: &[i16],
    tracks: impl Iterator<Item = &'a Arc<TrackLocalStaticSample>>,
) -> Result<(), String> {
    let sample = Sample {
        data: encoder.encode(pcm)?.into(),
        duration: Duration::from_millis(20),
        ..Default::default()
    };
    runtime.block_on(async {
        for track in tracks {
            track
                .write_sample(&sample)
                .await
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    })
}

#[derive(Default)]
struct Mix {
    sum: Vec<i32>,
    sources: i32,
}

impl Mix {
    fn add(&mut self, pcm: &[i16], volume: u8) {
        if volume == 0 {
            return;
        }
        self.sum.resize(opus_codec::FRAME_SAMPLES, 0);
        self.sources += 1;
        for (sum, sample) in self.sum.iter_mut().zip(pcm) {
            *sum += i32::from(*sample) * i32::from(volume) / 100;
        }
    }

    fn finish(self) -> Option<Vec<i16>> {
        (self.sources > 0).then(|| {
            self.sum
                .into_iter()
                .map(|sample| (sample / self.sources) as i16)
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn releasing_push_to_talk_is_immediate_even_when_signaling_queue_is_full() {
        let (send, _commands) = mpsc::sync_channel(1);
        assert!(send.send(Command::Stop).is_ok());
        let (_events, receive) = mpsc::sync_channel(1);
        let active = Arc::new(AtomicBool::new(true));
        let talking = Arc::new(AtomicBool::new(true));
        let client = Client {
            send,
            receive: Mutex::new(receive),
            active: active.clone(),
            talking: talking.clone(),
        };
        client.command(Command::Talk(false));
        assert!(!talking.load(Ordering::Acquire));
        client.command(Command::Talk(true));
        drop(client);
        assert!(!talking.load(Ordering::Acquire));
        assert!(!active.load(Ordering::Acquire));
    }
    #[test]
    fn ice_configuration_preserves_turn_credentials_and_normalizes_urls() {
        let servers = ice_servers(vec![
            json!({"urls":"turn:relay.test:3478","username":"lease-user","credential":"lease-secret"}),
            json!({"urls":["stun:stun.test"]}),
        ]);
        assert_eq!(servers[0].urls, vec!["turn:relay.test:3478"]);
        assert_eq!(servers[0].username, "lease-user");
        assert_eq!(servers[0].credential, "lease-secret");
        assert_eq!(servers[1].urls, vec!["stun:stun.test"]);
    }
}
