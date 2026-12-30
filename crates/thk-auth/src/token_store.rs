#[cfg(not(target_os = "android"))]
use keyring::Entry;
use serde::{Deserialize, Serialize};
use thk_core::ThkResult;
#[cfg(not(target_os = "android"))]
use thk_core::{ThkError, APP_ID};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredAuthTokens {
    pub mc_access_token: String,
    pub ms_refresh_token: Option<String>,
}

pub struct TokenStore;

#[cfg(not(target_os = "android"))]
impl TokenStore {
    fn legacy_key(account_id: &str) -> String {
        format!("account:{account_id}")
    }

    fn mc_key(account_id: &str) -> String {
        format!("account:{account_id}:mc")
    }

    fn ms_key(account_id: &str) -> String {
        format!("account:{account_id}:ms")
    }

    fn entry_for_key(key: &str) -> ThkResult<Entry> {
        Entry::new(APP_ID, key)
            .map_err(|e| ThkError::Auth(format!("Keyring initialization failed: {e}")))
    }

    fn can_fallback_to_sandboxed_store(err: &keyring::Error) -> bool {
        cfg!(target_os = "linux") || matches!(err, keyring::Error::TooLong(_, _))
    }

    const CHUNKED_HEADER_PREFIX: &'static str = "thk-chunked-v1:";
    const CHUNK_BYTE_LIMIT: usize = 2048;

    fn chunk_key(key: &str, idx: usize) -> String {
        format!("{key}:part:{idx}")
    }

    fn parse_chunk_count(raw: &[u8]) -> Option<usize> {
        let text = std::str::from_utf8(raw).ok()?;
        let count_str = text.strip_prefix(Self::CHUNKED_HEADER_PREFIX)?;
        let count = count_str.parse::<usize>().ok()?;
        (1..=64).contains(&count).then_some(count)
    }

    fn read_existing_chunk_count(entry: &Entry) -> Option<usize> {
        let bytes = entry.get_secret().ok()?;
        Self::parse_chunk_count(&bytes)
    }

    fn delete_chunk_entries(key: &str, count: usize) -> ThkResult<()> {
        for idx in 0..count {
            if let Ok(part_entry) = Self::entry_for_key(&Self::chunk_key(key, idx)) {
                match part_entry.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => {}
                    Err(_) if cfg!(target_os = "linux") => {}
                    Err(e) => {
                        return Err(ThkError::Auth(format!(
                            "Failed deleting credential chunk from OS Keyring: {e}"
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    fn save_chunked_secret(key: &str, entry: &Entry, value: &str, label: &str) -> ThkResult<()> {
        let old_count = Self::read_existing_chunk_count(entry).unwrap_or(0);
        let bytes = value.as_bytes();
        let chunks: Vec<&[u8]> = bytes.chunks(Self::CHUNK_BYTE_LIMIT).collect();
        if chunks.is_empty() || chunks.len() > 64 {
            return Err(ThkError::Auth(format!(
                "{label} exceeds supported keyring chunk capacity"
            )));
        }
        for (idx, chunk) in chunks.iter().enumerate() {
            let part_entry = Self::entry_for_key(&Self::chunk_key(key, idx))?;
            part_entry.set_secret(chunk).map_err(|err| {
                ThkError::Auth(format!("Failed saving {label} chunk to OS Keyring: {err}"))
            })?;
        }
        let header = format!("{}{}", Self::CHUNKED_HEADER_PREFIX, chunks.len());
        entry.set_secret(header.as_bytes()).map_err(|err| {
            ThkError::Auth(format!("Failed saving {label} header to OS Keyring: {err}"))
        })?;
        if old_count > chunks.len() {
            for idx in chunks.len()..old_count {
                if let Ok(part_entry) = Self::entry_for_key(&Self::chunk_key(key, idx)) {
                    let _ = part_entry.delete_credential();
                }
            }
        }
        let _ = thk_core::delete_sandboxed_secret(key);
        Ok(())
    }

    fn load_chunked_secret(key: &str, count: usize, label: &str) -> ThkResult<Option<String>> {
        let mut combined = Vec::with_capacity(count * Self::CHUNK_BYTE_LIMIT);
        for idx in 0..count {
            let part_entry = Self::entry_for_key(&Self::chunk_key(key, idx))?;
            let bytes = match part_entry.get_secret() {
                Ok(b) => b,
                Err(keyring::Error::NoEntry) => return Ok(None),
                Err(err) => {
                    return Err(ThkError::Auth(format!(
                        "Failed reading {label} chunk from OS Keyring: {err}"
                    )));
                }
            };
            combined.extend_from_slice(&bytes);
        }
        String::from_utf8(combined)
            .map(Some)
            .map_err(|e| ThkError::Auth(format!("Corrupt UTF-8 {label} in OS Keyring: {e}")))
    }

    fn save_single_secret(key: &str, value: &str, label: &str) -> ThkResult<()> {
        match Self::entry_for_key(key) {
            Ok(entry) => {
                let prev_chunks = Self::read_existing_chunk_count(&entry).unwrap_or(0);
                if cfg!(windows) && value.len() > Self::CHUNK_BYTE_LIMIT {
                    return Self::save_chunked_secret(key, &entry, value, label);
                }
                match entry.set_secret(value.as_bytes()) {
                    Ok(()) => {
                        if prev_chunks > 0 {
                            let _ = Self::delete_chunk_entries(key, prev_chunks);
                        }
                        let _ = thk_core::delete_sandboxed_secret(key);
                        Ok(())
                    }
                    Err(keyring::Error::TooLong(_, _)) if cfg!(windows) => {
                        Self::save_chunked_secret(key, &entry, value, label)
                    }
                    Err(err) if Self::can_fallback_to_sandboxed_store(&err) => {
                        tracing::warn!(
                            %err,
                            key,
                            "OS Keyring unavailable or credential oversized; storing token in user-private credential file"
                        );
                        thk_core::store_sandboxed_secret(key, value)?;
                        let _ = entry.delete_credential();
                        Ok(())
                    }
                    Err(err) => Err(ThkError::Auth(format!(
                        "Failed saving {label} to OS Keyring: {err}"
                    ))),
                }
            }
            Err(err) if cfg!(target_os = "linux") => {
                tracing::warn!(
                    %err,
                    key,
                    "Linux Secret Service unavailable; storing token in 0600 credential file"
                );
                thk_core::store_sandboxed_secret(key, value)
            }
            Err(err) => Err(err),
        }
    }

    fn load_single_secret(key: &str, label: &str) -> ThkResult<Option<String>> {
        match Self::entry_for_key(key) {
            Ok(entry) => match entry.get_secret() {
                Ok(bytes) if !bytes.is_empty() && !bytes.contains(&0) => {
                    if let Some(count) = Self::parse_chunk_count(&bytes) {
                        if let Some(reconstructed) = Self::load_chunked_secret(key, count, label)? {
                            return Ok(Some(reconstructed));
                        }
                    } else {
                        match String::from_utf8(bytes) {
                            Ok(secret) => return Ok(Some(secret)),
                            Err(_) => {
                                if let Ok(legacy_pw) = entry.get_password() {
                                    return Ok(Some(legacy_pw));
                                }
                            }
                        }
                    }
                }
                Ok(_) => match entry.get_password() {
                    Ok(legacy_pw) if !legacy_pw.is_empty() => return Ok(Some(legacy_pw)),
                    Ok(_) | Err(keyring::Error::NoEntry) => {}
                    Err(err) => {
                        if let Ok(Some(fb)) = thk_core::load_sandboxed_secret(key) {
                            return Ok(Some(fb));
                        }
                        return Err(ThkError::Auth(format!(
                            "Failed reading {label} from OS Keyring: {err}"
                        )));
                    }
                },
                Err(keyring::Error::NoEntry) => {}
                Err(err) => {
                    if let Ok(legacy_pw) = entry.get_password() {
                        if !legacy_pw.is_empty() {
                            return Ok(Some(legacy_pw));
                        }
                    }
                    if cfg!(target_os = "linux") {
                        return thk_core::load_sandboxed_secret(key);
                    }
                    if let Ok(Some(fb)) = thk_core::load_sandboxed_secret(key) {
                        return Ok(Some(fb));
                    }
                    return Err(ThkError::Auth(format!(
                        "Failed reading {label} from OS Keyring: {err}"
                    )));
                }
            },
            Err(err) => {
                if cfg!(target_os = "linux") {
                    return thk_core::load_sandboxed_secret(key);
                }
                return Err(err);
            }
        }
        thk_core::load_sandboxed_secret(key)
    }

    fn delete_single_secret(key: &str) -> ThkResult<()> {
        let fb_res = thk_core::delete_sandboxed_secret(key);
        let keyring_res = match Self::entry_for_key(key) {
            Ok(entry) => {
                if let Some(count) = Self::read_existing_chunk_count(&entry) {
                    let _ = Self::delete_chunk_entries(key, count);
                }
                match entry.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                    Err(_) if cfg!(target_os = "linux") => Ok(()),
                    Err(e) => Err(ThkError::Auth(format!(
                        "Failed deleting credentials from OS Keyring: {e}"
                    ))),
                }
            }
            Err(_) if cfg!(target_os = "linux") => Ok(()),
            Err(e) => Err(e),
        };
        fb_res?;
        keyring_res
    }

    pub fn save_tokens(account_id: &str, tokens: &StoredAuthTokens) -> ThkResult<()> {
        let mc_key = Self::mc_key(account_id);
        Self::save_single_secret(&mc_key, &tokens.mc_access_token, "Minecraft access token")?;

        let ms_key = Self::ms_key(account_id);
        match &tokens.ms_refresh_token {
            Some(refresh) if !refresh.is_empty() => {
                Self::save_single_secret(&ms_key, refresh, "Microsoft refresh token")?;
            }
            _ => {
                Self::delete_single_secret(&ms_key)?;
            }
        }

        let _ = Self::delete_single_secret(&Self::legacy_key(account_id));
        Ok(())
    }

    pub fn load_tokens(account_id: &str) -> ThkResult<Option<StoredAuthTokens>> {
        let mc_key = Self::mc_key(account_id);
        if let Some(mc_access_token) = Self::load_single_secret(&mc_key, "Minecraft token")? {
            if !mc_access_token.is_empty() {
                let ms_key = Self::ms_key(account_id);
                let ms_refresh_token = Self::load_single_secret(&ms_key, "refresh token")?
                    .filter(|val| !val.is_empty());
                return Ok(Some(StoredAuthTokens {
                    mc_access_token,
                    ms_refresh_token,
                }));
            }
        }

        let legacy_key = Self::legacy_key(account_id);
        if let Some(raw) = Self::load_single_secret(&legacy_key, "legacy credentials")? {
            let parsed: StoredAuthTokens = serde_json::from_str(&raw)?;
            let _ = Self::save_tokens(account_id, &parsed);
            return Ok(Some(parsed));
        }
        Ok(None)
    }

    pub fn delete_tokens(account_id: &str) -> ThkResult<()> {
        for key in [
            Self::mc_key(account_id),
            Self::ms_key(account_id),
            Self::legacy_key(account_id),
        ] {
            Self::delete_single_secret(&key)?;
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
impl TokenStore {
    pub fn save_tokens(account_id: &str, tokens: &StoredAuthTokens) -> ThkResult<()> {
        thk_core::store_sandboxed_secret(
            &format!("account:{account_id}:mc"),
            &tokens.mc_access_token,
        )?;
        match &tokens.ms_refresh_token {
            Some(refresh) if !refresh.is_empty() => {
                thk_core::store_sandboxed_secret(&format!("account:{account_id}:ms"), refresh)?;
            }
            _ => {
                let _ = thk_core::delete_sandboxed_secret(&format!("account:{account_id}:ms"));
            }
        }
        Ok(())
    }

    pub fn load_tokens(account_id: &str) -> ThkResult<Option<StoredAuthTokens>> {
        let Some(mc_access_token) =
            thk_core::load_sandboxed_secret(&format!("account:{account_id}:mc"))?
        else {
            return Ok(None);
        };
        let ms_refresh_token =
            thk_core::load_sandboxed_secret(&format!("account:{account_id}:ms"))?
                .filter(|v| !v.is_empty());
        Ok(Some(StoredAuthTokens {
            mc_access_token,
            ms_refresh_token,
        }))
    }

    pub fn delete_tokens(account_id: &str) -> ThkResult<()> {
        thk_core::delete_sandboxed_secret(&format!("account:{account_id}:mc"))?;
        thk_core::delete_sandboxed_secret(&format!("account:{account_id}:ms"))?;
        Ok(())
    }
}
