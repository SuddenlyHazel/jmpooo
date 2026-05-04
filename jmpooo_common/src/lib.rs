use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const HOSTS_ALPN: &[u8] = b"jmpooo/hosts/1";
pub const MAX_HOST_MESSAGE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostRequest {
    ListConnectedHosts,
    Pong(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostResponse {
    ConnectedHosts(Vec<String>),
    Error(String),
    Ping(u64),
}

pub fn encode_host_request(request: &HostRequest) -> Result<Vec<u8>, String> {
    encode_message(request)
}

pub fn encode_host_response(response: &HostResponse) -> Result<Vec<u8>, String> {
    encode_message(response)
}

pub fn try_decode_host_request(buffer: &mut Vec<u8>) -> Result<Option<HostRequest>, String> {
    try_decode_message(buffer)
}

pub fn try_decode_host_response(buffer: &mut Vec<u8>) -> Result<Option<HostResponse>, String> {
    try_decode_message(buffer)
}

fn encode_message<T: Serialize>(message: &T) -> Result<Vec<u8>, String> {
    postcard::to_allocvec_cobs(message).map_err(|err| err.to_string())
}

fn try_decode_message<T: DeserializeOwned>(buffer: &mut Vec<u8>) -> Result<Option<T>, String> {
    let Some(end) = buffer.iter().position(|byte| *byte == 0) else {
        if buffer.len() > MAX_HOST_MESSAGE_BYTES {
            return Err(format!(
                "host protocol message exceeds {MAX_HOST_MESSAGE_BYTES} bytes"
            ));
        }
        return Ok(None);
    };

    if end + 1 > MAX_HOST_MESSAGE_BYTES {
        return Err(format!(
            "host protocol message exceeds {MAX_HOST_MESSAGE_BYTES} bytes"
        ));
    }

    let mut frame = buffer.drain(..=end).collect::<Vec<_>>();
    postcard::from_bytes_cobs(&mut frame)
        .map(Some)
        .map_err(|err| err.to_string())
}
