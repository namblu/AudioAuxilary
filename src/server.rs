//! Embedded web receiver + HTTP/WebSocket API.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes as AxumBytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::sync::broadcast;
use tokio::time::MissedTickBehavior;

use crate::engine::EngineInner;
use crate::events::{PublicInfo, RelayEvent};
use crate::media;
use crate::qr;
use crate::util::now_ms;

const INDEX_HTML: &str = include_str!("web/index.html");
const STYLE_CSS: &str = include_str!("web/style.css");
const APP_JS: &str = include_str!("web/app.js");
const WORKLET_JS: &str = include_str!("web/player-worklet.js");
const MANIFEST: &str = include_str!("web/manifest.webmanifest");
const FAVICON_ICO: &[u8] = include_bytes!("web/favicon.ico");
const FAVICON_32: &[u8] = include_bytes!("web/favicon-32.png");
const ICON_192: &[u8] = include_bytes!("web/icon-192.png");
const ICON_256: &[u8] = include_bytes!("web/icon-256.png");
const APPLE_TOUCH: &[u8] = include_bytes!("web/apple-touch-icon.png");
const FONT_MANROPE: &[u8] = include_bytes!("web/fonts/manrope-latin.woff2");
const FONT_SORA: &[u8] = include_bytes!("web/fonts/sora-latin.woff2");

pub fn router(inner: Arc<EngineInner>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/index.html", get(index))
        .route("/style.css", get(style_css))
        .route("/app.js", get(app_js))
        .route("/player-worklet.js", get(worklet_js))
        .route("/manifest.webmanifest", get(manifest))
        .route("/favicon.ico", get(favicon_ico))
        .route("/favicon-32.png", get(favicon_32))
        .route("/icon-192.png", get(icon_192))
        .route("/icon-256.png", get(icon_256))
        .route("/apple-touch-icon.png", get(apple_touch))
        .route("/fonts/manrope-latin.woff2", get(font_manrope))
        .route("/fonts/sora-latin.woff2", get(font_sora))
        .route("/healthz", get(healthz))
        .route("/api/info", get(api_info))
        .route("/api/qr.svg", get(api_qr))
        .route("/ws", get(ws_handler))
        .fallback(fallback)
        .with_state(inner)
}

fn text_asset(content_type: &'static str, body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
        .into_response()
}

fn bytes_asset(content_type: &'static str, body: &'static [u8]) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        body,
    )
        .into_response()
}

async fn index() -> Response {
    text_asset("text/html; charset=utf-8", INDEX_HTML)
}

async fn style_css() -> Response {
    text_asset("text/css; charset=utf-8", STYLE_CSS)
}

async fn app_js() -> Response {
    text_asset("text/javascript; charset=utf-8", APP_JS)
}

async fn worklet_js() -> Response {
    text_asset("text/javascript; charset=utf-8", WORKLET_JS)
}

async fn manifest() -> Response {
    text_asset("application/manifest+json; charset=utf-8", MANIFEST)
}

async fn favicon_ico() -> Response {
    bytes_asset("image/x-icon", FAVICON_ICO)
}

async fn favicon_32() -> Response {
    bytes_asset("image/png", FAVICON_32)
}

async fn icon_192() -> Response {
    bytes_asset("image/png", ICON_192)
}

async fn icon_256() -> Response {
    bytes_asset("image/png", ICON_256)
}

async fn apple_touch() -> Response {
    bytes_asset("image/png", APPLE_TOUCH)
}

async fn font_manrope() -> Response {
    (
        [
            (header::CONTENT_TYPE, "font/woff2"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FONT_MANROPE,
    )
        .into_response()
}

async fn font_sora() -> Response {
    (
        [
            (header::CONTENT_TYPE, "font/woff2"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FONT_SORA,
    )
        .into_response()
}

async fn healthz() -> &'static str {
    "ok"
}

async fn api_info(State(inner): State<Arc<EngineInner>>) -> Json<PublicInfo> {
    Json(inner.public_info())
}

#[derive(Debug, Default, Deserialize)]
struct QrQuery {
    target: Option<String>,
    size: Option<u32>,
    dark: Option<String>,
    light: Option<String>,
}

fn safe_color(input: Option<String>, fallback: &str) -> String {
    match input {
        Some(c)
            if (4..=7).contains(&c.len())
                && c.starts_with('#')
                && c[1..].chars().all(|ch| ch.is_ascii_hexdigit()) =>
        {
            c
        }
        _ => fallback.to_string(),
    }
}

async fn api_qr(State(inner): State<Arc<EngineInner>>, Query(q): Query<QrQuery>) -> Response {
    let urls = inner.urls();
    let data = match q.target.as_deref() {
        Some("local") => urls.local_url,
        Some("lan") => urls.lan_urls.first().cloned().unwrap_or(urls.local_url),
        _ => urls.primary_url,
    };
    let module_px = q.size.unwrap_or(8).clamp(2, 32);
    let dark = safe_color(q.dark, "#0B1020");
    let light = safe_color(q.light, "#FFFFFF");
    match qr::qr_svg(&data, module_px, &dark, &light) {
        Ok(svg) => (
            [
                (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            svg,
        )
            .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

async fn fallback() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        r#"{"error":"not_found"}"#,
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
struct WsQuery {
    format: Option<String>,
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(inner): State<Arc<EngineInner>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
) -> Response {
    let format = match query.format.as_deref() {
        Some("pcm") => "pcm",
        _ => "opus",
    };
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    ws.on_upgrade(move |socket| handle_socket(socket, inner, addr, user_agent, format.to_string()))
}

struct ListenerGuard {
    inner: Arc<EngineInner>,
    id: u64,
}

impl Drop for ListenerGuard {
    fn drop(&mut self) {
        self.inner.unregister_listener(self.id);
    }
}

async fn send_json(
    sender: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    value: serde_json::Value,
) -> bool {
    sender
        .send(Message::Text(value.to_string().into()))
        .await
        .is_ok()
}

async fn handle_socket(
    socket: WebSocket,
    inner: Arc<EngineInner>,
    addr: SocketAddr,
    user_agent: String,
    format: String,
) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = inner.subscribe();
    let listener_id = inner.register_listener(addr.ip().to_string(), &user_agent, &format);
    let _guard = ListenerGuard {
        inner: Arc::clone(&inner),
        id: listener_id,
    };
    tracing::info!(%addr, format, "listener connected");

    let info = inner.public_info();
    let hello = serde_json::json!({
        "type": "hello",
        "app": info.app,
        "version": info.version,
        "name": info.name,
        "format": format,
        "active": info.active,
        "stream": info.stream,
        "serverTimeMs": now_ms(),
    });
    if !send_json(&mut sender, hello).await {
        return;
    }

    let mut ping = tokio::time::interval(Duration::from_secs(12));
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ping.tick().await; // The first tick fires immediately; skip it.

    loop {
        tokio::select! {
            biased;
            event = rx.recv() => {
                match event {
                    Ok(RelayEvent::StreamStarted(stream)) => {
                        let msg = serde_json::json!({ "type": "stream_started", "stream": stream });
                        if !send_json(&mut sender, msg).await { break; }
                    }
                    Ok(RelayEvent::StreamStopped { reason }) => {
                        let msg = serde_json::json!({ "type": "stream_stopped", "reason": reason });
                        if !send_json(&mut sender, msg).await { break; }
                    }
                    Ok(RelayEvent::Frame { opus, pcm, .. }) => {
                        let payload = if format == "pcm" { pcm } else { opus };
                        if sender.send(Message::Binary(payload)).await.is_err() { break; }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::debug!(listener = listener_id, skipped, "listener lagged behind broadcast");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(payload))) => {
                        if sender.send(Message::Pong(payload)).await.is_err() { break; }
                    }
                    Some(Ok(Message::Text(text))) => {
                        // {"type":"media","action":"next"|"previous"|"playpause"}
                        if let Some(action) = media::parse_ws_command(text.as_str()) {
                            inner.trigger_media(action);
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
            _ = ping.tick() => {
                if sender.send(Message::Ping(AxumBytes::new())).await.is_err() { break; }
            }
        }
    }

    let _ = sender.send(Message::Close(None)).await;
    tracing::info!(%addr, format, "listener disconnected");
}
