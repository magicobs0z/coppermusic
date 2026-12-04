//! 网易云扫码登录、账号、播放链接与平台歌单。
//!
//! 移植自 DangoMusic `NeteaseLogin.kt` / `NeteaseApi.kt` / `NeteasePlayback.kt` /
//! `NeteasePlayerRequest.kt`（GPL-3.0），协议常量与分支行为保持一致。

use super::Provider;
use crate::auth::login_expired;
use crate::cookie::{cookie_value, merge_set_cookies};
use crate::http::HttpResponse;
use crate::sign::{aes_cbc_base64, md5_hex, random_ascii, rsa_hex};
use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyInit};
use player_domain::{
    Account, AuthPollStatus, ErrorCode, PlayerError, PlayerResult, PlaylistSummary, QrSession,
    Quality, Track,
};
use serde_json::{json, Map, Value};

const PRESET_KEY: &[u8; 16] = b"0CoJUm6Qyw8W8jud";
const IV: &[u8; 16] = b"0102030405060708";
const PUB_EXP: &str = "010001";
const MODULUS: &str = "00e0b509f6259df8642dbc35662901477df22677ec152b5ff68ace615bb7b725152b3ab17a876aea8a5aa76d2e41762\
9ec4ee341f56135fccf695280104e0312ecbda92557c93870114af6c9d05c4f7f0c3685b7a46bee255932575cce10b42\
4d813cfe4875d3e82047b97ddef52741d546b8e289dc6935b3ece0462db0a22b8e7";
const WANTED_COOKIES: &[&str] = &["MUSIC_U", "__csrf", "MUSIC_A_T", "MUSIC_R_T", "NMTID"];
const EAPI_KEY: &[u8; 16] = b"e82ckenh8dichen8";
const EAPI_PATH: &str = "/api/song/enhance/player/url/v1";

fn weapi_body(json: &Value) -> Vec<(String, String)> {
    let secret = random_ascii(16);
    let text = json.to_string();
    let params = aes_cbc_base64(
        &aes_cbc_base64(&text, PRESET_KEY, IV),
        secret.as_bytes(),
        IV,
    );
    let reversed: String = secret.chars().rev().collect();
    let enc_sec_key = rsa_hex(&reversed, PUB_EXP, MODULUS);
    vec![("params".into(), params), ("encSecKey".into(), enc_sec_key)]
}

async fn weapi(
    provider: &Provider,
    path: &str,
    body: &Value,
    cookie: Option<&str>,
) -> PlayerResult<HttpResponse> {
    provider
        .http
        .post_form(
            &format!("https://music.163.com/weapi{path}"),
            &weapi_body(body),
            &[
                ("Referer", "https://music.163.com/".into()),
                ("Origin", "https://music.163.com".into()),
            ],
            cookie,
        )
        .await
}

fn eapi_encode(path: &str, json: &str) -> String {
    let digest = md5_hex(format!("nobody{path}use{json}md5forencrypt"));
    let plain = format!("{path}-36cd479b6b5-{json}-36cd479b6b5-{digest}");
    let cipher = ecb::Encryptor::<aes::Aes128>::new_from_slice(EAPI_KEY).expect("eapi key");
    let encrypted = cipher.encrypt_padded_vec_mut::<Pkcs7>(plain.as_bytes());
    encrypted.iter().map(|byte| format!("{byte:02X}")).collect()
}

async fn eapi(provider: &Provider, path: &str, body: Value, cookie: &str) -> PlayerResult<Value> {
    let mut payload = body;
    let mut header = Map::new();
    header.insert("os".into(), json!("pc"));
    header.insert("appver".into(), json!("2.10.13"));
    header.insert(
        "requestId".into(),
        json!(format!(
            "{}_{}",
            player_domain::now_epoch_ms(),
            rand::random::<u16>()
        )),
    );
    for key in ["MUSIC_U", "MUSIC_A", "__csrf"] {
        if let Some(value) = cookie_value(cookie, key) {
            header.insert(key.into(), json!(value));
        }
    }
    if let Value::Object(map) = &mut payload {
        map.insert("header".into(), Value::Object(header));
    }
    let encoded = eapi_encode(path, &payload.to_string());
    let url = format!(
        "https://interface.music.163.com/eapi{}",
        path.strip_prefix("/api").unwrap_or(path)
    );
    let response = provider
        .http
        .post_form(
            &url,
            &[("params".to_string(), encoded)],
            &[
                ("Referer", "https://music.163.com/".into()),
                ("User-Agent", "Mozilla/5.0".into()),
            ],
            Some(cookie),
        )
        .await?;
    if !(200..300).contains(&response.status) {
        return Err(PlayerError::new(
            ErrorCode::ProviderError,
            format!("网易云 eapi 返回 HTTP {}", response.status),
        ));
    }
    crate::http::parse_json(&response.body)
}

fn code_of(value: &Value) -> i64 {
    value
        .get("code")
        .and_then(Value::as_i64)
        .or_else(|| {
            value
                .get("code")
                .and_then(Value::as_u64)
                .map(|code| code as i64)
        })
        .unwrap_or(0)
}

fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Number(value)) => value.to_string(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------- 扫码登录

pub async fn qr_begin(provider: &Provider) -> PlayerResult<QrSession> {
    let response = weapi(
        provider,
        "/login/qrcode/unikey",
        &json!({ "type": 1 }),
        None,
    )
    .await?;
    let body = crate::http::parse_json(&response.body)?;
    let unikey = text(&body, "unikey");
    if unikey.is_empty() {
        return Err(PlayerError::new(
            ErrorCode::ProviderError,
            format!("网易云没有返回二维码 key（code {}）", code_of(&body)),
        ));
    }
    let (session_id, pending) = provider.new_pending(unikey.clone());
    let _ = pending;
    provider.qr_session(
        session_id,
        &format!("https://music.163.com/login?codekey={unikey}"),
    )
}

pub async fn qr_poll(
    provider: &Provider,
    session_id: &str,
) -> PlayerResult<super::super::provider::QrPollResult> {
    let pending = provider
        .get_pending(session_id)
        .ok_or_else(|| PlayerError::new(ErrorCode::NotFound, "二维码会话不存在或已取消"))?;
    if pending.expired() {
        provider.drop_pending(session_id);
        return Ok(super::super::provider::QrPollResult {
            status: AuthPollStatus::Expired,
            account: None,
            cookie: None,
        });
    }
    let response = weapi(
        provider,
        "/login/qrcode/client/login",
        &json!({ "key": pending.key, "type": 1 }),
        None,
    )
    .await?;
    let body = crate::http::parse_json(&response.body)?;
    let code = code_of(&body);
    let status = match code {
        801 => AuthPollStatus::Pending,
        802 => AuthPollStatus::Scanned,
        800 => {
            provider.drop_pending(session_id);
            AuthPollStatus::Expired
        }
        803 => {
            let cookie = merge_set_cookies(None, &response.set_cookies(), WANTED_COOKIES);
            if !cookie.contains("MUSIC_U=") {
                return Err(PlayerError::new(
                    ErrorCode::ProviderError,
                    "网易云登录成功但没有返回登录 Cookie",
                ));
            }
            provider.drop_pending(session_id);
            let account = fetch_account(provider, &cookie).await.ok().flatten();
            return Ok(super::super::provider::QrPollResult {
                status: AuthPollStatus::Confirmed,
                account,
                cookie: Some(cookie),
            });
        }
        other => {
            return Err(PlayerError::new(
                ErrorCode::ProviderError,
                format!("网易云扫码返回未知状态 {other}"),
            ))
        }
    };
    Ok(super::super::provider::QrPollResult {
        status,
        account: None,
        cookie: None,
    })
}

// ---------------------------------------------------------------- 账号

async fn fetch_account(provider: &Provider, cookie: &str) -> PlayerResult<Option<Account>> {
    let response = provider
        .http
        .get(
            "https://music.163.com/api/nuser/account/get",
            &[("Referer", "https://music.163.com/".into())],
            Some(cookie),
            crate::http::MAX_JSON_BYTES,
        )
        .await?;
    let body = crate::http::parse_json(&response.body)?;
    let profile = body.get("profile").filter(|value| value.is_object());
    let Some(profile) = profile else {
        return Ok(None);
    };
    let vip = profile.get("vipType").and_then(Value::as_i64).unwrap_or(0) > 0;
    Ok(Some(Account {
        nickname: text(profile, "nickname"),
        avatar_url: {
            let url = text(profile, "avatarUrl");
            (!url.is_empty()).then_some(url)
        },
        vip,
    }))
}

pub async fn account(provider: &Provider) -> PlayerResult<Option<Account>> {
    let Some(cookie) = provider.cookie().filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    fetch_account(provider, &cookie).await
}

// ---------------------------------------------------------------- 平台歌单

pub async fn provider_playlists(provider: &Provider) -> PlayerResult<Vec<PlaylistSummary>> {
    let cookie = provider.require_cookie()?;
    let account = fetch_account(provider, &cookie).await?;
    let nickname = account.map(|account| account.nickname).unwrap_or_default();
    let me = provider
        .http
        .get(
            "https://music.163.com/api/nuser/account/get",
            &[("Referer", "https://music.163.com/".into())],
            Some(&cookie),
            crate::http::MAX_JSON_BYTES,
        )
        .await?;
    let me = crate::http::parse_json(&me.body)?;
    let uid = me
        .get("profile")
        .and_then(|profile| profile.get("userId"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if uid == 0 {
        return Err(PlayerError::new(
            ErrorCode::AuthExpired,
            "网易云账号信息不完整，请重新登录",
        ));
    }
    let response = provider
        .http
        .get(
            &format!("https://music.163.com/api/user/playlist/?uid={uid}&limit=1000&offset=0"),
            &[("Referer", "https://music.163.com/".into())],
            Some(&cookie),
            crate::http::MAX_JSON_BYTES,
        )
        .await?;
    let body = crate::http::parse_json(&response.body)?;
    let items = body
        .get("playlist")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| PlaylistSummary {
                    id: item
                        .get("id")
                        .map(|value| value.to_string().trim_matches('"').to_owned())
                        .unwrap_or_default(),
                    provider: Some(player_domain::ProviderId::Wy),
                    name: text(item, "name"),
                    cover_url: text(item, "coverImgUrl"),
                    track_count: item.get("trackCount").and_then(Value::as_u64).unwrap_or(0),
                    creator: Some(nickname.clone()).filter(|name| !name.is_empty()),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(items)
}

pub async fn like(provider: &Provider, track: &Track, liked: bool) -> PlayerResult<bool> {
    let cookie = provider.require_cookie()?;
    let response = weapi(
        provider,
        &format!(
            "/radio/like?alg=itembased&trackId={}&time=3",
            track.native_id
        ),
        &json!({ "trackId": track.native_id, "like": liked }),
        Some(&cookie),
    )
    .await?;
    let body = crate::http::parse_json(&response.body)?;
    if code_of(&body) != 200 {
        return Err(PlayerError::new(
            ErrorCode::ProviderError,
            format!("网易云红心失败（code {}）", code_of(&body)),
        ));
    }
    Ok(liked)
}

pub async fn playlist_add(
    provider: &Provider,
    playlist_id: &str,
    track: &Track,
) -> PlayerResult<bool> {
    let cookie = provider.require_cookie()?;
    let response = weapi(
        provider,
        "/playlist/manipulate/tracks",
        &json!({
            "op": "add",
            "pid": playlist_id,
            "trackIds": format!("[{}]", track.native_id),
            "imme": "true"
        }),
        Some(&cookie),
    )
    .await?;
    let body = crate::http::parse_json(&response.body)?;
    let code = code_of(&body);
    if code != 200 {
        return Err(PlayerError::new(
            ErrorCode::ProviderError,
            format!("网易云写入歌单失败（code {code}）"),
        ));
    }
    Ok(true)
}

// ---------------------------------------------------------------- 播放链接

fn target_levels(quality: Quality) -> Vec<&'static str> {
    const LEVELS: [&str; 5] = ["hires", "lossless", "exhigh", "higher", "standard"];
    let index = match quality {
        Quality::HiRes => 0,
        Quality::Flac24Bit | Quality::Flac => 1,
        Quality::K320 => 2,
        Quality::K128 => 4,
    };
    LEVELS[index..].to_vec()
}

pub async fn resolve(
    provider: &Provider,
    track: &Track,
    quality: Quality,
) -> PlayerResult<super::super::provider::ResolvedUrl> {
    let cookie = provider.cookie();
    let id: i64 = track
        .native_id
        .parse()
        .map_err(|_| PlayerError::invalid_param("网易云曲目 ID 不是数字"))?;
    let mut preview = None;
    for level in target_levels(quality) {
        let body = json!({
            "ids": format!("[{id}]"),
            "level": level,
            "encodeType": if level == "lossless" { "flac" } else { "mp3" }
        });
        let root = match &cookie {
            Some(cookie) => eapi(provider, EAPI_PATH, body, cookie).await?,
            None => legacy_resolve(provider, id).await?,
        };
        let code = code_of(&root);
        if code == 301 && cookie.is_some() {
            return Err(login_expired("网易云"));
        }
        if matches!(code, -462 | 405 | 429) {
            return Err(PlayerError::new(
                ErrorCode::RateLimited,
                "网易云拒绝了播放请求，请稍后再试",
            ));
        }
        if code != 200 {
            continue;
        }
        let Some(row) = root
            .get("data")
            .and_then(Value::as_array)
            .and_then(|rows| rows.first())
        else {
            continue;
        };
        let row_code = row.get("code").and_then(Value::as_i64).unwrap_or(0);
        if matches!(row_code, 301 | -462 | 405 | 429) {
            if row_code == 301 && cookie.is_some() {
                return Err(login_expired("网易云"));
            }
            return Err(PlayerError::new(
                ErrorCode::RateLimited,
                "网易云拒绝了播放请求，请稍后再试",
            ));
        }
        let url = text(row, "url");
        if url.is_empty() {
            continue;
        }
        let format = text(row, "type").to_ascii_lowercase();
        if !format.is_empty()
            && !matches!(
                format.as_str(),
                "mp3" | "flac" | "ogg" | "vorbis" | "m4a" | "aac" | "wav"
            )
        {
            continue;
        }
        let trial = row
            .get("freeTrialInfo")
            .is_some_and(|value| value.is_object());
        let resolved = super::super::provider::ResolvedUrl {
            url,
            quality: quality_from_format(&format, quality),
            extension: (!format.is_empty()).then_some(format),
            headers: vec![("Referer".into(), "https://music.163.com/".into())],
        };
        if !trial {
            return Ok(resolved);
        }
        preview.get_or_insert(resolved);
    }
    if let Some(preview) = preview {
        return Ok(preview);
    }
    // 最后退回网易云外链（只对免费歌曲有效）；播放层会用 Range 探测剔除死链。
    Ok(super::super::provider::ResolvedUrl {
        url: format!("https://music.163.com/song/media/outer/url?id={id}.mp3"),
        quality: Quality::K128,
        extension: Some("mp3".into()),
        headers: vec![("Referer".into(), "https://music.163.com/".into())],
    })
}

async fn legacy_resolve(provider: &Provider, id: i64) -> PlayerResult<Value> {
    provider
        .http
        .get_json(
            &format!("https://music.163.com/api/song/enhance/player/url?ids=[{id}]&br=192000"),
            &[("Referer", "https://music.163.com/".into())],
            None,
        )
        .await
}

fn quality_from_format(format: &str, requested: Quality) -> Quality {
    match format {
        "flac" | "wav" => requested.max(Quality::Flac),
        _ => requested.min(Quality::K320).max(Quality::K128),
    }
}
