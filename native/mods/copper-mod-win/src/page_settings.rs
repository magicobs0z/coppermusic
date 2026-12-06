//! 设置页：播放（默认音质、自动播放）、缓存（占用、上限、清理）、关于（后端版本、账号入口）。
//!
//! 读写都走后端：读 `settings.get` / `cache.info` / `system.hello`，写 `settings.set` / `cache.clear`。
//! 写命令成功后作废对应缓存前缀，界面在下一次读取时自然刷新。

use crate::catalog::{
    self, Commands, HelloInfo, Query, SettingsInfo,
};
use crate::overlay_data::{QUALITIES, QUALITY_KEYS};
use crate::pages::{self, Nav, Page};
use copper_mod_core::{ModCore, RequestOptions};
use copper_mod_render::components::{controls, scroll, ScrollState, UiCtx, WidgetId};
use copper_mod_render::i18n;
use copper_mod_render::Rect;
use serde_json::json;

const ID_LIST: WidgetId = WidgetId::new(900);
const ID_QUALITY: WidgetId = WidgetId::new(901);
const ID_AUTO_PLAY: WidgetId = WidgetId::new(902);
const ID_CACHE_LIMIT: WidgetId = WidgetId::new(903);
const ID_CLEAR_AUDIO: WidgetId = WidgetId::new(904);
const ID_CLEAR_COVER: WidgetId = WidgetId::new(905);
const ID_CLEAR_ALL: WidgetId = WidgetId::new(906);
const ID_ACCOUNT: WidgetId = WidgetId::new(907);
const ID_HOTKEY: WidgetId = WidgetId::new(908);

/// 缓存上限档位（字节）。
const CACHE_LIMITS: [u64; 5] = [
    512 * 1024 * 1024,
    1024 * 1024 * 1024,
    2 * 1024 * 1024 * 1024,
    4 * 1024 * 1024 * 1024,
    8 * 1024 * 1024 * 1024,
];

/// 设置页跨帧状态。
#[derive(Debug, Default)]
pub struct SettingsState {
    pub settings: Query<SettingsInfo>,
    pub cache: Query<catalog::CacheInfo>,
    pub hello: Query<HelloInfo>,
    pub scroll: ScrollState,
    /// 本地选中的音质下标（写命令回来前先用它渲染）。
    pub quality: Option<usize>,
    /// 本地选中的缓存上限下标。
    pub cache_limit: Option<usize>,
}

impl SettingsState {
    /// 每帧请求数据。
    pub fn update(&mut self, core: Option<&ModCore>) {
        self.settings.load(
            core,
            "settings.get",
            "settings.get",
            json!({}),
            RequestOptions::cached(5_000),
            catalog::parse_settings,
            Some(catalog::demo_settings()),
        );
        self.cache.load(
            core,
            "cache.info",
            "cache.info",
            json!({}),
            RequestOptions::cached(5_000),
            catalog::parse_cache,
            Some(catalog::demo_cache()),
        );
        self.hello.load(
            core,
            "system.hello",
            "system.hello",
            json!({}),
            RequestOptions::cached(60_000),
            catalog::parse_hello,
            Some(HelloInfo {
                backend_version: "0.0.0".to_owned(),
                rpc_version: "1".to_owned(),
                platform: "windows".to_owned(),
            }),
        );
    }

    fn quality_index(&self) -> usize {
        if let Some(index) = self.quality {
            return index;
        }
        let key = self
            .settings
            .value()
            .map(|settings| settings.default_quality.clone())
            .unwrap_or_default();
        QUALITY_KEYS
            .iter()
            .position(|item| *item == key)
            .unwrap_or(1)
    }

    fn cache_limit_index(&self) -> usize {
        if let Some(index) = self.cache_limit {
            return index;
        }
        let bytes = self
            .settings
            .value()
            .map(|settings| settings.cache_limit_bytes)
            .unwrap_or(0);
        CACHE_LIMITS
            .iter()
            .position(|item| *item == bytes)
            .unwrap_or(2)
    }
}

/// 画设置页。
pub fn draw(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut SettingsState,
    commands: &mut Commands,
    nav: &mut Nav,
) {
    let tokens = *ctx.tokens;
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    // 每一行的高度固定，标题行也占一整行，整体走虚拟列表。
    const SECTION_PLAYBACK: usize = 0;
    const ROW_QUALITY: usize = 1;
    const ROW_AUTO_PLAY: usize = 2;
    const SECTION_INTERFACE: usize = 3;
    const ROW_HOTKEY: usize = 4;
    const SECTION_CACHE: usize = 5;
    const ROW_CACHE_SUMMARY: usize = 6;
    const ROW_CACHE_LIMIT: usize = 7;
    const ROW_CACHE_CLEAR: usize = 8;
    const SECTION_ABOUT: usize = 9;
    const ROW_BACKEND: usize = 10;
    const ROW_RPC: usize = 11;
    const ROW_PLATFORM: usize = 12;
    const ROW_ACCOUNT: usize = 13;
    const ROWS: usize = 14;

    let row_h = tokens.control.h + tokens.space.s1;
    let mut scroll_state = std::mem::take(&mut state.scroll);
    scroll::scroll_view(
        ctx,
        ID_LIST,
        rect,
        &mut scroll_state,
        ROWS,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(ROWS) {
                let row = frame.row(index, row_h);
                match index {
                    SECTION_PLAYBACK => pages::section_title(ctx, row, i18n::t("settingsPlayback"), ""),
                    ROW_QUALITY => {
                        let label = Rect::new(row.x, row.y, row.w * 0.3, row.h);
                        ctx.text_left(
                            i18n::t("defaultQuality"),
                            label,
                            tokens.font.md,
                            tokens.text_secondary,
                            Some(label.w),
                        );
                        let control_w = (row.w * 0.7).min(tokens.space.s6 * 9.0);
                        let control = Rect::new(
                            row.right() - control_w,
                            row.y + (row.h - tokens.control.h_sm) * 0.5,
                            control_w,
                            tokens.control.h_sm,
                        );
                        let labels: Vec<&str> = QUALITIES.iter().map(|item| item.0).collect();
                        let mut selected = state.quality_index();
                        if controls::segmented(ctx, ID_QUALITY, control, &labels, &mut selected) {
                            state.quality = Some(selected);
                            commands.issue(
                                core,
                                "settings.set",
                                json!({ "patch": { "defaultQuality": QUALITY_KEYS[selected] } }),
                                "settingsSaved",
                                "settings.get",
                            );
                        }
                    }
                    ROW_AUTO_PLAY => {
                        let label = Rect::new(row.x, row.y, row.w * 0.3, row.h);
                        ctx.text_left(
                            i18n::t("autoPlay"),
                            label,
                            tokens.font.md,
                            tokens.text_secondary,
                            Some(label.w),
                        );
                        let mut value = state
                            .settings
                            .value()
                            .map(|settings| settings.auto_play)
                            .unwrap_or(true);
                        let before = value;
                        let switch_rect = Rect::new(
                            row.right() - tokens.space.s6,
                            row.y + (row.h - tokens.control.h_sm) * 0.5,
                            tokens.space.s6,
                            tokens.control.h_sm,
                        );
                        controls::switch(ctx, ID_AUTO_PLAY, switch_rect, &mut value);
                        if value != before {
                            commands.issue(
                                core,
                                "settings.set",
                                json!({ "patch": { "autoPlay": value } }),
                                "settingsSaved",
                                "settings.get",
                            );
                        }
                    }
                    SECTION_INTERFACE => {
                        pages::section_title(ctx, row, i18n::t("settingsInterface"), "")
                    }
                    ROW_HOTKEY => {
                        let label = Rect::new(row.x, row.y, row.w * 0.3, row.h);
                        ctx.text_left(
                            i18n::t("hotkeyToggle"),
                            label,
                            tokens.font.md,
                            tokens.text_secondary,
                            Some(label.w),
                        );
                        let recording = crate::hotkey::is_recording();
                        let text = if recording {
                            i18n::t("hotkeyRecording").to_owned()
                        } else {
                            crate::hotkey::label()
                        };
                        let width = ctx.text.measure(&text, tokens.font.sm).width
                            + tokens.space.s4;
                        let button = Rect::new(
                            row.right() - width,
                            row.y + (row.h - tokens.control.h_sm) * 0.5,
                            width,
                            tokens.control.h_sm,
                        );
                        if recording {
                            let hint = Rect::new(
                                row.x + row.w * 0.3,
                                row.y,
                                (button.x - tokens.space.s3 - row.x - row.w * 0.3).max(0.0),
                                row.h,
                            );
                            ctx.text_left(
                                i18n::t("hotkeyCancel"),
                                hint,
                                tokens.font.sm,
                                tokens.text_disabled,
                                Some(hint.w),
                            );
                        }
                        if controls::button(
                            ctx,
                            ID_HOTKEY,
                            button,
                            &text,
                            if recording {
                                controls::ButtonKind::Primary
                            } else {
                                controls::ButtonKind::Secondary
                            },
                        ) {
                            if recording {
                                crate::hotkey::cancel_record();
                            } else {
                                crate::hotkey::begin_record();
                            }
                        }
                    }
                    SECTION_CACHE => pages::section_title(ctx, row, i18n::t("settingsCache"), ""),
                    ROW_CACHE_SUMMARY => {
                        let label = Rect::new(row.x, row.y, row.w * 0.3, row.h);
                        ctx.text_left(
                            i18n::t("cacheUsage"),
                            label,
                            tokens.font.md,
                            tokens.text_secondary,
                            Some(label.w),
                        );
                        let text = state.cache.value().map(|cache| {
                            i18n::t_with(
                                "cacheSummary",
                                &[
                                    ("audio", &catalog::format_bytes(cache.audio_bytes)),
                                    ("audioCount", &cache.audio_count.to_string()),
                                    ("cover", &catalog::format_bytes(cache.cover_bytes)),
                                    ("coverCount", &cache.cover_count.to_string()),
                                    ("limit", &catalog::format_bytes(cache.limit_bytes)),
                                ],
                            )
                        });
                        let value_rect = Rect::new(
                            row.x + row.w * 0.3,
                            row.y,
                            (row.w * 0.7).max(0.0),
                            row.h,
                        );
                        let _ = match text {
                            Some(text) => {
                                let text =
                                    pages::ellipsize(ctx, &text, tokens.font.sm, value_rect.w);
                                ctx.text_right(&text, value_rect, tokens.font.sm, tokens.text)
                            }
                            None => ctx.text_right(
                                i18n::t("loading"),
                                value_rect,
                                tokens.font.sm,
                                tokens.text_disabled,
                            ),
                        };
                    }
                    ROW_CACHE_LIMIT => {
                        let label = Rect::new(row.x, row.y, row.w * 0.3, row.h);
                        ctx.text_left(
                            i18n::t("cacheLimit"),
                            label,
                            tokens.font.md,
                            tokens.text_secondary,
                            Some(label.w),
                        );
                        let control_w = (row.w * 0.7).min(tokens.space.s6 * 9.0);
                        let control = Rect::new(
                            row.right() - control_w,
                            row.y + (row.h - tokens.control.h_sm) * 0.5,
                            control_w,
                            tokens.control.h_sm,
                        );
                        let labels: Vec<String> = CACHE_LIMITS
                            .iter()
                            .map(|bytes| catalog::format_bytes(*bytes))
                            .collect();
                        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                        let mut selected = state.cache_limit_index();
                        if controls::segmented(ctx, ID_CACHE_LIMIT, control, &refs, &mut selected) {
                            state.cache_limit = Some(selected);
                            commands.issue(
                                core,
                                "settings.set",
                                json!({ "patch": { "cacheLimitBytes": CACHE_LIMITS[selected] } }),
                                "settingsSaved",
                                "settings.get",
                            );
                        }
                    }
                    ROW_CACHE_CLEAR => {
                        let label = Rect::new(row.x, row.y, row.w * 0.3, row.h);
                        ctx.text_left(
                            i18n::t("cacheClear"),
                            label,
                            tokens.font.md,
                            tokens.text_secondary,
                            Some(label.w),
                        );
                        let labels = [
                            (i18n::t("clearAudio"), "audio", ID_CLEAR_AUDIO),
                            (i18n::t("clearCover"), "cover", ID_CLEAR_COVER),
                            (i18n::t("clearAll"), "all", ID_CLEAR_ALL),
                        ];
                        let mut right = row.right();
                        for (text, kind, id) in labels.into_iter().rev() {
                            let width =
                                ctx.text.measure(text, tokens.font.sm).width + tokens.space.s4;
                            let button = Rect::new(
                                right - width,
                                row.y + (row.h - tokens.control.h_sm) * 0.5,
                                width,
                                tokens.control.h_sm,
                            );
                            if controls::button(
                                ctx,
                                id,
                                button,
                                text,
                                controls::ButtonKind::Secondary,
                            ) {
                                commands.issue(
                                    core,
                                    "cache.clear",
                                    json!({ "kind": kind }),
                                    "cacheCleared",
                                    "cache.info",
                                );
                            }
                            right = button.x - tokens.space.s2;
                        }
                    }
                    SECTION_ABOUT => pages::section_title(ctx, row, i18n::t("settingsAbout"), ""),
                    ROW_BACKEND => info_row(
                        ctx,
                        row,
                        i18n::t("backendVersion"),
                        state
                            .hello
                            .value()
                            .map(|hello| hello.backend_version.clone())
                            .unwrap_or_default(),
                    ),
                    ROW_RPC => info_row(
                        ctx,
                        row,
                        i18n::t("rpcVersion"),
                        state
                            .hello
                            .value()
                            .map(|hello| hello.rpc_version.clone())
                            .unwrap_or_default(),
                    ),
                    ROW_PLATFORM => info_row(
                        ctx,
                        row,
                        i18n::t("platform"),
                        state
                            .hello
                            .value()
                            .map(|hello| hello.platform.clone())
                            .unwrap_or_default(),
                    ),
                    ROW_ACCOUNT => {
                        let label = Rect::new(row.x, row.y, row.w * 0.3, row.h);
                        ctx.text_left(
                            i18n::t("settingsAccount"),
                            label,
                            tokens.font.md,
                            tokens.text_secondary,
                            Some(label.w),
                        );
                        let text = i18n::t("accountManage");
                        let width = ctx.text.measure(text, tokens.font.sm).width + tokens.space.s4;
                        let button = Rect::new(
                            row.right() - width,
                            row.y + (row.h - tokens.control.h_sm) * 0.5,
                            width,
                            tokens.control.h_sm,
                        );
                        if controls::button(
                            ctx,
                            ID_ACCOUNT,
                            button,
                            text,
                            controls::ButtonKind::Secondary,
                        ) {
                            nav.page = Some(Page::Login);
                        }
                    }
                    _ => {}
                }
            }
        },
    );
    state.scroll = scroll_state;
}

/// 纯文本信息行：左侧名称、右侧值。
fn info_row(ctx: &mut UiCtx, row: Rect, label: &str, value: String) {
    let tokens = *ctx.tokens;
    let label_rect = Rect::new(row.x, row.y, row.w * 0.3, row.h);
    ctx.text_left(
        label,
        label_rect,
        tokens.font.md,
        tokens.text_secondary,
        Some(label_rect.w),
    );
    let value_rect = Rect::new(row.x + row.w * 0.3, row.y, (row.w * 0.7).max(0.0), row.h);
    let text = if value.is_empty() {
        i18n::t("loading").to_owned()
    } else {
        value
    };
    let text = pages::ellipsize(ctx, &text, tokens.font.sm, value_rect.w);
    ctx.text_right(&text, value_rect, tokens.font.sm, tokens.text);
}
