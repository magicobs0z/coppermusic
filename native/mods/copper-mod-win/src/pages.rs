//! 页面公共部分：页面枚举、导航请求、曲目行、关键词胶囊与状态文案。
//!
//! 所有页面都遵守同一套硬规则：颜色 / 圆角 / 间距 / 字号只取令牌；
//! 页面壳与大型卡片用阴影 + 描边，页面内部的分组只用微色阶。

use crate::catalog::{CatalogPlaylist, TrackItem};
use crate::images::{CoverCache, TEXTURE_ATLAS};
use crate::overlay_data::{current_line, format_time, Lyrics};
use copper_mod_render::anim::SpringPreset;
use copper_mod_render::components::{display, UiCtx, WidgetId};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::Rect;
use serde_json::Value;

/// 覆盖层的页面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    NowPlaying,
    Search,
    Discover,
    Playlist,
    Artist,
    Library,
    Settings,
    Login,
}

/// 页面在一帧里提出的导航请求；场景装配层在画完一帧后统一落地。
#[derive(Debug, Default)]
pub struct Nav {
    /// 切到某个页面（清空返回栈）。
    pub page: Option<Page>,
    /// 返回上一页。
    pub back: bool,
    /// 打开歌单详情：（平台，`None` 表示本地歌单，id，名称，曲目数）。
    pub playlist: Option<(Option<String>, String, String, u64)>,
    /// 打开歌手页：（平台，id，名称）。
    pub artist: Option<(String, String, String)>,
    /// 把指定曲目加入歌单（打开「加入歌单」弹层）。
    pub add_track: Option<Value>,
}

/// 曲目行在本帧被点到的动作。
#[derive(Debug, Default, Clone, PartialEq)]
pub struct RowHit {
    /// 点整行：播放。
    pub play: bool,
    /// 加入队列。
    pub enqueue: bool,
    /// 加入歌单。
    pub add: bool,
    /// 从歌单移除。
    pub remove: bool,
    /// 取消喜欢（只在已喜欢的行上出现）。
    pub unlike: bool,
    /// 点艺人名：打开歌手页（平台，id，名称）。
    pub artist: Option<(String, String, String)>,
}

impl RowHit {
    pub fn idle(&self) -> bool {
        !self.play
            && !self.enqueue
            && !self.add
            && !self.remove
            && !self.unlike
            && self.artist.is_none()
    }
}

/// 空态 / 加载态 / 错误态：主文案居中，副文案在下方。
pub fn message(ctx: &mut UiCtx, rect: Rect, title: &str, detail: Option<&str>) {
    let tokens = *ctx.tokens;
    let title_h = tokens.font.md + tokens.space.s2;
    let detail_h = if detail.is_some() {
        tokens.font.xs + tokens.space.s2
    } else {
        0.0
    };
    let top = rect.y + (rect.h - title_h - detail_h) * 0.5;
    ctx.text_centered(
        title,
        Rect::new(rect.x, top, rect.w, title_h),
        tokens.font.md,
        tokens.text_secondary,
    );
    if let Some(detail) = detail {
        ctx.text_centered(
            detail,
            Rect::new(rect.x, top + title_h, rect.w, detail_h),
            tokens.font.xs,
            tokens.text_disabled,
        );
    }
}

/// 分区标题：左侧标题 + 右侧说明。
pub fn section_title(ctx: &mut UiCtx, rect: Rect, title: &str, note: &str) {
    let tokens = *ctx.tokens;
    let note_w = if note.is_empty() {
        0.0
    } else {
        ctx.text.measure(note, tokens.font.xs).width + tokens.space.s3
    };
    let title_rect = Rect::new(rect.x, rect.y, (rect.w - note_w).max(0.0), rect.h);
    ctx.text_left(
        title,
        title_rect,
        tokens.font.md,
        tokens.text,
        Some(title_rect.w),
    );
    if note_w > 0.0 {
        ctx.text_right(
            note,
            Rect::new(title_rect.right(), rect.y, note_w, rect.h),
            tokens.font.xs,
            tokens.text_disabled,
        );
    }
}

/// 一行曲目：序号 / 标题 / 艺人 / 专辑 / 时长 + 行尾动作按钮。
///
/// 行尾从右往左依次是：移除（可选）、加入歌单、加入队列、取消喜欢（仅已喜欢时）。
#[allow(clippy::too_many_arguments)]
pub fn track_row(
    ctx: &mut UiCtx,
    base: WidgetId,
    index: usize,
    row: Rect,
    track: &TrackItem,
    current: bool,
    removable: bool,
    liked: bool,
) -> RowHit {
    let tokens = *ctx.tokens;
    let mut hit = RowHit::default();
    let interaction = ctx.interact(base.child(index as u64), row);
    if current {
        ctx.fill(row, tokens.radius.md, tokens.active);
    } else if interaction.hovered {
        ctx.fill(row, tokens.radius.md, tokens.hover);
    }

    let button = tokens.control.h_sm;
    let button_y = row.y + (row.h - button) * 0.5;
    let mut right = row.right() - tokens.space.s1;
    if removable {
        let rect = Rect::new(right - button, button_y, button, button);
        let state = ctx.interact(base.child(1_000 + index as u64), rect);
        ctx.icon(
            Icon::X,
            rect.inset(button * 0.24),
            if state.hovered {
                tokens.danger
            } else {
                tokens.text_secondary
            },
        );
        hit.remove = state.clicked;
        right = rect.x - tokens.space.s1;
    }
    let add = Rect::new(right - button, button_y, button, button);
    let add_state = ctx.interact(base.child(2_000 + index as u64), add);
    ctx.icon(
        Icon::ListPlus,
        add.inset(button * 0.2),
        if add_state.hovered {
            tokens.accent
        } else {
            tokens.text_secondary
        },
    );
    hit.add = add_state.clicked;
    right = add.x - tokens.space.s1;
    let enqueue = Rect::new(right - button, button_y, button, button);
    let enqueue_state = ctx.interact(base.child(3_000 + index as u64), enqueue);
    ctx.icon(
        Icon::Plus,
        enqueue.inset(button * 0.2),
        if enqueue_state.hovered {
            tokens.accent
        } else {
            tokens.text_secondary
        },
    );
    hit.enqueue = enqueue_state.clicked;
    right = enqueue.x;
    if liked {
        let heart = Rect::new(right - button, button_y, button, button);
        let heart_state = ctx.interact(base.child(5_000 + index as u64), heart);
        ctx.icon(
            Icon::HeartFilled,
            heart.inset(button * 0.2),
            if heart_state.hovered {
                tokens.danger
            } else {
                tokens.accent
            },
        );
        hit.unlike = heart_state.clicked;
        right = heart.x;
    }

    // 时长。
    let duration_w = tokens.space.s6;
    let duration_rect = Rect::new(right - duration_w - tokens.space.s2, row.y, duration_w, row.h);
    ctx.text_right(
        &format_time(track.duration_ms),
        duration_rect,
        tokens.font.xs,
        tokens.text_disabled,
    );

    // 序号：当前播放用图标。
    let index_w = tokens.space.s5;
    let index_rect = Rect::new(row.x + tokens.space.s2, row.y, index_w, row.h);
    if current {
        let size = tokens.font.sm;
        ctx.icon(
            Icon::Play,
            Rect::new(
                index_rect.x,
                index_rect.y + (index_rect.h - size) * 0.5,
                size,
                size,
            ),
            tokens.accent,
        );
    } else {
        ctx.text_left(
            &format!("{}", index + 1),
            index_rect,
            tokens.font.xs,
            tokens.text_disabled,
            None,
        );
    }

    // 标题 / 艺人 / 专辑按比例分剩余宽度。
    let text_x = index_rect.right() + tokens.space.s2;
    let text_w = (duration_rect.x - tokens.space.s2 - text_x).max(0.0);
    let title_w = text_w * 0.40;
    let artist_w = text_w * 0.32;
    let album_w = (text_w - title_w - artist_w - tokens.space.s4).max(0.0);
    let title_rect = Rect::new(text_x, row.y, title_w, row.h);
    ctx.text_left(
        track.title_or_placeholder(),
        title_rect,
        tokens.font.md,
        if current {
            tokens.text
        } else {
            tokens.text_secondary
        },
        Some(title_w),
    );
    let artist_rect = Rect::new(title_rect.right() + tokens.space.s2, row.y, artist_w, row.h);
    let artist_state = ctx.interact(base.child(4_000 + index as u64), artist_rect);
    let artist_color = if artist_state.hovered && !track.artist_links.is_empty() {
        tokens.accent
    } else {
        tokens.text_disabled
    };
    ctx.text_left(
        track.artists_or_placeholder(),
        artist_rect,
        tokens.font.sm,
        artist_color,
        Some(artist_w),
    );
    if artist_state.clicked {
        if let Some((id, name)) = track.artist_links.first() {
            hit.artist = Some((track.provider.clone(), id.clone(), name.clone()));
        }
    }
    if album_w > tokens.space.s5 {
        let album_rect = Rect::new(
            artist_rect.right() + tokens.space.s2,
            row.y,
            album_w,
            row.h,
        );
        ctx.text_left(
            &track.album,
            album_rect,
            tokens.font.sm,
            tokens.text_disabled,
            Some(album_w),
        );
    }

    hit.play = interaction.clicked
        && hit.artist.is_none()
        && !hit.enqueue
        && !hit.add
        && !hit.remove
        && !hit.unlike;
    hit
}

/// 一张封面：命中缓存时画图集里的那一格，否则画占位图标。
///
/// `url` 为空或还在拉取时都是占位；图集贴图由 `images` 模块维护。
pub fn cover_image(
    ctx: &mut UiCtx,
    rect: Rect,
    url: &str,
    covers: &mut CoverCache,
    icon: Icon,
) {
    let tokens = *ctx.tokens;
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    ctx.fill(rect, tokens.radius.md, tokens.surface_3);
    match covers.request(url) {
        Some(uv) => display::cover_uv(ctx, rect, TEXTURE_ATLAS, uv, 1.0),
        None => ctx.icon(icon, rect.inset(rect.h * 0.3), tokens.text_disabled),
    }
}

/// 歌单卡片：左侧封面 + 右侧名称与曲目数。点击返回 `true`。
pub fn playlist_card(
    ctx: &mut UiCtx,
    id: WidgetId,
    rect: Rect,
    item: &CatalogPlaylist,
    covers: &mut CoverCache,
) -> bool {
    let tokens = *ctx.tokens;
    let state = ctx.interact(id, rect);
    ctx.fill(
        rect,
        tokens.radius.md,
        if state.hovered {
            tokens.hover
        } else {
            tokens.surface_2
        },
    );
    let cover_size = (rect.h - tokens.space.s2 * 2.0).max(0.0);
    let cover = Rect::new(
        rect.x + tokens.space.s2,
        rect.y + tokens.space.s2,
        cover_size,
        cover_size,
    );
    cover_image(ctx, cover, &item.cover_url, covers, Icon::ListMusic);
    let text_x = cover.right() + tokens.space.s2;
    let text_w = (rect.right() - tokens.space.s2 - text_x).max(0.0);
    let name_rect = Rect::new(text_x, rect.y + tokens.space.s2, text_w, tokens.font.md + tokens.space.s1);
    ctx.text_left(
        &item.name,
        name_rect,
        tokens.font.md,
        tokens.text,
        Some(text_w),
    );
    let count = i18n::t_with("trackCount", &[("count", &item.track_count.to_string())]);
    let count_rect = Rect::new(text_x, name_rect.bottom(), text_w, tokens.font.xs + tokens.space.s1);
    ctx.text_left(&count, count_rect, tokens.font.xs, tokens.text_disabled, None);
    state.clicked
}

/// 滚动歌词：当前行高亮并自动居中；带翻译的行在下方多画一行小字。
///
/// 行高不固定（有没有翻译差一行），所以先算出每行的顶部偏移，再只画可视区里的行。
pub fn draw_lyrics(
    ctx: &mut UiCtx,
    rect: Rect,
    id: WidgetId,
    lyrics: &Lyrics,
    position_ms: u64,
) {
    let tokens = *ctx.tokens;
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    if lyrics.lines.is_empty() {
        let title_h = tokens.font.md + tokens.space.s2;
        let hint_h = tokens.font.xs + tokens.space.s2;
        let top = rect.y + (rect.h - title_h - hint_h) * 0.5;
        ctx.text_centered(
            i18n::t("lyricsEmpty"),
            Rect::new(rect.x, top, rect.w, title_h),
            tokens.font.md,
            tokens.text_secondary,
        );
        ctx.text_centered(
            i18n::t("lyricsEmptyHint"),
            Rect::new(rect.x, top + title_h, rect.w, hint_h),
            tokens.font.xs,
            tokens.text_disabled,
        );
        return;
    }

    let main_h = tokens.font.lg + tokens.space.s3;
    let sub_h = tokens.font.sm + tokens.space.s1;
    // 每行的顶部偏移（最后一项是总高度）。
    let count = lyrics.lines.len();
    let mut tops: Vec<f32> = Vec::with_capacity(count + 1);
    let mut y = 0.0;
    for index in 0..count {
        tops.push(y);
        let translated = lyrics
            .translations
            .get(index)
            .map(|text| !text.is_empty())
            .unwrap_or(false);
        y += main_h + if translated { sub_h } else { 0.0 };
    }
    tops.push(y);
    let total = y;

    let current = current_line(lyrics, position_ms).min(count - 1);
    let row_h = tops[current + 1] - tops[current];
    let target = (tops[current] + row_h * 0.5 - rect.h * 0.5).clamp(0.0, (total - rect.h).max(0.0));
    let offset = ctx.anim.appear(id.anim(1), target, target, SpringPreset::GENTLE);

    // 裁剪通道：行可以画到内容区外，由后端 scissor 裁掉。
    ctx.clip_push(rect);
    for index in 0..count {
        let top = rect.y + tops[index] - offset;
        let height = tops[index + 1] - tops[index];
        if top + height < rect.y {
            continue;
        }
        if top > rect.bottom() {
            break;
        }
        let active = index == current;
        let (size, color) = if active {
            (tokens.font.lg, tokens.text)
        } else {
            (tokens.font.md, tokens.text_secondary)
        };
        ctx.text_left(
            &lyrics.lines[index],
            Rect::new(rect.x, top, rect.w, main_h),
            size,
            color,
            Some(rect.w),
        );
        if let Some(translation) = lyrics
            .translations
            .get(index)
            .filter(|text| !text.is_empty())
        {
            ctx.text_left(
                translation,
                Rect::new(rect.x, top + main_h, rect.w, sub_h),
                tokens.font.sm,
                if active {
                    tokens.text_secondary
                } else {
                    tokens.text_disabled
                },
                Some(rect.w),
            );
        }
    }
    ctx.clip_pop();
}

/// 关键词胶囊：流式换行，返回被点到的下标。`selected` 用来高亮当前项。
pub fn chips(
    ctx: &mut UiCtx,
    id: WidgetId,
    rect: Rect,
    labels: &[String],
    selected: Option<usize>,
) -> Option<usize> {
    let tokens = *ctx.tokens;
    let height = tokens.control.h_sm;
    let gap = tokens.space.s2;
    let mut x = rect.x;
    let mut y = rect.y;
    let mut clicked = None;
    ctx.clip_push(rect);
    for (index, label) in labels.iter().enumerate() {
        let width = ctx.text.measure(label, tokens.font.sm).width + tokens.space.s4;
        if x + width > rect.right() {
            x = rect.x;
            y += height + gap;
        }
        if y + height > rect.bottom() {
            break;
        }
        let chip = Rect::new(x, y, width, height);
        let state = ctx.interact(id.child(index as u64), chip);
        let active = selected == Some(index);
        ctx.fill(
            chip,
            tokens.radius.full,
            if active {
                tokens.accent
            } else if state.hovered {
                tokens.active
            } else {
                tokens.surface_2
            },
        );
        ctx.text_centered(
            label,
            chip,
            tokens.font.sm,
            if active {
                tokens.accent_foreground
            } else if state.hovered {
                tokens.text
            } else {
                tokens.text_secondary
            },
        );
        if state.clicked {
            clicked = Some(index);
        }
        x += width + gap;
    }
    ctx.clip_pop();
    clicked
}

/// 文本截断到指定宽度（超出加省略号），避免长文案把布局撑破。
pub fn ellipsize(ctx: &mut UiCtx, text: &str, size: f32, max_width: f32) -> String {
    if max_width <= 0.0 || ctx.text.measure(text, size).width <= max_width {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while chars.len() > 1 {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>() + "…";
        if ctx.text.measure(&candidate, size).width <= max_width {
            return candidate;
        }
    }
    "…".to_owned()
}

/// 加载态 / 错误态 / 空态的统一入口：按 `loading → error → empty` 的顺序判定。
pub fn state_message(
    ctx: &mut UiCtx,
    rect: Rect,
    loading: bool,
    error: Option<&str>,
    empty_title: &str,
    empty_hint: Option<&str>,
) -> bool {
    if loading {
        message(ctx, rect, i18n::t("loading"), None);
        return true;
    }
    if let Some(error) = error {
        message(ctx, rect, i18n::t("loadFailed"), Some(error));
        return true;
    }
    if !empty_title.is_empty() {
        message(ctx, rect, empty_title, empty_hint);
        return true;
    }
    false
}
