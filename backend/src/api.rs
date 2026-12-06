use crate::auth::{discover_lan_interfaces, is_private_or_lan_ip, AuthService, LanInterface};
use crate::config::{constant_time_eq, ConfigStore, SnippetInput};
use crate::droidspaces::DroidspacesBackend;
use crate::files::FileService;
use crate::session::SessionManager;
use crate::static_assets::serve_static;
use crate::ws::terminal_ws_handler;
use axum::body::Body;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Multipart, Path, Query, Request, State};
use axum::http::{header, Extensions, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use tokio::sync::watch;
use tokio_util::io::ReaderStream;

pub struct AppState {
    pub config: Arc<ConfigStore>,
    pub auth: Arc<AuthService>,
    pub droidspaces: DroidspacesBackend,
    pub sessions: Arc<SessionManager>,
    pub files: Arc<FileService>,
    pub lan_reload_tx: watch::Sender<bool>,
    pub app_token: Option<String>,
}

pub fn build_router(state: Arc<AppState>) -> Router {
    let public_api = Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/auth/status", get(auth_status_handler))
        .route("/api/auth/login", post(login_handler))
        .route("/api/auth/logout", post(logout_handler))
        .route("/api/auth/app-handshake", get(app_handshake_handler));

    let upload_route = Router::new()
        .route("/api/containers/{name}/files/upload", post(upload_file_handler))
        .layer(DefaultBodyLimit::max(256 * 1024 * 1024));

    let protected_api = Router::new()
        .route("/api/auth/password", post(change_password_handler))
        .route("/api/auth/pairing-code", post(create_pairing_code_handler))
        .route("/api/auth/revoke-all", post(revoke_all_sessions_handler))
        .route("/api/containers", get(list_containers_handler))
        .route("/api/containers/{name}/users", get(list_container_users_handler))
        .route("/api/containers/{name}/files", get(list_files_handler))
        .route("/api/containers/{name}/files/download", get(download_file_handler))
        .merge(upload_route)
        .route("/api/sessions", get(list_sessions_handler).post(create_session_handler))
        .route("/api/sessions/{id}", delete(delete_session_handler))
        .route("/api/snippets", get(list_snippets_handler).post(create_snippet_handler))
        .route(
            "/api/snippets/{id}",
            put(update_snippet_handler).delete(delete_snippet_handler),
        )
        .route("/api/network/status", get(network_status_handler))
        .route("/api/network/lan", post(toggle_lan_handler))
        .route("/api/network/public", post(toggle_public_handler))
        .route("/ws/terminal/{id}", get(terminal_ws_handler))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth_middleware));

    Router::new()
        .merge(public_api)
        .merge(protected_api)
        .fallback(serve_static)
        .layer(middleware::from_fn_with_state(state.clone(), lan_gate_middleware))
        .with_state(state)
}

fn peer_ip_from_request(req: &Request) -> IpAddr {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

async fn lan_gate_middleware(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let peer_ip = peer_ip_from_request(&req);
    if !state.auth.is_lan_enabled() && !peer_ip.is_loopback() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "LAN access is disabled on this device" })),
        )
            .into_response();
    }
    if !state.auth.is_public_access_allowed() && !is_private_or_lan_ip(peer_ip) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Public internet access is disabled (LAN only)" })),
        )
            .into_response();
    }
    next.run(req).await
}

async fn require_auth_middleware(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let peer_ip = peer_ip_from_request(&req);
    let query_token = req
        .uri()
        .query()
        .and_then(|q| {
            q.split('&')
                .find_map(|pair| pair.strip_prefix("token="))
                .map(|s| s.to_string())
        });

    if !state
        .auth
        .is_request_authenticated(req.headers(), query_token.as_deref(), peer_ip)
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "authentication required" })),
        )
            .into_response();
    }

    next.run(req).await
}

async fn health_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let cfg = state.config.config();
    let app_token_fp = state.app_token.as_deref().map(token_fingerprint);
    Json(json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "port": cfg.port,
        "lan_enabled": cfg.lan_enabled,
        "mock_mode": state.droidspaces.is_mock(),
        "app_token_fp": app_token_fp,
    }))
}

fn token_fingerprint(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    hex::encode(&digest[..8])
}

#[derive(Debug, Deserialize)]
struct AuthStatusQuery {
    token: Option<String>,
}

async fn auth_status_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<AuthStatusQuery>,
    extensions: Extensions,
) -> impl IntoResponse {
    let peer_ip = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let authenticated = state
        .auth
        .is_request_authenticated(&headers, q.token.as_deref(), peer_ip);
    Json(json!({
        "authenticated": authenticated,
        "lan_enabled": state.auth.is_lan_enabled(),
        "mock_mode": state.droidspaces.is_mock(),
    }))
}

#[derive(Debug, Deserialize)]
struct LoginRequest {
    password: Option<String>,
    pairing_code: Option<String>,
    remember: Option<bool>,
}

async fn login_handler(
    State(state): State<Arc<AppState>>,
    Json(body): Json<LoginRequest>,
) -> Response {
    if !state
        .auth
        .verify_credential(body.password.as_deref(), body.pairing_code.as_deref())
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "密码或配对码错误" })),
        )
            .into_response();
    }

    let remember = body.remember.unwrap_or(true);
    let token = state.auth.issue_session_token_with_remember(remember);
    let cookie = state.auth.build_session_cookie(&token, remember);
    let mut res = (
        StatusCode::OK,
        Json(json!({
            "authenticated": true,
            "remember": remember,
            "token": token,
        })),
    )
        .into_response();
    res.headers_mut().insert(header::SET_COOKIE, cookie);
    res
}

async fn logout_handler(State(state): State<Arc<AppState>>) -> Response {
    let mut res = (StatusCode::OK, Json(json!({ "ok": true }))).into_response();
    res.headers_mut()
        .insert(header::SET_COOKIE, state.auth.build_clear_cookie());
    res
}

async fn app_handshake_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    extensions: Extensions,
) -> Response {
    let peer_ip = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));

    if !peer_ip.is_loopback() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "app handshake is only allowed on loopback" })),
        )
            .into_response();
    }

    let wants_html = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.contains("text/html"))
        .unwrap_or(false);

    let Some(expected) = state.app_token.as_deref() else {
        if wants_html {
            return (StatusCode::SEE_OTHER, [(header::LOCATION, "/".to_string())]).into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "app handshake not configured" })),
        )
            .into_response();
    };

    let provided = headers
        .get("x-app-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if !constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
        if wants_html {
            return (StatusCode::SEE_OTHER, [(header::LOCATION, "/".to_string())]).into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid app token" })),
        )
            .into_response();
    }

    let token = state.auth.issue_session_token();
    let mut res = (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, "/".to_string())],
    )
        .into_response();
    res.headers_mut()
        .insert(header::SET_COOKIE, state.auth.build_session_cookie(&token, true));
    res
}

#[derive(Debug, Deserialize)]
struct ChangePasswordRequest {
    current_password: Option<String>,
    new_password: String,
}

async fn change_password_handler(
    State(state): State<Arc<AppState>>,
    extensions: Extensions,
    Json(body): Json<ChangePasswordRequest>,
) -> Response {
    let peer_ip = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));

    // Phone app on loopback can set/reset the password directly; remote LAN clients must verify current password.
    if !peer_ip.is_loopback() {
        let current = body.current_password.as_deref().unwrap_or("");
        if !state.config.verify_password(current) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "当前密码不正确" })),
            )
                .into_response();
        }
    }
    if let Err(err) = state.config.set_password(&body.new_password) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response();
    }
    let token = state.auth.issue_session_token();
    let mut res = (
        StatusCode::OK,
        Json(json!({ "ok": true, "token": token })),
    )
        .into_response();
    res.headers_mut()
        .insert(header::SET_COOKIE, state.auth.build_session_cookie(&token, true));
    res
}

async fn revoke_all_sessions_handler(State(state): State<Arc<AppState>>) -> Response {
    if let Err(err) = state.config.rotate_signing_secret() {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response();
    }
    let token = state.auth.issue_session_token();
    let mut res = (
        StatusCode::OK,
        Json(json!({ "ok": true, "token": token })),
    )
        .into_response();
    res.headers_mut()
        .insert(header::SET_COOKIE, state.auth.build_session_cookie(&token, true));
    res
}

async fn create_pairing_code_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let info = state.auth.generate_pairing_code();
    Json(info)
}

async fn list_containers_handler(State(state): State<Arc<AppState>>) -> Response {
    match state.droidspaces.list_running().await {
        Ok(data) => (StatusCode::OK, Json(data)).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn list_container_users_handler(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Response {
    match state.droidspaces.list_users(&name).await {
        Ok(users) => (StatusCode::OK, Json(json!({ "users": users }))).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response(),
    }
}

async fn list_sessions_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(json!({ "sessions": state.sessions.list_sessions() }))
}

#[derive(Debug, Deserialize)]
struct CreateSessionRequest {
    container: String,
    user: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
}

async fn create_session_handler(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CreateSessionRequest>,
) -> Response {
    let cols = body.cols.unwrap_or(100);
    let rows = body.rows.unwrap_or(30);
    match state
        .sessions
        .create_session(&body.container, body.user.as_deref(), cols, rows)
    {
        Ok(info) => (StatusCode::CREATED, Json(info)).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response(),
    }
}

async fn delete_session_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    if state.sessions.close_session(&id) {
        (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "session not found" })),
        )
            .into_response()
    }
}

async fn list_snippets_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(json!({ "snippets": state.config.list_snippets() }))
}

async fn create_snippet_handler(
    State(state): State<Arc<AppState>>,
    Json(input): Json<SnippetInput>,
) -> Response {
    match state.config.create_snippet(input) {
        Ok(item) => (StatusCode::CREATED, Json(item)).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response(),
    }
}

async fn update_snippet_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(input): Json<SnippetInput>,
) -> Response {
    match state.config.update_snippet(&id, input) {
        Ok(Some(item)) => (StatusCode::OK, Json(item)).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "snippet not found" })),
        )
            .into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response(),
    }
}

async fn delete_snippet_handler(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.config.delete_snippet(&id) {
        Ok(true) => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "snippet not found" })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct PathQuery {
    path: Option<String>,
}

async fn list_files_handler(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<PathQuery>,
) -> Response {
    let target = q.path.as_deref().unwrap_or("/root");
    match state.files.list_dir(&name, target).await {
        Ok(listing) => (StatusCode::OK, Json(listing)).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response(),
    }
}

async fn download_file_handler(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<PathQuery>,
) -> Response {
    let Some(target) = q.path.as_deref() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "missing path parameter" })),
        )
            .into_response();
    };

    match state.files.spawn_download_stream(&name, target) {
        Ok((file_name, Some(mut child), None)) => {
            let Some(stdout) = child.stdout.take() else {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": "failed to capture download stream" })),
                )
                    .into_response();
            };
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            let stream = ReaderStream::new(stdout);
            let safe_disp = file_name.replace('"', "_");
            (
                StatusCode::OK,
                [
                    (
                        header::CONTENT_TYPE,
                        "application/octet-stream".to_string(),
                    ),
                    (
                        header::CONTENT_DISPOSITION,
                        format!("attachment; filename=\"{}\"", safe_disp),
                    ),
                ],
                Body::from_stream(stream),
            )
                .into_response()
        }
        Ok((file_name, None, Some(bytes))) => {
            let safe_disp = file_name.replace('"', "_");
            (
                StatusCode::OK,
                [
                    (
                        header::CONTENT_TYPE,
                        "application/octet-stream".to_string(),
                    ),
                    (
                        header::CONTENT_DISPOSITION,
                        format!("attachment; filename=\"{}\"", safe_disp),
                    ),
                ],
                bytes,
            )
                .into_response()
        }
        Ok(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "unexpected download state" })),
        )
            .into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response(),
    }
}

async fn upload_file_handler(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<PathQuery>,
    mut multipart: Multipart,
) -> Response {
    let dest_dir = q.path.as_deref().unwrap_or("/root");
    let mut uploaded_paths = Vec::new();

    while let Ok(Some(field)) = multipart.next_field().await {
        let filename = match field.file_name() {
            Some(f) if !f.trim().is_empty() => f.to_string(),
            _ => continue,
        };
        let bytes = match field.bytes().await {
            Ok(b) => b,
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("failed to read upload payload: {}", err) })),
                )
                    .into_response();
            }
        };
        match state
            .files
            .write_uploaded_file(&name, dest_dir, &filename, &bytes)
            .await
        {
            Ok(path) => uploaded_paths.push(path),
            Err(err) => {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": err }))).into_response();
            }
        }
    }

    if uploaded_paths.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "no file uploaded" })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(json!({ "uploaded": uploaded_paths })),
    )
        .into_response()
}

#[derive(Debug, Serialize)]
struct NetworkStatusResponse {
    port: u16,
    lan_enabled: bool,
    allow_public_access: bool,
    local_url: String,
    lan_interfaces: Vec<LanInterface>,
    adb_forward_cmd: String,
    is_local_client: bool,
    initial_password: Option<String>,
    has_custom_password: bool,
}

fn build_network_status(state: &AppState, is_local_client: bool) -> NetworkStatusResponse {
    let cfg = state.config.config();
    let lan_interfaces = discover_lan_interfaces(cfg.port, cfg.allow_public_access);
    let init_pwd = state.config.read_initial_password();
    let has_custom_password = init_pwd.is_none();
    NetworkStatusResponse {
        port: cfg.port,
        lan_enabled: cfg.lan_enabled,
        allow_public_access: cfg.allow_public_access,
        local_url: format!("http://127.0.0.1:{}", cfg.port),
        lan_interfaces,
        adb_forward_cmd: format!("adb forward tcp:{} tcp:{}", cfg.port, cfg.port),
        is_local_client,
        initial_password: if is_local_client { init_pwd } else { None },
        has_custom_password,
    }
}

async fn network_status_handler(
    State(state): State<Arc<AppState>>,
    extensions: Extensions,
) -> impl IntoResponse {
    let peer_ip = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    Json(build_network_status(&state, peer_ip.is_loopback()))
}

#[derive(Debug, Deserialize)]
struct ToggleBoolRequest {
    enabled: bool,
}

async fn toggle_lan_handler(
    State(state): State<Arc<AppState>>,
    extensions: Extensions,
    Json(body): Json<ToggleBoolRequest>,
) -> Response {
    let updated = match state.config.set_lan_enabled(body.enabled) {
        Ok(c) => c,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": err })),
            )
                .into_response();
        }
    };

    let tx = state.lan_reload_tx.clone();
    let enabled = updated.lan_enabled;
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        let _ = tx.send(enabled);
    });

    let peer_ip = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    (
        StatusCode::OK,
        Json(build_network_status(&state, peer_ip.is_loopback())),
    )
        .into_response()
}

async fn toggle_public_handler(
    State(state): State<Arc<AppState>>,
    extensions: Extensions,
    Json(body): Json<ToggleBoolRequest>,
) -> Response {
    let prev_lan = state.config.config().lan_enabled;
    let updated = match state.config.set_allow_public_access(body.enabled) {
        Ok(c) => c,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": err })),
            )
                .into_response();
        }
    };

    if updated.lan_enabled != prev_lan {
        let tx = state.lan_reload_tx.clone();
        let enabled = updated.lan_enabled;
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            let _ = tx.send(enabled);
        });
    }

    let peer_ip = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    (
        StatusCode::OK,
        Json(build_network_status(&state, peer_ip.is_loopback())),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Method;
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    use uuid::Uuid;

    fn make_test_app(lan_enabled: bool) -> (Router, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("ds_console_api_{}", Uuid::new_v4()));
        let (cfg, _) = ConfigStore::load_or_init(
            dir.clone(),
            Some(7681),
            Some(lan_enabled),
            Some("testpass".into()),
        )
        .unwrap();
        let config = Arc::new(cfg);
        let auth = Arc::new(AuthService::new(config.clone()));
        let backend = DroidspacesBackend::Mock;
        let sessions = Arc::new(SessionManager::new(backend.clone()));
        let files = Arc::new(FileService::new(backend.clone()));
        let (lan_reload_tx, _rx) = watch::channel(lan_enabled);
        let state = Arc::new(AppState {
            config,
            auth,
            droidspaces: backend,
            sessions,
            files,
            lan_reload_tx,
            app_token: Some("secret-app-token".to_string()),
        });
        (build_router(state), dir)
    }

    #[tokio::test]
    async fn auth_and_containers_and_lan_gate() {
        let (app, dir) = make_test_app(false);

        // 1. Non-loopback rejected with 403 when LAN is disabled
        let mut lan_req = Request::builder()
            .method(Method::GET)
            .uri("/api/health")
            .body(Body::empty())
            .unwrap();
        lan_req
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([192, 168, 1, 88], 55555))));
        let res = app.clone().oneshot(lan_req).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // 2. Unauthenticated loopback rejected with 401 on protected endpoint
        let req = Request::builder()
            .method(Method::GET)
            .uri("/api/containers")
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // 3. Login with password succeeds and returns token
        let login_req = Request::builder()
            .method(Method::POST)
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"password":"testpass"}"#))
            .unwrap();
        let res = app.clone().oneshot(login_req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let token = json["token"].as_str().unwrap().to_string();

        // 4. Authenticated containers request succeeds
        let auth_req = Request::builder()
            .method(Method::GET)
            .uri("/api/containers")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(auth_req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["running"].as_array().unwrap().len(), 2);

        // 5. Health exposes app_token_fp and handshake works only on loopback with valid token
        let health_req = Request::builder()
            .method(Method::GET)
            .uri("/api/health")
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(health_req).await.unwrap();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let hjson: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            hjson["app_token_fp"].as_str(),
            Some(token_fingerprint("secret-app-token").as_str())
        );

        let hs_ok = Request::builder()
            .method(Method::GET)
            .uri("/api/auth/app-handshake")
            .header("x-app-token", "secret-app-token")
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(hs_ok).await.unwrap();
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert!(res.headers().contains_key(header::SET_COOKIE));

        let hs_bad_html = Request::builder()
            .method(Method::GET)
            .uri("/api/auth/app-handshake")
            .header(header::ACCEPT, "text/html")
            .header("x-app-token", "wrong-token")
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(hs_bad_html).await.unwrap();
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert!(!res.headers().contains_key(header::SET_COOKIE));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn blocks_public_ips_by_default_and_allows_lan() {
        let (app, dir) = make_test_app(true);

        // Private LAN IP is allowed through lan_gate
        let mut lan_req = Request::builder()
            .method(Method::GET)
            .uri("/api/health")
            .body(Body::empty())
            .unwrap();
        lan_req
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([192, 168, 1, 88], 55555))));
        let res = app.clone().oneshot(lan_req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // Public IPv4 (8.8.8.8) is rejected with 403 when allow_public_access is false (default)
        let mut pub_req = Request::builder()
            .method(Method::GET)
            .uri("/api/health")
            .body(Body::empty())
            .unwrap();
        pub_req
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([8, 8, 8, 8], 55555))));
        let res = app.clone().oneshot(pub_req).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
