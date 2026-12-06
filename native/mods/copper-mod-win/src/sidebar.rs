//! 侧栏：搜索框、导航项与「我的歌单」列表。
//!
//! 搜索框与搜索页共用同一份输入状态：点它或在里面打字都会切到搜索页，
//! 因此整条搜索链路只有一个输入焦点。

use crate::overlay_data::PlaylistItem;
use crate::page_search::{SearchState, ID_INPUT};
use copper_mod_render::components::{controls, input, scroll, ScrollState, UiCtx, WidgetId};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::Rect;

const ID_NAV: WidgetId = WidgetId::new(600);
const ID_PLAYLISTS: WidgetId = WidgetId::new(601);

/// 侧栏跨帧状态。
#[derive(Debug, Default)]
pub struct Sidebar {
    pub playlists_scroll: ScrollState,
}

/// 侧栏在本帧产生的动作。
#[derive(Debug, Default)]
pub struct SidebarHit {
    /// 导航项变了（返回新的下标）。
    pub nav: Option<usize>,
    /// 打开一个本地歌单：（id，名称，曲目数）。
    pub playlist: Option<(String, String, u64)>,
    /// 输入框被点击或内容变了：需要切到搜索页。
    pub search_active: bool,
    /// 回车提交。
    pub submitted: Option<String>,
    /// 需要写入剪贴板的文本。
    pub copy: Option<String>,
    /// 需要从剪贴板读文本。
    pub paste: bool,
}

/// 侧栏导航项：图标 + 文案。最后一项是「调整位置」（只切模式，不换页面）。
pub fn nav_items() -> [(Icon, &'static str); 4] {
    [
        (Icon::Disc3, i18n::t("tabPlaying")),
        (Icon::Compass, i18n::t("tabDiscover")),
        (Icon::Library, i18n::t("tabLibrary")),
        (Icon::Move, i18n::t("adjustPosition")),
    ]
}

/// 导航项高度：项数 × 控件高度 + 间距。
pub fn nav_height(tokens: &copper_mod_render::theme::ThemeTokens) -> f32 {
    let count = nav_items().len() as f32;
    count * tokens.control.h + (count - 1.0) * tokens.space.s2
}

/// 画侧栏；`rect` 是侧栏玻璃的内容区。
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut Sidebar,
    search: &mut SearchState,
    nav_index: &mut usize,
    playlists: &[PlaylistItem],
    playlists_ready: bool,
    playlists_error: Option<&str>,
) -> SidebarHit {
    let tokens = *ctx.tokens;
    let mut hit = SidebarHit::default();
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return hit;
    }

    // 搜索框。
    let keys = ctx.keys;
    let before = search.input.text.clone();
    let search_rect = Rect::new(rect.x, rect.y, rect.w, tokens.control.h);
    let outcome = input::text_input(
        ctx,
        ID_INPUT,
        search_rect,
        &mut search.input,
        i18n::t("searchPlaceholder"),
        Icon::Search,
        keys,
    );
    hit.copy = outcome.copy.clone();
    hit.paste = outcome.paste;
    if outcome.submitted {
        hit.submitted = Some(search.input.text.clone());
    }
    if search.input.focused || search.input.text != before {
        hit.search_active = true;
    }

    // 导航。
    let nav_rect = Rect::new(
        rect.x,
        search_rect.bottom() + tokens.space.s3,
        rect.w,
        nav_height(&tokens),
    );
    let items = nav_items();
    let mut selected = *nav_index;
    if controls::tab_rail(ctx, ID_NAV, nav_rect, &items, &mut selected) {
        *nav_index = selected;
        hit.nav = Some(selected);
    }

    // 我的歌单。
    let mut top = nav_rect.bottom() + tokens.space.s3;
    let label_h = tokens.font.sm + tokens.space.s1;
    if top + label_h > rect.bottom() {
        return hit;
    }
    ctx.text_left(
        i18n::t("myPlaylists"),
        Rect::new(rect.x + tokens.space.s2, top, rect.w, label_h),
        tokens.font.xs,
        tokens.text_disabled,
        Some(rect.w),
    );
    top += label_h + tokens.space.s1;

    let body = Rect::new(rect.x, top, rect.w, (rect.bottom() - top).max(0.0));
    if body.h <= 0.0 {
        return hit;
    }
    if let Some(error) = playlists_error {
        ctx.text_left(
            i18n::t("loadFailed"),
            body,
            tokens.font.xs,
            tokens.text_disabled,
            Some(body.w),
        );
        let _ = error;
        return hit;
    }
    if !playlists_ready {
        ctx.text_left(
            i18n::t("loading"),
            body,
            tokens.font.xs,
            tokens.text_disabled,
            Some(body.w),
        );
        return hit;
    }
    if playlists.is_empty() {
        ctx.text_left(
            i18n::t("noLocalPlaylists"),
            body,
            tokens.font.xs,
            tokens.text_disabled,
            Some(body.w),
        );
        return hit;
    }

    let row_h = tokens.control.h;
    let rows = playlists.len();
    let mut scroll_state = std::mem::take(&mut state.playlists_scroll);
    scroll::scroll_view(
        ctx,
        ID_PLAYLISTS,
        body,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                let item = &playlists[index];
                let state_hit = ctx.interact(ID_PLAYLISTS.child(index as u64), row);
                if state_hit.hovered {
                    ctx.fill(row, tokens.radius.full, tokens.hover);
                }
                let size = tokens.font.md;
                ctx.icon(
                    Icon::ListMusic,
                    Rect::new(
                        row.x + tokens.space.s3,
                        row.y + (row.h - size) * 0.5,
                        size,
                        size,
                    ),
                    tokens.text_secondary,
                );
                let text_rect = Rect::new(
                    row.x + tokens.space.s3 + size + tokens.space.s2,
                    row.y,
                    (row.w - size - tokens.space.s5).max(0.0),
                    row.h,
                );
                ctx.text_left(
                    &item.name,
                    text_rect,
                    tokens.font.sm,
                    tokens.text_secondary,
                    Some(text_rect.w),
                );
                if state_hit.clicked {
                    hit.playlist = Some((item.id.clone(), item.name.clone(), item.track_count));
                }
            }
        },
    );
    state.playlists_scroll = scroll_state;
    hit
}
