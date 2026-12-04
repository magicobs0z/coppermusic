/// 唯一方法表：module.json 的 backend.methods 必须与此一致（contract 测试校验）。
pub const METHODS: &[&str] = &[
    "system.hello",
    "system.endpoint",
    "system.diagnostics",
    "system.modStatus",
    "system.modRegister",
    "auth.status",
    "auth.qr.begin",
    "auth.qr.poll",
    "auth.qr.cancel",
    "auth.logout",
    "catalog.search",
    "catalog.suggest",
    "catalog.hotKeywords",
    "catalog.home",
    "catalog.leaderboards",
    "catalog.leaderboard",
    "catalog.playlistSquare",
    "catalog.playlist",
    "catalog.artist",
    "catalog.lyric",
    "catalog.cover",
    "playback.play",
    "playback.playNow",
    "playback.pause",
    "playback.resume",
    "playback.toggle",
    "playback.next",
    "playback.previous",
    "playback.seek",
    "playback.setVolume",
    "playback.setMode",
    "playback.setQuality",
    "playback.state",
    "playback.enqueue",
    "playback.remove",
    "playback.move",
    "playback.jump",
    "playback.clearQueue",
    "playback.outputDevices",
    "playback.setOutputDevice",
    "library.playlists",
    "library.playlist.create",
    "library.playlist.rename",
    "library.playlist.delete",
    "library.playlist.tracks",
    "library.playlist.add",
    "library.playlist.remove",
    "library.playlist.reorder",
    "library.favorites.list",
    "library.favorites.has",
    "library.favorites.set",
    "library.history.list",
    "library.history.clear",
    "library.providerPlaylists",
    "library.providerPlaylist.add",
    "library.providerLike",
    "settings.get",
    "settings.set",
    "cache.info",
    "cache.clear",
];

pub fn is_known(method: &str) -> bool {
    METHODS.contains(&method)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn table_has_sixty_unique_methods() {
        assert_eq!(METHODS.len(), 60);
        let unique: BTreeSet<_> = METHODS.iter().collect();
        assert_eq!(unique.len(), METHODS.len());
    }
}
