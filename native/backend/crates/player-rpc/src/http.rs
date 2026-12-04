use crate::dispatch;
use crate::events;
use crate::methods;
use crate::wire::{self, Event, Response};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response as HttpResponse};
use axum::routing::get;
use axum::{Json, Router};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use player_application::{decode_art_key, PlayerService};
use player_domain::{ErrorCode, PlayerError};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Semaphore;

pub const MAX_IN_FLIGHT: usize = 16;
const MAX_ART_BYTES: usize = 16 * 1024 * 1024;

const ALLOWED_ORIGINS: &[&str] = &[
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
    "http://localhost:1420",
    "http://127.0.0.1:1420",
];

pub struct Context {
    pub service: Arc<PlayerService>,
    pub token: String,
    pub gate: Arc<Semaphore>,
    pub client: reqwest::Client,
}

impl Context {
    pub fn new(service: Arc<PlayerService>, token: String) -> Self {
        Self {
            service,
            token,
            gate: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(20))
                .build()
                .expect("art http client"),
        }
    }
}

pub fn router(context: Context) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/art/{key}", get(art))
        .route("/rpc", get(rpc_socket))
        .with_state(Arc::new(context))
}

async fn health(State(context): State<Arc<Context>>) -> Json<serde_json::Value> {
    Json(json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "platform": context.service.platform_id()
    }))
}

fn token_of<'a>(query: &'a HashMap<String, String>, headers: &'a HeaderMap) -> Option<&'a str> {
    query.get("token").map(String::as_str).or_else(|| {
        headers
            .get("x-copper-token")
            .and_then(|value| value.to_str().ok())
    })
}

fn origin_allowed(headers: &HeaderMap) -> bool {
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
    else {
        // 原生模组/命令行没有 Origin，只靠 token 鉴权。
        return true;
    };
    ALLOWED_ORIGINS.contains(&origin)
}

fn unauthorized() -> HttpResponse {
    (StatusCode::UNAUTHORIZED, "unauthorized").into_response()
}

async fn art(
    Path(key): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    State(context): State<Arc<Context>>,
    headers: HeaderMap,
) -> HttpResponse {
    if token_of(&query, &headers) != Some(context.token.as_str()) || !origin_allowed(&headers) {
        return unauthorized();
    }
    let Some(url) = decode_art_key(&key) else {
        return (StatusCode::NOT_FOUND, "bad art key").into_response();
    };
    let px = query
        .get("px")
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    if let Some(path) = context.service.cached_cover_path(&url, px) {
        if let Ok(bytes) = std::fs::read(&path) {
            return image_response(bytes);
        }
    }
    let response = match context.client.get(&url).send().await {
        Ok(response) => response,
        Err(_) => return (StatusCode::BAD_GATEWAY, "cover fetch failed").into_response(),
    };
    if !response.status().is_success() {
        return (StatusCode::BAD_GATEWAY, "cover fetch failed").into_response();
    }
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !content_type.starts_with("image/")
        && !content_type.is_empty()
        && content_type != "application/octet-stream"
    {
        return (StatusCode::UNSUPPORTED_MEDIA_TYPE, "not an image").into_response();
    }
    if response
        .content_length()
        .is_some_and(|length| length as usize > MAX_ART_BYTES)
    {
        return (StatusCode::PAYLOAD_TOO_LARGE, "cover too large").into_response();
    }
    let bytes = match response.bytes().await {
        Ok(bytes) if bytes.len() <= MAX_ART_BYTES => bytes.to_vec(),
        _ => return (StatusCode::BAD_GATEWAY, "cover fetch failed").into_response(),
    };
    match context.service.store_cover(&url, px, &bytes) {
        Ok(path) => match std::fs::read(path) {
            Ok(bytes) => image_response(bytes),
            Err(_) => image_response(bytes),
        },
        Err(_) => image_response(bytes),
    }
}

fn image_response(bytes: Vec<u8>) -> HttpResponse {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(image_content_type(&bytes)),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    (headers, bytes).into_response()
}

fn image_content_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else {
        "application/octet-stream"
    }
}

async fn rpc_socket(
    upgrade: WebSocketUpgrade,
    Query(query): Query<HashMap<String, String>>,
    State(context): State<Arc<Context>>,
    headers: HeaderMap,
) -> HttpResponse {
    if token_of(&query, &headers) != Some(context.token.as_str()) || !origin_allowed(&headers) {
        return unauthorized();
    }
    upgrade
        .on_upgrade(move |socket| socket_loop(socket, context))
        .into_response()
}

async fn socket_loop(socket: WebSocket, context: Arc<Context>) {
    let (mut sink, mut stream) = socket.split();
    let mut events = context.service.subscribe();
    let initial = Event::new("state", json!(context.service.playback_state()));
    if !send(&mut sink, &initial).await {
        return;
    }
    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(reply) = handle_text(&context, text.as_str()).await {
                            if !send_text(&mut sink, &reply).await {
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
            event = events.recv() => {
                match event {
                    Ok(event) => {
                        if let Some(wire) = events::to_wire(&event, &context.service) {
                            if !send(&mut sink, &wire).await {
                                break;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

async fn handle_text(context: &Context, text: &str) -> Option<String> {
    let request = match wire::parse_request(text) {
        Ok(request) => request,
        Err(error) => {
            return serde_json::to_string(&Response::error(None, &error)).ok();
        }
    };
    let id = request.id.clone();
    if !methods::is_known(&request.method) {
        let error = PlayerError::invalid_param(format!("未知方法: {}", request.method));
        return serde_json::to_string(&Response::error(id, &error)).ok();
    }
    let permit = match context.gate.try_acquire() {
        Ok(permit) => permit,
        Err(_) => {
            let error = PlayerError::new(ErrorCode::RateLimited, "并发请求过多").retryable(true);
            return serde_json::to_string(&Response::error(id, &error)).ok();
        }
    };
    let response = match dispatch::dispatch(&context.service, &request.method, request.params).await
    {
        Ok(value) => Response::ok(id, value),
        Err(error) => Response::error(id, &error),
    };
    drop(permit);
    serde_json::to_string(&response).ok()
}

async fn send(sink: &mut SplitSink<WebSocket, Message>, value: &impl serde::Serialize) -> bool {
    match serde_json::to_string(value) {
        Ok(text) => send_text(sink, &text).await,
        Err(_) => false,
    }
}

async fn send_text(sink: &mut SplitSink<WebSocket, Message>, text: &str) -> bool {
    sink.send(Message::Text(text.to_owned().into()))
        .await
        .is_ok()
}

#[allow(dead_code)]
async fn _drain(stream: &mut SplitStream<WebSocket>) {
    while stream.next().await.is_some() {}
}
