use crate::yggdrasil::normalize_skin_png_bytes_for_minecraft;
use reqwest::multipart::{Form, Part};
use reqwest::StatusCode;
use std::time::Duration;
use thk_core::models::SkinVariant;
use thk_core::{ThkError, ThkResult};

pub const MINESKIN_V2_GENERATE_URL: &str = "https://api.mineskin.org/v2/generate";
const MINESKIN_TIMEOUT_SECS: u64 = 35;
const MOJANG_TEXTURE_HTTPS_PREFIX: &str = "https://textures.minecraft.net/texture/";
const MOJANG_TEXTURE_HTTP_PREFIX: &str = "http://textures.minecraft.net/texture/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MineSkinUploadResult {
    pub texture_url: String,
    pub variant: SkinVariant,
    pub skin_command: String,
}

fn mineskin_variant_arg(variant: SkinVariant) -> &'static str {
    match variant {
        SkinVariant::Slim => "slim",
        SkinVariant::Wide => "classic",
    }
}

pub fn format_skinsrestorer_command(texture_url: &str, variant: SkinVariant) -> String {
    format!(
        "/skin url \"{}\" {}",
        texture_url.trim(),
        mineskin_variant_arg(variant)
    )
}

pub async fn upload_skin_to_mineskin(
    png_bytes: &[u8],
    variant: SkinVariant,
) -> ThkResult<MineSkinUploadResult> {
    if png_bytes.is_empty() {
        return Err(ThkError::InvalidInput("Skin PNG payload is empty.".into()));
    }
    thk_core::downloader::ensure_rustls_crypto_provider();

    let raw = png_bytes.to_vec();
    let normalized_png =
        tokio::task::spawn_blocking(move || normalize_skin_png_bytes_for_minecraft(&raw))
            .await
            .map_err(|e| ThkError::Process(format!("Skin normalization task failed: {e}")))??;

    let client = thk_core::downloader::configure_reqwest_client_builder(
        reqwest::Client::builder()
            .timeout(Duration::from_secs(MINESKIN_TIMEOUT_SECS))
            .user_agent(format!(
                "TriHienKun-Laucher/{} (https://github.com/PhamTriHien/TriHienKun_Laucher)",
                env!("CARGO_PKG_VERSION")
            )),
    )
    .build()?;

    let variant_arg = mineskin_variant_arg(variant);
    let file_part = Part::bytes(normalized_png)
        .file_name("skin.png")
        .mime_str("image/png")?;
    let form = Form::new()
        .text("variant", variant_arg)
        .text("visibility", "unlisted")
        .part("file", file_part);

    let resp = client
        .post(MINESKIN_V2_GENERATE_URL)
        .header(reqwest::header::ACCEPT, "application/json")
        .multipart(form)
        .send()
        .await?;

    let status = resp.status();
    const MAX_MINESKIN_RESPONSE_BYTES: usize = 1024 * 1024;
    if let Some(len) = resp.content_length() {
        if len > MAX_MINESKIN_RESPONSE_BYTES as u64 {
            return Err(ThkError::Provider(
                "MineSkin response exceeded 1 MiB safety limit".into(),
            ));
        }
    }
    let mut raw = Vec::new();
    let mut resp = resp;
    while let Some(chunk) = resp.chunk().await? {
        if raw.len().saturating_add(chunk.len()) > MAX_MINESKIN_RESPONSE_BYTES {
            return Err(ThkError::Provider(
                "MineSkin response exceeded 1 MiB safety limit".into(),
            ));
        }
        raw.extend_from_slice(&chunk);
    }
    let body = String::from_utf8(raw)
        .map_err(|e| ThkError::Provider(format!("MineSkin response was invalid UTF-8: {e}")))?;
    parse_mineskin_v2_response(status, &body, variant)
}

pub(crate) fn parse_mineskin_v2_response(
    status: StatusCode,
    body: &str,
    variant: SkinVariant,
) -> ThkResult<MineSkinUploadResult> {
    let parsed_json: Option<serde_json::Value> = serde_json::from_str(body).ok();

    if status == StatusCode::TOO_MANY_REQUESTS {
        let detail = parsed_json
            .as_ref()
            .and_then(extract_mineskin_error_message)
            .unwrap_or_else(|| "Rate limit reached; please wait a few seconds and retry.".into());
        return Err(ThkError::Provider(format!("HTTP 429: {detail}")));
    }

    if !status.is_success() {
        let detail = parsed_json
            .as_ref()
            .and_then(extract_mineskin_error_message)
            .unwrap_or_else(|| truncate_body_excerpt(body));
        return Err(ThkError::Provider(format!(
            "HTTP {}: {detail}",
            status.as_u16()
        )));
    }

    let value = parsed_json.ok_or_else(|| {
        ThkError::Provider("Invalid JSON response received from skin service.".into())
    })?;

    if value.get("success").and_then(|v| v.as_bool()) == Some(false) {
        let detail = extract_mineskin_error_message(&value)
            .unwrap_or_else(|| "Skin generation request was rejected.".into());
        return Err(ThkError::Provider(detail));
    }

    let candidate_url = value
        .pointer("/skin/texture/url/skin")
        .and_then(|v| v.as_str())
        .or_else(|| value.pointer("/data/texture/url").and_then(|v| v.as_str()))
        .or_else(|| value.pointer("/url/skin").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            value
                .pointer("/skin/texture/hash/skin")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
                .map(|hash| format!("{MOJANG_TEXTURE_HTTPS_PREFIX}{hash}"))
        })
        .ok_or_else(|| {
            ThkError::Provider("Response did not include a signed Mojang texture URL.".into())
        })?;

    let normalized_url = normalize_mojang_texture_url(&candidate_url)?;
    let skin_command = format_skinsrestorer_command(&normalized_url, variant);

    Ok(MineSkinUploadResult {
        texture_url: normalized_url,
        variant,
        skin_command,
    })
}

fn normalize_mojang_texture_url(raw: &str) -> ThkResult<String> {
    let trimmed = raw.trim();
    let https_url = if let Some(rest) = trimmed.strip_prefix(MOJANG_TEXTURE_HTTP_PREFIX) {
        format!("{MOJANG_TEXTURE_HTTPS_PREFIX}{rest}")
    } else {
        trimmed.to_string()
    };

    let Some(hash_segment) = https_url.strip_prefix(MOJANG_TEXTURE_HTTPS_PREFIX) else {
        return Err(ThkError::Provider(
            "Returned texture URL is not hosted on textures.minecraft.net.".into(),
        ));
    };

    if hash_segment.is_empty()
        || !hash_segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ThkError::Provider(
            "Returned Mojang texture URL has an invalid texture identifier.".into(),
        ));
    }

    Ok(https_url)
}

fn extract_mineskin_error_message(value: &serde_json::Value) -> Option<String> {
    if let Some(arr) = value.get("errors").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(msg) = item
                .get("message")
                .or_else(|| item.get("msg"))
                .and_then(|m| m.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(msg.to_string());
            }
        }
    }
    for key in ["error", "message"] {
        if let Some(msg) = value
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(msg.to_string());
        }
    }
    None
}

fn truncate_body_excerpt(body: &str) -> String {
    let collapsed: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return "Empty error body".into();
    }
    if collapsed.chars().count() > 140 {
        let head: String = collapsed.chars().take(137).collect();
        format!("{head}...")
    } else {
        collapsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_live_mineskin_v2_nested_response_for_slim_and_wide() {
        let live_body = r#"{
            "success": true,
            "skin": {
                "uuid": "37528cc3ef9648a58510b0518c0580bb",
                "shortId": "618e1cc9",
                "visibility": "unlisted",
                "variant": "slim",
                "texture": {
                    "data": { "value": "eyJ0aW1lc3RhbXAiOjF9", "signature": "abc" },
                    "hash": {
                        "skin": "fc29577effb6bd6b457ec3f13ed0d149b899597570dc83d605d54e4e1e0fd06b",
                        "cape": null
                    },
                    "url": {
                        "skin": "https://textures.minecraft.net/texture/fc29577effb6bd6b457ec3f13ed0d149b899597570dc83d605d54e4e1e0fd06b"
                    }
                }
            }
        }"#;

        let slim = parse_mineskin_v2_response(StatusCode::OK, live_body, SkinVariant::Slim)
            .expect("slim response should parse");
        assert_eq!(
            slim.texture_url,
            "https://textures.minecraft.net/texture/fc29577effb6bd6b457ec3f13ed0d149b899597570dc83d605d54e4e1e0fd06b"
        );
        assert_eq!(slim.variant, SkinVariant::Slim);
        assert_eq!(
            slim.skin_command,
            "/skin url \"https://textures.minecraft.net/texture/fc29577effb6bd6b457ec3f13ed0d149b899597570dc83d605d54e4e1e0fd06b\" slim"
        );

        let wide = parse_mineskin_v2_response(StatusCode::OK, live_body, SkinVariant::Wide)
            .expect("wide response should parse");
        assert_eq!(
            wide.skin_command,
            "/skin url \"https://textures.minecraft.net/texture/fc29577effb6bd6b457ec3f13ed0d149b899597570dc83d605d54e4e1e0fd06b\" classic"
        );
    }

    #[test]
    fn upgrades_http_url_and_supports_hash_fallback() {
        let http_body = r#"{
            "success": true,
            "data": {
                "texture": {
                    "url": "http://textures.minecraft.net/texture/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                }
            }
        }"#;
        let parsed = parse_mineskin_v2_response(StatusCode::OK, http_body, SkinVariant::Slim)
            .expect("http fallback should upgrade to https");
        assert_eq!(
            parsed.texture_url,
            "https://textures.minecraft.net/texture/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        );

        let hash_only_body = r#"{
            "success": true,
            "skin": {
                "texture": {
                    "hash": {
                        "skin": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
                    }
                }
            }
        }"#;
        let from_hash =
            parse_mineskin_v2_response(StatusCode::OK, hash_only_body, SkinVariant::Wide)
                .expect("hash fallback should build mojang texture url");
        assert_eq!(
            from_hash.skin_command,
            "/skin url \"https://textures.minecraft.net/texture/abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789\" classic"
        );
    }

    #[test]
    fn handles_rate_limit_errors_and_rejects_non_mojang_urls() {
        let rate_body = r#"{
            "success": false,
            "errors": [{ "code": "rate_limit", "message": "Too many requests, wait 3s" }]
        }"#;
        let err_429 =
            parse_mineskin_v2_response(StatusCode::TOO_MANY_REQUESTS, rate_body, SkinVariant::Slim)
                .unwrap_err()
                .to_string();
        assert!(err_429.contains("429"));
        assert!(err_429.contains("Too many requests"));

        let rejected_body = r#"{
            "success": false,
            "errors": [{ "message": "Invalid image dimensions" }]
        }"#;
        let err_reject =
            parse_mineskin_v2_response(StatusCode::OK, rejected_body, SkinVariant::Slim)
                .unwrap_err()
                .to_string();
        assert!(err_reject.contains("Invalid image dimensions"));

        let rogue_url_body = r#"{
            "success": true,
            "skin": { "texture": { "url": { "skin": "https://evil.example.com/texture/abc" } } }
        }"#;
        assert!(
            parse_mineskin_v2_response(StatusCode::OK, rogue_url_body, SkinVariant::Slim).is_err()
        );
    }
}
