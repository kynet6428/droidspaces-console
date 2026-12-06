use super::{PtyEvent, PtyHandle};
use std::ffi::CStr;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

static PTSNAME_LOCK: Mutex<()> = Mutex::new(());

struct UnixPtyHandle {
    master_writer: Mutex<File>,
    child_pid: i32,
}

impl PtyHandle for UnixPtyHandle {
    fn write_input(&self, data: &[u8]) -> Result<(), String> {
        let mut guard = self.master_writer.lock().unwrap();
        guard
            .write_all(data)
            .map_err(|e| format!("failed to write to pty: {}", e))?;
        let _ = guard.flush();
        Ok(())
    }

    fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        let guard = self.master_writer.lock().unwrap();
        let ws = libc::winsize {
            ws_row: rows.max(1),
            ws_col: cols.max(1),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let rc = unsafe { libc::ioctl(guard.as_raw_fd(), libc::TIOCSWINSZ as _, &ws) };
        if rc != 0 {
            return Err(format!(
                "TIOCSWINSZ failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    fn kill(&self) {
        if self.child_pid > 0 {
            unsafe {
                libc::kill(-self.child_pid, libc::SIGHUP);
                libc::kill(self.child_pid, libc::SIGTERM);
            }
        }
    }
}

pub fn spawn_unix_pty(
    bin_path: &Path,
    container: &str,
    user: Option<&str>,
    cols: u16,
    rows: u16,
) -> Result<(Arc<dyn PtyHandle>, mpsc::UnboundedReceiver<PtyEvent>), String> {
    let (master_fd, slave_fd) = open_pty_pair(cols, rows)?;

    let reader_fd = unsafe { libc::dup(master_fd) };
    if reader_fd < 0 {
        unsafe {
            libc::close(master_fd);
            libc::close(slave_fd);
        }
        return Err(format!(
            "dup(master_fd) failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let mut cmd = Command::new(bin_path);
    cmd.arg(format!("--name={}", container)).arg("enter");
    if let Some(u) = user {
        if !u.is_empty() && u != "root" {
            cmd.arg(u);
        }
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("LANG", "C.UTF-8");
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // SAFETY: pre_exec runs between fork and exec in the child process; only async-signal-safe syscalls are called.
    unsafe {
        cmd.pre_exec(move || {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::ioctl(slave_fd, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::dup2(slave_fd, libc::STDIN_FILENO) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::dup2(slave_fd, libc::STDOUT_FILENO) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::dup2(slave_fd, libc::STDERR_FILENO) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if slave_fd > 2 {
                libc::close(slave_fd);
            }
            if master_fd > 2 {
                libc::close(master_fd);
            }
            if reader_fd > 2 {
                libc::close(reader_fd);
            }
            Ok(())
        });
    }

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            unsafe {
                libc::close(slave_fd);
                libc::close(master_fd);
                libc::close(reader_fd);
            }
            return Err(format!("failed to spawn droidspaces enter: {}", e));
        }
    };

    // Parent closes slave_fd immediately so EOF propagates cleanly when child exits.
    unsafe {
        libc::close(slave_fd);
    }

    let child_pid = child.id() as i32;
    let master_writer = unsafe { File::from_raw_fd(master_fd) };
    let master_reader = unsafe { File::from_raw_fd(reader_fd) };

    let (tx, rx) = mpsc::unbounded_channel();

    // Dedicated blocking reader thread for PTY master output
    let tx_read = tx.clone();
    std::thread::spawn(move || {
        let mut reader = master_reader;
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx_read.send(PtyEvent::Output(buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    // EIO is expected on Linux/Android when slave side of PTY closes.
                    if e.raw_os_error() == Some(libc::EINTR) {
                        continue;
                    }
                    break;
                }
            }
        }
    });

    // Dedicated waiter thread to collect child exit status cleanly (no zombies)
    std::thread::spawn(move || {
        let mut child: Child = child;
        let code = child.wait().ok().and_then(|s| s.code());
        let _ = tx.send(PtyEvent::Exit(code));
    });

    let handle: Arc<dyn PtyHandle> = Arc::new(UnixPtyHandle {
        master_writer: Mutex::new(master_writer),
        child_pid,
    });

    Ok((handle, rx))
}

fn open_pty_pair(cols: u16, rows: u16) -> Result<(RawFd, RawFd), String> {
    let _guard = PTSNAME_LOCK.lock().unwrap();

    let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    if master_fd < 0 {
        return Err(format!(
            "posix_openpt failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    if unsafe { libc::grantpt(master_fd) } != 0 {
        let err = std::io::Error::last_os_error();
        unsafe { libc::close(master_fd) };
        return Err(format!("grantpt failed: {}", err));
    }

    if unsafe { libc::unlockpt(master_fd) } != 0 {
        let err = std::io::Error::last_os_error();
        unsafe { libc::close(master_fd) };
        return Err(format!("unlockpt failed: {}", err));
    }

    let name_ptr = unsafe { libc::ptsname(master_fd) };
    if name_ptr.is_null() {
        let err = std::io::Error::last_os_error();
        unsafe { libc::close(master_fd) };
        return Err(format!("ptsname failed: {}", err));
    }

    let slave_name = unsafe { CStr::from_ptr(name_ptr) }.to_owned();
    let slave_fd = unsafe { libc::open(slave_name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY) };
    if slave_fd < 0 {
        let err = std::io::Error::last_os_error();
        unsafe { libc::close(master_fd) };
        return Err(format!(
            "open({}) failed: {}",
            slave_name.to_string_lossy(),
            err
        ));
    }

    let ws = libc::winsize {
        ws_row: rows.max(1),
        ws_col: cols.max(1),
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    unsafe {
        libc::ioctl(master_fd, libc::TIOCSWINSZ as _, &ws);
    }

    Ok((master_fd, slave_fd))
}
