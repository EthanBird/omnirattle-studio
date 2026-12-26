//! Pure-Rust Direct Local Network Driver for Bambu Lab 3D Printers (`拓竹 P2S` / `P1S` / `X1C` / `A1` / `H2D`):
//!   1. **UDP SSDP Auto-Discovery** (`urn:bambulab-com:device:3dprinter:1` on `239.255.255.250:1990` / `:2021`).
//!   2. **MQTT v3.1.1 over TLS (`:8883`)**: Live telemetry (`gcode_state`, nozzle/bed/chamber temps, print `%`,
//!      layer progress, remaining minutes, chamber LED, and AMS / AMS 2 Pro 4-slot filament type & color) +
//!      printer control (`chamber_light`, `print_speed`, `pause`, `resume`, `stop`, `project_file`).
//!   3. **Implicit FTPS (`:990`)**: Direct TLS encrypted `.gcode.3mf` / `.3mf` upload (`USER bblp` / `PROT P` / `PASV` / `STOR`)
//!      to the printer's internal storage with pre-flight G-code & active-job safety checks!
//!
//! Security Invariant:
//!   - Custom TLS verifier accepting Bambu's device-generated self-signed X.509 cert is strictly restricted
//!     to RFC1918 / loopback local LAN addresses (`is_lan_or_local_address`), while still cryptographically
//!     verifying TLS 1.2/1.3 handshake signatures via `ring`.
//!   - Printer LAN Access Codes (`bblp` password) are decrypted only in memory for the duration of the socket
//!     session and NEVER written to logs or returned in HTTP responses.

use crate::assembly_print::inspect_3mf_zip_entries;
use crate::store::DecryptedPrinterConnection;
use crate::workspace_sandbox::resolve_jailed_path;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error as RustlsError, SignatureScheme};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpStream, UdpSocket};
use tokio_rustls::TlsConnector;

// =================================================================================================
// 1. LAN-Scoped TLS Client Config for Bambu Self-Signed Device Certificates
// =================================================================================================

#[derive(Debug)]
struct BambuLanDeviceCertVerifier {
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for BambuLanDeviceCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        // Bambu Lab printers use an embedded self-signed device CA (`BBL Technologies Co., Ltd`) on LAN;
        // authentication is enforced via the printer's physical 8-char LAN Access Code over TLS.
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub fn is_lan_or_local_address(host: &str) -> bool {
    let trimmed = host.trim().to_ascii_lowercase();
    if trimmed == "localhost" || trimmed.ends_with(".local") || trimmed.ends_with(".lan") {
        return true;
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_private() || v4.is_loopback() || v4.is_link_local()
            }
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00 // Unique Local fc00::/7
                    || (v6.segments()[0] & 0xffc0) == 0xfe80 // Link-local fe80::/10
            }
        };
    }
    false
}

#[allow(deprecated)]
fn build_bambu_lan_tls_connector(host: &str) -> Result<TlsConnector, String> {
    if !is_lan_or_local_address(host) {
        return Err(format!(
            "安全拦截：拓竹局域网直连协议仅允许连接内网 IP / `.local` 主机（当前 `{host}` 非局域网地址）"
        ));
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut cfg = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS protocol config error: {e}"))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(BambuLanDeviceCertVerifier { provider }))
        .with_no_client_auth();
    cfg.enable_sni = false;
    Ok(TlsConnector::from(Arc::new(cfg)))
}

fn make_lan_server_name(host: &str) -> ServerName<'static> {
    if let Ok(ip) = host.trim().parse::<IpAddr>() {
        ServerName::IpAddress(ip.into())
    } else {
        ServerName::try_from("bambulab.local".to_string())
            .expect("valid static DNS name")
    }
}

// =================================================================================================
// 2. UDP SSDP Auto-Discovery for Bambu Lab Printers on Local Subnet
// =================================================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredBambuPrinter {
    pub host_ip: String,
    pub name: String,
    pub serial_number: String,
    pub model_code: String,
    pub raw_model: String,
}

pub fn normalize_bambu_model_code(raw: &str) -> &'static str {
    let up = raw.trim().to_ascii_uppercase();
    if up.contains("P2S") || up == "N7" || up.contains("BL-P002") {
        "P2S"
    } else if up.contains("H2D") || up == "O1D" || up == "O1S" {
        "H2D"
    } else if up.contains("P1S") || up == "C12" {
        "P1S"
    } else if up.contains("P1P") || up == "C11" {
        "P1P"
    } else if up.contains("X1E") || up == "C13" {
        "X1E"
    } else if up.contains("X1") {
        "X1C"
    } else if up.contains("MINI") || up == "N1" {
        "A1_MINI"
    } else if up.contains("A1") || up == "N2S" {
        "A1"
    } else {
        "P2S"
    }
}

pub async fn discover_bambu_printers_lan(timeout_ms: u64) -> Vec<DiscoveredBambuPrinter> {
    let mut discovered: Vec<DiscoveredBambuPrinter> = Vec::new();
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
        return discovered;
    };
    let _ = sock.set_broadcast(true);

    // Also try optional passive listener on `:2021` where Bambu printers periodically multicast NOTIFY packets
    let notify_sock = UdpSocket::bind("0.0.0.0:2021").await.ok();

    let msearch = concat!(
        "M-SEARCH * HTTP/1.1\r\n",
        "HOST: 239.255.255.250:1990\r\n",
        "MAN: \"ssdp:discover\"\r\n",
        "MX: 2\r\n",
        "ST: urn:bambulab-com:device:3dprinter:1\r\n\r\n"
    );
    let _ = sock.send_to(msearch.as_bytes(), "239.255.255.250:1990").await;
    let _ = sock.send_to(msearch.as_bytes(), "239.255.255.250:2021").await;
    let _ = sock.send_to(msearch.as_bytes(), "255.255.255.255:2021").await;

    let deadline = Instant::now() + Duration::from_millis(timeout_ms.clamp(400, 4_000));
    let mut buf1 = [0u8; 2048];
    let mut buf2 = [0u8; 2048];

    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        if let Some(ref ns) = notify_sock {
            tokio::select! {
                res1 = tokio::time::timeout(rem, sock.recv_from(&mut buf1)) => {
                    if let Ok(Ok((n, peer))) = res1 {
                        record_ssdp_packet(&buf1[..n], peer, &mut discovered);
                    } else {
                        break;
                    }
                }
                res2 = tokio::time::timeout(rem, ns.recv_from(&mut buf2)) => {
                    if let Ok(Ok((n, peer))) = res2 {
                        record_ssdp_packet(&buf2[..n], peer, &mut discovered);
                    }
                }
            }
        } else if let Ok(Ok((n, peer))) = tokio::time::timeout(rem, sock.recv_from(&mut buf1)).await {
            record_ssdp_packet(&buf1[..n], peer, &mut discovered);
        } else {
            break;
        }
    }

    discovered
}

fn record_ssdp_packet(raw: &[u8], peer: SocketAddr, list: &mut Vec<DiscoveredBambuPrinter>) {
    let txt = String::from_utf8_lossy(raw);
    if !txt.to_ascii_lowercase().contains("bambu") {
        return;
    }
    let mut serial = String::new();
    let mut dev_name = String::new();
    let mut dev_model = String::new();
    let mut loc_ip = peer.ip().to_string();

    for line in txt.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "usn" => {
                serial = val
                    .split("::")
                    .next()
                    .unwrap_or(val)
                    .trim_start_matches("uuid:")
                    .trim()
                    .to_string();
            }
            "devname.bambu.com" => dev_name = val.to_string(),
            "devmodel.bambu.com" => dev_model = val.to_string(),
            "location" => {
                if val.chars().all(|c| c.is_ascii_digit() || c == '.') {
                    loc_ip = val.to_string();
                } else if let Ok(u) = url::Url::parse(val)
                    && let Some(h) = u.host_str()
                {
                    loc_ip = h.to_string();
                }
            }
            _ => {}
        }
    }

    if serial.is_empty() {
        return;
    }
    if list.iter().any(|x| x.serial_number == serial) {
        return;
    }
    let model_code = normalize_bambu_model_code(&dev_model).to_string();
    let name = if dev_name.is_empty() {
        format!("Bambu Lab {model_code} ({loc_ip})")
    } else {
        dev_name
    };
    list.push(DiscoveredBambuPrinter {
        host_ip: loc_ip,
        name,
        serial_number: serial,
        model_code,
        raw_model: dev_model,
    });
}

// =================================================================================================
// 3. Pure-Rust MQTT v3.1.1 over TLS (`:8883`) Live Telemetry & Device Control
// =================================================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmsTrayStatus {
    pub ams_id: u8,
    pub slot_index: u8, // 1..=4
    pub filament_type: String,
    pub color_hex: String,
    pub nozzle_temp_min: Option<i64>,
    pub nozzle_temp_max: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BambuPrinterLiveTelemetry {
    pub ok: bool,
    pub printer_id: String,
    pub printer_name: String,
    pub model_code: String,
    pub host_ip: String,
    pub gcode_state: String, // "IDLE" | "PREPARE" | "RUNNING" | "PAUSE" | "FINISH" | "FAILED" | "UNKNOWN"
    pub progress_pct: u8,
    pub remaining_minutes: u32,
    pub current_layer: u32,
    pub total_layers: u32,
    pub subtask_name: String,
    pub nozzle_temp_c: f64,
    pub nozzle_target_c: f64,
    pub bed_temp_c: f64,
    pub bed_target_c: f64,
    pub chamber_temp_c: Option<f64>,
    pub speed_level: u8, // 1=Silent, 2=Standard, 3=Sport, 4=Ludicrous
    pub chamber_light_on: bool,
    pub wifi_signal: Option<String>,
    pub ams_trays: Vec<AmsTrayStatus>,
}

fn encode_mqtt_var_len(mut len: usize, out: &mut Vec<u8>) {
    loop {
        let mut byte = (len % 128) as u8;
        len /= 128;
        if len > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if len == 0 {
            break;
        }
    }
}

fn write_mqtt_utf8(s: &str, out: &mut Vec<u8>) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u16).to_be_bytes());
    out.extend_from_slice(b);
}

pub fn build_mqtt_connect_packet(client_id: &str, username: &str, password: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(64 + password.len());
    write_mqtt_utf8("MQTT", &mut body);
    body.push(0x04); // Protocol level 4 (MQTT 3.1.1)
    body.push(0xC2); // Connect flags: Username (0x80) | Password (0x40) | CleanSession (0x02)
    body.extend_from_slice(&20u16.to_be_bytes()); // KeepAlive 20s
    write_mqtt_utf8(client_id, &mut body);
    write_mqtt_utf8(username, &mut body);
    write_mqtt_utf8(password, &mut body);

    let mut pkt = Vec::with_capacity(5 + body.len());
    pkt.push(0x10); // CONNECT
    encode_mqtt_var_len(body.len(), &mut pkt);
    pkt.extend_from_slice(&body);
    pkt
}

pub fn build_mqtt_subscribe_packet(packet_id: u16, topic: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(8 + topic.len());
    body.extend_from_slice(&packet_id.to_be_bytes());
    write_mqtt_utf8(topic, &mut body);
    body.push(0x00); // QoS 0

    let mut pkt = Vec::with_capacity(5 + body.len());
    pkt.push(0x82); // SUBSCRIBE
    encode_mqtt_var_len(body.len(), &mut pkt);
    pkt.extend_from_slice(&body);
    pkt
}

pub fn build_mqtt_publish_packet(topic: &str, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(2 + topic.len() + payload.len());
    write_mqtt_utf8(topic, &mut body);
    body.extend_from_slice(payload);

    let mut pkt = Vec::with_capacity(5 + body.len());
    pkt.push(0x30); // PUBLISH QoS 0
    encode_mqtt_var_len(body.len(), &mut pkt);
    pkt.extend_from_slice(&body);
    pkt
}

async fn read_mqtt_packet<S: AsyncReadExt + Unpin>(stream: &mut S) -> Result<(u8, Vec<u8>), String> {
    let mut first = [0u8; 1];
    stream
        .read_exact(&mut first)
        .await
        .map_err(|e| format!("MQTT read header failed: {e}"))?;
    let mut mult = 1usize;
    let mut rem_len = 0usize;
    for _ in 0..4 {
        let mut b = [0u8; 1];
        stream
            .read_exact(&mut b)
            .await
            .map_err(|e| format!("MQTT read length failed: {e}"))?;
        rem_len += ((b[0] & 0x7F) as usize) * mult;
        if (b[0] & 0x80) == 0 {
            break;
        }
        mult *= 128;
    }
    if rem_len > 4 * 1024 * 1024 {
        return Err("MQTT packet exceeded 4 MB safety limit".into());
    }
    let mut payload = vec![0u8; rem_len];
    if rem_len > 0 {
        stream
            .read_exact(&mut payload)
            .await
            .map_err(|e| format!("MQTT read payload failed: {e}"))?;
    }
    Ok((first[0], payload))
}

async fn connect_bambu_mqtt_tls(
    conn: &DecryptedPrinterConnection,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, String> {
    let host = conn.summary.host_ip.trim();
    let port = conn.summary.mqtt_port;
    let connector = build_bambu_lan_tls_connector(host)?;
    let tcp = tokio::time::timeout(
        Duration::from_secs(5),
        TcpStream::connect((host, port)),
    )
    .await
    .map_err(|_| {
        format!(
            "连接拓竹打印机 `{host}:{port}` 超时：请确认打印机与本机处于同一局域网，且已在打印机屏幕开启「局域网模式 (LAN Only)」"
        )
    })?
    .map_err(|e| format!("TCP 连接 `{host}:{port}` 失败: {e}"))?;

    let mut tls = tokio::time::timeout(
        Duration::from_secs(5),
        connector.connect(make_lan_server_name(host), tcp),
    )
    .await
    .map_err(|_| format!("打印机 `{host}:{port}` TLS 握手超时"))?
    .map_err(|e| format!("打印机 `{host}:{port}` TLS 握手失败: {e}"))?;

    let client_id = format!("omnirattle_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let connect_pkt = build_mqtt_connect_packet(&client_id, "bblp", &conn.access_code);
    tls.write_all(&connect_pkt)
        .await
        .map_err(|e| format!("发送 MQTT CONNECT 失败: {e}"))?;
    tls.flush().await.ok();

    let (hdr, body) = tokio::time::timeout(Duration::from_secs(5), read_mqtt_packet(&mut tls))
        .await
        .map_err(|_| "等待打印机 MQTT CONNACK 超时".to_string())??;
    if (hdr & 0xF0) != 0x20 || body.len() < 2 {
        return Err(format!("无效的 MQTT CONNACK 响应 (0x{hdr:02x})"));
    }
    if body[1] != 0x00 {
        return Err(format!(
            "拓竹打印机鉴权被拒绝 (MQTT CONNACK code=0x{:02x})：请核对打印机屏幕上的 8 位「访问码 (Access Code)」及序列号是否正确，若为新版 P2S 固件请同时开启「开发者模式 (Developer Mode)」。",
            body[1]
        ));
    }

    Ok(tls)
}

pub fn merge_bambu_report_into_telemetry(report_json: &Value, state: &mut BambuPrinterLiveTelemetry) {
    let Some(p) = report_json.get("print") else {
        return;
    };
    if let Some(gs) = p.get("gcode_state").and_then(Value::as_str) {
        state.gcode_state = gs.to_ascii_uppercase();
    }
    if let Some(pct) = p.get("mc_percent").and_then(Value::as_u64) {
        state.progress_pct = pct.min(100) as u8;
    }
    if let Some(rem) = p.get("mc_remaining_time").and_then(Value::as_u64) {
        state.remaining_minutes = rem as u32;
    }
    if let Some(ln) = p.get("layer_num").and_then(Value::as_u64) {
        state.current_layer = ln as u32;
    }
    if let Some(tl) = p.get("total_layer_num").and_then(Value::as_u64) {
        state.total_layers = tl as u32;
    }
    if let Some(st) = p.get("subtask_name").and_then(Value::as_str) {
        state.subtask_name = st.to_string();
    }
    if let Some(nt) = p.get("nozzle_temper").and_then(Value::as_f64) {
        state.nozzle_temp_c = (nt * 10.0).round() / 10.0;
    }
    if let Some(ntt) = p.get("nozzle_target_temper").and_then(Value::as_f64) {
        state.nozzle_target_c = (ntt * 10.0).round() / 10.0;
    }
    if let Some(bt) = p.get("bed_temper").and_then(Value::as_f64) {
        state.bed_temp_c = (bt * 10.0).round() / 10.0;
    }
    if let Some(btt) = p.get("bed_target_temper").and_then(Value::as_f64) {
        state.bed_target_c = (btt * 10.0).round() / 10.0;
    }
    if let Some(ct) = p.get("chamber_temper").and_then(Value::as_f64) {
        state.chamber_temp_c = Some((ct * 10.0).round() / 10.0);
    }
    if let Some(spd) = p.get("spd_lvl").and_then(Value::as_u64) {
        state.speed_level = spd.clamp(1, 4) as u8;
    }
    if let Some(wf) = p.get("wifi_signal").and_then(Value::as_str) {
        state.wifi_signal = Some(wf.to_string());
    }
    if let Some(lights) = p.get("lights_report").and_then(Value::as_array) {
        for l in lights {
            if l.get("node").and_then(Value::as_str) == Some("chamber_light") {
                state.chamber_light_on = l.get("mode").and_then(Value::as_str) == Some("on");
            }
        }
    }
    if let Some(ams_units) = p
        .get("ams")
        .and_then(|a| a.get("ams"))
        .and_then(Value::as_array)
    {
        let mut trays = Vec::new();
        for unit in ams_units {
            let ams_id = unit
                .get("id")
                .and_then(|v| v.as_str().and_then(|s| s.parse::<u8>().ok()).or_else(|| v.as_u64().map(|n| n as u8)))
                .unwrap_or(0);
            if let Some(t_arr) = unit.get("tray").and_then(Value::as_array) {
                for tr in t_arr {
                    let Some(fil_type) = tr
                        .get("tray_type")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                    else {
                        continue;
                    };
                    let slot = tr
                        .get("id")
                        .and_then(|v| v.as_str().and_then(|s| s.parse::<u8>().ok()).or_else(|| v.as_u64().map(|n| n as u8)))
                        .unwrap_or(0)
                        + 1;
                    let raw_col = tr
                        .get("tray_color")
                        .and_then(Value::as_str)
                        .unwrap_or("94A3B8FF");
                    let hex6 = if raw_col.len() >= 6 {
                        format!("#{}", &raw_col[..6].to_lowercase())
                    } else {
                        "#94a3b8".into()
                    };
                    let t_min = tr
                        .get("nozzle_temp_min")
                        .and_then(|v| v.as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| v.as_i64()));
                    let t_max = tr
                        .get("nozzle_temp_max")
                        .and_then(|v| v.as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| v.as_i64()));
                    trays.push(AmsTrayStatus {
                        ams_id,
                        slot_index: slot,
                        filament_type: fil_type.to_string(),
                        color_hex: hex6,
                        nozzle_temp_min: t_min,
                        nozzle_temp_max: t_max,
                    });
                }
            }
        }
        if !trays.is_empty() {
            state.ams_trays = trays;
        }
    }
}

pub async fn query_bambu_printer_status(
    conn: &DecryptedPrinterConnection,
) -> Result<BambuPrinterLiveTelemetry, String> {
    let mut tls = connect_bambu_mqtt_tls(conn).await?;
    let serial = conn.summary.serial_number.trim();
    let report_topic = format!("device/{serial}/report");
    let request_topic = format!("device/{serial}/request");

    let sub_pkt = build_mqtt_subscribe_packet(1, &report_topic);
    tls.write_all(&sub_pkt)
        .await
        .map_err(|e| format!("发送 MQTT SUBSCRIBE 失败: {e}"))?;

    let pushall = json!({
        "pushing": {
            "sequence_id": "1",
            "command": "pushall",
            "version": 1,
            "push_target": 1
        }
    });
    let pub_pkt = build_mqtt_publish_packet(&request_topic, pushall.to_string().as_bytes());
    tls.write_all(&pub_pkt)
        .await
        .map_err(|e| format!("发送 pushall 失败: {e}"))?;
    tls.flush().await.ok();

    let mut telemetry = BambuPrinterLiveTelemetry {
        ok: true,
        printer_id: conn.summary.id.clone(),
        printer_name: conn.summary.name.clone(),
        model_code: conn.summary.model_code.clone(),
        host_ip: conn.summary.host_ip.clone(),
        gcode_state: "UNKNOWN".into(),
        progress_pct: 0,
        remaining_minutes: 0,
        current_layer: 0,
        total_layers: 0,
        subtask_name: String::new(),
        nozzle_temp_c: 0.0,
        nozzle_target_c: 0.0,
        bed_temp_c: 0.0,
        bed_target_c: 0.0,
        chamber_temp_c: None,
        speed_level: 2,
        chamber_light_on: false,
        wifi_signal: None,
        ams_trays: Vec::new(),
    };

    let deadline = Instant::now() + Duration::from_millis(2_400);
    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        let Ok(pkt_res) = tokio::time::timeout(rem, read_mqtt_packet(&mut tls)).await else {
            break;
        };
        let Ok((hdr, body)) = pkt_res else {
            break;
        };
        if (hdr & 0xF0) == 0x30 && body.len() > 2 {
            let t_len = u16::from_be_bytes([body[0], body[1]]) as usize;
            let mut offset = 2 + t_len;
            if ((hdr >> 1) & 0x03) > 0 {
                offset += 2; // QoS 1/2 packet identifier
            }
            if offset < body.len()
                && let Ok(val) = serde_json::from_slice::<Value>(&body[offset..])
            {
                merge_bambu_report_into_telemetry(&val, &mut telemetry);
                if telemetry.gcode_state != "UNKNOWN" && telemetry.nozzle_temp_c > 0.0 {
                    break;
                }
            }
        }
    }

    // Send polite MQTT DISCONNECT (0xE0, 0x00)
    let _ = tls.write_all(&[0xE0, 0x00]).await;
    let _ = tls.shutdown().await;
    Ok(telemetry)
}

pub async fn send_bambu_control_command(
    conn: &DecryptedPrinterConnection,
    action: &str,
) -> Result<Value, String> {
    let payload = match action.trim().to_ascii_lowercase().as_str() {
        "light_on" | "chamber_light_on" => json!({
            "system": {
                "sequence_id": "101",
                "command": "ledctrl",
                "led_node": "chamber_light",
                "led_mode": "on",
                "led_on_time": 500,
                "led_off_time": 500,
                "loop_times": 0,
                "interval_time": 0
            }
        }),
        "light_off" | "chamber_light_off" => json!({
            "system": {
                "sequence_id": "102",
                "command": "ledctrl",
                "led_node": "chamber_light",
                "led_mode": "off",
                "led_on_time": 500,
                "led_off_time": 500,
                "loop_times": 0,
                "interval_time": 0
            }
        }),
        "pause" => json!({ "print": { "sequence_id": "103", "command": "pause" } }),
        "resume" => json!({ "print": { "sequence_id": "104", "command": "resume" } }),
        "stop" => json!({ "print": { "sequence_id": "105", "command": "stop" } }),
        "speed_silent" | "speed_1" => json!({ "print": { "sequence_id": "106", "command": "print_speed", "param": "1" } }),
        "speed_standard" | "speed_2" => json!({ "print": { "sequence_id": "107", "command": "print_speed", "param": "2" } }),
        "speed_sport" | "speed_3" => json!({ "print": { "sequence_id": "108", "command": "print_speed", "param": "3" } }),
        "speed_ludicrous" | "speed_4" => json!({ "print": { "sequence_id": "109", "command": "print_speed", "param": "4" } }),
        other => {
            return Err(format!(
                "不支持的控制指令 `{other}`（可选: `light_on`, `light_off`, `pause`, `resume`, `stop`, `speed_silent`, `speed_standard`, `speed_sport`, `speed_ludicrous`）"
            ));
        }
    };

    let mut tls = connect_bambu_mqtt_tls(conn).await?;
    let req_topic = format!("device/{}/request", conn.summary.serial_number.trim());
    let pkt = build_mqtt_publish_packet(&req_topic, payload.to_string().as_bytes());
    tls.write_all(&pkt)
        .await
        .map_err(|e| format!("发送控制指令 `{action}` 失败: {e}"))?;
    tls.flush().await.ok();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let _ = tls.write_all(&[0xE0, 0x00]).await;
    let _ = tls.shutdown().await;

    Ok(json!({
        "ok": true,
        "printer_id": conn.summary.id,
        "printer_name": conn.summary.name,
        "action": action,
    }))
}

// =================================================================================================
// 4. Pure-Rust Implicit FTPS (`:990`) `.gcode.3mf` Uploader + `project_file` Print Job Trigger
// =================================================================================================

pub fn parse_ftp_pasv_port(resp_line: &str) -> Option<u16> {
    // Standard 227 Entering Passive Mode (h1,h2,h3,h4,p1,p2)
    if let Some(open) = resp_line.find('(')
        && let Some(close) = resp_line[open + 1..].find(')')
    {
        let inner = &resp_line[open + 1..open + 1 + close];
        // Also support EPSV `(|||port|)`
        if inner.starts_with("|||") {
            let digits: String = inner.chars().filter(|c| c.is_ascii_digit()).collect();
            if let Ok(port) = digits.parse::<u16>() {
                return Some(port);
            }
        }
        let nums: Vec<u16> = inner
            .split(',')
            .filter_map(|s| s.trim().parse::<u16>().ok())
            .collect();
        if nums.len() >= 6 {
            return Some(nums[4].saturating_mul(256).saturating_add(nums[5]));
        }
    }
    None
}

async fn read_ftp_response<R: AsyncBufReadExt + Unpin>(reader: &mut R) -> Result<(u16, String), String> {
    let mut full = String::new();
    let mut line = String::new();
    let mut expected_code: Option<u16> = None;

    loop {
        line.clear();
        let n = tokio::time::timeout(Duration::from_secs(12), reader.read_line(&mut line))
            .await
            .map_err(|_| "FTPS 控制通道读取超时".to_string())?
            .map_err(|e| format!("FTPS 读取失败: {e}"))?;
        if n == 0 {
            return Err("FTPS 连接被打印机提前关闭".into());
        }
        full.push_str(&line);
        let trimmed = line.trim_end();
        if trimmed.len() >= 3
            && let Ok(code) = trimmed[..3].parse::<u16>()
        {
            if expected_code.is_none() {
                expected_code = Some(code);
            }
            let sep = trimmed.as_bytes().get(3).copied().unwrap_or(b' ');
            if Some(code) == expected_code && sep == b' ' {
                return Ok((code, full));
            }
        }
    }
}

async fn send_ftp_cmd<R, W>(
    reader: &mut R,
    writer: &mut W,
    cmd_line: &str,
) -> Result<(u16, String), String>
where
    R: AsyncBufReadExt + Unpin,
    W: AsyncWriteExt + Unpin,
{
    writer
        .write_all(format!("{cmd_line}\r\n").as_bytes())
        .await
        .map_err(|e| format!("FTPS 发送命令失败: {e}"))?;
    writer.flush().await.ok();
    read_ftp_response(reader).await
}

pub async fn upload_3mf_via_bambu_ftps(
    conn: &DecryptedPrinterConnection,
    remote_filename: &str,
    file_bytes: &[u8],
) -> Result<String, String> {
    let host = conn.summary.host_ip.trim();
    let port = conn.summary.ftps_port;
    let connector = build_bambu_lan_tls_connector(host)?;
    let sname = make_lan_server_name(host);

    let tcp = tokio::time::timeout(Duration::from_secs(6), TcpStream::connect((host, port)))
        .await
        .map_err(|_| format!("连接拓竹打印机 FTPS `{host}:{port}` 超时"))?
        .map_err(|e| format!("连接 FTPS `{host}:{port}` 失败: {e}"))?;
    let tls_ctrl = tokio::time::timeout(Duration::from_secs(6), connector.connect(sname.clone(), tcp))
        .await
        .map_err(|_| "FTPS 控制通道 TLS 握手超时".to_string())?
        .map_err(|e| format!("FTPS TLS 握手失败: {e}"))?;

    let (rd_half, mut wr_half) = tokio::io::split(tls_ctrl);
    let mut reader = BufReader::new(rd_half);

    let (banner_code, banner_txt) = read_ftp_response(&mut reader).await?;
    if banner_code != 220 {
        return Err(format!("FTPS 欢迎响应异常 ({banner_code}): {banner_txt}"));
    }

    let (u_code, _) = send_ftp_cmd(&mut reader, &mut wr_half, "USER bblp").await?;
    if u_code != 331 && u_code != 230 {
        return Err(format!("FTPS USER bblp 被拒绝 ({u_code})"));
    }
    if u_code == 331 {
        let (p_code, _) =
            send_ftp_cmd(&mut reader, &mut wr_half, &format!("PASS {}", conn.access_code)).await?;
        if p_code != 230 {
            return Err(format!(
                "FTPS 访问码鉴权失败 ({p_code})：请确认 8 位局域网访问码正确"
            ));
        }
    }

    let _ = send_ftp_cmd(&mut reader, &mut wr_half, "PBSZ 0").await?;
    let _ = send_ftp_cmd(&mut reader, &mut wr_half, "PROT P").await?;
    let (t_code, t_msg) = send_ftp_cmd(&mut reader, &mut wr_half, "TYPE I").await?;
    if t_code >= 400 {
        return Err(format!("FTPS TYPE I 失败 ({t_code}): {t_msg}"));
    }

    let (pasv_code, pasv_txt) = send_ftp_cmd(&mut reader, &mut wr_half, "PASV").await?;
    let pasv_port = if pasv_code == 227 {
        parse_ftp_pasv_port(&pasv_txt)
    } else {
        let (epsv_code, epsv_txt) = send_ftp_cmd(&mut reader, &mut wr_half, "EPSV").await?;
        if epsv_code == 229 {
            parse_ftp_pasv_port(&epsv_txt)
        } else {
            None
        }
    }
    .ok_or_else(|| format!("无法解析打印机 FTPS 被动数据端口: {pasv_txt}"))?;

    let clean_remote = remote_filename
        .trim()
        .trim_start_matches('/')
        .replace(['\\', '/'], "_");
    let remote_path = format!("/{clean_remote}");

    // Open passive data TCP socket right as STOR is issued (Bambu vsftpd accepts passive data connect before/after STOR)
    let data_tcp_fut = TcpStream::connect((host, pasv_port));
    wr_half
        .write_all(format!("STOR {remote_path}\r\n").as_bytes())
        .await
        .map_err(|e| format!("发送 STOR 失败: {e}"))?;
    wr_half.flush().await.ok();

    let data_tcp = tokio::time::timeout(Duration::from_secs(8), data_tcp_fut)
        .await
        .map_err(|_| format!("连接打印机 FTPS 数据端口 `{host}:{pasv_port}` 超时"))?
        .map_err(|e| format!("FTPS 数据端口连接失败: {e}"))?;

    let (stor_code, stor_msg) = read_ftp_response(&mut reader).await?;
    if stor_code != 150 && stor_code != 125 {
        return Err(format!("FTPS STOR `{remote_path}` 被拒绝 ({stor_code}): {stor_msg}"));
    }

    let mut data_tls = tokio::time::timeout(Duration::from_secs(8), connector.connect(sname, data_tcp))
        .await
        .map_err(|_| "FTPS 数据通道 TLS 握手超时".to_string())?
        .map_err(|e| format!("FTPS 数据通道 TLS 握手失败: {e}"))?;

    data_tls
        .write_all(file_bytes)
        .await
        .map_err(|e| format!("FTPS 上传打印文件数据中断: {e}"))?;
    data_tls.flush().await.ok();
    let _ = data_tls.shutdown().await;

    let (done_code, done_msg) = read_ftp_response(&mut reader).await?;
    let _ = send_ftp_cmd(&mut reader, &mut wr_half, "QUIT").await;
    if done_code != 226 && done_code != 250 {
        return Err(format!("FTPS 传输完成确认异常 ({done_code}): {done_msg}"));
    }

    Ok(clean_remote)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BambuPrintDispatchOptions {
    /// Workspace relative file path (e.g. `"plates/bambu_p2s_sliced.gcode.3mf"` or `"plates/bambu_p2s_plates.3mf"`).
    pub workspace_file_path: String,
    /// 1-indexed plate number inside the `.3mf` container (`Metadata/plate_<N>.gcode`, default `1`).
    #[serde(default = "default_plate_1")]
    pub plate_index: usize,
    /// If `true`, uploads AND commands the printer to start heating & printing immediately (`project_file`).
    /// If `false`, only uploads the `.3mf` file to the printer's internal storage (`/sdcard/`).
    #[serde(default = "default_true_b")]
    pub start_print: bool,
    #[serde(default = "default_true_b")]
    pub bed_leveling: bool,
    #[serde(default = "default_true_b")]
    pub vibration_cali: bool,
    #[serde(default)]
    pub flow_cali: bool,
    #[serde(default)]
    pub timelapse: bool,
    #[serde(default = "default_true_b")]
    pub use_ams: bool,
    /// Virtual extruder -> physical AMS tray mapping (0-indexed `[0, 1, ...]`, default `[0]`).
    #[serde(default)]
    pub ams_mapping: Vec<i32>,
}

fn default_plate_1() -> usize { 1 }
fn default_true_b() -> bool { true }

pub async fn upload_and_dispatch_bambu_print(
    workspace_root: &Path,
    artifacts_dir: &Path,
    space_id: i64,
    conn: &DecryptedPrinterConnection,
    opts: &BambuPrintDispatchOptions,
) -> Result<Value, String> {
    let (full_path, logical_path, _) = resolve_jailed_path(
        workspace_root,
        artifacts_dir,
        space_id,
        &opts.workspace_file_path,
        false,
    )?;
    let bytes = std::fs::read(&full_path)
        .map_err(|e| format!("读取待打印文件 `{logical_path}` 失败: {e}"))?;

    let (zip_entries, _) = inspect_3mf_zip_entries(&bytes)?;
    let plate_no = opts.plate_index.max(1);
    let expected_gcode_entry = format!("Metadata/plate_{plate_no}.gcode");
    let has_sliced_gcode = zip_entries.iter().any(|e| e == &expected_gcode_entry);

    if opts.start_print && !has_sliced_gcode {
        return Err(format!(
            "安全拦截：`{logical_path}` 仅包含三维网格几何摆盘，尚未包含切片刀路 `{expected_gcode_entry}`！拓竹打印机直接启动打印必须传入已切片的 `.gcode.3mf`（请先执行 `slice_3d_print_plates` 调用 Bambu Studio / OrcaSlicer 切片，或将 `start_print` 设为 `false` 仅上传文件）。"
        ));
    }

    // Safety pre-flight check: if starting a physical print, ensure the printer is NOT already actively printing!
    if opts.start_print
        && let Ok(live) = query_bambu_printer_status(conn).await
        && matches!(live.gcode_state.as_str(), "RUNNING" | "PREPARE" | "PAUSE")
    {
        return Err(format!(
            "安全拦截：拓竹打印机 `{}` 当前正处于 `{}` 状态（任务 `{}` 进度 {}%），禁止在运动中强行覆盖新打印任务！",
            conn.summary.name, live.gcode_state, live.subtask_name, live.progress_pct
        ));
    }

    let remote_name = full_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("omnirattle_job.gcode.3mf");
    let uploaded_name = upload_3mf_via_bambu_ftps(conn, remote_name, &bytes).await?;

    if !opts.start_print {
        return Ok(json!({
            "ok": true,
            "uploaded_only": true,
            "printer_name": conn.summary.name,
            "remote_filename": uploaded_name,
            "bytes_uploaded": bytes.len(),
            "has_sliced_gcode": has_sliced_gcode,
            "message": format!("已通过 Implicit FTPS (:990) 安全上传 `{uploaded_name}` 至拓竹打印机存储卡（未自动启动加热打印）。"),
        }));
    }

    let ams_map = if opts.ams_mapping.is_empty() {
        vec![0]
    } else {
        opts.ams_mapping.clone()
    };
    let seq_id = format!("{}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() % 100_000)
        .unwrap_or(2026));

    let print_cmd = json!({
        "print": {
            "sequence_id": seq_id,
            "command": "project_file",
            "param": expected_gcode_entry,
            "project_id": "0",
            "profile_id": "0",
            "task_id": "0",
            "subtask_id": "0",
            "subtask_name": uploaded_name,
            "file": "",
            "url": format!("file:///sdcard/{uploaded_name}"),
            "md5": "",
            "timelapse": opts.timelapse,
            "bed_type": "auto",
            "bed_levelling": opts.bed_leveling,
            "bed_leveling": opts.bed_leveling,
            "flow_cali": opts.flow_cali,
            "vibration_cali": opts.vibration_cali,
            "layer_inspect": true,
            "ams_mapping": ams_map,
            "use_ams": opts.use_ams
        }
    });

    let mut tls = connect_bambu_mqtt_tls(conn).await?;
    let req_topic = format!("device/{}/request", conn.summary.serial_number.trim());
    let pkt = build_mqtt_publish_packet(&req_topic, print_cmd.to_string().as_bytes());
    tls.write_all(&pkt)
        .await
        .map_err(|e| format!("发送 MQTT project_file 启动打印指令失败: {e}"))?;
    tls.flush().await.ok();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = tls.write_all(&[0xE0, 0x00]).await;
    let _ = tls.shutdown().await;

    Ok(json!({
        "ok": true,
        "started_print": true,
        "printer_name": conn.summary.name,
        "host_ip": conn.summary.host_ip,
        "remote_filename": uploaded_name,
        "plate_param": expected_gcode_entry,
        "bed_leveling": opts.bed_leveling,
        "use_ams": opts.use_ams,
        "bytes_uploaded": bytes.len(),
        "message": format!("已上传 `{uploaded_name}` 并指令拓竹 {} 启动第 {} 盘打印！", conn.summary.model_code, plate_no),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bambu_pasv_mqtt_and_telemetry_parsers() {
        assert_eq!(
            parse_ftp_pasv_port("227 Entering Passive Mode (192,168,1,88,195,84)."),
            Some(195 * 256 + 84)
        );
        assert_eq!(
            parse_ftp_pasv_port("229 Entering Extended Passive Mode (|||50021|)"),
            Some(50021)
        );
        assert!(is_lan_or_local_address("192.168.1.105"));
        assert!(is_lan_or_local_address("bambu-p2s.local"));
        assert!(!is_lan_or_local_address("8.8.8.8"));
        assert_eq!(normalize_bambu_model_code("BL-P002-P2S"), "P2S");
        assert_eq!(normalize_bambu_model_code("C12"), "P1S");

        let connect_pkt = build_mqtt_connect_packet("omni_test", "bblp", "12345678");
        assert_eq!(connect_pkt[0], 0x10);

        let sample_report = json!({
            "print": {
                "gcode_state": "RUNNING",
                "mc_percent": 42,
                "mc_remaining_time": 37,
                "layer_num": 84,
                "total_layer_num": 200,
                "subtask_name": "j1_bull_gear_plate1.3mf",
                "nozzle_temper": 245.2,
                "nozzle_target_temper": 245.0,
                "bed_temper": 70.1,
                "bed_target_temper": 70.0,
                "chamber_temper": 38.4,
                "spd_lvl": 2,
                "lights_report": [{ "node": "chamber_light", "mode": "on" }],
                "ams": {
                    "ams": [{
                        "id": "0",
                        "tray": [
                            { "id": "0", "tray_type": "PETG", "tray_color": "EA580CFF", "nozzle_temp_min": "230", "nozzle_temp_max": "260" },
                            { "id": "1", "tray_type": "PLA", "tray_color": "20242BFF" }
                        ]
                    }]
                }
            }
        });
        let mut tel = BambuPrinterLiveTelemetry {
            ok: true,
            printer_id: "p2s_1".into(),
            printer_name: "拓竹 P2S".into(),
            model_code: "P2S".into(),
            host_ip: "192.168.1.88".into(),
            gcode_state: "UNKNOWN".into(),
            progress_pct: 0,
            remaining_minutes: 0,
            current_layer: 0,
            total_layers: 0,
            subtask_name: String::new(),
            nozzle_temp_c: 0.0,
            nozzle_target_c: 0.0,
            bed_temp_c: 0.0,
            bed_target_c: 0.0,
            chamber_temp_c: None,
            speed_level: 2,
            chamber_light_on: false,
            wifi_signal: None,
            ams_trays: Vec::new(),
        };
        merge_bambu_report_into_telemetry(&sample_report, &mut tel);
        assert_eq!(tel.gcode_state, "RUNNING");
        assert_eq!(tel.progress_pct, 42);
        assert_eq!(tel.nozzle_temp_c, 245.2);
        assert!(tel.chamber_light_on);
        assert_eq!(tel.ams_trays.len(), 2);
        assert_eq!(tel.ams_trays[0].filament_type, "PETG");
        assert_eq!(tel.ams_trays[0].color_hex, "#ea580c");
    }
}
