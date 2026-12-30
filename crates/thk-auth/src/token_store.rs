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

    fn save_single_secret(key: &str, value: &str, label: &str) -> ThkResult<()> {
        match Self::entry_for_key(key) {
            Ok(entry) => match entry.set_secret(value.as_bytes()) {
                Ok(()) => {
                    let _ = thk_core::delete_sandboxed_secret(key);
                    Ok(())
                }
                Err(err) if Self::can_fallback_to_sandboxed_store(&err) => {
                    tracing::warn!(
                        %err,
                        key,
                        "OS Keyring unavailable or credential oversized; storing token in user-private credential file"
                    );
                    let _ = entry.delete_credential();
                    thk_core::store_sandboxed_secret(key, value)
                }
                Err(err) => Err(ThkError::Auth(format!(
                    "Failed saving {label} to OS Keyring: {err}"
                ))),
            },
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
                    match String::from_utf8(bytes) {
                        Ok(secret) => return Ok(Some(secret)),
                        Err(_) => {
                            if let Ok(legacy_pw) = entry.get_password() {
                                return Ok(Some(legacy_pw));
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
        let _ = thk_core::delete_sandboxed_secret(key);
        match Self::entry_for_key(key) {
            Ok(entry) => match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) if cfg!(target_os = "linux") => Ok(()),
                Err(e) => Err(ThkError::Auth(format!(
                    "Failed deleting credentials from OS Keyring: {e}"
                ))),
            },
            Err(_) if cfg!(target_os = "linux") => Ok(()),
            Err(e) => Err(e),
        }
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
