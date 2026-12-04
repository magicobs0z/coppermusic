//! 酷狗扫码登录、账号与播放链接。
//!
//! 移植自 DangoMusic `KugouWeb.kt` / `KugouDevice.kt` / `KugouLite.kt` /
//! `KugouGateway.kt` / `NativeLogin.kt` 的 `kugou()` 与 `KugouPlayback.kt`（GPL-3.0）。
//! 扫码走普通版网页二维码（`login-user.kugou.com/v2/qrcode` + `tokenLogin` 换网页会话）；
//! 扫码得到的 Cookie 里带 `KuGoo` / `KugooID` / `t`，概念版账号则按 `KugouLite` 的签名请求取歌。

use super::Provider;
use crate::cookie::{cookie_value, merge_set_cookies};
use crate::http::MAX_JSON_BYTES;
use crate::provider::{QrPollResult, ResolvedUrl};
use crate::sign::{form_body, md5_hex};
use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use num_bigint::BigUint;
use player_domain::{
    Account, AuthPollStatus, ErrorCode, PlayerError, PlayerResult, QrSession, Quality, Track,
};
use rand::Rng;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, OnceLock};

const WEB_SIGN_KEY: &str = "NVPh5oo715z5DIWAeQlhMDsWXXQV4hwt";
const LITE_APP_ID: &str = "3116";
const LITE_CLIENT_VERSION: &str = "11440";
/// 概念版取歌地址要求的版本号（和登录不同）。
const LITE_URL_VERSION: &str = "11430";
const LITE_SIGN_SALT: &str = "LnT6xpN3khm36zse0QzvmgTZ3waWdRSA";
const LITE_URL_KEY_SALT: &str = "185672dd44712f60bb1736df5a377e82";
const LITE_USER_AGENT: &str = "Android15-1070-11083-46-0-DiscoveryDRADProtocol-wifi";
const QR_PAGE: &str = "https://h5.kugou.com/apps/loginQRCode/html/index.html";

const GATEWAY_SALT: &str = "OIlwieks28dk2k092lksi2UIkp";
const APP_ID: &str = "1005";
const APP_VERSION: &str = "11430";
const APP_USER_AGENT: &str = "Android15-AndroidPhone-20489-46-0-wifi";
const WEB_USER_AGENT: &str = "Mozilla/5.0";
const KEY_SALT: &str = "57ae12eb6890223e355ccfcb74edf70d";

/// `KugouWeb.LOGIN_MODULUS`：tokenLogin 的 128 字节 RSA 块。
const LOGIN_MODULUS: &str = "B1B1EC76A1BBDBF0D18E8CD9A87E53FA3881E2F004C67C9DDA2CA677DBEFA3D61DF8463FE12D84FF4B4699E02C9D41CAB917F5A8FB9E35580C4BDF97763A0420A476295D763EE10174E6F9EBF7DF8A77BA5B20CDA4EE705DEF5BBA3C88567B9656E52C9CD5CD95CA735FF2D25F762B133273EEEB7B4F3EA8B6DA29040F3B67CD";
const TOKEN_ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;

// ---------------------------------------------------------------- 设备身份

#[derive(Debug, Clone)]
struct Device {
    guid: String,
    #[allow(dead_code)]
    dev: String,
    #[allow(dead_code)]
    mac: String,
    /// `BigInteger(1, MD5(guid)).toString()`：十进制设备号。
    mid: String,
}

static DEVICE: OnceLock<Device> = OnceLock::new();

/// `KugouDevice.get()`：进程内固定一套随机设备身份（原实现持久化到配置目录）。
fn device() -> &'static Device {
    DEVICE.get_or_init(|| {
        let mut rng = rand::thread_rng();
        let mut hex = |bytes: usize| {
            (0..bytes)
                .map(|_| format!("{:02X}", rng.gen::<u8>()))
                .collect::<String>()
        };
        let guid = hex(16);
        let dev = hex(5);
        let mac = (0..6)
            .map(|_| format!("{:02X}", rng.gen::<u8>()))
            .collect::<Vec<_>>()
            .join(":");
        let mid = BigUint::parse_bytes(md5_hex(&guid).as_bytes(), 16)
            .map(|value| value.to_str_radix(10))
            .unwrap_or_default();
        Device {
            guid,
            dev,
            mac,
            mid,
        }
    })
}

fn decimal_mid(guid: &str) -> String {
    BigUint::parse_bytes(md5_hex(guid).as_bytes(), 16)
        .map(|value| value.to_str_radix(10))
        .unwrap_or_default()
}

// ---------------------------------------------------------------- 签名与请求

fn sorted_pairs(params: &BTreeMap<String, String>) -> String {
    params
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("")
}

fn as_slice(params: &BTreeMap<String, String>) -> Vec<(String, String)> {
    params
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// `KugouWeb.signed()`：网页签名，大写 MD5。
fn web_signed(values: &[(&str, String)], device_guid: &str) -> BTreeMap<String, String> {
    let mut params = BTreeMap::new();
    params.insert("appid".into(), "1014".into());
    params.insert("srcappid".into(), "2919".into());
    params.insert("clientver".into(), "20000".into());
    params.insert(
        "clienttime".into(),
        player_domain::now_epoch_ms().to_string(),
    );
    params.insert("mid".into(), device_guid.into());
    params.insert("uuid".into(), device_guid.into());
    params.insert("dfid".into(), "-".into());
    for (key, value) in values {
        params.insert((*key).into(), value.clone());
    }
    let material = format!("{WEB_SIGN_KEY}{}{WEB_SIGN_KEY}", sorted_pairs(&params));
    params.insert("signature".into(), md5_hex(material).to_uppercase());
    params
}

/// `KugouLite.sign()` / `KugouGateway.signature()`：小写 MD5。
fn salted_sign(salt: &str, params: &BTreeMap<String, String>, body: &str) -> String {
    md5_hex(format!("{salt}{}{body}{salt}", sorted_pairs(params)))
}

async fn web_get(
    provider: &Provider,
    path: &str,
    values: &[(&str, String)],
    device_guid: &str,
    cookie: Option<&str>,
) -> PlayerResult<(Value, Vec<String>)> {
    let params = web_signed(values, device_guid);
    let url = format!("{path}?{}", form_body(&as_slice(&params)));
    let response = provider
        .http
        .get(
            &url,
            &[
                ("User-Agent", WEB_USER_AGENT.into()),
                ("Referer", "https://www.kugou.com/".into()),
            ],
            cookie,
            MAX_JSON_BYTES,
        )
        .await?;
    if !(200..300).contains(&response.status) {
        return Err(provider_error(format!(
            "酷狗登录返回 HTTP {}",
            response.status
        )));
    }
    let body = crate::http::parse_json(&response.body)?;
    Ok((body, response.set_cookies()))
}

fn provider_error(message: impl Into<String>) -> PlayerError {
    PlayerError::new(ErrorCode::ProviderError, message)
}

fn number(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(Value::as_i64)
        .or_else(|| value.get(key).and_then(Value::as_u64).map(|v| v as i64))
        .or_else(|| {
            value
                .get(key)
                .and_then(Value::as_str)
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Number(value)) => value.to_string(),
        Some(Value::Bool(value)) => value.to_string(),
        _ => String::new(),
    }
}

fn obj<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|value| value.is_object())
}

// ---------------------------------------------------------------- 扫码登录

/// `NativeLogin.kugou()`：普通版网页二维码。
pub async fn qr_begin(provider: &Provider) -> PlayerResult<QrSession> {
    let device_guid = device().guid.to_lowercase();
    let qrcode_txt = format!("{QR_PAGE}?appid=1014&");
    let values = [
        ("clientver", "1000".to_owned()),
        ("type", "1".to_owned()),
        ("plat", "4".to_owned()),
        ("qrcode_txt", qrcode_txt),
    ];
    let (root, set_cookies) = web_get(
        provider,
        "https://login-user.kugou.com/v2/qrcode",
        &values,
        &device_guid,
        None,
    )
    .await?;
    if number(&root, "status") != 1 {
        return Err(provider_error(format!(
            "酷狗拒绝了二维码请求（error_code {}）",
            number(&root, "error_code")
        )));
    }
    let data = obj(&root, "data").ok_or_else(|| provider_error("酷狗没有返回二维码数据"))?;
    let key = text(data, "qrcode");
    if key.is_empty() {
        return Err(provider_error("酷狗没有返回二维码 key"));
    }
    let image = text(data, "qrcode_img");
    let initial_cookies = merge_set_cookies(None, &set_cookies, &[]);
    let (session_id, _) = provider.new_pending(key.clone());
    {
        let mut pending = provider.pending();
        if let Some(slot) = pending.get_mut(&session_id) {
            slot.extra.insert("device".into(), device_guid);
            if !initial_cookies.is_empty() {
                slot.extra.insert("cookies".into(), initial_cookies);
            }
        }
    }
    // `NativeLogin.kugou()` 直接展示服务端 PNG；文本兜底用酷狗概念版同样的扫码页。
    let mut session = provider.qr_session(session_id, &format!("{QR_PAGE}?qrcode={key}"))?;
    if image.starts_with("data:image/") {
        session.qr_data_url = image;
    }
    Ok(session)
}

/// `NativeLogin.kugou()` 的轮询 + `KugouWeb.tokenLogin()` 换网页会话。
pub async fn qr_poll(provider: &Provider, session_id: &str) -> PlayerResult<QrPollResult> {
    let pending = provider
        .get_pending(session_id)
        .ok_or_else(|| PlayerError::new(ErrorCode::NotFound, "二维码会话不存在或已取消"))?;
    if pending.expired() {
        provider.drop_pending(session_id);
        return Ok(expired());
    }
    let device_guid = pending
        .extra
        .get("device")
        .cloned()
        .unwrap_or_else(|| device().guid.to_lowercase());
    let cookies = pending.extra.get("cookies").cloned().unwrap_or_default();

    let values = [
        ("clientver", "1000".to_owned()),
        ("plat", "4".to_owned()),
        ("qrcode", pending.key.clone()),
    ];
    let (root, set_cookies) = web_get(
        provider,
        "https://login-user.kugou.com/v2/get_userinfo_qrcode",
        &values,
        &device_guid,
        Some(cookies.as_str()),
    )
    .await?;
    let cookies = merge_set_cookies(
        (!cookies.is_empty()).then_some(cookies.as_str()),
        &set_cookies,
        &[],
    );
    store_cookies(provider, session_id, &cookies);
    if number(&root, "status") != 1 {
        return Err(provider_error(format!(
            "酷狗拒绝了扫码轮询（error_code {}）",
            number(&root, "error_code")
        )));
    }
    let data = obj(&root, "data").ok_or_else(|| provider_error("酷狗没有返回扫码状态"))?;
    match number(data, "status") {
        1 => Ok(pending_result(AuthPollStatus::Pending)),
        2 => Ok(pending_result(AuthPollStatus::Scanned)),
        4 => {
            let info = obj(data, "userinfo")
                .or_else(|| obj(data, "user_info"))
                .unwrap_or(data);
            let id = first_non_empty(&[text(info, "userid"), text(data, "userid")]);
            let token = first_non_empty(&[text(info, "token"), text(data, "token")]);
            if id.is_empty() || token.is_empty() {
                return Err(provider_error("酷狗登录成功但没有返回账号凭证"));
            }
            let (login, login_cookies) =
                token_login(provider, &id, &token, &device_guid, &cookies).await?;
            let cookies = merge_set_cookies(
                (!cookies.is_empty()).then_some(cookies.as_str()),
                &login_cookies,
                &[],
            );
            let account_data = obj(&login, "data");
            let web_token = first_non_empty(&[
                cookie_part(&cookies, "t"),
                account_data
                    .map(|data| text(data, "token"))
                    .unwrap_or_default(),
            ]);
            if web_token.is_empty() {
                return Err(provider_error("酷狗登录成功但没有返回网页 token"));
            }
            let web_id = first_non_empty(&[cookie_part(&cookies, "KugooID"), id.clone()]);
            let nickname = first_non_empty(&[
                account_data
                    .map(|data| text(data, "nickname"))
                    .unwrap_or_default(),
                text(info, "nickname"),
                text(data, "nickname"),
            ]);
            let avatar = kugou_image(&first_non_empty(&[
                account_data
                    .map(|data| text(data, "pic"))
                    .unwrap_or_default(),
                text(info, "pic"),
                text(info, "picurl"),
                text(data, "pic"),
            ]));
            let cookies = merge_set_cookies(
                (!cookies.is_empty()).then_some(cookies.as_str()),
                &[
                    format!("kg_device={device_guid}; Path=/"),
                    format!("userid={web_id}; Path=/"),
                    format!("token={web_token}; Path=/"),
                    format!("nickname={nickname}; Path=/"),
                    format!("pic={avatar}; Path=/"),
                ],
                &[],
            );
            provider.drop_pending(session_id);
            Ok(QrPollResult {
                status: AuthPollStatus::Confirmed,
                account: Some(Account {
                    nickname,
                    avatar_url: (!avatar.is_empty()).then_some(avatar),
                    vip: false,
                }),
                cookie: Some(cookies),
            })
        }
        _ => {
            provider.drop_pending(session_id);
            Ok(expired())
        }
    }
}

fn store_cookies(provider: &Provider, session_id: &str, cookies: &str) {
    let mut pending = provider.pending();
    if let Some(slot) = pending.get_mut(session_id) {
        slot.extra.insert("cookies".into(), cookies.to_owned());
    }
}

fn expired() -> QrPollResult {
    QrPollResult {
        status: AuthPollStatus::Expired,
        account: None,
        cookie: None,
    }
}

fn pending_result(status: AuthPollStatus) -> QrPollResult {
    QrPollResult {
        status,
        account: None,
        cookie: None,
    }
}

fn first_non_empty(values: &[String]) -> String {
    values
        .iter()
        .find(|value| !value.is_empty())
        .cloned()
        .unwrap_or_default()
}

// ---------------------------------------------------------------- 网页 token 换会话

/// `KugouWeb.tokenLogin()` + `encryptToken()`。
async fn token_login(
    provider: &Provider,
    user_id: &str,
    qr_token: &str,
    device_guid: &str,
    cookies: &str,
) -> PlayerResult<(Value, Vec<String>)> {
    let now = player_domain::now_epoch_ms();
    let key = random_token_key();
    let (pk, params) = encrypt_token(qr_token, &key, now)?;
    let values = [
        ("clientver", "20000".to_owned()),
        ("clienttime", (now / 1000).to_string()),
        ("dev", "web".to_owned()),
        ("userid", user_id.to_owned()),
        ("plat", "4".to_owned()),
        ("clienttime_ms", now.to_string()),
        ("pk", pk),
        ("params", params),
    ];
    let signed = web_signed(&values, device_guid);
    let url = format!(
        "https://loginservice.kugou.com/v1/login_by_token_get?{}",
        form_body(&as_slice(&signed))
    );
    let response = provider
        .http
        .get(
            &url,
            &[
                ("User-Agent", WEB_USER_AGENT.into()),
                ("Referer", "https://www.kugou.com/".into()),
            ],
            Some(cookies),
            MAX_JSON_BYTES,
        )
        .await?;
    let body = crate::http::parse_json(&response.body)?;
    if number(&body, "status") != 1 {
        return Err(provider_error(format!(
            "酷狗拒绝了登录换票（error {}）",
            number(&body, "error_code")
        )));
    }
    Ok((body, response.set_cookies()))
}

fn random_token_key() -> String {
    let mut rng = rand::thread_rng();
    (0..16)
        .map(|_| TOKEN_ALPHABET[rng.gen_range(0..TOKEN_ALPHABET.len())] as char)
        .collect()
}

fn encrypt_token(token: &str, key: &str, now: u64) -> PlayerResult<(String, String)> {
    let digest = md5_hex(key);
    let payload = json!({ "token": token }).to_string();
    let encrypted = Aes256CbcEnc::new_from_slices(digest.as_bytes(), &digest.as_bytes()[16..])
        .map_err(|_| provider_error("酷狗 token 加密失败"))?
        .encrypt_padded_vec_mut::<Pkcs7>(payload.as_bytes());
    let encrypted_hex = encrypted
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();

    let mut block = [0u8; 128];
    let metadata = json!({ "clienttime_ms": now, "key": key }).to_string();
    let bytes = metadata.as_bytes();
    if bytes.len() >= block.len() {
        return Err(provider_error("酷狗 token 元数据过长"));
    }
    block[..bytes.len()].copy_from_slice(bytes);
    let modulus = BigUint::parse_bytes(LOGIN_MODULUS.as_bytes(), 16)
        .ok_or_else(|| provider_error("酷狗登录模数无效"))?;
    let encoded = BigUint::from_bytes_be(&block)
        .modpow(&BigUint::from(65537u32), &modulus)
        .to_str_radix(16);
    let width = (encoded.len() + 3) / 4 * 4;
    Ok((format!("{encoded:0>width$}"), encrypted_hex))
}

// ---------------------------------------------------------------- 账号

/// `KugouWeb.cookiePart()`：`KuGoo` Cookie 里 `a=1&b=2` 形式的字段。
fn cookie_part(cookie: &str, name: &str) -> String {
    let raw = cookie_value(cookie, "KuGoo").unwrap_or("");
    let value = raw
        .split('&')
        .find_map(|part| part.strip_prefix(&format!("{name}=")))
        .map(str::to_owned)
        .or_else(|| cookie_value(cookie, name).map(str::to_owned))
        .unwrap_or_default();
    urlencoding::decode(&value)
        .map(|value| value.into_owned())
        .unwrap_or_default()
}

/// `KugouCatalog.image()`：把 `{size}` 换成 300，并只接受 https 地址。
fn kugou_image(raw: &str) -> String {
    let value = raw.replace("{size}", "300").trim().to_owned();
    let url = if let Some(rest) = value.strip_prefix("//") {
        format!("https:{rest}")
    } else if let Some(rest) = value.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        value
    };
    let Some(rest) = url.strip_prefix("https://") else {
        return String::new();
    };
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains('@') {
        String::new()
    } else {
        url
    }
}

struct KgSession {
    userid: String,
    token: String,
    device: String,
    concept: bool,
}

fn kg_session(cookie: &str) -> Option<KgSession> {
    let userid = first_non_empty(&[
        cookie_value(cookie, "userid").unwrap_or("").to_owned(),
        cookie_part(cookie, "KugooID"),
    ]);
    let token = first_non_empty(&[
        cookie_value(cookie, "token").unwrap_or("").to_owned(),
        cookie_part(cookie, "t"),
    ]);
    if userid.is_empty() || token.is_empty() {
        return None;
    }
    let device = first_non_empty(&[
        cookie_value(cookie, "kg_device").unwrap_or("").to_owned(),
        device().guid.to_lowercase(),
    ]);
    let concept = cookie_value(cookie, "concept")
        .map(|value| value == "1")
        .unwrap_or(false);
    Some(KgSession {
        userid,
        token,
        device,
        concept,
    })
}

pub async fn account(provider: &Provider) -> PlayerResult<Option<Account>> {
    let Some(cookie) = provider.cookie().filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let id = first_non_empty(&[
        cookie_value(&cookie, "userid").unwrap_or("").to_owned(),
        cookie_part(&cookie, "KugooID"),
    ]);
    if id.is_empty() {
        return Ok(None);
    }
    let nickname = first_non_empty(&[
        cookie_value(&cookie, "nickname").unwrap_or("").to_owned(),
        cookie_part(&cookie, "KugooNickName"),
    ]);
    let avatar = kugou_image(&first_non_empty(&[
        cookie_value(&cookie, "pic").unwrap_or("").to_owned(),
        cookie_part(&cookie, "Pic"),
        cookie_part(&cookie, "KugooPic"),
    ]));
    Ok(Some(Account {
        nickname,
        avatar_url: (!avatar.is_empty()).then_some(avatar),
        vip: false,
    }))
}

// ---------------------------------------------------------------- 音质

/// `AudioQuality.kugouQualities`：从高到低。
fn kugou_qualities(quality: Quality) -> Vec<&'static str> {
    match quality {
        Quality::Flac | Quality::Flac24Bit | Quality::HiRes => vec!["flac", "320", "128"],
        Quality::K320 => vec!["320", "128"],
        Quality::K128 => vec!["128"],
    }
}

fn quality_of(quality: &str) -> Quality {
    match quality {
        "flac" => Quality::Flac,
        "320" => Quality::K320,
        _ => Quality::K128,
    }
}

/// 实际拿到的档位：有 flac 扩展名才是无损；mp3 最高只到 320k。
fn obtained_quality(quality: &str, ext: &str) -> Quality {
    if ext.eq_ignore_ascii_case("flac") {
        Quality::Flac
    } else if quality == "flac" {
        Quality::K320
    } else {
        quality_of(quality)
    }
}

fn extension_of(ext: &str, url: &str) -> Option<String> {
    if !ext.is_empty() {
        let ext = ext.to_ascii_lowercase();
        return matches!(ext.as_str(), "mp3" | "flac" | "ogg" | "vorbis").then_some(ext);
    }
    let path = url.split('?').next().unwrap_or("").to_ascii_lowercase();
    ["mp3", "flac", "ogg", "m4a"]
        .iter()
        .find(|ext| path.ends_with(&format!(".{ext}")))
        .map(|ext| (*ext).to_owned())
}

fn playback_headers() -> Vec<(String, String)> {
    vec![
        ("Referer".into(), "https://m.kugou.com/".into()),
        ("User-Agent".into(), WEB_USER_AGENT.into()),
    ]
}

fn resolved(url: String, quality: &str, ext: &str) -> ResolvedUrl {
    let extension = extension_of(ext, &url);
    let detected = extension.as_deref().unwrap_or(ext);
    ResolvedUrl {
        url,
        quality: obtained_quality(quality, detected),
        extension,
        headers: playback_headers(),
    }
}

// ---------------------------------------------------------------- 播放入口

pub async fn resolve(
    provider: &Provider,
    track: &Track,
    quality: Quality,
) -> PlayerResult<ResolvedUrl> {
    let hash = track
        .extra
        .get("hash")
        .filter(|value| value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .cloned()
        .unwrap_or_else(|| track.native_id.clone());
    if hash.len() != 32 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(PlayerError::invalid_param("酷狗歌曲 hash 无效"));
    }
    let qualities = kugou_qualities(quality);
    let cookie = provider.cookie().filter(|value| !value.is_empty());

    if let Some(cookie) = cookie {
        if let Some(session) = kg_session(&cookie) {
            let found = if session.concept {
                concept_resolve(provider, track, &hash, &session, &cookie, &qualities).await?
            } else {
                standard_resolve(provider, track, &hash, &session, &cookie, &qualities).await?
            };
            if let Some(result) = found {
                return Ok(result);
            }
        }
    }
    if let Some(result) = guest_resolve(provider, &hash).await? {
        return Ok(result);
    }
    Err(provider_error("酷狗没有返回可播放地址"))
}

// ---------------------------------------------------------------- 普通版取歌

async fn standard_resolve(
    provider: &Provider,
    track: &Track,
    hash: &str,
    session: &KgSession,
    cookie: &str,
    qualities: &[&'static str],
) -> PlayerResult<Option<ResolvedUrl>> {
    let variants = if track
        .album
        .as_ref()
        .map(|album| !album.id.is_empty())
        .unwrap_or(false)
        || track
            .extra
            .get("albumAudioId")
            .map(|value| !value.is_empty())
            .unwrap_or(false)
    {
        vec![true, false]
    } else {
        vec![false]
    };
    let high: Vec<&'static str> = qualities
        .iter()
        .copied()
        .filter(|quality| *quality != "128")
        .collect();
    if let Some(result) = app_try(provider, track, hash, session, cookie, &high, &variants).await? {
        return Ok(Some(result));
    }
    for metadata in &variants {
        let root = web_song_info(provider, track, hash, session, cookie, *metadata).await?;
        check_status(&root)?;
        if let Some(result) = candidate(&root, track, qualities[0]) {
            return Ok(Some(result));
        }
    }
    // 网页会话不一定被 App 接口接受：最后再向 App 要 128k。
    app_try(provider, track, hash, session, cookie, &["128"], &variants).await
}

async fn app_try(
    provider: &Provider,
    track: &Track,
    hash: &str,
    session: &KgSession,
    cookie: &str,
    qualities: &[&'static str],
    variants: &[bool],
) -> PlayerResult<Option<ResolvedUrl>> {
    let mut trial = None;
    for quality in qualities {
        for metadata in variants {
            let root =
                app_song_url(provider, track, hash, session, cookie, quality, *metadata).await?;
            check_verification(&root)?;
            if let Some(result) = candidate(&root, track, quality) {
                if !is_trial(&root, track) {
                    return Ok(Some(result));
                }
                trial.get_or_insert(result);
            }
        }
    }
    Ok(trial)
}

/// `KugouPlayback.request()`：App 接口 `/v5/url`。
async fn app_song_url(
    provider: &Provider,
    track: &Track,
    hash: &str,
    session: &KgSession,
    cookie: &str,
    quality: &str,
    metadata: bool,
) -> PlayerResult<Value> {
    let hash = hash.to_ascii_lowercase();
    let mid = decimal_mid(&session.device);
    let now = player_domain::now_epoch_ms() / 1000;
    let dfid = first_non_empty(&[
        cookie_value(cookie, "kg_dfid").unwrap_or("").to_owned(),
        "-".into(),
    ]);
    let mut params = BTreeMap::new();
    params.insert("appid".into(), APP_ID.into());
    params.insert("clientver".into(), APP_VERSION.into());
    params.insert("clienttime".into(), now.to_string());
    params.insert("mid".into(), mid.clone());
    params.insert("uuid".into(), session.device.clone());
    params.insert("dfid".into(), dfid.clone());
    params.insert("userid".into(), session.userid.clone());
    params.insert("token".into(), session.token.clone());
    params.insert("hash".into(), hash.clone());
    params.insert("quality".into(), quality.into());
    params.insert(
        "album_id".into(),
        album_value(
            metadata,
            track.album.as_ref().map(|album| album.id.as_str()),
        ),
    );
    params.insert(
        "album_audio_id".into(),
        album_value(
            metadata,
            track.extra.get("albumAudioId").map(String::as_str),
        ),
    );
    params.insert("area_code".into(), "1".into());
    params.insert("ssa_flag".into(), "is_fromtrack".into());
    params.insert("version".into(), APP_VERSION.into());
    params.insert("page_id".into(), "151369488".into());
    params.insert("ppage_id".into(), "463467626,350369493,788954147".into());
    params.insert("behavior".into(), "play".into());
    params.insert("pid".into(), "2".into());
    params.insert("cmd".into(), "26".into());
    params.insert("pidversion".into(), "3001".into());
    params.insert("IsFreePart".into(), "0".into());
    params.insert("cdnBackup".into(), "1".into());
    params.insert("module".into(), String::new());
    let key = md5_hex(format!("{hash}{KEY_SALT}{APP_ID}{mid}{}", session.userid));
    params.insert("key".into(), key);
    params.insert("signature".into(), salted_sign(GATEWAY_SALT, &params, ""));
    let url = format!(
        "https://gateway.kugou.com/v5/url?{}",
        form_body(&as_slice(&params))
    );
    let response = provider
        .http
        .get(
            &url,
            &[
                ("User-Agent", APP_USER_AGENT.into()),
                ("x-router", "trackercdn.kugou.com".into()),
                ("mid", mid),
                ("dfid", dfid),
                (
                    "clienttime",
                    params.get("clienttime").cloned().unwrap_or_default(),
                ),
                ("kg-rc", "1".into()),
                ("kg-rec", "1".into()),
                ("kg-thash", "5d816a0".into()),
                ("kg-rf", "B9EDA08A64250DEFFBCADDEE00F8F25F".into()),
            ],
            Some(cookie),
            MAX_JSON_BYTES,
        )
        .await?;
    crate::http::parse_json(&response.body)
}

fn album_value(metadata: bool, value: Option<&str>) -> String {
    if !metadata {
        return "0".into();
    }
    let value = value.unwrap_or("");
    if value.is_empty() {
        "0".into()
    } else {
        value.to_owned()
    }
}

/// `KugouWeb.songInfo()`：网页播放接口（一般只给 128k）。
async fn web_song_info(
    provider: &Provider,
    track: &Track,
    hash: &str,
    session: &KgSession,
    cookie: &str,
    metadata: bool,
) -> PlayerResult<Value> {
    let dfid = first_non_empty(&[
        cookie_value(cookie, "kg_dfid").unwrap_or("").to_owned(),
        "-".into(),
    ]);
    let album = if metadata {
        track
            .album
            .as_ref()
            .map(|album| album.id.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let values = [
        ("hash", hash.to_owned()),
        ("album_id", album),
        ("platid", "4".to_owned()),
        ("userid", session.userid.clone()),
        ("token", session.token.clone()),
        ("dfid", dfid),
    ];
    let (root, _) = web_get(
        provider,
        "https://wwwapi.kugou.com/play/songinfo",
        &values,
        &session.device,
        Some(cookie),
    )
    .await?;
    if number(&root, "err_code") == 30020 {
        return Err(provider_error("酷狗要求额外的安全验证，请稍后再试"));
    }
    Ok(root)
}

// ---------------------------------------------------------------- 概念版取歌

/// `KugouLite.songUrl()`。
async fn concept_resolve(
    provider: &Provider,
    track: &Track,
    hash: &str,
    session: &KgSession,
    cookie: &str,
    qualities: &[&'static str],
) -> PlayerResult<Option<ResolvedUrl>> {
    ensure_daily_vip(provider, session, cookie).await;
    let mut trial = None;
    for quality in qualities {
        let root = lite_url_request(provider, track, hash, session, cookie, quality).await?;
        check_verification(&root)?;
        let Some(url) = play_url(&root) else { continue };
        let ext = text(&root, "extName");
        let ext_lower = ext.to_ascii_lowercase();
        if !ext_lower.is_empty() && ext_lower != "mp3" && ext_lower != "flac" {
            continue;
        }
        let seconds = number(&root, "timeLength");
        let duration = (track.duration_ms / 1000) as i64;
        let trial_only = seconds > 0 && duration > 5 && seconds < duration - 5;
        let result = resolved(url, quality, &ext);
        if !trial_only {
            return Ok(Some(result));
        }
        trial.get_or_insert(result);
    }
    Ok(trial)
}

/// `KugouLite.urlRequest()`。
async fn lite_url_request(
    provider: &Provider,
    track: &Track,
    hash: &str,
    session: &KgSession,
    cookie: &str,
    quality: &str,
) -> PlayerResult<Value> {
    let hash = hash.to_ascii_lowercase();
    let mut params = lite_base(session);
    let random_dfid: String = {
        let mut rng = rand::thread_rng();
        (0..24)
            .map(|_| {
                let chars = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
                chars[rng.gen_range(0..chars.len())] as char
            })
            .collect()
    };
    params.insert("dfid".into(), random_dfid);
    params.insert(
        "album_id".into(),
        track
            .album
            .as_ref()
            .map(|album| album.id.clone())
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| "0".into()),
    );
    params.insert("area_code".into(), "1".into());
    params.insert("hash".into(), hash.clone());
    params.insert("ssa_flag".into(), "is_fromtrack".into());
    params.insert("version".into(), LITE_URL_VERSION.into());
    params.insert("page_id".into(), "967177915".into());
    params.insert("quality".into(), quality.into());
    params.insert("album_audio_id".into(), "0".into());
    params.insert("behavior".into(), "play".into());
    params.insert("pid".into(), "411".into());
    params.insert("cmd".into(), "26".into());
    params.insert("pidversion".into(), "3001".into());
    params.insert("IsFreePart".into(), "0".into());
    params.insert("ppage_id".into(), "356753938,823673182,967485191".into());
    params.insert("cdnBackup".into(), "1".into());
    params.insert("module".into(), String::new());
    params.insert("clientver".into(), LITE_URL_VERSION.into());
    let key = md5_hex(format!(
        "{hash}{LITE_URL_KEY_SALT}{LITE_APP_ID}{}{}",
        device().mid,
        session.userid
    ));
    params.insert("key".into(), key);
    params.insert("signature".into(), salted_sign(LITE_SIGN_SALT, &params, ""));
    let url = format!(
        "https://gateway.kugou.com/v5/url?{}",
        form_body(&as_slice(&params))
    );
    let response = provider
        .http
        .get(
            &url,
            &[
                ("User-Agent", LITE_USER_AGENT.into()),
                ("dfid", params.get("dfid").cloned().unwrap_or_default()),
                ("mid", device().mid.clone()),
                (
                    "clienttime",
                    params.get("clienttime").cloned().unwrap_or_default(),
                ),
                ("kg-rc", "1".into()),
                ("kg-rec", "1".into()),
                ("kg-thash", "5d816a0".into()),
                ("kg-rf", "B9EDA08A64250DEFFBCADDEE00F8F25F".into()),
                ("x-router", "trackercdn.kugou.com".into()),
            ],
            Some(cookie),
            MAX_JSON_BYTES,
        )
        .await?;
    crate::http::parse_json(&response.body)
}

/// `KugouLite.base()`：概念版身份。
fn lite_base(session: &KgSession) -> BTreeMap<String, String> {
    let mut params = BTreeMap::new();
    params.insert("dfid".into(), "-".into());
    params.insert("mid".into(), device().mid.clone());
    params.insert("uuid".into(), "-".into());
    params.insert("appid".into(), LITE_APP_ID.into());
    params.insert("clientver".into(), LITE_CLIENT_VERSION.into());
    params.insert(
        "clienttime".into(),
        (player_domain::now_epoch_ms() / 1000).to_string(),
    );
    params.insert("token".into(), session.token.clone());
    params.insert("userid".into(), session.userid.clone());
    params
}

fn play_url(root: &Value) -> Option<String> {
    let raw = root.get("url").or_else(|| root.get("play_url"))?;
    let values: Vec<String> = if let Some(array) = raw.as_array() {
        array
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    } else {
        raw.as_str().map(str::to_owned).into_iter().collect()
    };
    values
        .iter()
        .flat_map(|value| split_urls(value))
        .find(|url| url.starts_with("https://") || url.starts_with("http://"))
}

/// 每日免费会员（`KugouLite.ensureDailyVip()`）：失败不影响播放。
async fn ensure_daily_vip(provider: &Provider, session: &KgSession, cookie: &str) {
    static CLAIMED: Mutex<String> = Mutex::new(String::new());
    let day = chrono::Utc::now()
        .with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8"))
        .format("%Y-%m-%d")
        .to_string();
    let mark = format!("{}@{day}", session.userid);
    {
        let mut claimed = CLAIMED.lock().unwrap_or_else(|p| p.into_inner());
        if *claimed == mark {
            return;
        }
        *claimed = mark;
    }
    let union = lite_request(
        provider,
        "https://kugouvip.kugou.com/v1/get_union_vip",
        &[
            ("busi_type", "concept".to_owned()),
            ("opt_product_types", "dvip,qvip".to_owned()),
            ("product_type", "svip".to_owned()),
        ],
        session,
        cookie,
        None,
        &[],
    )
    .await;
    let Ok(union) = union else { return };
    if error_code(&union) != 0 || is_vip(&union) {
        return;
    }
    let claim = lite_request(
        provider,
        "https://gateway.kugou.com/youth/v1/recharge/receive_vip_listen_song",
        &[("source_id", "90139".to_owned()), ("receive_day", day)],
        session,
        cookie,
        Some(String::new()),
        &[],
    )
    .await;
    let Ok(claim) = claim else { return };
    if !succeeded(&claim) {
        return;
    }
    let _ = lite_request(
        provider,
        "https://gateway.kugou.com/youth/v1/listen_song/upgrade_vip_reward",
        &[
            ("kugouid", session.userid.clone()),
            ("ad_type", "1".to_owned()),
        ],
        session,
        cookie,
        Some(String::new()),
        &[],
    )
    .await;
}

/// `KugouLite.request()`：概念版签名请求；`body` 为 `Some` 时用 POST。
async fn lite_request(
    provider: &Provider,
    url: &str,
    values: &[(&str, String)],
    session: &KgSession,
    cookie: &str,
    body: Option<String>,
    extra: &[(&str, String)],
) -> PlayerResult<Value> {
    let mut params = lite_base(session);
    for (key, value) in values {
        params.insert((*key).into(), value.clone());
    }
    let body_text = body.clone().unwrap_or_default();
    params.insert(
        "signature".into(),
        salted_sign(LITE_SIGN_SALT, &params, &body_text),
    );
    let target = format!("{url}?{}", form_body(&as_slice(&params)));
    let mut headers = vec![
        ("User-Agent", LITE_USER_AGENT.to_string()),
        ("dfid", params.get("dfid").cloned().unwrap_or_default()),
        ("mid", params.get("mid").cloned().unwrap_or_default()),
        (
            "clienttime",
            params.get("clienttime").cloned().unwrap_or_default(),
        ),
        ("kg-rc", "1".to_string()),
        ("kg-rec", "1".to_string()),
        ("kg-thash", "5d816a0".to_string()),
        ("kg-rf", "B9EDA08A64250DEFFBCADDEE00F8F25F".to_string()),
    ];
    for (key, value) in extra {
        headers.push((key, value.clone()));
    }
    let response = match body {
        // 原实现 `request(..., body = "", contentType = form)`：POST 一个空表单体。
        Some(_) => {
            provider
                .http
                .request(
                    reqwest::Method::POST,
                    &target,
                    Some(&[]),
                    None,
                    &headers,
                    Some(cookie),
                    MAX_JSON_BYTES,
                )
                .await
        }
        None => {
            provider
                .http
                .get(&target, &headers, Some(cookie), MAX_JSON_BYTES)
                .await
        }
    }?;
    crate::http::parse_json(&response.body)
}

// ---------------------------------------------------------------- 游客取歌

async fn guest_resolve(provider: &Provider, hash: &str) -> PlayerResult<Option<ResolvedUrl>> {
    let url = format!("https://m.kugou.com/app/i/getSongInfo.php?cmd=playInfo&hash={hash}");
    let response = provider
        .http
        .get(
            &url,
            &[
                ("Referer", "https://m.kugou.com/".into()),
                ("User-Agent", WEB_USER_AGENT.into()),
            ],
            None,
            MAX_JSON_BYTES,
        )
        .await?;
    let root = crate::http::parse_json(&response.body)?;
    Ok(candidate(&root, &dummy_track(hash), "128"))
}

fn dummy_track(hash: &str) -> Track {
    let mut track = Track::new(player_domain::ProviderId::Kg, hash.to_owned());
    track.duration_ms = 0;
    track
}

// ---------------------------------------------------------------- 响应解析

fn check_status(root: &Value) -> PlayerResult<()> {
    check_verification(root)?;
    Ok(())
}

/// `KugouLite.checkVerification()`。
fn check_verification(root: &Value) -> PlayerResult<()> {
    let code = error_code(root);
    let message = first_non_empty(&[text(root, "error"), text(root, "error_msg")]);
    if code == 20028 || message.contains("本次请求需要验证") {
        return Err(provider_error(
            "酷狗要求安全验证，请在酷狗 App 里播放一次后再试",
        ));
    }
    Ok(())
}

/// `KugouLite.errorCode()`。
fn error_code(root: &Value) -> i64 {
    let code = number(root, "errcode");
    if code != 0 {
        return code;
    }
    let code = number(root, "error_code");
    if code != 0 {
        return code;
    }
    obj(root, "data")
        .map(|data| {
            let code = number(data, "errcode");
            if code != 0 {
                code
            } else {
                number(data, "error_code")
            }
        })
        .unwrap_or(0)
}

fn succeeded(root: &Value) -> bool {
    let status = if root.get("status").is_some() {
        number(root, "status")
    } else {
        obj(root, "data")
            .map(|data| number(data, "status"))
            .unwrap_or(1)
    };
    error_code(root) == 0 && status == 1
}

fn is_vip(root: &Value) -> bool {
    let Some(data) = obj(root, "data") else {
        return false;
    };
    if number(data, "vip_type") > 0 || number(data, "is_vip") > 0 {
        return true;
    }
    data.get("busi_vip")
        .and_then(Value::as_array)
        .map(|items| {
            items.iter().any(|item| {
                item.is_object() && (number(item, "is_vip") > 0 || number(item, "vip_type") > 0)
            })
        })
        .unwrap_or(false)
}

/// `KugouPlayback.candidates()` / `KugouLite.playUrl()` 的公共地址解析。
fn candidate(root: &Value, track: &Track, quality: &str) -> Option<ResolvedUrl> {
    let data = obj(root, "data").unwrap_or(root);
    if number(root, "status") != 1 && number(data, "status") != 1 {
        return None;
    }
    let format = first_non_empty(&[text(data, "extName"), text(data, "extname")]);
    if !format.is_empty() {
        let lower = format.to_ascii_lowercase();
        if !matches!(lower.as_str(), "mp3" | "ogg" | "vorbis" | "flac") {
            return None;
        }
    }
    let mut urls = Vec::new();
    let mut seen = HashSet::new();
    for key in ["play_url", "url", "backup_url"] {
        let Some(raw) = data.get(key) else { continue };
        let values: Vec<String> = if let Some(array) = raw.as_array() {
            array
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        } else if let Some(value) = raw.as_str() {
            vec![value.to_owned()]
        } else {
            continue;
        };
        for value in values {
            for url in split_urls(&value) {
                if (url.starts_with("https://") || url.starts_with("http://"))
                    && seen.insert(url.clone())
                {
                    urls.push(url);
                }
            }
        }
    }
    let url = urls.into_iter().take(3).next()?;
    let _ = track;
    Some(resolved(url, quality, &format))
}

/// Kotlin 的 `split(",".toRegex() + "(?=https?://)")`：逗号后紧跟 http(s) 才切分。
fn split_urls(value: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b',' {
            let rest = value[index + 1..].trim_start();
            if rest.starts_with("https://") || rest.starts_with("http://") {
                if !current.trim().is_empty() {
                    parts.push(current.trim().to_owned());
                }
                current.clear();
                index += 1;
                continue;
            }
        }
        current.push(bytes[index] as char);
        index += 1;
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_owned());
    }
    parts
}

fn is_trial(root: &Value, track: &Track) -> bool {
    let data = obj(root, "data").unwrap_or(root);
    let ms = {
        let value = number(data, "timelength");
        if value > 0 {
            value
        } else {
            number(data, "timeLength") * 1000
        }
    };
    ms > 0 && track.duration_ms > 5000 && ms < track.duration_ms as i64 - 5000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_values_match_kugou_web() {
        let signed = web_signed(&[("type", "1".to_owned())], "abc");
        assert_eq!(signed.get("appid").map(String::as_str), Some("1014"));
        assert_eq!(signed.get("signature").map(String::len), Some(32));
    }

    #[test]
    fn quality_ladder_matches_audio_quality() {
        assert_eq!(kugou_qualities(Quality::Flac), vec!["flac", "320", "128"]);
        assert_eq!(kugou_qualities(Quality::K320), vec!["320", "128"]);
        assert_eq!(kugou_qualities(Quality::K128), vec!["128"]);
        assert_eq!(quality_of("320"), Quality::K320);
    }

    #[test]
    fn encrypts_token_like_kugou_web() {
        let (pk, params) = encrypt_token("token", "ABCDEFGHIJKLMNOP", 1_700_000_000_000).unwrap();
        assert_eq!(
            params,
            "65b82234e6c95d7edb64d79fda093e88e4d5f378c0bd22f969c5cab229d90506"
        );
        assert_eq!(
            pk,
            "79b77904d7715d4ca30ae37bf65653a1bb2ca776a58ec232dbf03819b3a0d57760d5ba1d39dbbc7572e25612f06fcd23f8cd9f8c706b0d16a9d93485d96c6616dfe27d1b89ee2b696c700dab9533e12ec1a2aaf579b45360a39b1387b23327282bc3be9cb3b48370f320e7b391b7798ae6a55d45a3de889c00cdc817c19408cd"
        );
    }

    #[test]
    fn splits_comma_joined_urls() {
        let urls = split_urls("https://a/1.mp3,https://b/2.mp3");
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[1], "https://b/2.mp3");
    }

    #[test]
    fn parses_candidate_urls() {
        let root = json!({
            "status": 1,
            "url": "https://cdn/1.mp3",
            "extName": "mp3",
            "timeLength": 100
        });
        let mut track = Track::new(player_domain::ProviderId::Kg, "0".repeat(32));
        track.duration_ms = 100_000;
        let result = candidate(&root, &track, "320").unwrap();
        assert_eq!(result.quality, Quality::K320);
        assert_eq!(result.extension.as_deref(), Some("mp3"));
    }
}
