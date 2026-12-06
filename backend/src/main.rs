mod api;
mod auth;
mod config;
mod droidspaces;
mod files;
mod pty;
mod session;
mod static_assets;
mod ws;

use api::{build_router, AppState};
use auth::{discover_lan_interfaces, AuthService};
use clap::Parser;
use config::ConfigStore;
use droidspaces::DroidspacesBackend;
use files::FileService;
use session::SessionManager;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tracing::{error, info, warn};

#[derive(Parser, Debug)]
#[command(
    name = "ds-console",
    version,
    about = "Droidspaces container debug console & web terminal daemon"
)]
struct CliArgs {
    /// Listening TCP port
    #[arg(long, env = "DS_CONSOLE_PORT")]
    port: Option<u16>,

    /// Data directory for config.json and snippets.json
    #[arg(long, env = "DS_CONSOLE_DATA_DIR")]
    data_dir: Option<PathBuf>,

    /// Path to droidspaces binary (auto-detected if omitted)
    #[arg(long, env = "DS_CONSOLE_DROIDSPACES_BIN")]
    droidspaces_bin: Option<PathBuf>,

    /// Override initial/configured login password
    #[arg(long, env = "DS_CONSOLE_PASSWORD")]
    password: Option<String>,

    /// Start in local-only mode (127.0.0.1); default is LAN enabled (0.0.0.0) with mandatory auth
    #[arg(long)]
    local_only: bool,

    /// Optional per-launch secret token used by the Android wrapper app on loopback only
    #[arg(long, env = "DS_CONSOLE_APP_TOKEN")]
    app_token: Option<String>,

    /// Run with mock containers & PTY for Windows/desktop development and testing
    #[arg(long)]
    mock: bool,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "ds_console=info,tower_http=warn".into()),
        )
        .init();

    let args = CliArgs::parse();
    let data_dir = args.data_dir.unwrap_or_else(default_data_dir);
    let lan_override = if args.local_only { Some(false) } else { None };

    let (config_store, generated_password) = match ConfigStore::load_or_init(
        data_dir.clone(),
        args.port,
        lan_override,
        args.password,
    ) {
        Ok(res) => res,
        Err(err) => {
            error!("Failed to initialize config store: {}", err);
            std::process::exit(1);
        }
    };

    let cfg = config_store.config();
    let config = Arc::new(config_store);
    let auth = Arc::new(AuthService::new(config.clone()));
    let backend = if args.mock {
        info!("Starting in --mock mode (simulated Droidspaces containers & PTY)");
        DroidspacesBackend::Mock
    } else {
        let b = DroidspacesBackend::detect_real(args.droidspaces_bin);
        if let Some(path) = b.bin_path() {
            info!("Using Droidspaces binary: {}", path.display());
        }
        b
    };

    let sessions = Arc::new(SessionManager::new(backend.clone()));
    let files = Arc::new(FileService::new(backend.clone()));
    let (lan_reload_tx, mut lan_reload_rx) = watch::channel(cfg.lan_enabled);

    let state = Arc::new(AppState {
        config,
        auth,
        droidspaces: backend,
        sessions: sessions.clone(),
        files,
        lan_reload_tx,
        app_token: args.app_token.filter(|s| !s.trim().is_empty()),
    });

    print_startup_banner(cfg.port, cfg.lan_enabled, &data_dir, generated_password.as_deref());

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    tokio::spawn(async move {
        wait_for_shutdown_signal().await;
        info!("Shutdown signal received, cleaning up active PTY sessions...");
        let _ = shutdown_tx.send(true);
    });

    let mut current_lan = cfg.lan_enabled;
    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        let bind_addr: SocketAddr = if current_lan {
            SocketAddr::from(([0, 0, 0, 0], cfg.port))
        } else {
            SocketAddr::from(([127, 0, 0, 1], cfg.port))
        };

        let listener = match TcpListener::bind(bind_addr).await {
            Ok(l) => l,
            Err(err) => {
                error!("Failed to bind {}: {}", bind_addr, err);
                if current_lan {
                    warn!("Falling back to 127.0.0.1:{}", cfg.port);
                    match TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], cfg.port))).await {
                        Ok(l) => l,
                        Err(e2) => {
                            error!("Fallback bind also failed: {}", e2);
                            std::process::exit(1);
                        }
                    }
                } else {
                    std::process::exit(1);
                }
            }
        };

        info!(
            "Listening on http://{} (LAN access: {})",
            listener.local_addr().unwrap_or(bind_addr),
            if current_lan { "ENABLED" } else { "LOCAL ONLY" }
        );

        let app = build_router(state.clone());
        let mut reload_rx_clone = lan_reload_rx.clone();
        let mut shutdown_rx_clone = shutdown_rx.clone();

        let server = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = reload_rx_clone.changed() => {
                    info!("Reloading TCP listener for updated LAN access setting...");
                }
                _ = shutdown_rx_clone.changed() => {}
            }
        });

        if let Err(err) = server.await {
            error!("HTTP server error: {}", err);
        }

        if *shutdown_rx.borrow() {
            break;
        }
        if lan_reload_rx.has_changed().unwrap_or(false) {
            current_lan = *lan_reload_rx.borrow_and_update();
        }
    }

    sessions.close_all();
    info!("ds-console exited cleanly.");
}

fn default_data_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        PathBuf::from("/data/adb/ds-console")
    }
    #[cfg(not(target_os = "android"))]
    {
        PathBuf::from("./ds-console-data")
    }
}

fn print_startup_banner(
    port: u16,
    lan_enabled: bool,
    data_dir: &PathBuf,
    generated_password: Option<&str>,
) {
    info!("==================================================");
    info!(" Droidspaces Console v{}", env!("CARGO_PKG_VERSION"));
    info!(" Data dir : {}", data_dir.display());
    info!(" Local URL: http://127.0.0.1:{}", port);
    if lan_enabled {
        let ifaces = discover_lan_interfaces(port, false);
        if ifaces.is_empty() {
            info!(" LAN URL  : http://<device-ip>:{}", port);
        } else {
            for iface in ifaces {
                info!(" LAN URL  : {} ({})", iface.url, iface.interface);
            }
        }
    }
    if let Some(pass) = generated_password {
        info!(" Initial Password: {}", pass);
        info!(" (Saved to {}/initial_password.txt until changed)", data_dir.display());
    }
    info!("==================================================");
}

async fn wait_for_shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
