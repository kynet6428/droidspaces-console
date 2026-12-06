use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContainerInfo {
    pub name: String,
    pub status: String,
    pub distribution: Option<String>,
    pub hostname: Option<String>,
    pub ip: Option<String>,
    pub pid: Option<u32>,
    pub uptime: Option<String>,
    pub cpu_usage: Option<String>,
    pub memory_usage: Option<String>,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShowResponse {
    pub total: usize,
    pub ram_total_kb: Option<u64>,
    pub running: Vec<ContainerInfo>,
    pub mock_mode: bool,
}

#[derive(Debug, Clone)]
pub enum DroidspacesBackend {
    Real { bin_path: PathBuf },
    Mock,
}

impl DroidspacesBackend {
    pub fn detect_real(override_path: Option<PathBuf>) -> Self {
        if let Some(p) = override_path {
            return Self::Real { bin_path: p };
        }
        let candidates = [
            "/data/local/Droidspaces/bin/droidspaces",
            "/system/bin/droidspaces",
            "/usr/local/bin/droidspaces",
            "droidspaces",
        ];
        for cand in candidates {
            let p = PathBuf::from(cand);
            if p.is_absolute() && p.exists() {
                return Self::Real { bin_path: p };
            }
        }
        Self::Real {
            bin_path: PathBuf::from("/data/local/Droidspaces/bin/droidspaces"),
        }
    }

    pub fn is_mock(&self) -> bool {
        matches!(self, Self::Mock)
    }

    pub fn bin_path(&self) -> Option<&PathBuf> {
        match self {
            Self::Real { bin_path } => Some(bin_path),
            Self::Mock => None,
        }
    }

    pub async fn list_running(&self) -> Result<ShowResponse, String> {
        match self {
            Self::Mock => Ok(mock_show_response()),
            Self::Real { bin_path } => {
                let output = Command::new(bin_path)
                    .args(["--json", "show"])
                    .output()
                    .await
                    .map_err(|e| format!("failed to execute {}: {}", bin_path.display(), e))?;

                let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

                if !output.status.success() && stdout.is_empty() {
                    return Err(format!(
                        "droidspaces show failed ({}): {}",
                        output.status, stderr
                    ));
                }

                parse_show_json(&stdout, false)
            }
        }
    }

    pub async fn list_users(&self, container: &str) -> Result<Vec<String>, String> {
        validate_container_name(container)?;
        match self {
            Self::Mock => Ok(vec!["root".to_string(), "ubuntu".to_string(), "dev".to_string()]),
            Self::Real { .. } => {
                let script = r#"awk -F: '($1=="root" || ($3>=1000 && $3<65534)) && $7 !~ /(nologin|false)$/ {print $1}' /etc/passwd 2>/dev/null || echo root"#;
                let out = self
                    .run_command(container, None, &["sh", "-c", script], None)
                    .await?;
                let mut users: Vec<String> = String::from_utf8_lossy(&out)
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty() && validate_username(l).is_ok())
                    .collect();
                if !users.iter().any(|u| u == "root") {
                    users.insert(0, "root".to_string());
                }
                users.dedup();
                Ok(users)
            }
        }
    }

    pub async fn run_command(
        &self,
        container: &str,
        user: Option<&str>,
        args: &[&str],
        stdin_bytes: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        validate_container_name(container)?;
        if let Some(u) = user {
            validate_username(u)?;
        }

        match self {
            Self::Mock => Err("run_command is handled via mock helpers".to_string()),
            Self::Real { bin_path } => {
                let mut cmd = Command::new(bin_path);
                cmd.arg(format!("--name={}", container));
                if let Some(u) = user {
                    cmd.arg(format!("--user={}", u));
                }
                if stdin_bytes.is_some() {
                    cmd.arg("--stdin");
                }
                cmd.arg("run").arg("--");
                for a in args {
                    cmd.arg(a);
                }
                cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
                if stdin_bytes.is_some() {
                    cmd.stdin(Stdio::piped());
                } else {
                    cmd.stdin(Stdio::null());
                }

                let mut child = cmd
                    .spawn()
                    .map_err(|e| format!("failed to spawn droidspaces run: {}", e))?;

                if let Some(data) = stdin_bytes {
                    if let Some(mut stdin) = child.stdin.take() {
                        stdin
                            .write_all(data)
                            .await
                            .map_err(|e| format!("failed to write stdin: {}", e))?;
                        stdin
                            .shutdown()
                            .await
                            .map_err(|e| format!("failed to close stdin: {}", e))?;
                    }
                }

                let output = child
                    .wait_with_output()
                    .await
                    .map_err(|e| format!("failed to wait on droidspaces run: {}", e))?;

                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    return Err(if stderr.is_empty() {
                        format!("command exited with {}", output.status)
                    } else {
                        stderr
                    });
                }

                Ok(output.stdout)
            }
        }
    }

    pub fn spawn_stream_command(
        &self,
        container: &str,
        args: &[&str],
        with_stdin: bool,
    ) -> Result<tokio::process::Child, String> {
        validate_container_name(container)?;
        match self {
            Self::Mock => Err("mock mode does not spawn real child".to_string()),
            Self::Real { bin_path } => {
                let mut cmd = Command::new(bin_path);
                cmd.arg(format!("--name={}", container));
                if with_stdin {
                    cmd.arg("--stdin");
                }
                cmd.arg("run").arg("--");
                for a in args {
                    cmd.arg(a);
                }
                cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
                if with_stdin {
                    cmd.stdin(Stdio::piped());
                } else {
                    cmd.stdin(Stdio::null());
                }
                cmd.spawn()
                    .map_err(|e| format!("failed to spawn droidspaces command: {}", e))
            }
        }
    }
}

pub fn validate_container_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 64 {
        return Err("invalid container name length".to_string());
    }
    if name.starts_with('-') {
        return Err("container name cannot start with '-'".to_string());
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err("container name contains invalid characters".to_string());
    }
    Ok(())
}

pub fn validate_username(user: &str) -> Result<(), String> {
    if user.is_empty() || user.len() > 64 {
        return Err("invalid username length".to_string());
    }
    if user.starts_with('-') {
        return Err("username cannot start with '-'".to_string());
    }
    if !user
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err("username contains invalid characters".to_string());
    }
    Ok(())
}

pub fn parse_show_json(raw_text: &str, mock_mode: bool) -> Result<ShowResponse, String> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Ok(ShowResponse {
            total: 0,
            ram_total_kb: None,
            running: Vec::new(),
            mock_mode,
        });
    }

    // Some CLI builds might print log lines like "[*] ..." before the JSON payload.
    let val: Value = if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        v
    } else {
        let mut parsed_val = None;
        let mut last_err = String::new();
        for (idx, ch) in trimmed.char_indices() {
            if ch == '{' || ch == '[' {
                // Only consider JSON candidates at start of text or right after a newline
                if idx == 0 || trimmed.as_bytes()[idx - 1] == b'\n' {
                    match serde_json::from_str::<Value>(&trimmed[idx..]) {
                        Ok(v) => {
                            parsed_val = Some(v);
                            break;
                        }
                        Err(e) => last_err = e.to_string(),
                    }
                }
            }
        }
        parsed_val.ok_or_else(|| {
            format!(
                "invalid JSON from droidspaces show ({}): {}",
                last_err, trimmed
            )
        })?
    };

    let (total, ram_total_kb, items) = match &val {
        Value::Object(map) => {
            let arr = map
                .get("running")
                .or_else(|| map.get("containers"))
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let total = map
                .get("total")
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
                .unwrap_or(arr.len());
            let ram_total_kb = map.get("ram_total_kb").and_then(|v| v.as_u64());
            (total, ram_total_kb, arr)
        }
        Value::Array(arr) => (arr.len(), None, arr.clone()),
        _ => return Err("unexpected JSON root type from droidspaces show".to_string()),
    };

    let mut running = Vec::with_capacity(items.len());
    for item in items {
        if let Some(info) = parse_container_value(item) {
            running.push(info);
        }
    }

    Ok(ShowResponse {
        total,
        ram_total_kb,
        running,
        mock_mode,
    })
}

fn parse_container_value(val: Value) -> Option<ContainerInfo> {
    let obj = val.as_object()?;
    let name = pick_str(obj, &["name", "container", "id"])?;
    let status = pick_str(obj, &["status", "state"]).unwrap_or_else(|| "running".to_string());
    let distribution = pick_str(obj, &["distribution", "distro", "os", "pretty_name"]);
    let hostname = pick_str(obj, &["hostname", "host"]);
    let ip = pick_str(obj, &["ip", "ipv4", "ip_address", "nat_ip"]);
    let pid = obj
        .get("pid")
        .or_else(|| obj.get("init_pid"))
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);
    let uptime = pick_uptime(obj);
    let cpu_usage = pick_cpu(obj);
    let memory_usage = pick_memory(obj);

    Some(ContainerInfo {
        name,
        status,
        distribution,
        hostname,
        ip,
        pid,
        uptime,
        cpu_usage,
        memory_usage,
        raw: val,
    })
}

fn pick_str(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(s) = v.as_str() {
                let t = s.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

fn pick_uptime(obj: &serde_json::Map<String, Value>) -> Option<String> {
    if let Some(s) = pick_str(obj, &["uptime", "uptime_str"]) {
        return Some(s);
    }
    let secs = obj
        .get("uptime_sec")
        .or_else(|| obj.get("uptime_secs"))
        .or_else(|| obj.get("uptime"))
        .and_then(|v| v.as_u64())?;
    Some(format_duration(secs))
}

fn pick_cpu(obj: &serde_json::Map<String, Value>) -> Option<String> {
    if let Some(s) = pick_str(obj, &["cpu_usage", "cpu", "cpu_pct"]) {
        return Some(s);
    }
    if let Some(permill) = obj.get("cpu_permill").and_then(|v| v.as_f64()) {
        return Some(format!("{:.1}%", permill / 10.0));
    }
    let num = obj
        .get("cpu_percent")
        .or_else(|| obj.get("cpu_usage"))
        .or_else(|| obj.get("cpu"))
        .and_then(|v| v.as_f64())?;
    Some(format!("{:.1}%", num))
}

fn pick_memory(obj: &serde_json::Map<String, Value>) -> Option<String> {
    if let Some(s) = pick_str(obj, &["memory_usage", "ram_usage", "mem", "memory"]) {
        return Some(s);
    }
    if let Some(kb) = obj
        .get("ram_used_kb")
        .or_else(|| obj.get("ram_kb"))
        .or_else(|| obj.get("memory_kb"))
        .or_else(|| obj.get("mem_kb"))
        .or_else(|| obj.get("rss_kb"))
        .and_then(|v| v.as_u64())
    {
        return Some(format_kb(kb));
    }
    if let Some(mb) = obj
        .get("ram_mb")
        .or_else(|| obj.get("memory_mb"))
        .and_then(|v| v.as_f64())
    {
        return Some(format!("{:.0} MB", mb));
    }
    None
}

fn format_duration(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{}d {}h", days, hours)
    } else if hours > 0 {
        format!("{}h {}m", hours, mins)
    } else if mins > 0 {
        format!("{}m {}s", mins, secs % 60)
    } else {
        format!("{}s", secs)
    }
}

fn format_kb(kb: u64) -> String {
    if kb >= 1024 * 1024 {
        format!("{:.2} GB", kb as f64 / (1024.0 * 1024.0))
    } else if kb >= 1024 {
        format!("{:.0} MB", kb as f64 / 1024.0)
    } else {
        format!("{} KB", kb)
    }
}

fn mock_show_response() -> ShowResponse {
    let sample = serde_json::json!({
        "total": 2,
        "ram_total_kb": 11434056,
        "running": [
            {
                "name": "ubuntu-dev",
                "status": "running",
                "distribution": "Ubuntu 24.04 LTS",
                "hostname": "ubuntu-dev",
                "ip": "172.28.0.2",
                "pid": 14820,
                "uptime": "3h 18m",
                "cpu_usage": "1.4%",
                "memory_usage": "216 MB"
            },
            {
                "name": "alpine-net",
                "status": "running",
                "distribution": "Alpine Linux 3.21",
                "hostname": "alpine-net",
                "ip": "172.28.0.3",
                "pid": 15904,
                "uptime": "1d 4h",
                "cpu_usage": "0.2%",
                "memory_usage": "32 MB"
            }
        ]
    });
    parse_show_json(&sample.to_string(), true).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_empty_v7_output() {
        let raw = r#"{"total":1,"ram_total_kb":11434056,"running":[]}"#;
        let parsed = parse_show_json(raw, false).unwrap();
        assert_eq!(parsed.total, 1);
        assert_eq!(parsed.ram_total_kb, Some(11434056));
        assert!(parsed.running.is_empty());
    }

    #[test]
    fn parses_numeric_metrics_and_prefix_noise() {
        let raw = "[*] scanning...\n{\"total\":2,\"ram_total_kb\":8192000,\"running\":[{\"name\":\"test\",\"distro\":\"Debian 12\",\"ipv4\":\"172.28.0.5\",\"pid\":4242,\"uptime_sec\":3720,\"cpu_percent\":2.5,\"ram_kb\":131072}]}";
        let parsed = parse_show_json(raw, false).unwrap();
        assert_eq!(parsed.running.len(), 1);
        let c = &parsed.running[0];
        assert_eq!(c.name, "test");
        assert_eq!(c.distribution.as_deref(), Some("Debian 12"));
        assert_eq!(c.ip.as_deref(), Some("172.28.0.5"));
        assert_eq!(c.pid, Some(4242));
        assert_eq!(c.uptime.as_deref(), Some("1h 2m"));
        assert_eq!(c.cpu_usage.as_deref(), Some("2.5%"));
        assert_eq!(c.memory_usage.as_deref(), Some("128 MB"));
    }

    #[test]
    fn rejects_unsafe_container_names() {
        assert!(validate_container_name("ubuntu-24.04_dev").is_ok());
        assert!(validate_container_name("-rf").is_err());
        assert!(validate_container_name("a;rm -rf /").is_err());
        assert!(validate_container_name("../etc").is_err());
    }
}
