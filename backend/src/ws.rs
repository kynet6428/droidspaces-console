use crate::api::AppState;
use crate::session::{SessionBroadcast, TerminalSession};
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::debug;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientControlMsg {
    Resize { cols: u16, rows: u16 },
    Ping,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerControlMsg {
    Ready {
        session_id: String,
        container: String,
        user: String,
        running: bool,
        exit_code: Option<i32>,
    },
    Exit {
        code: Option<i32>,
    },
    Pong,
}

pub async fn terminal_ws_handler(
    ws: WebSocketUpgrade,
    Path(session_id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Response {
    let Some(session) = state.sessions.get_session(&session_id) else {
        return (StatusCode::NOT_FOUND, "session not found").into_response();
    };

    ws.on_upgrade(move |socket| handle_terminal_socket(socket, session))
}

async fn handle_terminal_socket(socket: WebSocket, session: Arc<TerminalSession>) {
    let (mut ws_sender, mut ws_receiver) = socket.split();

    let (snapshot, info, mut rx) = session.attach();

    let ready_json = serde_json::to_string(&ServerControlMsg::Ready {
        session_id: info.id.clone(),
        container: info.container.clone(),
        user: info.user.clone(),
        running: info.running,
        exit_code: info.exit_code,
    })
    .unwrap();
    if ws_sender.send(Message::Text(ready_json.into())).await.is_err() {
        return;
    }

    if !snapshot.is_empty()
        && ws_sender
            .send(Message::Binary(Bytes::from(snapshot)))
            .await
            .is_err()
    {
        return;
    }

    if !info.running {
        let exit_json = serde_json::to_string(&ServerControlMsg::Exit {
            code: info.exit_code,
        })
        .unwrap();
        let _ = ws_sender.send(Message::Text(exit_json.into())).await;
    }

    let (ctrl_tx, mut ctrl_rx) = tokio::sync::mpsc::unbounded_channel::<Message>();

    let mut send_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                Some(direct_msg) = ctrl_rx.recv() => {
                    if ws_sender.send(direct_msg).await.is_err() {
                        break;
                    }
                }
                event = rx.recv() => {
                    match event {
                        Ok(SessionBroadcast::Output(bytes)) => {
                            if ws_sender.send(Message::Binary(Bytes::from(bytes))).await.is_err() {
                                break;
                            }
                        }
                        Ok(SessionBroadcast::Exit(code)) => {
                            let msg = serde_json::to_string(&ServerControlMsg::Exit { code }).unwrap();
                            let _ = ws_sender.send(Message::Text(msg.into())).await;
                        }
                        Err(broadcast::error::RecvError::Lagged(n)) => {
                            debug!("websocket lagged by {} broadcast frames", n);
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    let session_in = session.clone();
    let mut recv_task = tokio::spawn(async move {
        while let Some(Ok(msg)) = ws_receiver.next().await {
            match msg {
                Message::Binary(bytes) => {
                    let _ = session_in.write_input(&bytes);
                }
                Message::Text(text) => {
                    let s = text.as_str();
                    if let Ok(ctrl) = serde_json::from_str::<ClientControlMsg>(s) {
                        match ctrl {
                            ClientControlMsg::Resize { cols, rows } => {
                                let _ = session_in.resize(cols, rows);
                            }
                            ClientControlMsg::Ping => {
                                let pong = serde_json::to_string(&ServerControlMsg::Pong).unwrap();
                                let _ = ctrl_tx.send(Message::Text(pong.into()));
                            }
                        }
                    } else {
                        // Treat non-JSON text frames as raw input for interoperability
                        let _ = session_in.write_input(s.as_bytes());
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    });

    tokio::select! {
        _ = &mut send_task => recv_task.abort(),
        _ = &mut recv_task => send_task.abort(),
    }
}
