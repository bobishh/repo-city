use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    num::NonZeroU32,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use iroh::{EndpointAddr, EndpointId, RelayMode, RelayUrl};
use iroh_relay::server::{ClientRateLimit, RelayConfig, Server, ServerConfig};
use meta_mesh_native::{NativeBrowserConnection, NativeNode, NativeNodeOptions};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::{Mutex, mpsc},
    time::{sleep, timeout},
};

#[allow(dead_code)]
mod room_authority;
#[allow(dead_code)]
mod room_protocol;
#[allow(dead_code)]
mod room_rpc;
#[allow(dead_code)]
mod room_state;

use room_rpc::Gateway;

const LOOPBACK: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0));
const DEADLINE: Duration = Duration::from_secs(8);
const AUDIO_SAMPLES: usize = 960;
const AUDIO_FRAME_COUNT: usize = 100;
const LAB_READ_LIMIT: usize = 32 * 1024;

#[derive(Deserialize)]
struct Request {
    id: u64,
    #[serde(flatten)]
    command: Command,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Command {
    Start {
        name: String,
        relay: bool,
    },
    Dial {
        name: String,
        peer: EndpointId,
        ip: Option<SocketAddr>,
        link: String,
    },
    Exchange {
        link: String,
        data: String,
    },
    Close {
        link: String,
    },
    RelayStats,
    Rate {
        bytes_per_second: Option<NonZeroU32>,
    },
    StartRoom {
        host: String,
    },
    Audio,
}

struct Lab {
    relay: Server,
    relay_url: RelayUrl,
    nodes: HashMap<String, NativeNode>,
    links: HashMap<String, Arc<NativeBrowserConnection>>,
    room: Option<Arc<Mutex<Gateway>>>,
}

impl Lab {
    async fn start() -> Result<Self> {
        let mut config = ServerConfig::default();
        config.relay = Some(RelayConfig::new(LOOPBACK));
        let relay = Server::spawn(config)
            .await
            .context("bind loopback Iroh relay")?;
        let address = relay.http_addr().context("relay has no HTTP address")?;
        Ok(Self {
            relay,
            relay_url: format!("http://{address}").parse()?,
            nodes: HashMap::new(),
            links: HashMap::new(),
            room: None,
        })
    }

    async fn command(&mut self, command: Command) -> Result<Value> {
        match command {
            Command::StartRoom { host } => self.start_room(&host).await,
            Command::Start { name, relay } => {
                ensure!(!self.nodes.contains_key(&name), "duplicate native endpoint");
                let relay_mode = if relay {
                    RelayMode::custom([self.relay_url.clone()])
                } else {
                    RelayMode::Disabled
                };
                let node = NativeNode::start_with_options(NativeNodeOptions {
                    allow_any: true,
                    bind_addr: LOOPBACK,
                    relay_mode,
                    ..Default::default()
                })
                .await
                .map_err(|error| anyhow!(error.to_string()))?;
                if relay {
                    timeout(DEADLINE, async {
                        while node.addr().relay_urls().next().is_none() {
                            sleep(Duration::from_millis(25)).await;
                        }
                    })
                    .await
                    .context("native endpoint did not register with relay")?;
                }
                let inbox = node.rpc_inbox();
                tokio::spawn(async move {
                    while let Some(request) = inbox.receive().await {
                        if request.payload().len() <= LAB_READ_LIMIT {
                            let data = request.payload().to_vec();
                            let _ = request.respond(data);
                        }
                    }
                });
                let endpoint = node.endpoint_id();
                let ip = node
                    .addr()
                    .ip_addrs()
                    .find(|ip| ip.ip().is_loopback())
                    .copied();
                self.nodes.insert(name, node);
                Ok(json!({ "endpoint": endpoint.to_string(), "ip": ip }))
            }
            Command::Dial {
                name,
                peer,
                ip,
                link,
            } => {
                ensure!(!self.links.contains_key(&link), "duplicate native link");
                let target = EndpointAddr::new(peer);
                let target = match ip {
                    Some(ip) => {
                        ensure!(ip.ip().is_loopback(), "fixture permits only loopback IPs");
                        target.with_ip_addr(ip)
                    }
                    None => target.with_relay_url(self.relay_url.clone()),
                };
                let connection = self
                    .nodes
                    .get(&name)
                    .context("unknown native endpoint")?
                    .connect_browser(target, DEADLINE)
                    .await
                    .map_err(|error| anyhow!(error.to_string()))?;
                self.links.insert(link, Arc::new(connection));
                Ok(Value::Null)
            }
            Command::Close { link } => {
                self.links
                    .remove(&link)
                    .context("unknown native link")?
                    .close();
                Ok(Value::Null)
            }
            Command::RelayStats => {
                let metrics = &self.relay.metrics().server;
                Ok(json!({ "forwarded": metrics.bytes_sent.get(),
                    "rate_limited": metrics.bytes_rx_ratelimited_total.get() }))
            }
            Command::Rate { bytes_per_second } => {
                self.relay
                    .relay_service()
                    .context("relay service unavailable")?
                    .set_client_rate_limit(bytes_per_second.map(ClientRateLimit::new));
                Ok(Value::Null)
            }
            Command::Audio => Ok(json!(
                audio_packets()?
                    .iter()
                    .map(|packet| STANDARD.encode(packet))
                    .collect::<Vec<_>>()
            )),
            Command::Exchange { .. } => unreachable!("dispatched concurrently"),
        }
    }

    async fn start_room(&mut self, host: &str) -> Result<Value> {
        ensure!(self.room.is_none(), "room already started");
        let host_id = self.nodes.get(host).context("unknown host")?.endpoint_id();
        let endpoint = endpoint_hex(host_id);
        let node = NativeNode::start_with_options(NativeNodeOptions {
            accept_unlisted_browser_rpc: true,
            bind_addr: LOOPBACK,
            relay_mode: RelayMode::custom([self.relay_url.clone()]),
            ..Default::default()
        })
        .await
        .map_err(|error| anyhow!(error.to_string()))?;
        timeout(DEADLINE, async {
            while node.addr().relay_urls().next().is_none() {
                sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .context("room endpoint did not register with relay")?;
        let (gateway, admission) =
            Gateway::host(&endpoint, Value::Null, now_ms()).map_err(room_error)?;
        node.authorize_peer(host_id);
        let gateway = Arc::new(Mutex::new(gateway));
        let shared_room = gateway.clone();
        let inbox = node.rpc_inbox();
        tokio::spawn(async move {
            while let Some(request) = inbox.receive().await {
                let endpoint = endpoint_hex(request.remote_endpoint_id());
                let reply =
                    shared_room
                        .lock()
                        .await
                        .exchange(&endpoint, request.payload(), now_ms());
                let _ = request.respond(reply);
            }
        });
        let authority_endpoint = node.endpoint_id();
        self.nodes.insert("room-authority".into(), node);
        self.room = Some(gateway);
        Ok(
            json!({"endpoint": authority_endpoint, "key": admission["key"],
            "scope": admission["scope"], "host": admission["session"]}),
        )
    }
}

fn endpoint_hex(endpoint: EndpointId) -> String {
    endpoint
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_millis() as u64
}

fn room_error(error: room_state::RoomError) -> anyhow::Error {
    anyhow!("{error:?}")
}

fn audio_packets() -> Result<Vec<Vec<u8>>> {
    let mut encoder = opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip)?;
    encoder.set_bitrate(opus::Bitrate::Bits(24_000))?;
    (0..AUDIO_FRAME_COUNT)
        .map(|frame| {
            let pcm: Vec<_> = (0..AUDIO_SAMPLES)
                .map(|index| {
                    let seconds = (frame * AUDIO_SAMPLES + index) as f32 / 48_000.0;
                    (12_000.0 * (std::f32::consts::TAU * 220.0 * seconds).sin()) as i16
                })
                .collect();
            Ok(encoder.encode_vec(&pcm, 1_275)?)
        })
        .collect()
}

async fn exchange(connection: Option<Arc<NativeBrowserConnection>>, data: String) -> Result<Value> {
    let connection = connection.context("unknown native link")?;
    ensure!(
        data.len() <= LAB_READ_LIMIT.div_ceil(3) * 4,
        "lab payload too large"
    );
    let payload = STANDARD.decode(data)?;
    ensure!(payload.len() <= LAB_READ_LIMIT, "lab payload too large");
    let response = connection
        .exchange(&payload, DEADLINE)
        .await
        .map_err(|error| anyhow!(error.to_string()))?;
    Ok(json!(STANDARD.encode(response)))
}

fn send_reply(replies: &mpsc::UnboundedSender<Value>, id: u64, result: Result<Value>) {
    let message = match result {
        Ok(value) => json!({ "id": id, "value": value }),
        Err(error) => json!({ "id": id, "error": format!("{error:#}") }),
    };
    let _ = replies.send(message);
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut lab = Lab::start().await?;
    println!("{}", json!({ "relay": lab.relay_url.to_string() }));
    let (replies, mut receiver) = mpsc::unbounded_channel::<Value>();
    let output = tokio::spawn(async move {
        while let Some(reply) = receiver.recv().await {
            println!("{reply}");
        }
    });
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = input.next_line().await? {
        let Request { id, command } = serde_json::from_str(&line)?;
        match command {
            Command::Exchange { link, data } => {
                let connection = lab.links.get(&link).cloned();
                let replies = replies.clone();
                tokio::spawn(
                    async move { send_reply(&replies, id, exchange(connection, data).await) },
                );
            }
            command => send_reply(&replies, id, lab.command(command).await),
        }
    }
    drop(replies);
    output.await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_audio_decodes_into_twenty_millisecond_frames() -> Result<()> {
        let mut decoder = opus::Decoder::new(48_000, opus::Channels::Mono)?;
        let mut samples = [0; AUDIO_SAMPLES];
        let packets = audio_packets()?;
        assert_eq!(packets.len(), AUDIO_FRAME_COUNT);
        for packet in packets {
            assert_eq!(decoder.decode(&packet, &mut samples, false)?, AUDIO_SAMPLES);
        }
        assert!(samples.iter().any(|sample| *sample != 0));
        Ok(())
    }
}
