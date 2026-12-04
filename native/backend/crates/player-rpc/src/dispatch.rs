use player_application::PlayerService;
use player_domain::{
    PageRequest, PlayerError, PlayerResult, ProviderId, Quality, RepeatMode, SettingsPatch, Track,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

fn parse<T: DeserializeOwned>(params: Value) -> PlayerResult<T> {
    serde_json::from_value(params)
        .map_err(|error| PlayerError::invalid_param(format!("参数不合法: {error}")))
}

fn provider(value: &str) -> PlayerResult<ProviderId> {
    ProviderId::parse(value).ok_or_else(|| PlayerError::invalid_param(format!("未知平台: {value}")))
}

fn optional_provider(value: Option<String>) -> PlayerResult<Option<ProviderId>> {
    match value.as_deref() {
        None | Some("") | Some("all") => Ok(None),
        Some(value) => provider(value).map(Some),
    }
}

fn page(page: Option<u32>, limit: Option<u32>) -> PageRequest {
    PageRequest::new(page.unwrap_or(1), limit.unwrap_or(30))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderParams {
    provider: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QrPollParams {
    provider: String,
    session_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchParams {
    query: String,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SuggestParams {
    query: String,
    #[serde(default)]
    provider: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HotParams {
    #[serde(default)]
    provider: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BoardParams {
    provider: String,
    board_id: String,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SquareParams {
    provider: String,
    #[serde(default)]
    sort_id: Option<String>,
    #[serde(default)]
    tag_id: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistParams {
    provider: String,
    playlist_id: String,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArtistParams {
    provider: String,
    artist_id: String,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LyricParams {
    provider: String,
    track_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoverParams {
    provider: String,
    track_id: String,
    #[serde(default)]
    px: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayParams {
    tracks: Vec<Track>,
    #[serde(default)]
    start_index: Option<usize>,
    #[serde(default)]
    quality: Option<Quality>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayNowParams {
    track: Track,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeekParams {
    position_ms: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VolumeParams {
    volume: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModeParams {
    #[serde(default)]
    repeat: Option<RepeatMode>,
    #[serde(default)]
    shuffle: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QualityParams {
    quality: Quality,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnqueueParams {
    tracks: Vec<Track>,
    #[serde(default)]
    position: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexParams {
    index: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveParams {
    from: usize,
    to: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceParams {
    #[serde(default)]
    device_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NameParams {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameParams {
    playlist_id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistIdParams {
    playlist_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistTracksParams {
    playlist_id: String,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistAddParams {
    playlist_id: String,
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistRemoveParams {
    playlist_id: String,
    track_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReorderParams {
    playlist_id: String,
    from: usize,
    to: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FavoritesHasParams {
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FavoriteSetParams {
    track: Track,
    liked: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderPlaylistAddParams {
    provider: String,
    playlist_id: String,
    track: Track,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderLikeParams {
    provider: String,
    track: Track,
    liked: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsParams {
    patch: SettingsPatch,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CacheClearParams {
    kind: String,
}

pub async fn dispatch(service: &PlayerService, method: &str, params: Value) -> PlayerResult<Value> {
    match method {
        // ---------------------------------------------------------- system
        "system.hello" => Ok(json!(service.hello())),
        "system.endpoint" => service
            .endpoint()
            .map(|info| json!(info))
            .ok_or_else(|| PlayerError::not_found("本机服务尚未就绪")),
        "system.diagnostics" => Ok(json!(service.diagnostics())),
        "system.modStatus" => Ok(json!(service.mod_status())),
        "system.modRegister" => Ok(json!(service.mod_register().await?)),
        // ---------------------------------------------------------- auth
        "auth.status" => Ok(json!(service.auth_status())),
        "auth.qr.begin" => {
            let params: ProviderParams = parse(params)?;
            Ok(json!(service.qr_begin(provider(&params.provider)?).await?))
        }
        "auth.qr.poll" => {
            let params: QrPollParams = parse(params)?;
            Ok(json!(
                service
                    .qr_poll(provider(&params.provider)?, &params.session_id)
                    .await?
            ))
        }
        "auth.qr.cancel" => {
            let params: QrPollParams = parse(params)?;
            service
                .qr_cancel(provider(&params.provider)?, &params.session_id)
                .await?;
            Ok(json!({ "ok": true }))
        }
        "auth.logout" => {
            let params: ProviderParams = parse(params)?;
            service.logout(provider(&params.provider)?).await?;
            Ok(json!({ "ok": true }))
        }
        // ---------------------------------------------------------- catalog
        "catalog.search" => {
            let params: SearchParams = parse(params)?;
            let provider = optional_provider(params.provider)?;
            Ok(json!(
                service
                    .search(&params.query, provider, page(params.page, params.limit))
                    .await?
            ))
        }
        "catalog.suggest" => {
            let params: SuggestParams = parse(params)?;
            let provider = optional_provider(params.provider)?;
            Ok(json!({
                "keywords": service.suggest(&params.query, provider).await?
            }))
        }
        "catalog.hotKeywords" => {
            let params: HotParams = parse(params)?;
            Ok(json!({
                "keywords": service.hot_keywords(optional_provider(params.provider)?).await?
            }))
        }
        "catalog.home" => {
            let params: ProviderParams = parse(params)?;
            Ok(json!(service.home(provider(&params.provider)?).await?))
        }
        "catalog.leaderboards" => {
            let params: ProviderParams = parse(params)?;
            Ok(json!({
                "boards": service.leaderboards(provider(&params.provider)?).await?
            }))
        }
        "catalog.leaderboard" => {
            let params: BoardParams = parse(params)?;
            Ok(json!(
                service
                    .leaderboard(
                        provider(&params.provider)?,
                        &params.board_id,
                        page(params.page, params.limit)
                    )
                    .await?
            ))
        }
        "catalog.playlistSquare" => {
            let params: SquareParams = parse(params)?;
            Ok(json!(
                service
                    .playlist_square(
                        provider(&params.provider)?,
                        params.sort_id.as_deref(),
                        params.tag_id.as_deref(),
                        page(params.page, params.limit)
                    )
                    .await?
            ))
        }
        "catalog.playlist" => {
            let params: PlaylistParams = parse(params)?;
            Ok(json!(
                service
                    .playlist(
                        provider(&params.provider)?,
                        &params.playlist_id,
                        page(params.page, params.limit)
                    )
                    .await?
            ))
        }
        "catalog.artist" => {
            let params: ArtistParams = parse(params)?;
            Ok(json!(
                service
                    .artist(
                        provider(&params.provider)?,
                        &params.artist_id,
                        page(params.page, params.limit)
                    )
                    .await?
            ))
        }
        "catalog.lyric" => {
            let params: LyricParams = parse(params)?;
            Ok(json!({
                "lyrics": service
                    .lyric(provider(&params.provider)?, &params.track_id)
                    .await?
            }))
        }
        "catalog.cover" => {
            let params: CoverParams = parse(params)?;
            Ok(json!(
                service
                    .cover(
                        provider(&params.provider)?,
                        &params.track_id,
                        params.px.unwrap_or(300)
                    )
                    .await?
            ))
        }
        // ---------------------------------------------------------- playback
        "playback.play" => {
            let params: PlayParams = parse(params)?;
            Ok(json!({
                "state": service
                    .play(params.tracks, params.start_index, params.quality)
                    .await?
            }))
        }
        "playback.playNow" => {
            let params: PlayNowParams = parse(params)?;
            Ok(json!({ "state": service.play_now(params.track).await? }))
        }
        "playback.pause" => Ok(json!({ "state": service.pause().await? })),
        "playback.resume" => Ok(json!({ "state": service.resume().await? })),
        "playback.toggle" => Ok(json!({ "state": service.toggle().await? })),
        "playback.next" => Ok(json!({ "state": service.next().await? })),
        "playback.previous" => Ok(json!({ "state": service.previous().await? })),
        "playback.seek" => {
            let params: SeekParams = parse(params)?;
            Ok(json!({ "state": service.seek(params.position_ms).await? }))
        }
        "playback.setVolume" => {
            let params: VolumeParams = parse(params)?;
            Ok(json!({ "state": service.set_volume(params.volume).await? }))
        }
        "playback.setMode" => {
            let params: ModeParams = parse(params)?;
            Ok(json!({
                "state": service.set_mode(params.repeat, params.shuffle).await?
            }))
        }
        "playback.setQuality" => {
            let params: QualityParams = parse(params)?;
            Ok(json!({ "state": service.set_quality(params.quality).await? }))
        }
        "playback.state" => Ok(json!({ "state": service.playback_state() })),
        "playback.enqueue" => {
            let params: EnqueueParams = parse(params)?;
            Ok(json!({
                "state": service.enqueue(params.tracks, params.position).await?
            }))
        }
        "playback.remove" => {
            let params: IndexParams = parse(params)?;
            Ok(json!({ "state": service.remove(params.index).await? }))
        }
        "playback.move" => {
            let params: MoveParams = parse(params)?;
            Ok(json!({
                "state": service.move_track(params.from, params.to).await?
            }))
        }
        "playback.jump" => {
            let params: IndexParams = parse(params)?;
            Ok(json!({ "state": service.jump(params.index).await? }))
        }
        "playback.clearQueue" => Ok(json!({ "state": service.clear_queue().await? })),
        "playback.outputDevices" => Ok(json!(service.output_devices().await?)),
        "playback.setOutputDevice" => {
            let params: DeviceParams = parse(params)?;
            Ok(json!({
                "state": service.set_output_device(params.device_id).await?
            }))
        }
        // ---------------------------------------------------------- library
        "library.playlists" => Ok(json!({ "items": service.local_playlists()? })),
        "library.playlist.create" => {
            let params: NameParams = parse(params)?;
            Ok(json!({ "playlist": service.create_playlist(&params.name)? }))
        }
        "library.playlist.rename" => {
            let params: RenameParams = parse(params)?;
            Ok(json!({
                "playlist": service.rename_playlist(&params.playlist_id, &params.name)?
            }))
        }
        "library.playlist.delete" => {
            let params: PlaylistIdParams = parse(params)?;
            service.delete_playlist(&params.playlist_id)?;
            Ok(json!({ "ok": true }))
        }
        "library.playlist.tracks" => {
            let params: PlaylistTracksParams = parse(params)?;
            Ok(json!(service.playlist_tracks(
                &params.playlist_id,
                page(params.page, params.limit)
            )?))
        }
        "library.playlist.add" => {
            let params: PlaylistAddParams = parse(params)?;
            Ok(json!({
                "playlist": service
                    .add_playlist_tracks(&params.playlist_id, &params.tracks)?
            }))
        }
        "library.playlist.remove" => {
            let params: PlaylistRemoveParams = parse(params)?;
            Ok(json!({
                "playlist": service
                    .remove_playlist_tracks(&params.playlist_id, &params.track_ids)?
            }))
        }
        "library.playlist.reorder" => {
            let params: ReorderParams = parse(params)?;
            Ok(json!({
                "playlist": service
                    .reorder_playlist(&params.playlist_id, params.from, params.to)?
            }))
        }
        "library.favorites.list" => {
            let params: PageOnly = parse(params)?;
            Ok(json!(service.favorites(page(params.page, params.limit))?))
        }
        "library.favorites.has" => {
            let params: FavoritesHasParams = parse(params)?;
            Ok(json!({ "liked": service.favorites_has(&params.tracks)? }))
        }
        "library.favorites.set" => {
            let params: FavoriteSetParams = parse(params)?;
            Ok(json!({
                "liked": service.favorite_set(&params.track, params.liked)?
            }))
        }
        "library.history.list" => {
            let params: PageOnly = parse(params)?;
            Ok(json!(service.history(page(params.page, params.limit))?))
        }
        "library.history.clear" => {
            service.history_clear()?;
            Ok(json!({ "ok": true }))
        }
        "library.providerPlaylists" => {
            let params: ProviderParams = parse(params)?;
            Ok(json!({
                "items": service
                    .provider_playlists(provider(&params.provider)?)
                    .await?
            }))
        }
        "library.providerPlaylist.add" => {
            let params: ProviderPlaylistAddParams = parse(params)?;
            Ok(json!({
                "added": service
                    .provider_playlist_add(
                        provider(&params.provider)?,
                        &params.playlist_id,
                        &params.track
                    )
                    .await?
            }))
        }
        "library.providerLike" => {
            let params: ProviderLikeParams = parse(params)?;
            Ok(json!({
                "liked": service
                    .provider_like(
                        provider(&params.provider)?,
                        &params.track,
                        params.liked
                    )
                    .await?
            }))
        }
        // ----------------------------------------------------- settings/cache
        "settings.get" => Ok(json!(service.get_settings())),
        "settings.set" => {
            let params: SettingsParams = parse(params)?;
            Ok(json!(service.set_settings(params.patch).await?))
        }
        "cache.info" => Ok(json!(service.cache_info())),
        "cache.clear" => {
            let params: CacheClearParams = parse(params)?;
            Ok(json!({
                "freedBytes": service.clear_cache(&params.kind)?
            }))
        }
        other => Err(PlayerError::invalid_param(format!("未知方法: {other}"))),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageOnly {
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    limit: Option<u32>,
}
