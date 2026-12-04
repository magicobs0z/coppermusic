use player_domain::{ErrorCode, PlayerError, PlayerResult};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, SET_COOKIE};
use reqwest::{Client, Method};
use serde_json::Value;
use std::time::Duration;

pub const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone)]
pub struct HttpClient {
    client: Client,
    gate: crate::limit::RequestGate,
}

pub struct HttpResponse {
    pub status: u16,
    pub body: String,
    pub headers: HeaderMap,
}

impl HttpResponse {
    pub fn set_cookies(&self) -> Vec<String> {
        self.headers
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .map(str::to_owned)
            .collect()
    }
}

impl HttpClient {
    pub fn new() -> Self {
        let client = Client::builder()
            .user_agent(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
            )
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(25))
            .build()
            .expect("reqwest client");
        Self {
            client,
            gate: crate::limit::RequestGate::default(),
        }
    }

    pub fn raw(&self) -> &Client {
        &self.client
    }

    pub async fn request(
        &self,
        method: Method,
        url: &str,
        form: Option<&[(String, String)]>,
        json: Option<&Value>,
        headers: &[(&str, String)],
        cookie: Option<&str>,
        max_bytes: usize,
    ) -> PlayerResult<HttpResponse> {
        let _permit = self.gate.acquire().await;
        let mut request = self.client.request(method, url);
        if let Some(form) = form {
            request = request.form(form);
        }
        if let Some(json) = json {
            request = request.json(json);
        }
        let mut header_map = HeaderMap::new();
        for (name, value) in headers {
            if let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(name.as_bytes()),
                HeaderValue::from_str(value),
            ) {
                header_map.insert(name, value);
            }
        }
        if let Some(cookie) = cookie.filter(|value| !value.is_empty()) {
            if let Ok(value) = HeaderValue::from_str(cookie) {
                header_map.insert(reqwest::header::COOKIE, value);
            }
        }
        let response = request
            .headers(header_map)
            .send()
            .await
            .map_err(|error| transport_error(&error))?;
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        if let Some(length) = response.content_length() {
            if length as usize > max_bytes {
                return Err(PlayerError::new(
                    ErrorCode::ProviderError,
                    "平台响应超过允许的大小",
                ));
            }
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|error| transport_error(&error))?;
        if bytes.len() > max_bytes {
            return Err(PlayerError::new(
                ErrorCode::ProviderError,
                "平台响应超过允许的大小",
            ));
        }
        let body = String::from_utf8_lossy(&bytes).into_owned();
        Ok(HttpResponse {
            status,
            body,
            headers,
        })
    }

    pub async fn post_form(
        &self,
        url: &str,
        form: &[(String, String)],
        headers: &[(&str, String)],
        cookie: Option<&str>,
    ) -> PlayerResult<HttpResponse> {
        self.request(
            Method::POST,
            url,
            Some(form),
            None,
            headers,
            cookie,
            MAX_JSON_BYTES,
        )
        .await
    }

    pub async fn post_json(
        &self,
        url: &str,
        body: &Value,
        headers: &[(&str, String)],
        cookie: Option<&str>,
    ) -> PlayerResult<HttpResponse> {
        self.request(
            Method::POST,
            url,
            None,
            Some(body),
            headers,
            cookie,
            MAX_JSON_BYTES,
        )
        .await
    }

    pub async fn get(
        &self,
        url: &str,
        headers: &[(&str, String)],
        cookie: Option<&str>,
        max_bytes: usize,
    ) -> PlayerResult<HttpResponse> {
        self.request(Method::GET, url, None, None, headers, cookie, max_bytes)
            .await
    }

    pub async fn get_json(
        &self,
        url: &str,
        headers: &[(&str, String)],
        cookie: Option<&str>,
    ) -> PlayerResult<Value> {
        let response = self.get(url, headers, cookie, MAX_JSON_BYTES).await?;
        if !(200..300).contains(&response.status) {
            return Err(PlayerError::new(
                ErrorCode::ProviderError,
                format!("平台返回 HTTP {}", response.status),
            ));
        }
        parse_json(&response.body)
    }
}

pub fn parse_json(body: &str) -> PlayerResult<Value> {
    let trimmed = body.trim().trim_start_matches('\u{feff}');
    if let Ok(value) = serde_json::from_str(trimmed) {
        return Ok(value);
    }
    let start = trimmed
        .find(['{', '['])
        .ok_or_else(|| PlayerError::new(ErrorCode::ProviderError, "平台返回的不是 JSON"))?;
    let end = trimmed
        .rfind(['}', ']'])
        .ok_or_else(|| PlayerError::new(ErrorCode::ProviderError, "平台返回的 JSON 不完整"))?;
    serde_json::from_str(&trimmed[start..=end]).map_err(|error| {
        PlayerError::new(
            ErrorCode::ProviderError,
            format!("平台 JSON 解析失败: {error}"),
        )
    })
}

pub fn transport_error(error: &reqwest::Error) -> PlayerError {
    if error.is_timeout() {
        PlayerError::new(ErrorCode::Timeout, "平台请求超时").retryable(true)
    } else if error.is_connect() {
        PlayerError::new(ErrorCode::Network, "无法连接平台").retryable(true)
    } else {
        PlayerError::new(ErrorCode::Network, format!("平台请求失败: {error}")).retryable(true)
    }
}

pub fn map_lx(provider: &str, error: anyhow::Error) -> PlayerError {
    let text = error.to_string();
    let lower = text.to_ascii_lowercase();
    let code = if lower.contains("timeout") || lower.contains("timed out") {
        ErrorCode::Timeout
    } else if lower.contains("429") || lower.contains("too many") || lower.contains("频繁") {
        ErrorCode::RateLimited
    } else if lower.contains("401")
        || lower.contains("403")
        || lower.contains("login")
        || lower.contains("登录")
    {
        ErrorCode::AuthRequired
    } else if lower.contains("404") || lower.contains("not found") || lower.contains("不存在") {
        ErrorCode::NotFound
    } else {
        ErrorCode::ProviderError
    };
    PlayerError::new(code, format!("{provider} 请求失败"))
        .details(serde_json::json!({ "detail": text }))
}
