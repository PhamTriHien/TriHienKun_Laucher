use super::*;
use crate::ftp_mod_sync::key::MOD_SYNC_KEY_PREFIX;
use crate::ftp_mod_sync::tunnel::start_ftp_tunnel_host;
use crate::virtual_port::generate_virtual_room_secret_key;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use iroh::{EndpointAddr, SecretKey};
use std::io::Write;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use thk_core::hash::{sha256_bytes, sha256_file};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn make_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("thk-ftpsync-{label}-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn key_roundtrip_validation_and_constant_time_token_check() {
    let secret = SecretKey::generate();
    let payload = ModSyncKeyPayload {
        v: MOD_SYNC_KEY_VERSION,
        sync_id: "sync-123".into(),
        label: "Create Survival".into(),
        game_version: "1.20.1".into(),
        loader: "forge".into(),
        loader_version: Some("47.3.0".into()),
        p2p_addr: Some(EndpointAddr::from(secret.public())),
        lan_addrs: vec!["192.168.1.15:25991".into()],
        username: "thk_sync".into(),
        token: generate_auth_token(),
    };
    let encoded = encode_mod_sync_key(&payload).unwrap();
    assert!(encoded.starts_with(MOD_SYNC_KEY_PREFIX));

    let decoded = decode_mod_sync_key(&format!("  \"{encoded}\"  ")).unwrap();
    assert_eq!(decoded, payload);

    assert!(decode_mod_sync_key("").is_err());
    assert!(decode_mod_sync_key("thk1_wrong_prefix").is_err());
    assert!(decode_mod_sync_key("thkftp1_!!!bad_base64!!!").is_err());

    let oversized_json = format!(
        r#"{{"v":1,"sync_id":"s","label":"{}","game_version":"1.20.1","loader":"fabric","loader_version":null,"p2p_addr":null,"lan_addrs":["127.0.0.1:2121"],"username":"u","token":"t"}}"#,
        "A".repeat(24 * 1024)
    );
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
    enc.write_all(oversized_json.as_bytes()).unwrap();
    let compressed = enc.finish().unwrap();
    let bomb_key = format!(
        "{MOD_SYNC_KEY_PREFIX}{}",
        base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            &compressed
        )
    );
    assert!(decode_mod_sync_key(&bomb_key).is_err());

    let huge_encoded = format!("{MOD_SYNC_KEY_PREFIX}{}", "A".repeat(33 * 1024));
    assert!(decode_mod_sync_key(&huge_encoded).is_err());

    assert_ne!(
        crate::ftp_mod_sync::client::staging_part_filename("mod-one.jar", "deadbeef0123456789"),
        crate::ftp_mod_sync::client::staging_part_filename("mod-two.jar", "deadbeef0123456789"),
    );

    assert!(constant_time_eq(b"secret-token-123", b"secret-token-123"));
    assert!(!constant_time_eq(b"secret-token-123", b"secret-token-124"));
    assert!(!constant_time_eq(b"short", b"longer-token"));
}

#[test]
fn manifest_index_caching_toggle_rename_mirror_and_traversal_defense() {
    let host_dir = make_temp_dir("manifest-host");
    let client_dir = make_temp_dir("manifest-client");

    let alpha_bytes = b"alpha-mod-jar-binary-content";
    let beta_bytes = b"beta-mod-jar-binary-content-longer";
    let gamma_bytes = b"gamma-mod-jar-binary-content";

    std::fs::write(host_dir.join("alpha.jar"), alpha_bytes).unwrap();
    std::fs::write(host_dir.join("beta.jar"), beta_bytes).unwrap();
    std::fs::write(host_dir.join("gamma.jar.disabled"), gamma_bytes).unwrap();
    std::fs::write(host_dir.join(".hidden.jar"), b"ignored").unwrap();
    std::fs::write(host_dir.join("readme.txt"), b"ignored").unwrap();

    let meta = ModSourceMeta {
        sync_id: "profile-1".into(),
        source_name: "Test Pack".into(),
        game_version: "1.21.1".into(),
        loader: "fabric".into(),
        loader_version: Some("0.16.0".into()),
    };

    let mut idx = ModDirectoryIndex::default();
    let (m1, changed1) = idx.refresh(&host_dir, &meta).unwrap();
    assert!(changed1);
    assert_eq!(m1.revision, 1);
    assert_eq!(m1.files.len(), 3);

    let (m2, changed2) = idx.refresh(&host_dir, &meta).unwrap();
    assert!(!changed2);
    assert_eq!(m2.revision, 1);

    std::fs::write(client_dir.join("alpha.jar"), alpha_bytes).unwrap();
    std::fs::write(client_dir.join("gamma.jar"), gamma_bytes).unwrap();
    std::fs::write(client_dir.join("extra-client.jar"), b"extra").unwrap();

    let plan = compute_sync_plan(&client_dir, &m2, true).unwrap();
    assert_eq!(plan.skipped_count, 1);
    assert_eq!(
        plan.to_rename,
        vec![("gamma.jar".to_string(), "gamma.jar.disabled".to_string())]
    );
    assert_eq!(plan.to_download.len(), 1);
    assert_eq!(plan.to_download[0].file_name, "beta.jar");
    assert_eq!(plan.to_delete, vec!["extra-client.jar".to_string()]);

    let mut bad_manifest = m2;
    bad_manifest.files[0].file_name = "../escape.jar".into();
    assert!(compute_sync_plan(&client_dir, &bad_manifest, false).is_err());

    let _ = std::fs::remove_dir_all(host_dir);
    let _ = std::fs::remove_dir_all(client_dir);
}

#[tokio::test]
async fn adaptive_controller_scales_up_down_and_respects_bandwidth_limiter() {
    assert_eq!(adaptive_chunk_size(100 * 1024), 32 * 1024);
    assert_eq!(adaptive_chunk_size(1024 * 1024), 64 * 1024);
    assert_eq!(adaptive_chunk_size(5 * 1024 * 1024), 128 * 1024);
    assert_eq!(adaptive_chunk_size(20 * 1024 * 1024), 256 * 1024);
    assert_eq!(adaptive_chunk_size(60 * 1024 * 1024), 512 * 1024);

    let (slow_conn, slow_read) = adaptive_timeouts(100 * 1024, 300);
    let (fast_conn, fast_read) = adaptive_timeouts(10 * 1024 * 1024, 15);
    assert!(slow_conn > fast_conn && slow_read > fast_read);

    let lan_ctrl = AdaptiveConcurrencyController::new(0, 12, 5, true, 10);
    assert_eq!(lan_ctrl.current_target(), 4);

    let wan_ctrl = AdaptiveConcurrencyController::new(0, 12, 180, false, 10);
    assert_eq!(wan_ctrl.current_target(), 2);

    let t0 = Instant::now();
    wan_ctrl.evaluate_with_bps(500_000, 10, t0);
    assert_eq!(wan_ctrl.current_target(), 3);
    wan_ctrl.evaluate_with_bps(650_000, 10, t0 + Duration::from_secs(3));
    assert_eq!(wan_ctrl.current_target(), 4);
    wan_ctrl.evaluate_with_bps(300_000, 10, t0 + Duration::from_secs(6));
    assert_eq!(wan_ctrl.current_target(), 3);
    wan_ctrl.evaluate_with_bps(900_000, 10, t0 + Duration::from_secs(8));
    assert_eq!(wan_ctrl.current_target(), 3);
    wan_ctrl.evaluate_with_bps(1_050_000, 10, t0 + Duration::from_secs(12));
    assert_eq!(wan_ctrl.current_target(), 4);

    wan_ctrl.report_stall();
    assert_eq!(wan_ctrl.current_target(), 3);

    let limiter = BandwidthLimiter::new(4096);
    let cancel = CancellationToken::new();
    limiter.acquire(2048, &cancel).await.unwrap();
    let cancel_token = CancellationToken::new();
    cancel_token.cancel();
    assert!(matches!(
        limiter.acquire(4096, &cancel_token).await,
        Err(ThkError::Cancelled)
    ));
}

#[tokio::test]
async fn direct_ftp_sync_end_to_end_incremental_toggle_resume_and_security() {
    let host_dir = make_temp_dir("direct-host");
    let client_dir = make_temp_dir("direct-client");

    let alpha = vec![0x41u8; 48 * 1024];
    let beta: Vec<u8> = (0..(180 * 1024)).map(|i| (i % 251) as u8).collect();
    let gamma = vec![0x67u8; 32 * 1024];

    std::fs::write(host_dir.join("alpha-1.0.jar"), &alpha).unwrap();
    std::fs::write(host_dir.join("beta-2.0.jar"), &beta).unwrap();
    std::fs::write(host_dir.join("gamma-3.0.jar.disabled"), &gamma).unwrap();

    let meta = ModSourceMeta {
        sync_id: "directsync123".into(),
        source_name: "Direct Pack".into(),
        game_version: "1.20.1".into(),
        loader: "forge".into(),
        loader_version: Some("47.3.0".into()),
    };
    let token = generate_auth_token();
    let cancel = CancellationToken::new();
    let server = EmbeddedModFtpServer::start(
        FtpServerConfig {
            mods_dir: host_dir.clone(),
            source_meta: meta.clone(),
            username: "thk_sync".into(),
            token: token.clone(),
            preferred_port: 0,
            upload_limiter: Arc::new(BandwidthLimiter::new(0)),
        },
        cancel.clone(),
        None,
    )
    .await
    .unwrap();

    let ctrl_addr = format!("127.0.0.1:{}", server.bound_port);

    // Raw FTP security audit: unauthenticated rejection, write command rejection, traversal rejection.
    {
        let raw_stream = TcpStream::connect(&ctrl_addr).await.unwrap();
        let (r, mut w) = raw_stream.into_split();
        let mut reader = BufReader::new(r);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("220"));

        w.write_all(b"RETR alpha-1.0.jar\r\n").await.unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("530"));

        w.write_all(b"USER thk_sync\r\n").await.unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("331"));

        w.write_all(format!("PASS {token}\r\n").as_bytes())
            .await
            .unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("230"));

        w.write_all(b"STOR hack.jar\r\n").await.unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("550"));

        w.write_all(b"DELE alpha-1.0.jar\r\n").await.unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("550"));

        w.write_all(b"RETR ../outside.txt\r\n").await.unwrap();
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("550"));

        w.write_all(b"QUIT\r\n").await.unwrap();
    }

    let key = encode_mod_sync_key(&ModSyncKeyPayload {
        v: MOD_SYNC_KEY_VERSION,
        sync_id: meta.sync_id.clone(),
        label: meta.source_name.clone(),
        game_version: meta.game_version.clone(),
        loader: meta.loader.clone(),
        loader_version: meta.loader_version.clone(),
        p2p_addr: None,
        lan_addrs: vec![ctrl_addr],
        username: "thk_sync".into(),
        token,
    })
    .unwrap();

    // Seed client with exact match alpha, toggle-renamed gamma, extra local file, and 50% partial beta.
    std::fs::write(client_dir.join("alpha-1.0.jar"), &alpha).unwrap();
    std::fs::write(client_dir.join("gamma-3.0.jar"), &gamma).unwrap();
    std::fs::write(client_dir.join("stale-mod.jar"), b"should-be-removed").unwrap();

    let beta_sha = sha256_bytes(&beta);
    let partial_dir = client_dir.join(".thk-ftpsync-directsync12");
    std::fs::create_dir_all(&partial_dir).unwrap();
    std::fs::write(
        partial_dir.join(crate::ftp_mod_sync::client::staging_part_filename(
            "beta-2.0.jar",
            &beta_sha,
        )),
        &beta[..90 * 1024],
    )
    .unwrap();

    let report = sync_mods_from_key(
        &client_dir,
        &key,
        ModSyncClientOptions {
            mirror_delete_extra: true,
            ..Default::default()
        },
        Some(cancel.clone()),
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(report.transport, ModSyncTransportKind::DirectLan);
    assert_eq!(report.skipped_files, 1);
    assert_eq!(report.renamed_files, 1);
    assert_eq!(report.downloaded_files, 1);
    assert_eq!(report.deleted_files, 1);

    assert_eq!(
        sha256_file(&client_dir.join("alpha-1.0.jar")).unwrap(),
        sha256_bytes(&alpha)
    );
    assert_eq!(
        sha256_file(&client_dir.join("beta-2.0.jar")).unwrap(),
        beta_sha
    );
    assert_eq!(
        sha256_file(&client_dir.join("gamma-3.0.jar.disabled")).unwrap(),
        sha256_bytes(&gamma)
    );
    assert!(!client_dir.join("gamma-3.0.jar").exists());
    assert!(!client_dir.join("stale-mod.jar").exists());
    assert!(!partial_dir.exists());

    // Second sync should be a zero-byte no-op.
    let second_report = sync_mods_from_key(
        &client_dir,
        &key,
        ModSyncClientOptions {
            mirror_delete_extra: true,
            ..Default::default()
        },
        Some(cancel.clone()),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(second_report.downloaded_files, 0);
    assert_eq!(second_report.renamed_files, 0);
    assert_eq!(second_report.deleted_files, 0);
    assert_eq!(second_report.skipped_files, 3);

    cancel.cancel();
    let _ = std::fs::remove_dir_all(host_dir);
    let _ = std::fs::remove_dir_all(client_dir);
}

#[tokio::test]
async fn iroh_p2p_quic_ftp_tunnel_sync_and_passive_port_whitelist_work_end_to_end() {
    let host_dir = make_temp_dir("p2p-host");
    let client_dir = make_temp_dir("p2p-client");

    let mod_a: Vec<u8> = (0..(96 * 1024)).map(|i| ((i * 7) % 256) as u8).collect();
    let mod_b: Vec<u8> = (0..(128 * 1024)).map(|i| ((i * 13) % 256) as u8).collect();
    let mod_c = vec![0x5Au8; 24 * 1024];

    std::fs::write(host_dir.join("mod-a.jar"), &mod_a).unwrap();
    std::fs::write(host_dir.join("mod-b.jar"), &mod_b).unwrap();
    std::fs::write(host_dir.join("mod-c.jar.disabled"), &mod_c).unwrap();

    let meta = ModSourceMeta {
        sync_id: "p2psync999".into(),
        source_name: "P2P Modpack".into(),
        game_version: "1.21.1".into(),
        loader: "neoforge".into(),
        loader_version: Some("21.1.42".into()),
    };
    let token = generate_auth_token();
    let cancel = CancellationToken::new();
    let server = EmbeddedModFtpServer::start(
        FtpServerConfig {
            mods_dir: host_dir.clone(),
            source_meta: meta.clone(),
            username: "thk_sync".into(),
            token: token.clone(),
            preferred_port: 0,
            upload_limiter: Arc::new(BandwidthLimiter::new(0)),
        },
        cancel.clone(),
        None,
    )
    .await
    .unwrap();

    // Verify AllowedPassivePorts rejects unissued ports and consumes registered ports once.
    assert!(!server.allowed_passive_ports.consume(59999));
    server.allowed_passive_ports.register(45123);
    assert!(server.allowed_passive_ports.consume(45123));
    assert!(!server.allowed_passive_ports.consume(45123));

    let secret_b64 = generate_virtual_room_secret_key();
    let tunnel = start_ftp_tunnel_host(
        server.bound_port,
        server.allowed_passive_ports.clone(),
        Some(&secret_b64),
        true,
        cancel.clone(),
    )
    .await
    .unwrap();

    // Force P2P path (no LAN addresses) so FtpTunnelProxy + EPSV rewrite + QUIC streams run end-to-end.
    let p2p_only_key = encode_mod_sync_key(&ModSyncKeyPayload {
        v: MOD_SYNC_KEY_VERSION,
        sync_id: meta.sync_id.clone(),
        label: meta.source_name.clone(),
        game_version: meta.game_version.clone(),
        loader: meta.loader.clone(),
        loader_version: meta.loader_version.clone(),
        p2p_addr: Some(tunnel.addr),
        lan_addrs: Vec::new(),
        username: "thk_sync".into(),
        token,
    })
    .unwrap();

    let report = sync_mods_from_key(
        &client_dir,
        &p2p_only_key,
        ModSyncClientOptions {
            mirror_delete_extra: false,
            download_limit_kbps: 0,
            max_connections: 0,
            low_ram_mode: false,
            offline_local_only: true,
        },
        Some(cancel.clone()),
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(report.transport, ModSyncTransportKind::InternetP2p);
    assert_eq!(report.downloaded_files, 3);
    assert_eq!(
        sha256_file(&client_dir.join("mod-a.jar")).unwrap(),
        sha256_bytes(&mod_a)
    );
    assert_eq!(
        sha256_file(&client_dir.join("mod-b.jar")).unwrap(),
        sha256_bytes(&mod_b)
    );
    assert_eq!(
        sha256_file(&client_dir.join("mod-c.jar.disabled")).unwrap(),
        sha256_bytes(&mod_c)
    );

    // Ensure LAN unreachable address still falls back to P2P cleanly.
    let unused_listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let closed_lan_port = unused_listener.local_addr().unwrap().port();
    drop(unused_listener);

    let mut payload_with_dead_lan = decode_mod_sync_key(&p2p_only_key).unwrap();
    payload_with_dead_lan.lan_addrs = vec![format!("127.0.0.1:{closed_lan_port}")];
    let fallback_key = encode_mod_sync_key(&payload_with_dead_lan).unwrap();

    let second_report = sync_mods_from_key(
        &client_dir,
        &fallback_key,
        ModSyncClientOptions {
            offline_local_only: true,
            ..Default::default()
        },
        Some(cancel.clone()),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(second_report.transport, ModSyncTransportKind::InternetP2p);
    assert_eq!(second_report.skipped_files, 3);
    assert_eq!(second_report.downloaded_files, 0);

    cancel.cancel();
    let _ = std::fs::remove_dir_all(host_dir);
    let _ = std::fs::remove_dir_all(client_dir);
}
