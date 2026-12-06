//! 正在播放页：封面、标题 / 艺人 / 专辑与滚动歌词。
//!
//! 播放控制已经拆到底部常驻播放栏，这一页只负责「现在放的是什么」与歌词。
//! 歌词没有卡片，内容直接压在深色玻璃上，靠裁剪通道限制在内容区内。

use crate::overlay_data::{current_line, Data, Lyrics};
use copper_mod_render::anim::SpringPreset;
use copper_mod_render::components::{display, UiCtx, WidgetId};
use copper_mod_render::icons::Icon;
use copper_mod_render::i18n;
use copper_mod_render::Rect;

const ID_LYRIC_SCROLL: WidgetId = WidgetId::new(300);

/// 画正在播放页；`rect` 是内容区（已内缩）。
pub fn draw(ctx: &mut UiCtx, rect: Rect, data: &Data, lyrics: &Lyrics) {
    let tokens = *ctx.tokens;
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let cover_side = rect.h.min(rect.w * 0.36).max(0.0);
    let cover = Rect::new(
        rect.x,
        rect.y + (rect.h - cover_side) * 0.5,
        cover_side,
        cover_side,
    );
    if cover_side > 0.0 {
        if data.has_cover {
            display::cover(ctx, cover, 0, 1.0);
        } else {
            ctx.fill(cover, tokens.radius.md, tokens.surface_3);
            ctx.icon(
                Icon::Music,
                cover.inset(cover_side * 0.32),
                tokens.text_disabled,
            );
        }
    }

    let left = cover.right() + tokens.space.s5;
    let right = Rect::new(left, rect.y, (rect.right() - left).max(0.0), rect.h);
    if right.w <= 0.0 {
        return;
    }

    let mut top = right.y;
    let title_h = tokens.font.xl + tokens.space.s2;
    ctx.text_left(
        data.title_or_placeholder(),
        Rect::new(right.x, top, right.w, title_h),
        tokens.font.xl,
        tokens.text,
        Some(right.w),
    );
    top += title_h;
    let artist_h = tokens.font.sm + tokens.space.s2;
    ctx.text_left(
        data.artists_or_placeholder(),
        Rect::new(right.x, top, right.w, artist_h),
        tokens.font.sm,
        tokens.text_secondary,
        Some(right.w),
    );
    top += artist_h;
    if !data.album.is_empty() {
        let album_h = tokens.font.xs + tokens.space.s3;
        ctx.text_left(
            &data.album,
            Rect::new(right.x, top, right.w, album_h),
            tokens.font.xs,
            tokens.text_disabled,
            Some(right.w),
        );
        top += album_h;
    }

    let body = Rect::new(
        right.x,
        top,
        right.w,
        (right.bottom() - top).max(0.0),
    );
    draw_lyrics(ctx, body, data, lyrics);
}

/// 滚动歌词：当前行高亮并自动居中，无歌词时给出空态。
fn draw_lyrics(ctx: &mut UiCtx, rect: Rect, data: &Data, lyrics: &Lyrics) {
    let tokens = *ctx.tokens;
    if rect.h <= 0.0 {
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

    let line_height = tokens.font.lg + tokens.space.s3;
    let visible = (rect.h / line_height).floor().max(1.0);
    let total = lyrics.lines.len() as f32 * line_height;
    let max_offset = (total - rect.h).max(0.0);
    let current = current_line(lyrics, data.position_ms);
    let target = (current as f32 * line_height - (visible - 1.0) * 0.5 * line_height)
        .clamp(0.0, max_offset);
    let offset = ctx.anim.appear(
        ID_LYRIC_SCROLL.anim(1),
        target,
        target,
        SpringPreset::GENTLE,
    );
    let first = (offset / line_height).floor().max(0.0) as usize;
    // 裁剪通道：行可以画到内容区外，由后端 scissor 裁掉。
    ctx.clip_push(rect);
    for index in first..lyrics.lines.len() {
        let top = rect.y + index as f32 * line_height - offset;
        if top + line_height < rect.y || top > rect.bottom() {
            continue;
        }
        let (size, color) = if index == current {
            (tokens.font.lg, tokens.text)
        } else {
            (tokens.font.md, tokens.text_secondary)
        };
        ctx.text_left(
            &lyrics.lines[index],
            Rect::new(rect.x, top, rect.w, line_height),
            size,
            color,
            Some(rect.w),
        );
    }
    ctx.clip_pop();
}
