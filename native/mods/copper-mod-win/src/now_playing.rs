//! 正在播放页：封面、标题 / 艺人 / 专辑、平台喜欢与滚动歌词。
//!
//! 播放控制已经拆到底部常驻播放栏，这一页只负责「现在放的是什么」与歌词。
//! 歌词没有卡片，内容直接压在深色玻璃上，靠裁剪通道限制在内容区内。

use crate::images::CoverCache;
use crate::overlay_data::{Data, Intent, Lyrics, RpcView};
use crate::pages;
use copper_mod_render::components::{controls, display, UiCtx, WidgetId};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::Rect;

const ID_LYRIC_SCROLL: WidgetId = WidgetId::new(300);
const ID_PROVIDER_LIKE: WidgetId = WidgetId::new(301);

/// 画正在播放页；`rect` 是内容区（已内缩）。
pub fn draw(
    ctx: &mut UiCtx,
    rect: Rect,
    data: &Data,
    lyrics: &Lyrics,
    rpc: &RpcView,
    covers: &mut CoverCache,
    intent: &mut Intent,
) {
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
            // 封面块缺失：走 `catalog.cover` 回退的地址，没有地址时画占位图标。
            pages::cover_image(ctx, cover, rpc.cover_url(), covers, Icon::Music);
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

    // 平台喜欢：后端没有查询接口，点过之后才有状态，所以初始按「未喜欢」显示。
    if !data.track_id.is_empty() {
        let size = tokens.control.h_sm;
        let action = Rect::new(right.x, top, size, size);
        let liked = rpc.provider_liked().unwrap_or(false);
        let icon = if liked {
            Icon::HeartFilled
        } else {
            Icon::Heart
        };
        if controls::icon_button(
            ctx,
            ID_PROVIDER_LIKE,
            action,
            icon,
            controls::ButtonKind::Ghost,
            liked,
        ) {
            intent.provider_like = true;
        }
        let label = if liked {
            i18n::t("platformLiked")
        } else {
            i18n::t("platformLike")
        };
        let label_rect = Rect::new(
            action.right() + tokens.space.s2,
            action.y,
            (right.right() - action.right() - tokens.space.s2).max(0.0),
            size,
        );
        ctx.text_left(
            label,
            label_rect,
            tokens.font.sm,
            tokens.text_secondary,
            Some(label_rect.w),
        );
        top = action.bottom() + tokens.space.s2;
    }

    let body = Rect::new(
        right.x,
        top,
        right.w,
        (right.bottom() - top).max(0.0),
    );
    pages::draw_lyrics(ctx, body, ID_LYRIC_SCROLL, lyrics, data.position_ms);
}
