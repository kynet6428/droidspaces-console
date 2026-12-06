use crate::config::{constant_time_eq, generate_hex_secret, ConfigStore};
use axum::http::{header, HeaderMap, HeaderValue};
use hmac::{Hmac, Mac};
use rand::Rng;
use serde::Serialize;
use sha2::Sha256;
use std::collections::HashMap;
use std::net::{IpAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

pub const SESSION_COOKIE_NAME: &str = "ds_console_session";
pub const SESSION_TTL_REMEMBER_SECS: u64 = 365 * 24 * 3600;
pub const SESSION_TTL_EPHEMERAL_SECS: u64 = 12 * 3600;
pub const PAIRING_TTL_SECS: u64 = 60;

#[derive(Debug, Clone, Serialize)]
pub struct PairingCodeInfo {
    pub code: String,
    pub expires_in_secs: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LanInterface {
    pub interface: String,
    pub ip: String,
    pub url: String,
}

pub struct AuthService {
    config: Arc<ConfigStore>,
    pairing_codes: Mutex<HashMap<String, Instant>>,
}

impl AuthService {
    pub fn new(config: Arc<ConfigStore>) -> Self {
        Self {
            config,
            pairing_codes: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_lan_enabled(&self) -> bool {
        self.config.config().lan_enabled
    }

    pub fn is_public_access_allowed(&self) -> bool {
        self.config.config().allow_public_access
    }

    pub fn allow_local_no_auth(&self) -> bool {
        self.config.config().allow_local_no_auth
    }

    pub fn issue_session_token(&self) -> String {
        self.issue_session_token_with_remember(true)
    }

    pub fn issue_session_token_with_remember(&self, remember: bool) -> String {
        let cfg = self.config.config();
        let ttl = if remember {
            SESSION_TTL_REMEMBER_SECS
        } else {
            SESSION_TTL_EPHEMERAL_SECS
        };
        let exp = now_unix_secs() + ttl;
        let nonce = generate_hex_secret(12);
        let payload = format!("{}.{}", exp, nonce);
        let sig = sign_payload(&cfg.signing_secret, &payload);
        format!("{}.{}", payload, sig)
    }

    pub fn verify_session_token(&self, token: &str) -> bool {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() != 3 {
            return false;
        }
        let exp: u64 = match parts[0].parse() {
            Ok(v) => v,
            Err(_) => return false,
        };
        if exp < now_unix_secs() {
            return false;
        }
        let cfg = self.config.config();
        let payload = format!("{}.{}", parts[0], parts[1]);
        let expected = sign_payload(&cfg.signing_secret, &payload);
        constant_time_eq(parts[2].as_bytes(), expected.as_bytes())
    }

    pub fn generate_pairing_code(&self) -> PairingCodeInfo {
        let mut guard = self.pairing_codes.lock().unwrap();
        let now = Instant::now();
        guard.retain(|_, exp| *exp > now);
        while guard.len() >= 5 {
            if let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, exp)| *exp)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest_key);
            } else {
                break;
            }
        }
        let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000u32));
        guard.insert(code.clone(), now + Duration::from_secs(PAIRING_TTL_SECS));
        PairingCodeInfo {
            code,
            expires_in_secs: PAIRING_TTL_SECS,
        }
    }

    pub fn verify_credential(&self, password: Option<&str>, pairing_code: Option<&str>) -> bool {
        if let Some(code) = pairing_code {
            let trimmed = code.trim();
            if !trimmed.is_empty() {
                let mut guard = self.pairing_codes.lock().unwrap();
                let now = Instant::now();
                guard.retain(|_, exp| *exp > now);
                if guard.remove(trimmed).is_some() {
                    return true;
                }
            }
        }
        if let Some(pass) = password {
            if self.config.verify_password(pass) {
                return true;
            }
        }
        false
    }

    pub fn is_request_authenticated(
        &self,
        headers: &HeaderMap,
        query_token: Option<&str>,
        peer_ip: IpAddr,
    ) -> bool {
        if peer_ip.is_loopback() && self.allow_local_no_auth() {
            return true;
        }
        if let Some(token) = extract_token_from_headers(headers) {
            if self.verify_session_token(&token) {
                return true;
            }
        }
        if let Some(token) = query_token {
            if self.verify_session_token(token) {
                return true;
            }
        }
        false
    }

    pub fn build_session_cookie(&self, token: &str, remember: bool) -> HeaderValue {
        let cookie = if remember {
            format!(
                "{}={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
                SESSION_COOKIE_NAME, token, SESSION_TTL_REMEMBER_SECS
            )
        } else {
            format!(
                "{}={}; HttpOnly; SameSite=Lax; Path=/",
                SESSION_COOKIE_NAME, token
            )
        };
        HeaderValue::from_str(&cookie).unwrap()
    }

    pub fn build_clear_cookie(&self) -> HeaderValue {
        HeaderValue::from_str(&format!(
            "{}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0",
            SESSION_COOKIE_NAME
        ))
        .unwrap()
    }
}

pub fn extract_token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(auth_val) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(token) = auth_val.strip_prefix("Bearer ").or_else(|| auth_val.strip_prefix("bearer ")) {
            let trimmed = token.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    if let Some(cookie_val) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie_val.split(';') {
            let trimmed = part.trim();
            if let Some(val) = trimmed.strip_prefix(&format!("{}=", SESSION_COOKIE_NAME)) {
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn sign_payload(secret: &str, payload: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts key of any size");
    mac.update(payload.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn is_private_or_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4.is_loopback() || v4.is_private() || v4.is_link_local();
            }
            if v6.is_loopback() {
                return true;
            }
            let first = v6.segments()[0];
            // Unique Local Address (fc00::/7) or Link-Local (fe80::/10)
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

pub fn discover_lan_interfaces(port: u16, include_cellular: bool) -> Vec<LanInterface> {
    let mut results = Vec::new();

    #[cfg(unix)]
    {
        if let Ok(output) = std::process::Command::new("ip")
            .args(["-4", "-o", "addr", "show", "scope", "global"])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                for line in text.lines() {
                    // Format: "14: wlan0    inet 192.168.1.50/24 brd ... scope global wlan0"
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 4 {
                        let iface = parts[1].trim_end_matches(':').to_string();
                        if iface.starts_with("ds-") || iface.starts_with("docker") || iface.starts_with("veth") {
                            continue;
                        }
                        let is_cellular = iface.starts_with("rmnet")
                            || iface.starts_with("ccmni")
                            || iface.starts_with("pdp");
                        if is_cellular && !include_cellular {
                            continue;
                        }
                        if let Some(inet_idx) = parts.iter().position(|p| *p == "inet") {
                            if let Some(cidr) = parts.get(inet_idx + 1) {
                                let ip = cidr.split('/').next().unwrap_or("").to_string();
                                if !ip.is_empty() && !ip.starts_with("127.") && !ip.starts_with("172.28.") {
                                    results.push(LanInterface {
                                        interface: iface,
                                        url: format!("http://{}:{}", ip, port),
                                        ip,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if results.is_empty() {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect("8.8.8.8:80").is_ok() {
                if let Ok(local) = sock.local_addr() {
                    let ip = local.ip().to_string();
                    if !local.ip().is_loopback() {
                        results.push(LanInterface {
                            interface: "default".to_string(),
                            url: format!("http://{}:{}", ip, port),
                            ip,
                        });
                    }
                }
            }
        }
    }

    // Prioritize reachable LAN interfaces for Android users:
    // Wi-Fi / Hotspot -> USB tethering / Ethernet -> VPN -> other -> Cellular (rmnet/ccmni)
    results.sort_by_key(|item| {
        let name = item.interface.as_str();
        if name.starts_with("wlan") || name.starts_with("wifi") || name.starts_with("swlan") || name.starts_with("ap") {
            0
        } else if name.starts_with("rndis") || name.starts_with("usb") || name.starts_with("ncm") || name.starts_with("eth") || name.starts_with("en") {
            1
        } else if name.starts_with("tailscale") || name.starts_with("wg") || name.starts_with("tun") {
            2
        } else if name.starts_with("rmnet") || name.starts_with("ccmni") || name.starts_with("pdp") {
            9
        } else {
            5
        }
    });
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn token_and_pairing_code_lifecycle() {
        let dir = std::env::temp_dir().join(format!("ds_console_auth_{}", Uuid::new_v4()));
        let (cfg, _) =
            ConfigStore::load_or_init(dir.clone(), Some(7681), Some(true), Some("hunter2".into()))
                .unwrap();
        let auth = AuthService::new(Arc::new(cfg));

        let token = auth.issue_session_token();
        assert!(auth.verify_session_token(&token));
        assert!(!auth.verify_session_token("invalid.token.here"));

        let pairing = auth.generate_pairing_code();
        assert_eq!(pairing.code.len(), 6);
        assert!(auth.verify_credential(None, Some(&pairing.code)));
        // Single-use: second attempt must fail
        assert!(!auth.verify_credential(None, Some(&pairing.code)));
        // Password still works
        assert!(auth.verify_credential(Some("hunter2"), None));
        assert!(!auth.verify_credential(Some("wrong"), None));

        let _ = fs::remove_dir_all(&dir);
    }
}
