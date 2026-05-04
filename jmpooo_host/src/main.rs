use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use iroh::{SecretKey, endpoint::Connection};
use iroh_webrtc_transport::{NativeWebRtcIrohNode, WebRtcNodeConfig};
use jmpooo_common::{
    HOSTS_ALPN, HostRequest, HostResponse, encode_host_response, try_decode_host_request,
};
use tokio::sync::broadcast;
use tracing::{debug, error, info, warn};
use tracing_subscriber::EnvFilter;

type ConnectedHosts = Arc<Mutex<BTreeSet<String>>>;
type HostUpdates = broadcast::Sender<Vec<String>>;
const SECRET_PATH: &str = ".secret";
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(12);

struct PeerPresence {
    remote: String,
    connected_hosts: ConnectedHosts,
    host_updates: HostUpdates,
}

impl PeerPresence {
    fn new(remote: String, connected_hosts: ConnectedHosts, host_updates: HostUpdates) -> Self {
        let inserted = connected_hosts
            .lock()
            .expect("connected host set poisoned")
            .insert(remote.clone());
        info!(remote, inserted, "peer marked connected");
        publish_connected_hosts(&connected_hosts, &host_updates);

        Self {
            remote,
            connected_hosts,
            host_updates,
        }
    }
}

impl Drop for PeerPresence {
    fn drop(&mut self) {
        let removed = self
            .connected_hosts
            .lock()
            .expect("connected host set poisoned")
            .remove(&self.remote);
        info!(remote = %self.remote, removed, "peer marked disconnected");
        publish_connected_hosts(&self.connected_hosts, &self.host_updates);
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing();

    let secret_key = load_or_create_secret(SECRET_PATH)?;
    info!(secret_path = SECRET_PATH, "loaded host secret");
    let node = NativeWebRtcIrohNode::builder(WebRtcNodeConfig::default(), secret_key)
        .accept_facade(HOSTS_ALPN)
        .spawn()
        .await
        .context("failed to start native WebRTC host")?;
    let connected_hosts = ConnectedHosts::default();
    let (host_updates, _) = broadcast::channel(32);

    node.endpoint().online().await;
    info!(
        endpoint_id = %node.endpoint_id(),
        alpn = %String::from_utf8_lossy(HOSTS_ALPN),
        "native WebRTC host online"
    );
    info!(query = %format!("?host={}", node.endpoint_id()), "browser query");

    loop {
        let connection = node
            .accept(HOSTS_ALPN)
            .await
            .context("failed to accept host protocol connection")?;
        info!(remote = %connection.remote_id(), "accepted host protocol connection");
        let connected_hosts = connected_hosts.clone();
        let host_updates = host_updates.clone();
        tokio::spawn(async move {
            if let Err(error) = serve_connection(connection, connected_hosts, host_updates).await {
                error!(error = %format!("{error:#}"), "host protocol connection failed");
            }
        });
    }
}

async fn serve_connection(
    connection: Connection,
    connected_hosts: ConnectedHosts,
    host_updates: HostUpdates,
) -> Result<()> {
    let remote = connection.remote_id().to_string();
    let presence = PeerPresence::new(
        remote.clone(),
        connected_hosts.clone(),
        host_updates.clone(),
    );

    let (mut send, mut recv) = connection
        .accept_bi()
        .await
        .context("failed to accept host protocol stream")?;
    info!(remote, "accepted host protocol stream");
    let mut host_updates_rx = host_updates.subscribe();
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut heartbeat = tokio::time::interval(HEARTBEAT_INTERVAL);
    let mut heartbeat_nonce = 0_u64;
    let mut last_pong = Instant::now();

    send_connected_hosts(&mut send, &connected_hosts).await?;
    debug!(remote, "sent initial connected-hosts snapshot");

    loop {
        tokio::select! {
            read = recv.read(&mut chunk) => {
                let Some(read) = read.context("failed to read host protocol message")? else {
                    info!(remote, "host protocol receive stream reached EOF");
                    break;
                };
                debug!(remote, bytes = read, "read host protocol bytes");
                buffer.extend_from_slice(&chunk[..read]);

                while let Some(request) = try_decode_host_request(&mut buffer)
                    .map_err(|error| anyhow!(error))
                    .context("failed to decode host request")?
                {
                    match request {
                        HostRequest::ListConnectedHosts => {
                            info!(remote, "received list-connected-hosts request");
                            send_connected_hosts(&mut send, &connected_hosts).await?;
                        }
                        HostRequest::Pong(nonce) => {
                            if nonce == heartbeat_nonce {
                                last_pong = Instant::now();
                                debug!(remote, nonce, "received heartbeat pong");
                            } else {
                                warn!(
                                    remote,
                                    nonce,
                                    expected = heartbeat_nonce,
                                    "received stale heartbeat pong"
                                );
                            }
                        }
                    }
                }
            }
            update = host_updates_rx.recv() => {
                match update {
                    Ok(hosts) => {
                        debug!(remote, count = hosts.len(), "broadcasting connected-hosts snapshot to peer");
                        send_host_response(&mut send, HostResponse::ConnectedHosts(hosts)).await?;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        warn!(remote, "peer lagged host update broadcast; sending fresh snapshot");
                        send_connected_hosts(&mut send, &connected_hosts).await?;
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        warn!(remote, "host update broadcast channel closed");
                        break;
                    }
                }
            }
            _ = heartbeat.tick() => {
                if last_pong.elapsed() > HEARTBEAT_TIMEOUT {
                    warn!(
                        remote,
                        heartbeat_nonce,
                        elapsed_ms = last_pong.elapsed().as_millis(),
                        timeout_ms = HEARTBEAT_TIMEOUT.as_millis(),
                        "heartbeat timed out; dropping peer"
                    );
                    break;
                }
                heartbeat_nonce = heartbeat_nonce.wrapping_add(1);
                debug!(remote, nonce = heartbeat_nonce, "sending heartbeat ping");
                send_host_response(&mut send, HostResponse::Ping(heartbeat_nonce)).await?;
            }
        }
    }

    drop(presence);
    info!(remote, "peer presence cleared; starting connection cleanup");

    if !buffer.is_empty() {
        warn!(
            remote,
            buffered_bytes = buffer.len(),
            "stream closed with incomplete host protocol message"
        );
        let response = HostResponse::Error("incomplete host protocol request".into());
        if let Ok(encoded) = encode_host_response(&response) {
            let _ = send.write_all(&encoded).await;
        }
    }

    match send.finish() {
        Ok(()) => debug!(remote, "finished host protocol send stream"),
        Err(error) => warn!(remote, error = %error, "failed to finish host protocol send stream"),
    }

    match tokio::time::timeout(Duration::from_secs(1), send.stopped()).await {
        Ok(Ok(error_code)) => debug!(remote, ?error_code, "host protocol send stream stopped"),
        Ok(Err(error)) => {
            warn!(remote, error = %error, "host protocol send stream stopped with error")
        }
        Err(_) => warn!(
            remote,
            "timed out waiting for host protocol send stream to stop"
        ),
    }

    match tokio::time::timeout(Duration::from_secs(1), connection.closed()).await {
        Ok(error) => info!(remote, error = %error, "host protocol connection closed"),
        Err(_) => warn!(
            remote,
            "timed out waiting for host protocol connection to close"
        ),
    }
    Ok(())
}

fn connected_host_list(connected_hosts: &ConnectedHosts) -> Vec<String> {
    connected_hosts
        .lock()
        .expect("connected host set poisoned")
        .iter()
        .cloned()
        .collect()
}

fn publish_connected_hosts(connected_hosts: &ConnectedHosts, host_updates: &HostUpdates) {
    let hosts = connected_host_list(connected_hosts);
    let count = hosts.len();
    let subscribers = host_updates.receiver_count();
    match host_updates.send(hosts) {
        Ok(delivered) => debug!(
            count,
            subscribers, delivered, "published connected-hosts snapshot"
        ),
        Err(error) => {
            debug!(count, subscribers, error = %error, "connected-hosts snapshot had no receivers")
        }
    }
}

async fn send_connected_hosts(
    send: &mut iroh::endpoint::SendStream,
    connected_hosts: &ConnectedHosts,
) -> Result<()> {
    send_host_response(
        send,
        HostResponse::ConnectedHosts(connected_host_list(connected_hosts)),
    )
    .await
}

async fn send_host_response(
    send: &mut iroh::endpoint::SendStream,
    response: HostResponse,
) -> Result<()> {
    let response_kind = match &response {
        HostResponse::ConnectedHosts(hosts) => {
            debug!(count = hosts.len(), "encoding connected-hosts response");
            "connected_hosts"
        }
        HostResponse::Error(error) => {
            warn!(error, "encoding error response");
            "error"
        }
        HostResponse::Ping(nonce) => {
            debug!(nonce, "encoding heartbeat ping");
            "ping"
        }
    };
    let encoded = encode_host_response(&response)
        .map_err(|error| anyhow!(error))
        .context("failed to encode host response")?;
    send.write_all(&encoded)
        .await
        .with_context(|| format!("failed to send host {response_kind} response"))?;
    debug!(response_kind, bytes = encoded.len(), "sent host response");
    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new("jmpooo_host=debug,iroh_webrtc_transport=info,iroh=warn")
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .compact()
        .init();
}

fn load_or_create_secret(path: impl AsRef<Path>) -> Result<SecretKey> {
    let path = path.as_ref();
    if path.exists() {
        let secret = fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        return parse_secret(secret.trim())
            .with_context(|| format!("failed to parse {}", path.display()));
    }

    let secret_key = SecretKey::generate();
    fs::write(path, format!("{}\n", encode_hex(&secret_key.to_bytes())))
        .with_context(|| format!("failed to create {}", path.display()))?;
    Ok(secret_key)
}

fn parse_secret(secret: &str) -> Result<SecretKey> {
    let bytes = decode_hex_32(secret)?;
    Ok(SecretKey::from_bytes(&bytes))
}

fn encode_hex(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push(hex_digit(byte >> 4));
        out.push(hex_digit(byte & 0x0f));
    }
    out
}

fn decode_hex_32(value: &str) -> Result<[u8; 32]> {
    if value.len() != 64 {
        bail!(".secret must contain exactly 64 lowercase hex characters");
    }

    let mut out = [0_u8; 32];
    for (index, chunk) in value.as_bytes().chunks_exact(2).enumerate() {
        out[index] = (hex_value(chunk[0])? << 4) | hex_value(chunk[1])?;
    }
    Ok(out)
}

fn hex_digit(value: u8) -> char {
    match value {
        0..=9 => (b'0' + value) as char,
        10..=15 => (b'a' + value - 10) as char,
        _ => unreachable!("hex digit is always in range"),
    }
}

fn hex_value(value: u8) -> Result<u8> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),
        b'a'..=b'f' => Ok(value - b'a' + 10),
        _ => bail!(".secret contains a non-lowercase-hex character"),
    }
}
