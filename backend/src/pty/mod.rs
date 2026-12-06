use crate::droidspaces::DroidspacesBackend;
use std::sync::Arc;
use tokio::sync::mpsc;

pub mod mock;
#[cfg(unix)]
pub mod unix;

#[derive(Debug)]
pub enum PtyEvent {
    Output(Vec<u8>),
    Exit(Option<i32>),
}

pub trait PtyHandle: Send + Sync {
    fn write_input(&self, data: &[u8]) -> Result<(), String>;
    fn resize(&self, cols: u16, rows: u16) -> Result<(), String>;
    fn kill(&self);
}

pub fn spawn_container_pty(
    backend: &DroidspacesBackend,
    container: &str,
    user: Option<&str>,
    cols: u16,
    rows: u16,
) -> Result<(Arc<dyn PtyHandle>, mpsc::UnboundedReceiver<PtyEvent>), String> {
    match backend {
        DroidspacesBackend::Mock => mock::spawn_mock_pty(container, user, cols, rows),
        DroidspacesBackend::Real { bin_path } => {
            #[cfg(unix)]
            {
                unix::spawn_unix_pty(bin_path, container, user, cols, rows)
            }
            #[cfg(not(unix))]
            {
                let _ = bin_path;
                Err("Real Droidspaces PTY is only supported on Android/Linux hosts; use --mock on Windows".to_string())
            }
        }
    }
}
