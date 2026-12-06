use crate::droidspaces::{validate_container_name, validate_username, DroidspacesBackend};
use crate::pty::{spawn_container_pty, PtyEvent, PtyHandle};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;
use uuid::Uuid;

const RING_BUFFER_LIMIT: usize = 256 * 1024;
const BROADCAST_CAPACITY: usize = 256;

#[derive(Debug, Clone, Serialize)]
pub struct SessionInfo {
    pub id: String,
    pub container: String,
    pub user: String,
    pub created_at: u64,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone)]
pub enum SessionBroadcast {
    Output(Vec<u8>),
    Exit(Option<i32>),
}

struct SessionInner {
    info: SessionInfo,
    ring_buffer: VecDeque<u8>,
}

pub struct TerminalSession {
    pty: Arc<dyn PtyHandle>,
    inner: Mutex<SessionInner>,
    tx: broadcast::Sender<SessionBroadcast>,
}

impl TerminalSession {
    pub fn info(&self) -> SessionInfo {
        self.inner.lock().unwrap().info.clone()
    }

    pub fn attach(&self) -> (Vec<u8>, SessionInfo, broadcast::Receiver<SessionBroadcast>) {
        let guard = self.inner.lock().unwrap();
        let snapshot: Vec<u8> = guard.ring_buffer.iter().copied().collect();
        let info = guard.info.clone();
        let rx = self.tx.subscribe();
        (snapshot, info, rx)
    }

    pub fn write_input(&self, data: &[u8]) -> Result<(), String> {
        self.pty.write_input(data)
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        let clamped_cols = cols.clamp(20, 400);
        let clamped_rows = rows.clamp(5, 200);
        self.pty.resize(clamped_cols, clamped_rows)?;
        let mut guard = self.inner.lock().unwrap();
        guard.info.cols = clamped_cols;
        guard.info.rows = clamped_rows;
        Ok(())
    }

    pub fn kill(&self) {
        self.pty.kill();
    }

    fn push_output(&self, chunk: Vec<u8>) {
        {
            let mut guard = self.inner.lock().unwrap();
            let buf = &mut guard.ring_buffer;
            for &b in &chunk {
                buf.push_back(b);
            }
            if buf.len() > RING_BUFFER_LIMIT {
                let excess = buf.len() - RING_BUFFER_LIMIT;
                buf.drain(..excess);
            }
        }
        let _ = self.tx.send(SessionBroadcast::Output(chunk));
    }

    fn mark_exited(&self, code: Option<i32>) {
        {
            let mut guard = self.inner.lock().unwrap();
            guard.info.running = false;
            guard.info.exit_code = code;
        }
        let _ = self.tx.send(SessionBroadcast::Exit(code));
    }
}

pub struct SessionManager {
    backend: DroidspacesBackend,
    sessions: Mutex<HashMap<String, Arc<TerminalSession>>>,
}

impl SessionManager {
    pub fn new(backend: DroidspacesBackend) -> Self {
        Self {
            backend,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub fn create_session(
        &self,
        container: &str,
        user: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> Result<SessionInfo, String> {
        validate_container_name(container)?;
        let resolved_user = match user {
            Some(u) if !u.trim().is_empty() => {
                let trimmed = u.trim();
                validate_username(trimmed)?;
                trimmed.to_string()
            }
            _ => "root".to_string(),
        };
        let clamped_cols = cols.clamp(20, 400);
        let clamped_rows = rows.clamp(5, 200);

        let (pty, mut rx) = spawn_container_pty(
            &self.backend,
            container,
            Some(&resolved_user),
            clamped_cols,
            clamped_rows,
        )?;

        let id = Uuid::new_v4().to_string();
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let info = SessionInfo {
            id: id.clone(),
            container: container.to_string(),
            user: resolved_user,
            created_at,
            running: true,
            exit_code: None,
            cols: clamped_cols,
            rows: clamped_rows,
        };

        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        let session = Arc::new(TerminalSession {
            pty,
            inner: Mutex::new(SessionInner {
                info: info.clone(),
                ring_buffer: VecDeque::with_capacity(8192),
            }),
            tx,
        });

        {
            let mut guard = self.sessions.lock().unwrap();
            guard.insert(id, session.clone());
        }

        // Background pump keeps draining PTY even when zero WebSockets are connected.
        tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                match ev {
                    PtyEvent::Output(bytes) => session.push_output(bytes),
                    PtyEvent::Exit(code) => {
                        session.mark_exited(code);
                        break;
                    }
                }
            }
        });

        Ok(info)
    }

    pub fn list_sessions(&self) -> Vec<SessionInfo> {
        let guard = self.sessions.lock().unwrap();
        let mut items: Vec<SessionInfo> = guard.values().map(|s| s.info()).collect();
        items.sort_by_key(|s| s.created_at);
        items
    }

    pub fn get_session(&self, id: &str) -> Option<Arc<TerminalSession>> {
        self.sessions.lock().unwrap().get(id).cloned()
    }

    pub fn close_session(&self, id: &str) -> bool {
        let removed = self.sessions.lock().unwrap().remove(id);
        if let Some(sess) = removed {
            sess.kill();
            true
        } else {
            false
        }
    }

    pub fn close_all(&self) {
        let all: Vec<Arc<TerminalSession>> = {
            let mut guard = self.sessions.lock().unwrap();
            guard.drain().map(|(_, v)| v).collect()
        };
        for sess in all {
            sess.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::{sleep, Duration};

    #[tokio::test]
    async fn mock_session_persists_output_in_ring_buffer() {
        let mgr = SessionManager::new(DroidspacesBackend::Mock);
        let info = mgr
            .create_session("ubuntu-dev", Some("root"), 100, 30)
            .unwrap();
        assert_eq!(info.container, "ubuntu-dev");
        assert!(info.running);

        let sess = mgr.get_session(&info.id).unwrap();
        sess.write_input(b"echo hello_ring\n").unwrap();
        sleep(Duration::from_millis(60)).await;

        let (snapshot, latest_info, _rx) = sess.attach();
        let text = String::from_utf8_lossy(&snapshot);
        assert!(text.contains("hello_ring"), "snapshot was: {}", text);
        assert!(latest_info.running);

        sess.resize(120, 40).unwrap();
        assert_eq!(sess.info().cols, 120);
        assert_eq!(sess.info().rows, 40);

        assert!(mgr.close_session(&info.id));
        assert!(mgr.get_session(&info.id).is_none());
    }
}
