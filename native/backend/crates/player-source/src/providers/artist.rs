use super::convert::{quality_of, split_artists};
use super::Provider;
use crate::http::MAX_JSON_BYTES;
use crate::providers::ProviderKind;
use player_domain::{
    Album, AlbumSummary, Artist, ArtistDetail, ErrorCode, PageRequest, PlayerError, PlayerResult,
    ProviderId, Quality, Track, TrackArtist,
};
use serde_json::Value;

/// 洛雪只提供目录接口，没有歌手页；网易云按 DangoMusic 的公开 API 补一个。
pub async fn artist(
    provider: &Provider,
    artist_id: &str,
    page: PageRequest,
) -> PlayerResult<ArtistDetail> {
    if provider.kind != ProviderKind::Wy {
        return Err(PlayerError::unsupported_capability("歌手页"));
    }
    let page = page.normalized();
    let detail = provider
        .http
        .get_json(
            &format!("https://music.163.com/api/v1/artist/{artist_id}"),
            &[("Referer", "https://music.163.com/".into())],
            provider.cookie().as_deref(),
        )
        .await?;
    let code = detail.get("code").and_then(Value::as_u64).unwrap_or(0);
    if code != 200 {
        return Err(PlayerError::new(
            ErrorCode::ProviderError,
            format!("网易云歌手页返回 code {code}"),
        ));
    }
    let artist_value = detail.get("artist").cloned().unwrap_or(Value::Null);
    let artist = Artist {
        id: artist_value
            .get("id")
            .map(value_to_string)
            .unwrap_or_else(|| artist_id.to_owned()),
        name: text(&artist_value, "name"),
        avatar_url: {
            let url = text(&artist_value, "picUrl");
            (!url.is_empty()).then_some(url)
        },
        bio: {
            let bio = text(&artist_value, "briefDesc");
            (!bio.is_empty()).then_some(bio)
        },
    };

    let hot_songs: Vec<Track> = detail
        .get("hotSongs")
        .and_then(Value::as_array)
        .map(|songs| {
            songs
                .iter()
                .take(page.limit as usize)
                .filter_map(|song| song_to_track(song, true))
                .collect()
        })
        .unwrap_or_default();

    let albums = provider
        .http
        .get(
            &format!("https://music.163.com/api/artist/albums/{artist_id}?limit=100&offset=0"),
            &[("Referer", "https://music.163.com/".into())],
            provider.cookie().as_deref(),
            MAX_JSON_BYTES,
        )
        .await
        .ok()
        .and_then(|response| crate::http::parse_json(&response.body).ok())
        .map(|value| {
            value
                .get("hotAlbums")
                .and_then(Value::as_array)
                .map(|albums| {
                    albums
                        .iter()
                        .map(|album| AlbumSummary {
                            id: album.get("id").map(value_to_string).unwrap_or_default(),
                            name: text(album, "name"),
                            cover_url: text(album, "picUrl"),
                            track_count: album.get("size").and_then(Value::as_u64).unwrap_or(0),
                        })
                        .collect()
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();

    Ok(ArtistDetail {
        artist,
        hot_songs,
        albums,
    })
}

fn song_to_track(song: &Value, can_play: bool) -> Option<Track> {
    let id = song.get("id").map(value_to_string)?;
    if id.is_empty() {
        return None;
    }
    let mut track = Track::new(ProviderId::Wy, id);
    track.title = text(song, "name");
    track.artists = song
        .get("ar")
        .and_then(Value::as_array)
        .map(|artists| {
            artists
                .iter()
                .map(|artist| TrackArtist {
                    id: artist.get("id").map(value_to_string).unwrap_or_default(),
                    name: text(artist, "name"),
                })
                .collect()
        })
        .or_else(|| {
            let singer = text(song, "singer");
            (!singer.is_empty()).then(|| split_artists(&singer))
        })
        .unwrap_or_default();
    let album = song.get("al").filter(|value| value.is_object());
    if let Some(album) = album {
        let name = text(album, "name");
        if !name.is_empty() {
            track.album = Some(Album {
                id: album.get("id").map(value_to_string).unwrap_or_default(),
                name,
            });
        }
        let pic = text(album, "picUrl");
        if !pic.is_empty() {
            track.cover_url = Some(pic.clone());
            track.extra.insert("picUrl".into(), pic);
        }
    }
    track.duration_ms = song.get("dt").and_then(Value::as_u64).unwrap_or(0);
    track.playable = can_play;
    track.quality_tags = song
        .get("h")
        .and_then(|h| h.get("br"))
        .and_then(Value::as_u64)
        .map(|bitrate| match bitrate {
            br if br >= 999_000 => vec![Quality::Flac],
            br if br >= 320_000 => vec![Quality::K128, Quality::K320],
            _ => vec![Quality::K128],
        })
        .unwrap_or_else(|| {
            track
                .extra
                .get("qualityHint")
                .and_then(|value| quality_of(value))
                .map(|quality| vec![quality])
                .unwrap_or_default()
        });
    Some(track)
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).map(value_to_string).unwrap_or_default()
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Number(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
        _ => String::new(),
    }
}
