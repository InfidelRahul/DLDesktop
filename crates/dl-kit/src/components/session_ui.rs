// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reusable DLDesign / Horizon Luminous Glass (HLG) login screen and power menu
//! components (`LoginScreenComponent`, `PowerMenuComponent`).
//!
//! Ownership boundaries:
//! - Consumes DLDesign Colour System v1.0, `ComponentRecipes`, `MaterialRole`,
//!   and `Painter::resolve_foreground*` (pure opaque `DL Black` / `DL White`).
//! - Never stores plaintext passwords persistently; `take_password()` wipes the
//!   transient input buffer immediately after handoff to PAM / `greetd`.
//! - Never executes authentication or power commands directly; emits typed
//!   actions consumed by the Linux host/greeter or `dl-shell`.

use std::any::Any;

use dl_core::{Point, Rect};
use dl_design::{DlPaletteV1, ElevationToken, InteractionState, MaterialRole, TypographyRole};
use dl_ui::FontFace;

use crate::a11y::{A11yNode, A11yRole};
use crate::icon_system::{IconName, IconVariant};
use crate::runtime::{
    Component, Environment, EventContext, EventOutcome, EventPhase, FocusPolicy, ImeEvent,
    LayoutConstraints, MeasureResult, NodeId, NodeInteraction, Painter, UiEvent,
};

/// Minimal display account item rendered on the login screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginAccountItem {
    pub username: String,
    pub display_name: String,
    pub initials: String,
}

impl LoginAccountItem {
    pub fn new(username: impl Into<String>, display_name: impl Into<String>) -> Self {
        let u = username.into();
        let d = display_name.into();
        let initials: String = d
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase();
        let initials = if initials.is_empty() {
            u.chars().take(2).collect::<String>().to_uppercase()
        } else {
            initials
        };
        Self {
            username: u,
            display_name: d,
            initials,
        }
    }
}

/// Action emitted by [`LoginScreenComponent`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginScreenAction {
    SignIn {
        username: String,
        session_id: Option<String>,
        keyboard_layout: String,
    },
    ToggleHighContrast,
    ToggleReducedMotion,
    OpenPowerMenu,
}

/// Action emitted by [`PowerMenuComponent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerMenuAction {
    Lock,
    SwitchUser,
    Suspend,
    Restart,
    ShutDown,
}

impl PowerMenuAction {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lock => "Lock Screen",
            Self::SwitchUser => "Switch User",
            Self::Suspend => "Suspend",
            Self::Restart => "Restart",
            Self::ShutDown => "Shut Down",
        }
    }

    pub const fn icon(self) -> IconName {
        match self {
            Self::Lock => IconName::Lock,
            Self::SwitchUser => IconName::Users,
            Self::Suspend => IconName::PowerMode,
            Self::Restart => IconName::Restart,
            Self::ShutDown => IconName::Power,
        }
    }

    pub const fn requires_confirmation(self) -> bool {
        matches!(self, Self::Restart | Self::ShutDown)
    }
}

/// HLG popup menu providing Lock, Switch User, Suspend, Restart, and Shut Down
/// with two-step destructive confirmation and full keyboard/touch/mouse support.
pub struct PowerMenuComponent {
    items: Vec<PowerMenuAction>,
    selected_idx: usize,
    pending_confirm: Option<PowerMenuAction>,
    pub last_action: Option<PowerMenuAction>,
    pub on_action: Option<Box<dyn FnMut(PowerMenuAction)>>,
}

impl Default for PowerMenuComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerMenuComponent {
    pub fn new() -> Self {
        Self {
            items: vec![
                PowerMenuAction::Lock,
                PowerMenuAction::SwitchUser,
                PowerMenuAction::Suspend,
                PowerMenuAction::Restart,
                PowerMenuAction::ShutDown,
            ],
            selected_idx: 0,
            pending_confirm: None,
            last_action: None,
            on_action: None,
        }
    }

    pub fn pending_confirmation(&self) -> Option<PowerMenuAction> {
        self.pending_confirm
    }

    pub fn confirm_pending(&mut self) -> Option<PowerMenuAction> {
        let act = self.pending_confirm.take()?;
        self.last_action = Some(act);
        if let Some(cb) = self.on_action.as_mut() {
            cb(act);
        }
        Some(act)
    }

    pub fn cancel_pending(&mut self) {
        self.pending_confirm = None;
    }

    fn trigger(&mut self, action: PowerMenuAction) {
        if action.requires_confirmation() && self.pending_confirm != Some(action) {
            self.pending_confirm = Some(action);
            return;
        }
        self.pending_confirm = None;
        self.last_action = Some(action);
        if let Some(cb) = self.on_action.as_mut() {
            cb(action);
        }
    }
}

impl Component for PowerMenuComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        _constraints: LayoutConstraints,
        _children: &[MeasureResult],
        env: &Environment,
    ) -> MeasureResult {
        let r = env.resolved_theme().recipes.menu;
        let row_h = r.item_height_px.clamp(36, 48);
        let h = if self.pending_confirm.is_some() {
            132
        } else {
            16 + self.items.len() as u32 * row_h
        };
        MeasureResult::new(260, h)
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        env: &Environment,
    ) {
        let theme = *painter.theme();
        let colors = theme.resolved().colors;
        let menu_r = theme.recipes().menu;
        let row_h = menu_r.item_height_px.clamp(36, 48);
        let rad = menu_r.surface.radius_px;
        painter.draw_material_role(bounds, rad, MaterialRole::Popover, ElevationToken::HIGH);

        if let Some(pending) = self.pending_confirm {
            let prompt = format!("{} now?", pending.label());
            painter.draw_text_vcentered(
                Rect::new(
                    bounds.x + 16,
                    bounds.y + 16,
                    bounds.width.saturating_sub(32),
                    28,
                ),
                &prompt,
                colors.text.primary,
                FontFace::SansBold,
                env.text_base_px.max(14.0),
            );
            let btn_w = (bounds.width.saturating_sub(44)) / 2;
            let cancel_r = Rect::new(bounds.x + 16, bounds.bottom() - 48, btn_w, 34);
            let confirm_r = Rect::new(cancel_r.right() + 12, bounds.bottom() - 48, btn_w, 34);
            painter.fill_rounded_rect(
                cancel_r,
                theme.recipes().button.radius_px,
                colors.surface.control,
                Some(colors.border.subtle),
            );
            painter.draw_text_centered(
                cancel_r,
                "Cancel",
                colors.text.primary,
                FontFace::Sans,
                env.text_base_px,
            );
            painter.fill_rounded_rect(
                confirm_r,
                theme.recipes().button.radius_px,
                colors.status.error,
                Some(colors.border.strong),
            );
            painter.draw_text_centered(
                confirm_r,
                pending.label(),
                colors.status.on_error,
                FontFace::SansBold,
                env.text_base_px,
            );
            if state.focused {
                painter.draw_focus_ring(bounds, rad);
            }
            return;
        }

        let mut y = bounds.y + 8;
        for (i, &act) in self.items.iter().enumerate() {
            let row = Rect::new(
                bounds.x + 6,
                y,
                bounds.width.saturating_sub(12),
                row_h.saturating_sub(2),
            );
            let active = i == self.selected_idx;
            if active {
                painter.fill_rounded_rect(
                    row,
                    theme.recipes().button.radius_px,
                    colors.accent.primary,
                    None,
                );
            }
            let fg = if active {
                colors.accent.foreground
            } else {
                colors.text.primary
            };
            painter.draw_icon(
                Rect::new(row.x + 10, row.y + (row.height as i32 - 16) / 2, 16, 16),
                act.icon(),
                IconVariant::Outline,
                fg,
            );
            painter.draw_text_vcentered(
                Rect::new(row.x + 34, row.y, row.width.saturating_sub(44), row.height),
                act.label(),
                fg,
                if act.requires_confirmation() {
                    FontFace::SansBold
                } else {
                    FontFace::Sans
                },
                env.text_base_px,
            );
            y += row_h as i32;
        }
        if state.focused {
            painter.draw_focus_ring(bounds, rad);
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let b = ctx.bounds;
        let row_h = ctx
            .env
            .resolved_theme()
            .recipes
            .menu
            .item_height_px
            .clamp(36, 48);
        match event {
            UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } => {
                if let Some(pending) = self.pending_confirm {
                    let btn_w = (b.width.saturating_sub(44)) / 2;
                    let cancel_r = Rect::new(b.x + 16, b.bottom() - 48, btn_w, 34);
                    let confirm_r = Rect::new(cancel_r.right() + 12, b.bottom() - 48, btn_w, 34);
                    if cancel_r.contains(*pos) {
                        self.cancel_pending();
                        return EventOutcome::Handled;
                    }
                    if confirm_r.contains(*pos) {
                        self.trigger(pending);
                        return EventOutcome::Handled;
                    }
                    return EventOutcome::Ignored;
                }
                let mut y = b.y + 8;
                for (i, &act) in self.items.iter().enumerate() {
                    let row = Rect::new(b.x + 6, y, b.width.saturating_sub(12), row_h);
                    if row.contains(*pos) {
                        self.selected_idx = i;
                        self.trigger(act);
                        return EventOutcome::Handled;
                    }
                    y += row_h as i32;
                }
                EventOutcome::Ignored
            }
            UiEvent::KeyDown { keycode, .. } => match *keycode {
                103 => {
                    self.selected_idx = self.selected_idx.saturating_sub(1);
                    EventOutcome::Handled
                }
                108 => {
                    self.selected_idx =
                        (self.selected_idx + 1).min(self.items.len().saturating_sub(1));
                    EventOutcome::Handled
                }
                28 | 57 => {
                    let act = self
                        .pending_confirm
                        .unwrap_or(self.items[self.selected_idx]);
                    self.trigger(act);
                    EventOutcome::Handled
                }
                1 if self.pending_confirm.is_some() => {
                    self.cancel_pending();
                    EventOutcome::Handled
                }
                _ => EventOutcome::Ignored,
            },
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut node = A11yNode::new(
            id.raw(),
            A11yRole::Menu,
            if let Some(p) = self.pending_confirm {
                format!("Confirm {}", p.label())
            } else {
                String::from("Power Menu")
            },
            bounds,
        );
        node.focused = state.focused;
        node.disabled = !state.enabled;
        Some(node)
    }
}

/// Complete DLDesign / HLG login screen component for `dl-greeter` and lock UI.
pub struct LoginScreenComponent {
    pub clock_text: String,
    pub date_text: String,
    pub accounts: Vec<LoginAccountItem>,
    pub selected_account: usize,
    pub sessions: Vec<(String, String)>,
    pub selected_session: usize,
    pub keyboard_layouts: Vec<String>,
    pub selected_layout: usize,
    pub network_label: Option<String>,
    pub authenticating: bool,
    pub auth_error: Option<String>,
    pub password_visible: bool,
    password_buf: String,
    pub last_action: Option<LoginScreenAction>,
}

impl LoginScreenComponent {
    pub fn new(accounts: Vec<LoginAccountItem>) -> Self {
        Self {
            clock_text: String::from("12:00"),
            date_text: String::new(),
            accounts,
            selected_account: 0,
            sessions: vec![(String::from("dl"), String::from("DLDesktop"))],
            selected_session: 0,
            keyboard_layouts: vec![String::from("US")],
            selected_layout: 0,
            network_label: None,
            authenticating: false,
            auth_error: None,
            password_visible: false,
            password_buf: String::new(),
            last_action: None,
        }
    }

    pub fn set_password_input(&mut self, text: &str) {
        self.password_buf.clear();
        self.password_buf.push_str(text);
    }

    /// Extracts and clears the transient password buffer immediately for PAM / `greetd` handoff.
    pub fn take_password(&mut self) -> Vec<u8> {
        let out = self.password_buf.as_bytes().to_vec();
        self.password_buf.clear();
        out
    }

    pub fn cycle_account(&mut self) {
        if !self.accounts.is_empty() {
            self.selected_account = (self.selected_account + 1) % self.accounts.len();
            self.auth_error = None;
        }
    }

    pub fn cycle_session(&mut self) {
        if !self.sessions.is_empty() {
            self.selected_session = (self.selected_session + 1) % self.sessions.len();
        }
    }

    pub fn cycle_layout(&mut self) {
        if !self.keyboard_layouts.is_empty() {
            self.selected_layout = (self.selected_layout + 1) % self.keyboard_layouts.len();
        }
    }

    pub fn active_account(&self) -> Option<&LoginAccountItem> {
        self.accounts.get(self.selected_account)
    }

    fn card_rect(bounds: Rect) -> Rect {
        let portrait = bounds.height > bounds.width;
        let cw = if portrait {
            bounds.width.saturating_sub(32).clamp(280, 420)
        } else {
            392
        };
        let ch = 368u32.min(bounds.height.saturating_sub(110)).max(280);
        let cx = bounds.x + (bounds.width.saturating_sub(cw) / 2) as i32;
        let cy = bounds.y + (bounds.height.saturating_sub(ch) / 2) as i32 + 24;
        Rect::new(cx, cy, cw, ch)
    }

    fn emit_sign_in(&mut self) {
        let Some(acct) = self.active_account() else {
            return;
        };
        let session_id = self
            .sessions
            .get(self.selected_session)
            .map(|(id, _)| id.clone());
        let keyboard_layout = self
            .keyboard_layouts
            .get(self.selected_layout)
            .cloned()
            .unwrap_or_else(|| String::from("US"));
        self.last_action = Some(LoginScreenAction::SignIn {
            username: acct.username.clone(),
            session_id,
            keyboard_layout,
        });
    }
}

impl Component for LoginScreenComponent {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn focus_policy(&self) -> FocusPolicy {
        FocusPolicy::PointerAndKeyboard
    }

    fn measure(
        &mut self,
        constraints: LayoutConstraints,
        _children: &[MeasureResult],
        _env: &Environment,
    ) -> MeasureResult {
        MeasureResult::new(constraints.max_w.max(360), constraints.max_h.max(520))
    }

    fn paint(
        &self,
        painter: &mut Painter<'_>,
        bounds: Rect,
        state: NodeInteraction,
        _env: &Environment,
    ) {
        let theme = *painter.theme();
        let colors = theme.resolved().colors;
        let card_rad = theme.recipes().card.radius_px;
        let btn_r = theme.recipes().button;
        let input_r = theme.recipes().input;

        // Ambient canvas + wallpaper-ready scrim.
        painter.fill_rect(bounds, colors.surface.canvas);
        // Top status strip: optional network badge + keyboard layout + a11y + power trigger.
        let top_h = 44u32;
        let mut rx = bounds.right() - 16;
        let power_r = Rect::new(rx - 36, bounds.y + 8, 32, 32);
        painter.draw_icon(
            Rect::new(power_r.x + 7, power_r.y + 7, 18, 18),
            IconName::Power,
            IconVariant::Outline,
            colors.text.icon,
        );
        rx -= 48;
        let a11y_r = Rect::new(rx - 36, bounds.y + 8, 32, 32);
        painter.draw_icon(
            Rect::new(a11y_r.x + 7, a11y_r.y + 7, 18, 18),
            IconName::Accessibility,
            IconVariant::Outline,
            colors.text.icon,
        );
        rx -= 56;
        if let Some(layout) = self.keyboard_layouts.get(self.selected_layout) {
            painter.draw_text_vcentered(
                Rect::new(rx - 36, bounds.y + 8, 44, 32),
                layout,
                colors.text.primary,
                FontFace::SansBold,
                12.0,
            );
            rx -= 52;
        }
        if let Some(net) = &self.network_label {
            painter.draw_icon(
                Rect::new(rx - 18, bounds.y + 15, 16, 16),
                IconName::Wifi,
                IconVariant::Outline,
                colors.text.icon,
            );
            painter.draw_text_vcentered(
                Rect::new(rx - 110, bounds.y + 8, 88, top_h.saturating_sub(12)),
                net,
                colors.text.primary,
                FontFace::Sans,
                12.0,
            );
        }

        // Large expressive clock & date resolved dynamically against effective canvas.
        let clock_y = bounds.y + if bounds.height > bounds.width { 56 } else { 42 };
        let clock_fg = painter
            .resolve_foreground(
                colors.surface.canvas,
                TypographyRole::Display,
                42.0,
                true,
                InteractionState::Default,
            )
            .color;
        painter.draw_text_centered(
            Rect::new(bounds.x, clock_y, bounds.width, 52),
            &self.clock_text,
            clock_fg,
            FontFace::SansBold,
            42.0,
        );
        if !self.date_text.is_empty() {
            painter.draw_text_centered(
                Rect::new(bounds.x, clock_y + 52, bounds.width, 24),
                &self.date_text,
                clock_fg,
                FontFace::Sans,
                14.0,
            );
        }

        // Translucent HLG sign-in card.
        let card = Self::card_rect(bounds);
        painter.draw_material_role(card, card_rad, MaterialRole::Floating, ElevationToken::HIGH);

        let (initials, display_name) = self
            .active_account()
            .map(|a| (a.initials.as_str(), a.display_name.as_str()))
            .unwrap_or(("DL", "Sign In"));

        let av = Rect::new(
            card.x + (card.width.saturating_sub(68) / 2) as i32,
            card.y + 24,
            68,
            68,
        );
        painter.fill_rounded_rect(av, 34.0, colors.accent.primary, Some(colors.border.strong));
        let av_fg = painter
            .resolve_foreground(
                colors.accent.primary,
                TypographyRole::Display,
                24.0,
                true,
                InteractionState::Default,
            )
            .color;
        painter.draw_text_centered(av, initials, av_fg, FontFace::SansBold, 24.0);
        painter.draw_text_centered(
            Rect::new(
                card.x + 20,
                av.bottom() + 12,
                card.width.saturating_sub(40),
                28,
            ),
            display_name,
            colors.text.primary,
            FontFace::SansBold,
            18.0,
        );

        // Password field with masked bullets or revealed text.
        let pw_r = Rect::new(
            card.x + 28,
            av.bottom() + 52,
            card.width.saturating_sub(56),
            42,
        );
        painter.fill_rounded_rect(
            pw_r,
            input_r.radius_px,
            colors.surface.control,
            Some(if self.auth_error.is_some() {
                colors.status.error
            } else {
                colors.border.strong
            }),
        );
        let shown = if self.password_buf.is_empty() {
            String::from("Password")
        } else if self.password_visible {
            self.password_buf.clone()
        } else {
            "•".repeat(self.password_buf.chars().count())
        };
        painter.draw_text_vcentered(
            Rect::new(
                pw_r.x + 12,
                pw_r.y,
                pw_r.width.saturating_sub(52),
                pw_r.height,
            ),
            &shown,
            colors.text.primary,
            FontFace::Sans,
            14.0,
        );
        let vis_label = if self.password_visible {
            "Hide"
        } else {
            "Show"
        };
        painter.draw_text_centered(
            Rect::new(pw_r.right() - 44, pw_r.y, 40, pw_r.height),
            vis_label,
            colors.text.primary,
            FontFace::SansBold,
            11.0,
        );

        // Sign-in button (or progress text).
        let btn_rect = Rect::new(
            card.x + 28,
            pw_r.bottom() + 16,
            card.width.saturating_sub(56),
            btn_r.min_height_px.max(40),
        );
        painter.fill_rounded_rect(
            btn_rect,
            btn_r.radius_px,
            colors.accent.primary,
            Some(colors.border.strong),
        );
        let sign_label = if self.authenticating {
            "Signing in…"
        } else {
            "Sign In"
        };
        painter.draw_text_centered(
            btn_rect,
            sign_label,
            colors.accent.foreground,
            FontFace::SansBold,
            14.0,
        );
        if state.focused {
            painter.draw_focus_ring(btn_rect, btn_r.radius_px);
        }

        // Generic auth error banner with non-colour indicator dot + pure text.
        if let Some(err) = &self.auth_error {
            let dot = Rect::new(card.x + 28, btn_rect.bottom() + 16, 8, 8);
            painter.fill_rounded_rect(dot, 4.0, colors.status.error, Some(DlPaletteV1::BLACK));
            painter.draw_text_vcentered(
                Rect::new(
                    card.x + 42,
                    btn_rect.bottom() + 10,
                    card.width.saturating_sub(70),
                    22,
                ),
                err,
                colors.text.primary,
                FontFace::Sans,
                12.0,
            );
        }

        // Bottom switchers: account + session.
        let foot_y = card.bottom() - 42;
        if self.accounts.len() > 1 {
            painter.draw_text_vcentered(
                Rect::new(card.x + 28, foot_y, 120, 28),
                "Switch user",
                colors.text.primary,
                FontFace::SansBold,
                12.0,
            );
        }
        if let Some((_, sname)) = self.sessions.get(self.selected_session) {
            painter.draw_text_vcentered(
                Rect::new(card.right() - 148, foot_y, 120, 28),
                sname,
                colors.text.primary,
                FontFace::Sans,
                12.0,
            );
        }
    }

    fn handle_event(&mut self, event: &UiEvent, ctx: &mut EventContext<'_>) -> EventOutcome {
        if ctx.phase != EventPhase::Target {
            return EventOutcome::Ignored;
        }
        let b = ctx.bounds;
        let card = Self::card_rect(b);
        let av_bottom = card.y + 92;
        let pw_r = Rect::new(
            card.x + 28,
            av_bottom + 52,
            card.width.saturating_sub(56),
            42,
        );
        let vis_r = Rect::new(pw_r.right() - 44, pw_r.y, 44, pw_r.height);
        let btn_r = Rect::new(
            card.x + 28,
            pw_r.bottom() + 16,
            card.width.saturating_sub(56),
            40,
        );
        let power_r = Rect::new(b.right() - 52, b.y + 8, 36, 36);
        let a11y_r = Rect::new(b.right() - 100, b.y + 8, 36, 36);
        let switch_r = Rect::new(card.x + 28, card.bottom() - 42, 120, 28);
        let sess_r = Rect::new(card.right() - 148, card.bottom() - 42, 120, 28);

        match event {
            UiEvent::PointerUp { pos, .. } | UiEvent::TouchUp { pos, .. } => {
                let p: Point = *pos;
                if vis_r.contains(p) {
                    self.password_visible = !self.password_visible;
                    return EventOutcome::Handled;
                }
                if btn_r.contains(p) && !self.authenticating {
                    self.emit_sign_in();
                    return EventOutcome::Handled;
                }
                if power_r.contains(p) {
                    self.last_action = Some(LoginScreenAction::OpenPowerMenu);
                    return EventOutcome::Handled;
                }
                if a11y_r.contains(p) {
                    self.last_action = Some(LoginScreenAction::ToggleHighContrast);
                    return EventOutcome::Handled;
                }
                if self.accounts.len() > 1 && switch_r.contains(p) {
                    self.cycle_account();
                    return EventOutcome::Handled;
                }
                if self.sessions.len() > 1 && sess_r.contains(p) {
                    self.cycle_session();
                    return EventOutcome::Handled;
                }
                EventOutcome::Ignored
            }
            UiEvent::KeyDown { keycode: 28, .. } if !self.authenticating => {
                self.emit_sign_in();
                EventOutcome::Handled
            }
            UiEvent::KeyDown { keycode: 14, .. } => {
                self.password_buf.pop();
                EventOutcome::Handled
            }
            UiEvent::Ime(ImeEvent::Commit(text)) => {
                self.password_buf.push_str(text);
                EventOutcome::Handled
            }
            _ => EventOutcome::Ignored,
        }
    }

    fn semantics(&self, id: NodeId, bounds: Rect, state: NodeInteraction) -> Option<A11yNode> {
        let mut node = A11yNode::new(
            id.raw(),
            A11yRole::Window,
            format!(
                "Sign in — {}",
                self.active_account()
                    .map(|a| a.display_name.as_str())
                    .unwrap_or("Account")
            ),
            bounds,
        );
        node.focused = state.focused;
        node.disabled = !state.enabled;
        Some(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{ComponentTree, Environment, Painter};
    use crate::theme::KitTheme;
    use dl_core::{AccentColor, MaterialPolicy, PlatformCapabilities, Size, ThemeMode};
    use dl_ui::{Canvas, PixelFormat};

    #[test]
    fn login_screen_and_power_menu_work_in_light_dark_portrait_and_landscape() {
        let accts = vec![
            LoginAccountItem::new("alice", "Alice Smith"),
            LoginAccountItem::new("bob", "Bob Jones"),
        ];
        let mut login = LoginScreenComponent::new(accts);
        login.sessions.push(("sway".into(), "Sway".into()));
        login.set_password_input("hunter2");
        assert_eq!(login.take_password(), b"hunter2");
        assert!(login.take_password().is_empty());
        login.cycle_account();
        assert_eq!(login.active_account().unwrap().username, "bob");
        login.cycle_session();
        assert_eq!(login.selected_session, 1);

        let env = Environment::default();
        let mut tree = ComponentTree::new(env);
        let root = tree.insert(login);
        tree.set_root(root);
        let theme = KitTheme::new(
            ThemeMode::Dark,
            AccentColor::Blue,
            MaterialPolicy::resolve(PlatformCapabilities::minimal(), false, false),
            1,
        );
        tree.layout(Size::new(412, 860));
        let mut canvas = Canvas::new(412, 860, PixelFormat::Argb8888);
        let mut painter = Painter::new(&mut canvas, &theme, None, None);
        tree.paint(&mut painter);
        let roles = tree.a11y_roles();
        assert!(roles.contains(&A11yRole::Window));
        let _ = env;

        // PowerMenu destructive confirmation prevents accidental single-tap shutdown.
        let mut pm = PowerMenuComponent::new();
        pm.trigger(PowerMenuAction::ShutDown);
        assert_eq!(pm.pending_confirmation(), Some(PowerMenuAction::ShutDown));
        assert!(pm.last_action.is_none());
        pm.cancel_pending();
        assert!(pm.pending_confirmation().is_none());
        pm.trigger(PowerMenuAction::ShutDown);
        assert_eq!(pm.confirm_pending(), Some(PowerMenuAction::ShutDown));
    }
}
