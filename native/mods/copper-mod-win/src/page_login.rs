//! 登录页：各平台账号状态 + 二维码登录。
//!
//! 流程：`auth.qr.begin{provider}` 拿会话与二维码 → 每 2 秒 `auth.qr.poll` 轮询状态 →
//! `confirmed` 后刷新 `auth.status`；离开页面或点取消时 `auth.qr.cancel`。
//! 二维码的解析与解码在 `qr` 模块，渲染线程只读结果。

use crate::catalog::{self, AuthItem, Commands, ProvidersState, Query};
use crate::pages::{self, Nav};
use crate::qr::{self, QrPayload};
use copper_mod_core::{ModCore, Poll, RequestOptions};
use copper_mod_render::components::{controls, scroll, ScrollState, UiCtx, WidgetId};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::Rect;
use serde_json::{json, Value};

const ID_LIST: WidgetId = WidgetId::new(950);
const ID_QR: WidgetId = WidgetId::new(951);
const ID_CANCEL: WidgetId = WidgetId::new(952);
const ID_REFRESH: WidgetId = WidgetId::new(953);
const ID_BACK: WidgetId = WidgetId::new(954);

/// 轮询间隔（秒）。
const POLL_INTERVAL: f32 = 2.0;

/// 二维码会话状态。
#[derive(Debug, Clone, PartialEq)]
pub enum QrState {
    /// 正在申请二维码。
    Loading,
    /// 等待扫码。
    Pending,
    /// 已扫码，等待确认。
    Scanned,
    /// 已失效。
    Expired,
    /// 失败（附错误信息）。
    Failed(String),
}

/// 登录页跨帧状态。
#[derive(Debug, Default)]
pub struct LoginState {
    pub status: Query<Vec<AuthItem>>,
    pub scroll: ScrollState,
    /// 正在登录的平台。
    pub provider: Option<String>,
    pub session_id: String,
    pub payload: Option<QrPayload>,
    /// 上一次解析的二维码 data URL。
    qr_url: String,
    pub state: QrState,
    /// 登录成功后的提示（i18n 键），由场景装配层取走转成 Toast。
    pending_toast: Option<&'static str>,
    poll_timer: f32,
    begin_key: String,
    begin_seq: u64,
    poll_key: String,
    poll_seq: u64,
}

impl Default for QrState {
    fn default() -> Self {
        Self::Loading
    }
}

impl LoginState {
    /// 申请某个平台的二维码。
    pub fn begin(&mut self, core: Option<&ModCore>, provider: &str) {
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            return;
        };
        self.cancel(Some(core));
        self.provider = Some(provider.to_owned());
        self.session_id.clear();
        self.payload = None;
        self.qr_url.clear();
        self.state = QrState::Loading;
        self.poll_timer = 0.0;
        self.begin_seq = self.begin_seq.wrapping_add(1);
        self.begin_key = format!("cmd:qr-begin:{}", self.begin_seq);
        core.request(
            &self.begin_key,
            "auth.qr.begin",
            json!({ "provider": provider }),
            RequestOptions::command(),
        );
    }

    /// 取消当前会话。
    pub fn cancel(&mut self, core: Option<&ModCore>) {
        if let (Some(core), Some(provider)) = (core, self.provider.as_ref()) {
            if !self.session_id.is_empty() {
                core.request(
                    &format!("cmd:qr-cancel:{}", self.begin_seq),
                    "auth.qr.cancel",
                    json!({ "provider": provider, "sessionId": self.session_id }),
                    RequestOptions::command(),
                );
            }
        }
        self.provider = None;
        self.session_id.clear();
        self.payload = None;
        self.qr_url.clear();
        self.begin_key.clear();
        self.poll_key.clear();
        self.state = QrState::Loading;
        qr::show_image(None);
    }

    /// 独立验证程序用：伪造一个二维码会话，检查排版。
    pub fn demo_session(&mut self) {        self.provider = Some("wy".to_owned());
        self.session_id = "demo".to_owned();
        self.qr_url = qr::demo_data_url();
        self.payload = qr::parse_data_url(&self.qr_url);
        self.state = QrState::Pending;
    }

    /// 取走一条待呈现的提示。
    pub fn take_toast(&mut self) -> Option<&'static str> {
        self.pending_toast.take()
    }

    /// 每帧推进：账号状态、申请结果、轮询与解码结果。
    pub fn update(&mut self, core: Option<&ModCore>, providers: &ProvidersState, dt: f32) {
        self.status.load(
            core,
            "auth.status",
            "auth.status",
            json!({}),
            RequestOptions::cached(15_000),
            |value| catalog::parse_auth(value, providers.items()),
            Some(catalog::demo_auth(providers.items())),
        );
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            return;
        };

        // 申请结果。
        if !self.begin_key.is_empty() {
            if let Poll::Ready(entry) = core.poll(&self.begin_key) {
                core.invalidate(&self.begin_key);
                self.begin_key.clear();
                match entry.value.as_ref() {
                    Some(value) => {
                        self.session_id = text_of(value, "sessionId");
                        let url = text_of(value, "qrDataUrl");
                        self.qr_url = url.clone();
                        self.payload = qr::parse_data_url(&url);
                        self.state = if self.session_id.is_empty() {
                            QrState::Failed(i18n::t("loginFailed").to_owned())
                        } else {
                            QrState::Pending
                        };
                        self.poll_timer = 0.0;
                    }
                    None => {
                        self.state = QrState::Failed(
                            entry
                                .error
                                .clone()
                                .unwrap_or_else(|| i18n::t("loginFailed").to_owned()),
                        );
                    }
                }
            }
        }

        // 图片二维码：等后台解码。
        if self.payload.is_none() && self.qr_url.contains("base64") {
            if let Some(image) = qr::take_decoded() {
                qr::show_image(Some(image.clone()));
                self.payload = Some(QrPayload::Image(image));
            }
        }

        // 轮询。
        if self.session_id.is_empty()
            || !matches!(self.state, QrState::Pending | QrState::Scanned)
        {
            return;
        }
        self.poll_timer += dt;
        if self.poll_timer < POLL_INTERVAL {
            return;
        }
        self.poll_timer = 0.0;
        self.poll_seq = self.poll_seq.wrapping_add(1);
        self.poll_key = format!("cmd:qr-poll:{}", self.poll_seq);
        let Some(provider) = self.provider.clone() else {
            return;
        };
        core.request(
            &self.poll_key,
            "auth.qr.poll",
            json!({ "provider": provider, "sessionId": self.session_id }),
            RequestOptions::command(),
        );
        if let Poll::Ready(entry) = core.poll(&self.poll_key) {
            core.invalidate(&self.poll_key);
            self.poll_key.clear();
            let Some(value) = entry.value.as_ref() else {
                self.state = QrState::Failed(
                    entry
                        .error
                        .clone()
                        .unwrap_or_else(|| i18n::t("loginFailed").to_owned()),
                );
                return;
            };
            match text_of(value, "status").as_str() {
                "pending" => self.state = QrState::Pending,
                "scanned" => self.state = QrState::Scanned,
                "confirmed" => {
                    core.invalidate_prefix("auth.status");
                    self.pending_toast = Some("loginSuccess");
                    self.cancel(Some(core));
                }
                "expired" | "canceled" => {
                    self.state = QrState::Expired;
                    qr::show_image(None);
                }
                other => {
                    self.state = QrState::Failed(other.to_owned());
                }
            }
        }
    }
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// 画登录页。
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut LoginState,
    providers: &ProvidersState,
    commands: &mut Commands,
    nav: &mut Nav,
) {
    let tokens = *ctx.tokens;
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let button = tokens.control.h;
    let back = Rect::new(rect.x, rect.y, button, button);
    if controls::icon_button(
        ctx,
        ID_BACK,
        back,
        Icon::ArrowLeft,
        controls::ButtonKind::Ghost,
        false,
    ) {
        if state.provider.is_some() {
            state.cancel(core);
        } else {
            nav.back = true;
        }
    }
    let title_rect = Rect::new(
        back.right() + tokens.space.s2,
        rect.y,
        (rect.right() - back.right() - tokens.space.s2).max(0.0),
        button,
    );
    pages::section_title(ctx, title_rect, i18n::t("settingsAccount"), "");

    let body = Rect::new(
        rect.x,
        back.bottom() + tokens.space.s3,
        rect.w,
        (rect.bottom() - back.bottom() - tokens.space.s3).max(0.0),
    );
    if body.h <= 0.0 {
        return;
    }

    if state.provider.is_some() {
        draw_qr(ctx, body, core, state, commands);
        return;
    }

    let Some(items) = state.status.value() else {
        pages::state_message(
            ctx,
            body,
            state.status.loading(),
            state.status.error(),
            i18n::t("noProviders"),
            Some(i18n::t("noProvidersHint")),
        );
        return;
    };
    let rows: Vec<&AuthItem> = items
        .iter()
        .filter(|item| {
            providers
                .items()
                .iter()
                .find(|provider| provider.id == item.provider)
                .map(|provider| provider.login)
                .unwrap_or(true)
        })
        .collect();
    if rows.is_empty() {
        pages::message(ctx, body, i18n::t("loginUnsupported"), None);
        return;
    }
    let row_h = tokens.control.h;
    let count = rows.len();
    let mut pending_action: Option<(String, bool)> = None;
    let mut scroll_state = std::mem::take(&mut state.scroll);
    scroll::scroll_view(
        ctx,
        ID_LIST,
        body,
        &mut scroll_state,
        count,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(count) {
                let row = frame.row(index, row_h);
                let item = rows[index];
                let hit = ctx.interact(ID_LIST.child(index as u64), row);
                if hit.hovered {
                    ctx.fill(row, tokens.radius.md, tokens.hover);
                }
                let size = tokens.font.lg;
                ctx.icon(
                    Icon::User,
                    Rect::new(
                        row.x + tokens.space.s3,
                        row.y + (row.h - size) * 0.5,
                        size,
                        size,
                    ),
                    if item.logged_in {
                        tokens.accent
                    } else {
                        tokens.text_secondary
                    },
                );
                let status = if item.logged_in {
                    if item.nickname.is_empty() {
                        i18n::t("loggedIn").to_owned()
                    } else {
                        item.nickname.clone()
                    }
                } else {
                    i18n::t("loggedOut").to_owned()
                };
                let label = item.label.clone();
                let action = if item.logged_in {
                    i18n::t("logout")
                } else {
                    i18n::t("login")
                };
                let action_w = ctx.text.measure(action, tokens.font.sm).width + tokens.space.s4;
                let action_rect = Rect::new(
                    row.right() - action_w - tokens.space.s2,
                    row.y + (row.h - tokens.control.h_sm) * 0.5,
                    action_w,
                    tokens.control.h_sm,
                );
                let clicked = controls::button(
                    ctx,
                    ID_LIST.child(1_000 + index as u64),
                    action_rect,
                    action,
                    if item.logged_in {
                        controls::ButtonKind::Secondary
                    } else {
                        controls::ButtonKind::Primary
                    },
                );
                let text_rect = Rect::new(
                    row.x + tokens.space.s3 + size + tokens.space.s2,
                    row.y,
                    (action_rect.x - tokens.space.s3 - row.x - size - tokens.space.s3).max(0.0),
                    row.h,
                );
                let name_w = ctx.text.measure(&label, tokens.font.md).width;
                ctx.text_left(
                    &label,
                    text_rect,
                    tokens.font.md,
                    tokens.text,
                    Some(text_rect.w),
                );
                let mut offset = name_w + tokens.space.s2;
                if item.vip {
                    let badge = i18n::t("vipBadge");
                    let badge_w = ctx.text.measure(badge, tokens.font.xs).width;
                    let badge_rect = Rect::new(
                        text_rect.x + offset,
                        row.y,
                        badge_w,
                        row.h,
                    );
                    ctx.text_left(badge, badge_rect, tokens.font.xs, tokens.accent, None);
                    offset += badge_w + tokens.space.s2;
                }
                let status_rect = Rect::new(
                    text_rect.x + offset,
                    row.y,
                    (text_rect.right() - text_rect.x - offset).max(0.0),
                    row.h,
                );
                ctx.text_left(
                    &status,
                    status_rect,
                    tokens.font.sm,
                    if item.logged_in {
                        tokens.success
                    } else {
                        tokens.text_disabled
                    },
                    Some(status_rect.w),
                );
                if clicked {
                    pending_action = Some((item.provider.clone(), item.logged_in));
                }
            }
        },
    );
    state.scroll = scroll_state;
    if let Some((provider, logged_in)) = pending_action {
        if logged_in {
            commands.issue(
                core,
                "auth.logout",
                json!({ "provider": provider }),
                "logoutSuccess",
                "auth.status",
            );
        } else {
            state.begin(core, &provider);
        }
    }
}

/// 二维码会话：二维码 + 状态 + 取消 / 刷新。
fn draw_qr(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut LoginState,
    commands: &mut Commands,
) {
    let tokens = *ctx.tokens;
    let size = (rect.h - tokens.control.h * 2.0 - tokens.space.s4).clamp(120.0, 260.0);
    let qr = Rect::new(
        rect.x + (rect.w - size) * 0.5,
        rect.y + tokens.space.s2,
        size,
        size,
    );
    let drawn = qr::draw(ctx, qr, state.payload.as_ref());
    if !drawn {
        ctx.fill(qr, tokens.radius.md, tokens.surface_2);
        ctx.icon(
            Icon::QrCode,
            qr.inset(size * 0.35),
            tokens.text_disabled,
        );
    }

    let status = match &state.state {
        QrState::Loading => i18n::t("loading").to_owned(),
        QrState::Pending => i18n::t("scanQr").to_owned(),
        QrState::Scanned => i18n::t("qrScanned").to_owned(),
        QrState::Expired => i18n::t("qrExpired").to_owned(),
        QrState::Failed(error) => error.clone(),
    };
    let status_rect = Rect::new(rect.x, qr.bottom() + tokens.space.s3, rect.w, tokens.control.h);
    ctx.text_centered(
        &status,
        status_rect,
        tokens.font.md,
        match state.state {
            QrState::Failed(_) => tokens.danger,
            QrState::Scanned => tokens.success,
            _ => tokens.text_secondary,
        },
    );

    let cancel_label = i18n::t("cancel");
    let refresh_label = i18n::t("refreshQr");
    let cancel_w = ctx.text.measure(cancel_label, tokens.font.sm).width + tokens.space.s5;
    let refresh_w = ctx.text.measure(refresh_label, tokens.font.sm).width + tokens.space.s5;
    let total = cancel_w + refresh_w + tokens.space.s3;
    let y = status_rect.bottom() + tokens.space.s2;
    let cancel = Rect::new(rect.x + (rect.w - total) * 0.5, y, cancel_w, tokens.control.h_sm);
    let refresh = Rect::new(cancel.right() + tokens.space.s3, y, refresh_w, tokens.control.h_sm);
    if controls::button(
        ctx,
        ID_CANCEL,
        cancel,
        cancel_label,
        controls::ButtonKind::Ghost,
    ) {
        state.cancel(core);
        return;
    }
    if controls::button(
        ctx,
        ID_REFRESH,
        refresh,
        refresh_label,
        controls::ButtonKind::Primary,
    ) {
        if let Some(provider) = state.provider.clone() {
            state.begin(core, &provider);
        }
    }
    let _ = commands;
    let _ = ID_QR;
}
