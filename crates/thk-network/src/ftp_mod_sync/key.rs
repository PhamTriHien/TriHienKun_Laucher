use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use iroh::EndpointAddr;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::SocketAddr;
use thk_core::{ThkError, ThkResult};

pub const MOD_SYNC_KEY_PREFIX: &str = "thkftp1_";
pub const MOD_SYNC_KEY_VERSION: u8 = 1;
const MAX_ENCODED_SYNC_KEY_BYTES: usize = 32 * 1024;
const MAX_DECOMPRESSED_SYNC_KEY_BYTES: u64 = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModSyncTransportKind {
    DirectLan,
    InternetP2p,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModSyncKeyPayload {
    pub v: u8,
    pub sync_id: String,
    pub label: String,
    pub game_version: String,
    pub loader: String,
    pub loader_version: Option<String>,
    pub p2p_addr: Option<EndpointAddr>,
    pub lan_addrs: Vec<String>,
    pub username: String,
    pub token: String,
}

pub fn generate_auth_token() -> String {
    let mut raw = [0u8; 24];
    rand::rng().fill_bytes(&mut raw);
    URL_SAFE_NO_PAD.encode(raw)
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn validate_payload(payload: &ModSyncKeyPayload) -> ThkResult<()> {
    if payload.v != MOD_SYNC_KEY_VERSION {
        return Err(ThkError::InvalidInput(format!(
            "Unsupported mod sync key version: v{}",
            payload.v
        )));
    }
    if payload.sync_id.trim().is_empty()
        || payload.sync_id.chars().any(char::is_control)
        || payload.username.trim().is_empty()
        || payload.username.chars().any(char::is_control)
        || payload.token.trim().is_empty()
        || payload.token.chars().any(char::is_control)
    {
        return Err(ThkError::InvalidInput(
            "Invalid credentials in mod sync key.".into(),
        ));
    }
    for addr_str in &payload.lan_addrs {
        addr_str.trim().parse::<SocketAddr>().map_err(|_| {
            ThkError::InvalidInput(format!("Invalid LAN address in mod sync key: {addr_str}"))
        })?;
    }
    if payload.p2p_addr.is_none() && payload.lan_addrs.is_empty() {
        return Err(ThkError::InvalidInput(
            "Mod sync key has no reachable network address.".into(),
        ));
    }
    Ok(())
}

pub fn encode_mod_sync_key(payload: &ModSyncKeyPayload) -> ThkResult<String> {
    validate_payload(payload)?;
    let json = serde_json::to_vec(payload)
        .map_err(|e| ThkError::InvalidInput(format!("Failed to serialize mod sync key: {e}")))?;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(&json)
        .map_err(|e| ThkError::InvalidInput(format!("Failed to compress mod sync key: {e}")))?;
    let compressed = encoder
        .finish()
        .map_err(|e| ThkError::InvalidInput(format!("Failed to finalize mod sync key: {e}")))?;
    Ok(format!(
        "{MOD_SYNC_KEY_PREFIX}{}",
        URL_SAFE_NO_PAD.encode(&compressed)
    ))
}

pub fn decode_mod_sync_key(raw: &str) -> ThkResult<ModSyncKeyPayload> {
    let mut trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed = trimmed[1..trimmed.len() - 1].trim();
    }
    if trimmed.is_empty() {
        return Err(ThkError::InvalidInput("Sync key cannot be empty.".into()));
    }
    let encoded = trimmed.strip_prefix(MOD_SYNC_KEY_PREFIX).ok_or_else(|| {
        ThkError::InvalidInput("Invalid mod sync key format (expected thkftp1_...).".into())
    })?;
    if encoded.len() > MAX_ENCODED_SYNC_KEY_BYTES {
        return Err(ThkError::InvalidInput(
            "Mod sync key exceeds maximum allowed encoded length.".into(),
        ));
    }
    let compressed = URL_SAFE_NO_PAD
        .decode(encoded)
        .or_else(|_| URL_SAFE.decode(encoded))
        .map_err(|e| ThkError::InvalidInput(format!("Invalid mod sync key encoding: {e}")))?;
    let mut decoder =
        ZlibDecoder::new(compressed.as_slice()).take(MAX_DECOMPRESSED_SYNC_KEY_BYTES + 1);
    let mut json_bytes = Vec::new();
    decoder
        .read_to_end(&mut json_bytes)
        .map_err(|e| ThkError::InvalidInput(format!("Failed to decompress mod sync key: {e}")))?;
    if json_bytes.len() as u64 > MAX_DECOMPRESSED_SYNC_KEY_BYTES {
        return Err(ThkError::InvalidInput(
            "Mod sync key exceeds maximum allowed size.".into(),
        ));
    }
    let payload: ModSyncKeyPayload = serde_json::from_slice(&json_bytes)
        .map_err(|e| ThkError::InvalidInput(format!("Corrupted mod sync key payload: {e}")))?;
    validate_payload(&payload)?;
    Ok(payload)
}
