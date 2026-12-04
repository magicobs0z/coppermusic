//! QQ 音乐扫码登录、账号与播放链接。
//!
//! 移植自 DangoMusic `QqAppSession.kt` / `QqAppChannel.kt` / `QqPlayback.kt` 以及
//! `NativeLogin.kt` 的 `qq()` / `qqRequest()` / `qqData()`（GPL-3.0）。原实现通过
//! `QqAppChannel` 的 MQTT over WebSocket 接收扫码事件；本 crate 只暴露轮询式登录接口，
//! 因此扫码状态改为轮询同一个 `qrcodeID` 的 `music.login.LoginServer.GetQRCodeStatus`，
//! 拿到票据后仍按 `QqAppSession.complete()` 的 `LoginServer.Login` 换票与 `GetLoginUserInfo`
//! 校验流程执行。协议常量、comm profile、错误码与 Cookie 名保持与 Kotlin 一致。

use super::Provider;
use crate::auth::login_expired;
use crate::cookie::{cookie_value, hash33, merge_set_cookies};
use crate::provider::{QrPollResult, ResolvedUrl};
use crate::sign::random_numeric;
use player_domain::{
    Account, AuthPollStatus, ErrorCode, PlayerError, PlayerResult, QrSession, Quality, Track,
};
use serde_json::{json, Map, Value};
use std::time::Duration;

const MUSICU: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
const REFERER: &str = "https://y.qq.com/";
/// 原 `QqAppSession.complete()` / `QqPlayback.call()` 的重试错误码。
const RETRY_CODES: [i64; 3] = [1000, 104400, 104401];
/// `QqAppSession.candidate()` 写入的 Cookie 名；`tme_login_type` 是本移植额外保存的登录类型，
/// 原实现放在 `NativeAccount.loginType` 字段里，这里只能落在 Cookie 中。
const WANTED_COOKIES: &[&str] = &[
    "qqmusic_key",
    "qqmusic_uin",
    "uin",
    "login_type",
    "tme_login_type",
];
const ISURE_HOST: &str = "https://isure.stream.qqmusic.qq.com/";

// ---------------------------------------------------------------- JSON helpers

fn as_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().map(|value| value as i64))
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
}

fn number(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(as_i64).unwrap_or(0)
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

/// `QqAppSession.call()` / `QqPlayback.call()` 的响应判定：先看外层 code，再看 `req_0.code`。
fn reply(root: &Value) -> (i64, Option<Value>) {
    let block = obj(root, "req_0");
    let code = match root.get("code") {
        None => -1,
        Some(value) if as_i64(value).unwrap_or(0) != 0 => as_i64(value).unwrap_or(0),
        Some(_) => match block.and_then(|block| block.get("code")) {
            None => -1,
            Some(code) => as_i64(code).unwrap_or(0),
        },
    };
    let data = block.and_then(|block| obj(block, "data")).cloned();
    (code, data)
}

fn base_comm(ct: i64, cv: i64) -> Map<String, Value> {
    let mut comm = Map::new();
    comm.insert("ct".into(), json!(ct));
    comm.insert("cv".into(), json!(cv));
    comm
}

fn auth_comm(ct: i64, cv: i64, uin: &str, key: &str, login_type: i64) -> Map<String, Value> {
    let mut comm = base_comm(ct, cv);
    comm.insert("uin".into(), json!(uin));
    comm.insert("authst".into(), json!(key));
    comm.insert("g_tk".into(), json!(hash33(key)));
    comm.insert("tmeLoginType".into(), json!(login_type));
    comm
}

async fn call(
    provider: &Provider,
    comm: Map<String, Value>,
    module: &str,
    method: &str,
    params: Value,
    cookie: Option<&str>,
) -> PlayerResult<(i64, Option<Value>)> {
    let payload = json!({
        "comm": Value::Object(comm),
        "req_0": { "module": module, "method": method, "param": params }
    });
    let response = provider
        .http
        .post_json(
            MUSICU,
            &payload,
            &[("Referer", REFERER.to_string())],
            cookie,
        )
        .await?;
    let body = crate::http::parse_json(&response.body)?;
    Ok(reply(&body))
}

fn provider_error(message: impl Into<String>) -> PlayerError {
    PlayerError::new(ErrorCode::ProviderError, message)
}

/// `NativeLogin.qqData()` 的错误码映射。
fn qr_reject(code: i64) -> PlayerError {
    match code {
        20279 => provider_error("QQ 音乐设备数已达上限，请在 App 中移除不用的设备后重试"),
        104604 => provider_error("QQ 音乐登录尝试过于频繁，请稍后再试"),
        1000 | 104400 | 104401 => provider_error("QQ 音乐登录已失效，请刷新二维码"),
        other => provider_error(format!("QQ 音乐拒绝了登录（code {other}）")),
    }
}

// ---------------------------------------------------------------- 扫码登录

/// 对应 `NativeLogin.qq()` 的 `CreateQRCode` 请求：
/// `comm.ct=23/cv=0`，`param.tmeAppID=qqmusic, ct=19, cv=2201`。
pub async fn qr_begin(provider: &Provider) -> PlayerResult<QrSession> {
    let comm = base_comm(23, 0);
    let params = json!({ "tmeAppID": "qqmusic", "ct": 19, "cv": 2201 });
    let (code, data) = call(
        provider,
        comm,
        "music.login.LoginServer",
        "CreateQRCode",
        params,
        None,
    )
    .await?;
    if code != 0 {
        return Err(qr_reject(code));
    }
    let data = data.ok_or_else(|| provider_error("QQ 音乐没有返回二维码数据"))?;
    let qr_id = text(&data, "qrcodeID");
    let image = text(&data, "qrcode");
    if qr_id.is_empty() || image.is_empty() {
        return Err(provider_error("QQ 音乐没有返回二维码"));
    }
    let (session_id, _) = provider.new_pending(qr_id.clone());
    // 原 App 扫码用服务端下发的 PNG；本 crate 的 `qr_session` 由文本生成二维码，
    // 这里保留 `qr_session` 的会话登记，再把二维码换成服务端图片（与 `NativeLogin.show()` 一致）。
    let mut session = provider.qr_session(session_id, &qr_id)?;
    if image.starts_with("data:image/") {
        session.qr_data_url = image;
    }
    Ok(session)
}

fn poll_status(info: &Value) -> (AuthPollStatus, bool) {
    let status = text(info, "status").to_ascii_lowercase();
    let scan_user = obj(info, "scanUser");
    let music_id = scan_user
        .map(|user| text(user, "musicId"))
        .unwrap_or_default();
    let uid = number(info, "uid");
    let has_user = !music_id.is_empty() || uid > 0;
    match status.as_str() {
        "confirmed" | "success" | "logined" | "login" => (AuthPollStatus::Confirmed, true),
        "canceled" | "cancelled" => (AuthPollStatus::Canceled, false),
        "timeout" | "expired" | "invalid" | "failed" | "loginfailed" => {
            (AuthPollStatus::Expired, false)
        }
        // `GetQRCodeStatus` 在未确认时也会回它自己的拼写 "scaned"；只有出现扫码用户才算真的已扫码。
        "scaned" => {
            if has_user {
                (AuthPollStatus::Confirmed, true)
            } else {
                (AuthPollStatus::Pending, false)
            }
        }
        "scanned" => {
            if has_user {
                (AuthPollStatus::Confirmed, true)
            } else {
                (AuthPollStatus::Scanned, false)
            }
        }
        _ => (AuthPollStatus::Pending, false),
    }
}

/// 轮询 `GetQRCodeStatus`；确认后用 `QqAppSession.complete()` 换票并校验。
pub async fn qr_poll(provider: &Provider, session_id: &str) -> PlayerResult<QrPollResult> {
    let pending = provider
        .get_pending(session_id)
        .ok_or_else(|| PlayerError::new(ErrorCode::NotFound, "二维码会话不存在或已取消"))?;
    if pending.expired() {
        provider.drop_pending(session_id);
        return Ok(QrPollResult {
            status: AuthPollStatus::Expired,
            account: None,
            cookie: None,
        });
    }

    let comm = base_comm(23, 0);
    let params = json!({ "qrcodeID": pending.key.clone(), "tmeAppID": "qqmusic" });
    let (code, data) = call(
        provider,
        comm,
        "music.login.LoginServer",
        "GetQRCodeStatus",
        params,
        None,
    )
    .await?;
    if code != 0 {
        if RETRY_CODES.contains(&code) || code == 104400 {
            provider.drop_pending(session_id);
            return Ok(QrPollResult {
                status: AuthPollStatus::Expired,
                account: None,
                cookie: None,
            });
        }
        return Err(qr_reject(code));
    }
    let data = data.unwrap_or(Value::Null);
    let info = obj(&data, "info").cloned().unwrap_or(Value::Null);
    let (status, confirmed) = poll_status(&info);
    if status == AuthPollStatus::Expired || status == AuthPollStatus::Canceled {
        provider.drop_pending(session_id);
        return Ok(QrPollResult {
            status,
            account: None,
            cookie: None,
        });
    }
    if !confirmed {
        return Ok(QrPollResult {
            status,
            account: None,
            cookie: None,
        });
    }

    let scan_user = obj(&info, "scanUser").cloned().unwrap_or(Value::Null);
    let user = {
        let music_id = text(&scan_user, "musicId");
        if music_id.is_empty() {
            let uid = number(&info, "uid");
            if uid > 0 {
                uid.to_string()
            } else {
                String::new()
            }
        } else {
            music_id
        }
    };
    let ticket = {
        let ticket = text(&data, "token");
        if ticket.is_empty() {
            text(&info, "token")
        } else {
            ticket
        }
    };
    let (account, cookie) = complete(provider, &pending.key, &user, &ticket).await?;
    provider.drop_pending(session_id);
    Ok(QrPollResult {
        status: AuthPollStatus::Confirmed,
        account: Some(account),
        cookie: Some(cookie),
    })
}

/// `QqAppSession.complete()`：QR 票据换 musickey；换不到时退回手机推送的 key，
/// 两条路径都要用 `GetLoginUserInfo` 做只读校验。
async fn complete(
    provider: &Provider,
    qr_id: &str,
    user: &str,
    ticket: &str,
) -> PlayerResult<(Account, String)> {
    let parsed_user: i64 = user
        .parse()
        .map_err(|_| provider_error("手机确认没有返回有效的 QQ 音乐账号"))?;
    let mut last_code = -1;

    if !ticket.is_empty() {
        let mut comm = base_comm(19, 2201);
        comm.insert("tmeLoginType".into(), json!(6));
        let params = json!({
            "musicid": parsed_user,
            "qrCodeID": qr_id,
            "token": ticket,
            "loginType": 6,
            "needCookie": 1
        });
        let (code, data) = call(
            provider,
            comm,
            "music.login.LoginServer",
            "Login",
            params,
            None,
        )
        .await?;
        last_code = code;
        if code == 0 {
            if let Some(data) = data {
                let id = {
                    let id = text(&data, "musicid");
                    if id.is_empty() {
                        text(&data, "str_musicid")
                    } else {
                        id
                    }
                };
                let key = text(&data, "musickey");
                if let Some((cookie, login_type)) = candidate(&id, &key, &data) {
                    if let Some(profile) = verify(provider, &cookie, &id, &key, login_type).await? {
                        return Ok((account_from_profile(&profile), cookie));
                    }
                }
            }
        }
    }

    // 换票失败：手机推过来的 key 本身能用也行（只是没有续期凭证）。
    if let Some((cookie, login_type)) = candidate(user, ticket, &Value::Null) {
        if let Some(profile) = verify(provider, cookie.as_str(), user, ticket, login_type).await? {
            return Ok((account_from_profile(&profile), cookie));
        }
    }

    Err(qr_reject(last_code))
}

/// `QqAppSession.candidate()`：校验账号 / key，写入 qqmusic_uin / qqmusic_key / login_type。
fn candidate(id: &str, key: &str, data: &Value) -> Option<(String, i64)> {
    let valid_id = !id.is_empty()
        && id.len() <= 19
        && id.as_bytes()[0] != b'0'
        && id.bytes().all(|byte| byte.is_ascii_digit());
    if !valid_id || key.is_empty() || key.contains('\r') || key.contains('\n') || key.contains(';')
    {
        return None;
    }
    let login_type = if data.get("loginType").and_then(as_i64).is_some() {
        number(data, "loginType")
    } else if key.starts_with("W_X") {
        1
    } else {
        2
    };
    // cookie 里的 login_type 与 NativeAccount.loginType 相反（QQ 网页语义）。
    let cookie_login_type = if login_type == 1 { 2 } else { 1 };
    let lines = vec![
        format!("qqmusic_uin={id}; Path=/; Secure"),
        format!("qqmusic_key={key}; Path=/; Secure"),
        format!("login_type={cookie_login_type}; Path=/; Secure"),
        format!("uin={id}; Path=/; Secure"),
        format!("tme_login_type={login_type}; Path=/"),
    ];
    let cookie = merge_set_cookies(None, &lines, WANTED_COOKIES);
    Some((cookie, login_type))
}

async fn verify_once(
    provider: &Provider,
    cookie: &str,
    id: &str,
    key: &str,
    login_type: i64,
) -> PlayerResult<(i64, Option<Value>)> {
    let comm = auth_comm(19, 2201, id, key, login_type);
    call(
        provider,
        comm,
        "music.UserInfo.userInfoServer",
        "GetLoginUserInfo",
        json!({}),
        Some(cookie),
    )
    .await
}

/// `QqAppSession.verify()`：`music.UserInfo.userInfoServer/GetLoginUserInfo`，只读校验。
async fn verify(
    provider: &Provider,
    cookie: &str,
    id: &str,
    key: &str,
    login_type: i64,
) -> PlayerResult<Option<Value>> {
    let (mut code, mut data) = verify_once(provider, cookie, id, key, login_type).await?;
    if RETRY_CODES.contains(&code) {
        tokio::time::sleep(Duration::from_millis(300)).await;
        (code, data) = verify_once(provider, cookie, id, key, login_type).await?;
    }
    if code != 0 {
        return Ok(None);
    }
    let Some(data) = data.take().filter(|value| value.is_object()) else {
        return Ok(None);
    };
    if data
        .as_object()
        .map(|object| object.is_empty())
        .unwrap_or(true)
    {
        return Ok(None);
    }
    let identity = {
        let value = text(&data, "musicid");
        if value.is_empty() {
            text(&data, "str_musicid")
        } else {
            value
        }
    };
    if !identity.is_empty() && identity != id {
        return Ok(None);
    }
    Ok(Some(data))
}

// ---------------------------------------------------------------- 账号

fn cookie_uin(cookie: &str) -> String {
    let raw = cookie_value(cookie, "qqmusic_uin")
        .or_else(|| cookie_value(cookie, "uin"))
        .unwrap_or("");
    raw.trim_start_matches('o').to_owned()
}

fn cookie_login_type(cookie: &str, key: &str) -> i64 {
    cookie_value(cookie, "tme_login_type")
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| if key.starts_with("W_X") { 1 } else { 2 })
}

pub async fn account(provider: &Provider) -> PlayerResult<Option<Account>> {
    let Some(cookie) = provider.cookie().filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let key = cookie_value(&cookie, "qqmusic_key")
        .unwrap_or("")
        .to_owned();
    let id = cookie_uin(&cookie);
    if key.is_empty() || id.is_empty() {
        return Ok(None);
    }
    let login_type = cookie_login_type(&cookie, &key);
    let profile = verify(provider, &cookie, &id, &key, login_type).await?;
    Ok(profile.map(|profile| account_from_profile(&profile)))
}

fn profile_field(data: &Value, fields: &[&str]) -> String {
    for name in fields {
        let value = text(data, name);
        if !value.is_empty() {
            return value;
        }
    }
    // GetLoginUserInfo 把资料嵌在 data.info（有时再嵌一层 base）。
    for name in ["info", "userInfo", "userinfo", "base"] {
        let Some(child) = obj(data, name) else {
            continue;
        };
        for field in fields {
            let value = text(child, field);
            if !value.is_empty() {
                return value;
            }
        }
        if let Some(base) = obj(child, "base") {
            for field in fields {
                let value = text(base, field);
                if !value.is_empty() {
                    return value;
                }
            }
        }
    }
    String::new()
}

fn normalize_avatar(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    let url = if let Some(rest) = value.strip_prefix("//") {
        format!("https:{rest}")
    } else if let Some(rest) = value.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        value.to_owned()
    };
    let rest = url.strip_prefix("https://")?;
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains('@') {
        return None;
    }
    Some(url)
}

fn account_from_profile(data: &Value) -> Account {
    let nickname = profile_field(data, &["nick", "nickname", "nickName"]);
    let avatar = profile_field(data, &["headurl", "headUrl", "logo", "avatarUrl", "avatar"]);
    Account {
        nickname,
        avatar_url: normalize_avatar(&avatar),
        vip: number(data, "vip") > 0 || number(data, "vipType") > 0,
    }
}

// ---------------------------------------------------------------- 播放链接

/// `AudioQuality.qqFiles`：从高到低。Rust 的三个无损档都按 QQ 的无损档处理。
fn qq_files(quality: Quality) -> Vec<(&'static str, &'static str)> {
    match quality {
        Quality::HiRes | Quality::Flac24Bit | Quality::Flac => {
            vec![("F000", "flac"), ("M800", "mp3"), ("M500", "mp3")]
        }
        Quality::K320 => vec![("M800", "mp3"), ("M500", "mp3")],
        Quality::K128 => vec![("M500", "mp3")],
    }
}

fn quality_of_prefix(prefix: &str) -> Quality {
    match prefix {
        "F000" => Quality::Flac,
        "M800" => Quality::K320,
        _ => Quality::K128,
    }
}

fn valid_mid(mid: &str) -> bool {
    !mid.is_empty() && mid.len() <= 64 && mid.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn media_id(track: &Track) -> String {
    track
        .extra
        .get("strMediaMid")
        .filter(|value| valid_mid(value))
        .cloned()
        .unwrap_or_else(|| track.native_id.clone())
}

async fn metadata(
    provider: &Provider,
    track: &Track,
    account: Option<&(String, String, i64)>,
) -> PlayerResult<Option<String>> {
    let comm = match account {
        Some((uin, key, login_type)) => auth_comm(24, 0, uin, key, *login_type),
        None => base_comm(24, 0),
    };
    let cookie = if account.is_some() {
        provider.cookie()
    } else {
        None
    };
    let (code, data) = call(
        provider,
        comm,
        "music.pf_song_detail_svr",
        "get_song_detail_yqq",
        json!({ "song_mid": track.native_id }),
        cookie.as_deref(),
    )
    .await?;
    if code != 0 {
        return Ok(None);
    }
    let media = data
        .as_ref()
        .and_then(|data| obj(data, "track_info"))
        .and_then(|info| obj(info, "file"))
        .map(|file| text(file, "media_mid"))
        .unwrap_or_default();
    Ok(valid_mid(&media).then_some(media))
}

fn query_request(
    provider: &Provider,
    desktop: bool,
    account: Option<&(String, String, i64)>,
) -> (Map<String, Value>, String, String, Value, Option<String>) {
    let guid = random_numeric(10);
    let uin = account
        .map(|(uin, _, _)| uin.clone())
        .unwrap_or_else(|| "0".into());
    let mut params = Map::new();
    params.insert("guid".into(), json!(guid));
    params.insert("uin".into(), json!(uin));
    params.insert("ctx".into(), json!(0));
    if !desktop {
        params.insert("loginflag".into(), json!(1));
        params.insert("platform".into(), json!("20"));
    }
    let comm = match account {
        Some((uin, key, login_type)) if desktop => auth_comm(19, 2201, uin, key, *login_type),
        Some((uin, key, login_type)) => auth_comm(24, 0, uin, key, *login_type),
        None if desktop => base_comm(19, 2201),
        None => base_comm(24, 0),
    };
    let module = if desktop {
        "music.vkey.GetVkey"
    } else {
        "vkey.GetVkeyServer"
    };
    let method = if desktop { "UrlGetVkey" } else { "CgiGetVkey" };
    let cookie = if account.is_some() {
        provider.cookie()
    } else {
        None
    };
    (
        comm,
        module.to_string(),
        method.to_string(),
        Value::Object(params),
        cookie,
    )
}

async fn fetch_vkey(
    provider: &Provider,
    media: &str,
    native_id: &str,
    files: &[(&'static str, &'static str)],
    desktop: bool,
    account: Option<&(String, String, i64)>,
) -> PlayerResult<(i64, Option<Value>, Option<String>)> {
    let (comm, module, method, mut params, cookie) = query_request(provider, desktop, account);
    if let Value::Object(map) = &mut params {
        let filenames = files
            .iter()
            .map(|(prefix, ext)| format!("{prefix}{media}.{ext}"))
            .collect::<Vec<_>>();
        map.insert("filename".into(), json!(filenames));
        map.insert(
            "songmid".into(),
            json!(vec![native_id.to_owned(); files.len()]),
        );
        map.insert("songtype".into(), json!(vec![0; files.len()]));
    }
    let (code, data) = call(provider, comm, &module, &method, params, cookie.as_deref()).await?;
    Ok((code, data, cookie))
}

/// `QqPlayback.parse()`：从 `sip` + `midurlinfo` 里挑出第一个可播放地址。
fn parse_song_url(
    data: &Value,
    files: &[(&'static str, &'static str)],
) -> Option<(String, Quality, String)> {
    let hosts: Vec<String> = data
        .get("sip")
        .and_then(Value::as_array)
        .map(|hosts| {
            hosts
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let rows = data.get("midurlinfo").and_then(Value::as_array)?;
    for (index, row) in rows.iter().enumerate() {
        if number(row, "result") != 0 {
            continue;
        }
        let path = text(row, "purl");
        if path.is_empty() {
            continue;
        }
        let mut candidates: Vec<String> = Vec::new();
        if path.starts_with("https://") || path.starts_with("http://") {
            candidates.push(path.clone());
        } else {
            let mut hosts = hosts.clone();
            hosts.sort_by_key(|host| if host.starts_with("https://") { 0 } else { 1 });
            hosts.push(ISURE_HOST.to_owned());
            for host in hosts {
                candidates.push(format!(
                    "{}/{}",
                    host.trim_end_matches('/'),
                    path.trim_start_matches('/')
                ));
            }
        }
        let (prefix, extension) = files
            .get(index)
            .copied()
            .map(|(prefix, ext)| (prefix, ext))
            .unwrap_or_else(|| {
                if path.contains(".flac") {
                    ("F000", "flac")
                } else {
                    ("M500", "mp3")
                }
            });
        for candidate in candidates {
            if valid_audio_url(&candidate, extension) {
                return Some((candidate, quality_of_prefix(prefix), extension.to_owned()));
            }
        }
    }
    None
}

fn valid_audio_url(url: &str, extension: &str) -> bool {
    let rest = if let Some(rest) = url.strip_prefix("https://") {
        rest
    } else if let Some(rest) = url.strip_prefix("http://") {
        rest
    } else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains('@') {
        return false;
    }
    let path = rest.split('?').next().unwrap_or("").to_ascii_lowercase();
    path.ends_with(".mp3") || path.ends_with(".flac") || path.ends_with(&format!(".{extension}"))
}

async fn account_auth(provider: &Provider) -> Option<(String, String, i64)> {
    let cookie = provider.cookie()?;
    let key = cookie_value(&cookie, "qqmusic_key")?.to_owned();
    let uin = cookie_uin(&cookie);
    if key.is_empty() || uin.is_empty() {
        return None;
    }
    let login_type = cookie_login_type(&cookie, &key);
    Some((uin, key, login_type))
}

pub async fn resolve(
    provider: &Provider,
    track: &Track,
    quality: Quality,
) -> PlayerResult<ResolvedUrl> {
    if !valid_mid(&track.native_id) {
        return Err(PlayerError::invalid_param("QQ 音乐歌曲 mid 无效"));
    }
    let account = account_auth(provider).await;
    let mut media = media_id(track);
    // 搜索结果偶尔缺 media MID：先查一次元数据，避免去要 M500<歌曲 mid> 这种不存在的文件。
    if media == track.native_id {
        if let Some(resolved) = metadata(provider, track, account.as_ref()).await? {
            media = resolved;
        }
    }
    if !valid_mid(&media) {
        return Err(PlayerError::invalid_param("QQ 音乐 media mid 无效"));
    }
    let files = qq_files(quality);

    let mut replies_all_failed = true;
    for desktop in [true, false] {
        let (code, data, _) = fetch_vkey(
            provider,
            &media,
            &track.native_id,
            &files,
            desktop,
            account.as_ref(),
        )
        .await?;
        if code != -3 {
            replies_all_failed = false;
        }
        if code == 0 {
            if let Some(data) = data {
                if let Some((url, obtained, extension)) = parse_song_url(&data, &files) {
                    return Ok(ResolvedUrl {
                        url,
                        quality: obtained,
                        extension: Some(extension),
                        headers: playback_headers(),
                    });
                }
            }
        }
    }
    if replies_all_failed {
        return Err(provider_error("QQ 音乐播放请求失败，请稍后重试").retryable(true));
    }
    if account.is_none() {
        return Err(provider_error("QQ 音乐没有返回可播放地址"));
    }
    // 空 purl 本身不代表登录失效；单独校验一次登录态再提示重新扫码。
    let Some((uin, key, login_type)) = account else {
        return Err(provider_error("QQ 音乐没有返回可播放地址"));
    };
    let comm = auth_comm(19, 2201, &uin, &key, login_type);
    let (code, _) = call(
        provider,
        comm,
        "music.UserInfo.userInfoServer",
        "GetLoginUserInfo",
        json!({}),
        provider.cookie().as_deref(),
    )
    .await?;
    if RETRY_CODES.contains(&code) {
        return Err(login_expired("QQ 音乐"));
    }
    Err(provider_error(
        "QQ 音乐没有返回可播放地址，请换一个版本试试",
    ))
}

fn playback_headers() -> Vec<(String, String)> {
    vec![
        ("Referer".into(), REFERER.to_string()),
        (
            "User-Agent".into(),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36"
                .into(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_uses_inner_code() {
        let root: Value =
            serde_json::from_str(r#"{"code":0,"req_0":{"code":0,"data":{"ok":true}}}"#).unwrap();
        let (code, data) = reply(&root);
        assert_eq!(code, 0);
        assert!(data.unwrap()["ok"].as_bool().unwrap());

        let bad: Value = serde_json::from_str(r#"{"code":0,"req_0":{"code":104400}}"#).unwrap();
        assert_eq!(reply(&bad).0, 104400);
    }

    #[test]
    fn quality_ladder_matches_audio_quality() {
        assert_eq!(qq_files(Quality::Flac)[0], ("F000", "flac"));
        assert_eq!(qq_files(Quality::K320)[0], ("M800", "mp3"));
        assert_eq!(qq_files(Quality::K128), vec![("M500", "mp3")]);
        assert_eq!(quality_of_prefix("M800"), Quality::K320);
    }

    #[test]
    fn candidate_builds_cookie() {
        let (cookie, login_type) = candidate("123456", "W_Xkey", &Value::Null).unwrap();
        assert_eq!(login_type, 1);
        assert!(cookie.contains("qqmusic_uin=123456"));
        assert!(cookie.contains("qqmusic_key=W_Xkey"));
        assert!(cookie.contains("login_type=2"));
        assert!(candidate("0abc", "key", &Value::Null).is_none());
    }
}
