use hmac::{Hmac, Mac};
use rand::distributions::Alphanumeric;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

const HASH_ROUNDS: usize = 20_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub port: u16,
    pub lan_enabled: bool,
    #[serde(default)]
    pub allow_public_access: bool,
    pub allow_local_no_auth: bool,
    pub password_salt: String,
    pub password_hash: String,
    pub signing_secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub command: String,
    pub category: String,
    #[serde(default = "default_true")]
    pub auto_enter: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct SnippetInput {
    pub name: String,
    pub command: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default = "default_true")]
    pub auto_enter: bool,
}

fn default_category() -> String {
    "General".to_string()
}

pub struct ConfigStore {
    data_dir: PathBuf,
    config: RwLock<AppConfig>,
    snippets: RwLock<Vec<Snippet>>,
}

impl ConfigStore {
    pub fn load_or_init(
        data_dir: PathBuf,
        port_override: Option<u16>,
        lan_override: Option<bool>,
        password_override: Option<String>,
    ) -> Result<(Self, Option<String>), String> {
        fs::create_dir_all(&data_dir)
            .map_err(|e| format!("failed to create data dir {}: {}", data_dir.display(), e))?;

        let config_path = data_dir.join("config.json");
        let init_pass_path = data_dir.join("initial_password.txt");
        let mut generated_password: Option<String> = None;

        let mut cfg = if config_path.exists() {
            let raw = fs::read_to_string(&config_path)
                .map_err(|e| format!("failed to read config.json: {}", e))?;
            serde_json::from_str::<AppConfig>(&raw)
                .map_err(|e| format!("failed to parse config.json: {}", e))?
        } else {
            let initial_pass = password_override.clone().unwrap_or_else(generate_password);
            let salt = generate_hex_secret(16);
            let hash = hash_password(&initial_pass, &salt);
            let signing_secret = generate_hex_secret(32);

            if password_override.is_none() {
                generated_password = Some(initial_pass.clone());
                let _ = write_secret_file(&init_pass_path, &format!("{}\n", initial_pass));
            }

            AppConfig {
                port: port_override.unwrap_or(7681),
                lan_enabled: lan_override.unwrap_or(true),
                allow_public_access: false,
                allow_local_no_auth: false,
                password_salt: salt,
                password_hash: hash,
                signing_secret,
            }
        };

        let mut dirty = !config_path.exists();
        if let Some(p) = port_override {
            if cfg.port != p {
                cfg.port = p;
                dirty = true;
            }
        }
        if let Some(lan) = lan_override {
            if cfg.lan_enabled != lan {
                cfg.lan_enabled = lan;
                dirty = true;
            }
        }
        if let Some(pass) = password_override {
            if !verify_password(&pass, &cfg.password_salt, &cfg.password_hash) {
                let salt = generate_hex_secret(16);
                cfg.password_hash = hash_password(&pass, &salt);
                cfg.password_salt = salt;
                let _ = fs::remove_file(&init_pass_path);
                dirty = true;
            }
        }

        if dirty {
            atomic_write_json(&config_path, &cfg)?;
        }

        let snippets_path = data_dir.join("snippets.json");
        let snippets = if snippets_path.exists() {
            let raw = fs::read_to_string(&snippets_path)
                .map_err(|e| format!("failed to read snippets.json: {}", e))?;
            serde_json::from_str::<Vec<Snippet>>(&raw).unwrap_or_else(|_| default_snippets())
        } else {
            let defaults = default_snippets();
            atomic_write_json(&snippets_path, &defaults)?;
            defaults
        };

        Ok((
            Self {
                data_dir,
                config: RwLock::new(cfg),
                snippets: RwLock::new(snippets),
            },
            generated_password,
        ))
    }

    pub fn config(&self) -> AppConfig {
        self.config.read().unwrap().clone()
    }

    pub fn set_lan_enabled(&self, enabled: bool) -> Result<AppConfig, String> {
        let updated = {
            let mut guard = self.config.write().unwrap();
            guard.lan_enabled = enabled;
            if !enabled {
                guard.allow_public_access = false;
            }
            guard.clone()
        };
        atomic_write_json(&self.data_dir.join("config.json"), &updated)?;
        Ok(updated)
    }

    pub fn set_allow_public_access(&self, enabled: bool) -> Result<AppConfig, String> {
        let updated = {
            let mut guard = self.config.write().unwrap();
            guard.allow_public_access = enabled;
            if enabled {
                guard.lan_enabled = true;
            }
            guard.clone()
        };
        atomic_write_json(&self.data_dir.join("config.json"), &updated)?;
        Ok(updated)
    }

    pub fn rotate_signing_secret(&self) -> Result<(), String> {
        let updated = {
            let mut guard = self.config.write().unwrap();
            guard.signing_secret = generate_hex_secret(32);
            guard.clone()
        };
        atomic_write_json(&self.data_dir.join("config.json"), &updated)?;
        Ok(())
    }

    pub fn set_password(&self, new_password: &str) -> Result<(), String> {
        if new_password.len() < 4 {
            return Err("password must be at least 4 characters".to_string());
        }
        let updated = {
            let mut guard = self.config.write().unwrap();
            let salt = generate_hex_secret(16);
            guard.password_hash = hash_password(new_password, &salt);
            guard.password_salt = salt;
            guard.signing_secret = generate_hex_secret(32);
            guard.clone()
        };
        atomic_write_json(&self.data_dir.join("config.json"), &updated)?;
        let _ = fs::remove_file(self.data_dir.join("initial_password.txt"));
        Ok(())
    }

    pub fn verify_password(&self, candidate: &str) -> bool {
        let guard = self.config.read().unwrap();
        verify_password(candidate, &guard.password_salt, &guard.password_hash)
    }

    pub fn read_initial_password(&self) -> Option<String> {
        let path = self.data_dir.join("initial_password.txt");
        fs::read_to_string(path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn list_snippets(&self) -> Vec<Snippet> {
        self.snippets.read().unwrap().clone()
    }

    pub fn create_snippet(&self, input: SnippetInput) -> Result<Snippet, String> {
        let name = input.name.trim();
        let command = input.command.trim();
        if name.is_empty() || command.is_empty() {
            return Err("snippet name and command cannot be empty".to_string());
        }
        let snippet = Snippet {
            id: Uuid::new_v4().to_string(),
            name: name.to_string(),
            command: command.to_string(),
            category: if input.category.trim().is_empty() {
                "General".to_string()
            } else {
                input.category.trim().to_string()
            },
            auto_enter: input.auto_enter,
        };
        let snapshot = {
            let mut guard = self.snippets.write().unwrap();
            guard.push(snippet.clone());
            guard.clone()
        };
        atomic_write_json(&self.data_dir.join("snippets.json"), &snapshot)?;
        Ok(snippet)
    }

    pub fn update_snippet(&self, id: &str, input: SnippetInput) -> Result<Option<Snippet>, String> {
        let name = input.name.trim();
        let command = input.command.trim();
        if name.is_empty() || command.is_empty() {
            return Err("snippet name and command cannot be empty".to_string());
        }
        let mut updated_item = None;
        let snapshot = {
            let mut guard = self.snippets.write().unwrap();
            for item in guard.iter_mut() {
                if item.id == id {
                    item.name = name.to_string();
                    item.command = command.to_string();
                    item.category = if input.category.trim().is_empty() {
                        "General".to_string()
                    } else {
                        input.category.trim().to_string()
                    };
                    item.auto_enter = input.auto_enter;
                    updated_item = Some(item.clone());
                    break;
                }
            }
            guard.clone()
        };
        if updated_item.is_some() {
            atomic_write_json(&self.data_dir.join("snippets.json"), &snapshot)?;
        }
        Ok(updated_item)
    }

    pub fn delete_snippet(&self, id: &str) -> Result<bool, String> {
        let (removed, snapshot) = {
            let mut guard = self.snippets.write().unwrap();
            let before = guard.len();
            guard.retain(|s| s.id != id);
            (guard.len() != before, guard.clone())
        };
        if removed {
            atomic_write_json(&self.data_dir.join("snippets.json"), &snapshot)?;
        }
        Ok(removed)
    }
}

pub fn hash_password(password: &str, salt: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(salt.as_bytes()).expect("HMAC accepts key of any size");
    mac.update(password.as_bytes());
    let mut state = mac.finalize().into_bytes();
    for _ in 0..HASH_ROUNDS {
        let mut step =
            HmacSha256::new_from_slice(salt.as_bytes()).expect("HMAC accepts key of any size");
        step.update(&state);
        state = step.finalize().into_bytes();
    }
    hex::encode(state)
}

pub fn verify_password(candidate: &str, salt: &str, expected_hex: &str) -> bool {
    let computed = hash_password(candidate, salt);
    constant_time_eq(computed.as_bytes(), expected_hex.as_bytes())
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn generate_hex_secret(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    rand::thread_rng().fill(&mut buf[..]);
    hex::encode(buf)
}

fn generate_password() -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(10)
        .map(char::from)
        .collect()
}

fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| format!("failed to serialize json: {}", e))?;
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, json)
        .map_err(|e| format!("failed to write {}: {}", tmp_path.display(), e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp_path, path)
        .map_err(|e| format!("failed to replace {}: {}", path.display(), e))?;
    Ok(())
}

fn write_secret_file(path: &Path, content: &str) -> Result<(), String> {
    fs::write(path, content).map_err(|e| format!("failed to write {}: {}", path.display(), e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn default_snippets() -> Vec<Snippet> {
    vec![
        Snippet {
            id: "builtin-sys-failed".to_string(),
            name: "检查失败服务".to_string(),
            command: "systemctl --failed".to_string(),
            category: "System".to_string(),
            auto_enter: true,
        },
        Snippet {
            id: "builtin-journal".to_string(),
            name: "最新系统日志".to_string(),
            command: "journalctl -n 50 --no-pager".to_string(),
            category: "Logs".to_string(),
            auto_enter: true,
        },
        Snippet {
            id: "builtin-ip".to_string(),
            name: "查看网络接口".to_string(),
            command: "ip -br a".to_string(),
            category: "Network".to_string(),
            auto_enter: true,
        },
        Snippet {
            id: "builtin-ports".to_string(),
            name: "监听端口列表".to_string(),
            command: "ss -tulpn".to_string(),
            category: "Network".to_string(),
            auto_enter: true,
        },
        Snippet {
            id: "builtin-disk".to_string(),
            name: "磁盘空间".to_string(),
            command: "df -h".to_string(),
            category: "System".to_string(),
            auto_enter: true,
        },
        Snippet {
            id: "builtin-procs".to_string(),
            name: "进程列表".to_string(),
            command: "ps aux --sort=-%mem | head -n 20".to_string(),
            category: "System".to_string(),
            auto_enter: true,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_hash_and_verify_roundtrip() {
        let salt = generate_hex_secret(16);
        let hash = hash_password("s3cr3t!", &salt);
        assert!(verify_password("s3cr3t!", &salt, &hash));
        assert!(!verify_password("wrong", &salt, &hash));
    }

    #[test]
    fn snippets_crud_persists_to_disk() {
        let dir = std::env::temp_dir().join(format!("ds_console_cfg_{}", Uuid::new_v4()));
        let (store, generated) =
            ConfigStore::load_or_init(dir.clone(), Some(7681), Some(true), Some("pass123".into()))
                .unwrap();
        assert!(generated.is_none());
        assert!(store.verify_password("pass123"));
        let created = store
            .create_snippet(SnippetInput {
                name: "Test".into(),
                command: "echo hi".into(),
                category: "Dev".into(),
                auto_enter: true,
            })
            .unwrap();
        assert!(store.list_snippets().iter().any(|s| s.id == created.id));

        let updated = store
            .update_snippet(
                &created.id,
                SnippetInput {
                    name: "Test 2".into(),
                    command: "echo hello".into(),
                    category: "Dev".into(),
                    auto_enter: false,
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(updated.name, "Test 2");
        assert!(!updated.auto_enter);

        assert!(store.delete_snippet(&created.id).unwrap());
        assert!(!store.list_snippets().iter().any(|s| s.id == created.id));
        let _ = fs::remove_dir_all(&dir);
    }
}
