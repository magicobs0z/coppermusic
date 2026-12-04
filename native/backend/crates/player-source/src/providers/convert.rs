use lx_core::{MusicInfo, QualityInfo, SongListItem};
use player_domain::{
    Album, Board, Page, PageRequest, PlaylistSummary, Quality, Track, TrackArtist,
};
use std::collections::BTreeMap;

pub fn parse_duration(interval: Option<&str>) -> u64 {
    let Some(interval) = interval else {
        return 0;
    };
    let parts: Vec<u64> = interval
        .split(':')
        .map(|part| part.trim().parse::<u64>().unwrap_or(0))
        .collect();
    match parts.as_slice() {
        [minutes, seconds] => minutes * 60_000 + seconds * 1_000,
        [hours, minutes, seconds] => hours * 3_600_000 + minutes * 60_000 + seconds * 1_000,
        _ => 0,
    }
}

pub fn split_artists(singer: &str) -> Vec<TrackArtist> {
    singer
        .split(['、', '/', '&', ',', ';'])
        .flat_map(|part| part.split("feat.").map(str::trim))
        .filter(|name| !name.is_empty())
        .map(|name| TrackArtist::new(String::new(), name.to_owned()))
        .collect()
}

pub fn quality_of(value: &str) -> Option<Quality> {
    match value.trim().to_ascii_lowercase().as_str() {
        "128k" | "128" => Some(Quality::K128),
        "320k" | "320" => Some(Quality::K320),
        "flac" | "lossless" => Some(Quality::Flac),
        "flac24bit" | "192k" | "24bit" => Some(Quality::Flac24Bit),
        "hires" | "hi-res" => Some(Quality::HiRes),
        _ => None,
    }
}

pub fn quality_tags(meta: &lx_core::MusicMeta) -> Vec<Quality> {
    let mut qualities: Vec<Quality> = meta
        .qualitys
        .iter()
        .filter_map(|QualityInfo { ty, .. }| quality_of(ty))
        .collect();
    qualities.sort_by_key(|quality| quality.rank());
    qualities.dedup();
    qualities
}

pub fn native_id(provider: player_domain::ProviderId, info: &MusicInfo) -> String {
    match provider {
        player_domain::ProviderId::Mg => info
            .meta
            .copyright_id
            .clone()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| info.meta.song_id.clone()),
        _ => info.meta.song_id.clone(),
    }
}

pub fn to_track(provider: player_domain::ProviderId, info: &MusicInfo, can_play: bool) -> Track {
    let mut track = Track::new(provider, native_id(provider, info));
    track.title = info.name.clone();
    track.artists = split_artists(&info.singer);
    track.duration_ms = parse_duration(info.interval.as_deref());
    track.cover_url = info.meta.pic_url.clone().filter(|value| !value.is_empty());
    track.quality_tags = quality_tags(&info.meta);
    track.vip = track.quality_tags.is_empty() && can_play;
    track.playable = can_play;
    if !info.meta.album_name.is_empty() {
        track.album = Some(Album {
            id: info.meta.album_id.clone().unwrap_or_default(),
            name: info.meta.album_name.clone(),
        });
    }
    let mut extra = BTreeMap::new();
    let mut put = |key: &str, value: Option<&String>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            extra.insert(key.to_owned(), value.clone());
        }
    };
    put("hash", info.meta.hash.as_ref());
    put("albumAudioId", info.meta.album_audio_id.as_ref());
    put("strMediaMid", info.meta.str_media_mid.as_ref());
    put("albumMid", info.meta.album_mid.as_ref());
    put("copyrightId", info.meta.copyright_id.as_ref());
    put("lrcUrl", info.meta.lrc_url.as_ref());
    put("mrcUrl", info.meta.mrc_url.as_ref());
    put("trcUrl", info.meta.trc_url.as_ref());
    if let Some(id) = info.meta.tx_id {
        extra.insert("songId".into(), id.to_string());
    }
    if let Some(pic) = info.meta.pic_url.as_ref().filter(|value| !value.is_empty()) {
        extra.insert("picUrl".into(), pic.clone());
    }
    track.extra = extra;
    track
}

/// 歌词/封面接口仍要 LX 的 `MusicInfo`，从稳定字段重建。
pub fn to_music_info(track: &Track) -> MusicInfo {
    let mut info = MusicInfo::online(
        track.provider.as_str(),
        track.native_id.clone(),
        track.title.clone(),
        track.artist_names(),
    );
    info.interval = {
        let seconds = track.duration_ms / 1000;
        (seconds > 0).then(|| format!("{:02}:{:02}", seconds / 60, seconds % 60))
    };
    if let Some(album) = &track.album {
        info.meta.album_name = album.name.clone();
        info.meta.album_id = (!album.id.is_empty()).then(|| album.id.clone());
    }
    info.meta.pic_url = track.cover_url.clone();
    info.meta.qualitys = track
        .quality_tags
        .iter()
        .map(|quality| QualityInfo {
            ty: quality.as_str().to_owned(),
            size: None,
            hash: track.extra.get("hash").cloned(),
        })
        .collect();
    info.meta.hash = track.extra.get("hash").cloned();
    info.meta.album_audio_id = track.extra.get("albumAudioId").cloned();
    info.meta.str_media_mid = track.extra.get("strMediaMid").cloned();
    info.meta.album_mid = track.extra.get("albumMid").cloned();
    info.meta.copyright_id = track.extra.get("copyrightId").cloned();
    info.meta.lrc_url = track.extra.get("lrcUrl").cloned();
    info.meta.mrc_url = track.extra.get("mrcUrl").cloned();
    info.meta.trc_url = track.extra.get("trcUrl").cloned();
    info.meta.tx_id = track
        .extra
        .get("songId")
        .and_then(|value| value.parse().ok());
    if let Some(id) = track.extra.get("songId") {
        info.meta.tx_id = id.parse().ok();
    }
    info
}

pub fn track_page(
    provider: player_domain::ProviderId,
    list: &[MusicInfo],
    request: PageRequest,
    total: u64,
    can_play: bool,
) -> Page<Track> {
    let items = list
        .iter()
        .map(|info| to_track(provider, info, can_play))
        .collect();
    Page::new(items, request, (total > 0).then_some(total))
}

pub fn board(provider: player_domain::ProviderId, item: lx_core::BoardItem) -> Board {
    let _ = provider;
    Board {
        id: item.bangid,
        title: item.name,
        cover_url: item.pic,
    }
}

pub fn playlist_summary(
    provider: player_domain::ProviderId,
    item: &SongListItem,
) -> PlaylistSummary {
    PlaylistSummary {
        id: item.id.clone(),
        provider: Some(provider),
        name: item.name.clone(),
        cover_url: item.img.clone(),
        track_count: item.total.unwrap_or(0),
        creator: (!item.author.is_empty()).then(|| item.author.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_domain::ProviderId;

    #[test]
    fn parses_duration_and_artists() {
        assert_eq!(parse_duration(Some("04:29")), 269_000);
        assert_eq!(parse_duration(Some("1:02:03")), 3_723_000);
        let artists = split_artists("周杰伦、方文山");
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[1].name, "方文山");
    }

    #[test]
    fn converts_lx_song_and_back() {
        let raw = r#"{"id":"tx_001","name":"晴天","singer":"周杰伦","source":"tx","interval":"04:29",
            "meta":{"songId":"001","albumName":"叶惠美","albumId":12,"picUrl":"https://p/x.jpg",
            "qualitys":[{"type":"128k"},{"type":"320k"}],"_qualitys":{},"strMediaMid":"abc","id":123,"albumMid":"x"}}"#;
        let info: MusicInfo = serde_json::from_str(raw).unwrap();
        let track = to_track(ProviderId::Tx, &info, true);
        assert_eq!(track.id, "tx:001");
        assert_eq!(track.duration_ms, 269_000);
        assert_eq!(track.quality_tags, vec![Quality::K128, Quality::K320]);
        assert_eq!(
            track.extra.get("strMediaMid").map(String::as_str),
            Some("abc")
        );
        let rebuilt = to_music_info(&track);
        assert_eq!(rebuilt.meta.song_id, "001");
        assert_eq!(rebuilt.meta.tx_id, Some(123));
        assert_eq!(rebuilt.meta.album_mid.as_deref(), Some("x"));
    }
}
