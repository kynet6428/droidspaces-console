use super::{PtyEvent, PtyHandle};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

struct MockPtyState {
    line_buf: String,
    container: String,
    user: String,
    cols: u16,
    rows: u16,
    closed: bool,
}

struct MockPtyHandle {
    state: Mutex<MockPtyState>,
    tx: mpsc::UnboundedSender<PtyEvent>,
}

impl MockPtyHandle {
    fn prompt(state: &MockPtyState) -> String {
        let sym = if state.user == "root" { "#" } else { "$" };
        format!(
            "\x1b[1;32m{}@{}\x1b[0m:\x1b[1;34m~\x1b[0m{} ",
            state.user, state.container, sym
        )
    }

    fn execute_line(state: &mut MockPtyState, tx: &mpsc::UnboundedSender<PtyEvent>, line: &str) {
        let cmd = line.trim();
        let mut out = String::from("\r\n");
        match cmd {
            "" => {}
            "help" => {
                out.push_str("Mock Droidspaces Shell commands:\r\n");
                out.push_str("  uname -a   whoami   ip -br a   ls   df -h   env   exit\r\n");
            }
            "whoami" => {
                out.push_str(&format!("{}\r\n", state.user));
            }
            "uname -a" | "uname" => {
                out.push_str(&format!(
                    "Linux {} 6.6.30-android15-8 #1 SMP PREEMPT aarch64 GNU/Linux\r\n",
                    state.container
                ));
            }
            "ip -br a" | "ip a" => {
                out.push_str("lo               UNKNOWN        127.0.0.1/8\r\n");
                out.push_str("eth0             UP             172.28.0.2/16\r\n");
            }
            "ls" | "ls -la" => {
                out.push_str("\x1b[1;34mapp\x1b[0m  \x1b[1;34mlogs\x1b[0m  README.md  setup.sh\r\n");
            }
            "df -h" => {
                out.push_str("Filesystem      Size  Used Avail Use% Mounted on\r\n");
                out.push_str("/dev/loop0      8.0G  1.2G  6.4G  16% /\r\n");
            }
            "env" => {
                out.push_str(&format!(
                    "TERM=xterm-256color\r\nUSER={}\r\nHOSTNAME={}\r\nCOLUMNS={}\r\nLINES={}\r\n",
                    state.user, state.container, state.cols, state.rows
                ));
            }
            "exit" | "logout" => {
                out.push_str("logout\r\n");
                let _ = tx.send(PtyEvent::Output(out.into_bytes()));
                state.closed = true;
                let _ = tx.send(PtyEvent::Exit(Some(0)));
                return;
            }
            other => {
                if let Some(rest) = other.strip_prefix("echo ") {
                    out.push_str(rest);
                    out.push_str("\r\n");
                } else {
                    out.push_str(&format!("[mock:{}] executed: {}\r\n", state.container, other));
                }
            }
        }
        out.push_str(&Self::prompt(state));
        let _ = tx.send(PtyEvent::Output(out.into_bytes()));
    }
}

impl PtyHandle for MockPtyHandle {
    fn write_input(&self, data: &[u8]) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return Err("mock pty already exited".to_string());
        }
        let text = String::from_utf8_lossy(data).to_string();
        for ch in text.chars() {
            match ch {
                '\r' | '\n' => {
                    let line = std::mem::take(&mut state.line_buf);
                    Self::execute_line(&mut state, &self.tx, &line);
                    if state.closed {
                        break;
                    }
                }
                '\x03' => {
                    // Ctrl+C
                    state.line_buf.clear();
                    let msg = format!("^C\r\n{}", Self::prompt(&state));
                    let _ = self.tx.send(PtyEvent::Output(msg.into_bytes()));
                }
                '\x04' => {
                    // Ctrl+D
                    if state.line_buf.is_empty() {
                        let _ = self.tx.send(PtyEvent::Output(b"logout\r\n".to_vec()));
                        state.closed = true;
                        let _ = self.tx.send(PtyEvent::Exit(Some(0)));
                        break;
                    }
                }
                '\x0c' => {
                    // Ctrl+L
                    let msg = format!("\x1b[2J\x1b[H{}{}", Self::prompt(&state), state.line_buf);
                    let _ = self.tx.send(PtyEvent::Output(msg.into_bytes()));
                }
                '\x7f' | '\x08' => {
                    if state.line_buf.pop().is_some() {
                        let _ = self.tx.send(PtyEvent::Output(b"\x08 \x08".to_vec()));
                    }
                }
                '\t' => {
                    state.line_buf.push_str("  ");
                    let _ = self.tx.send(PtyEvent::Output(b"  ".to_vec()));
                }
                c if !c.is_control() => {
                    state.line_buf.push(c);
                    let mut buf = [0u8; 4];
                    let s = c.encode_utf8(&mut buf);
                    let _ = self.tx.send(PtyEvent::Output(s.as_bytes().to_vec()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        state.cols = cols;
        state.rows = rows;
        Ok(())
    }

    fn kill(&self) {
        let mut state = self.state.lock().unwrap();
        if !state.closed {
            state.closed = true;
            let _ = self.tx.send(PtyEvent::Exit(Some(130)));
        }
    }
}

pub fn spawn_mock_pty(
    container: &str,
    user: Option<&str>,
    cols: u16,
    rows: u16,
) -> Result<(Arc<dyn PtyHandle>, mpsc::UnboundedReceiver<PtyEvent>), String> {
    let (tx, rx) = mpsc::unbounded_channel();
    let user_str = user
        .filter(|u| !u.is_empty())
        .unwrap_or("root")
        .to_string();
    let state = MockPtyState {
        line_buf: String::new(),
        container: container.to_string(),
        user: user_str.clone(),
        cols,
        rows,
        closed: false,
    };
    let banner = format!(
        "\x1b[1;36mDroidspaces Console [MOCK PTY]\x1b[0m attached to \x1b[1;33m{}\x1b[0m as \x1b[1;32m{}\x1b[0m\r\nType 'help' for sample commands.\r\n{}",
        container,
        user_str,
        MockPtyHandle::prompt(&state)
    );
    let _ = tx.send(PtyEvent::Output(banner.into_bytes()));

    let handle: Arc<dyn PtyHandle> = Arc::new(MockPtyHandle {
        state: Mutex::new(state),
        tx,
    });
    Ok((handle, rx))
}
