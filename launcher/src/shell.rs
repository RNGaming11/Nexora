//! Shared parts of Nexora's app shell: vertical navigation, sidebar rows, selected states,
//! account controls and consistent rounded action buttons.
use crate::plate::alpha;
use crate::theme::{self, night, Step, Theme};
use crate::{hover_fade, keyboard, track_hover};
use gpui::{div, prelude::*, px, rgb, Div, FontWeight, Hsla, SharedString, Stateful};

/// A night colour as GPUI's.
pub fn c(color: u32) -> Hsla {
    rgb(color).into()
}

/// Text in one of the night's type steps (`night::TYPE`), at its own weight.
pub fn text(step: Step, color: Hsla) -> Div {
    div()
        .font_family(if step.px >= night::DISPLAY.px {
            theme::DISPLAY_FONT
        } else {
            theme::FONT
        })
        .font_weight(FontWeight(step.weight as f32))
        .text_size(px(step.px))
        .line_height(px(step.line_px()))
        .text_color(color)
}

/// The sidebar's solid surface with a subtle divider on its right edge.
pub fn sidebar_plate(t: &Theme) -> Div {
    let n = t.night;
    div()
        .bg(c(n.side))
        .border_r_1()
        .border_color(alpha(n.stroke, n.stroke_alpha))
}

/// The rounded surface behind a selected row or tab.
fn selected(_steps: usize, t: &Theme) -> Div {
    let n = t.night;
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(px(11.))
        .bg(alpha(n.card_hi, n.card_hi_alpha))
        .border_1()
        .border_color(alpha(n.stroke, n.stroke_alpha * 1.5))
}

/// The same rounded shape, fading in while the pointer is over `id`.
fn hovered(id: &SharedString, _steps: usize, t: &Theme) -> gpui::AnyElement {
    let n = t.night;
    let layer = move || {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .rounded(px(11.))
            .bg(alpha(n.card_hi, n.card_hi_alpha * 0.58))
    };
    hover_fade(id, layer, |d, a| d.opacity(a))
}

/// A sidebar row (an instance or server), with its icon and two lines of status text.
pub fn row(id: impl Into<SharedString>, selected_now: bool, t: &Theme) -> Stateful<Div> {
    let id = id.into();
    let d = div()
        .id(id.clone())
        .relative()
        .flex()
        .items_center()
        .gap(px(12.))
        .h(px(54.))
        .px(px(9.))
        .rounded(px(11.))
        .cursor_pointer();
    let d = if selected_now {
        d.child(selected(2, t))
    } else {
        d.child(hovered(&id, 2, t))
    };
    keyboard(track_hover(d, id), t)
}

/// A row's two lines: the name, and its state after a small square in `state`'s colour when it
/// has one ("Ready · 26.3" in green, "Needs preparing" in amber).
pub fn row_text(name: impl Into<SharedString>, sub: String, state: Option<Hsla>, t: &Theme) -> Div {
    let n = t.night;
    div()
        .relative()
        .flex()
        .flex_col()
        .min_w_0()
        .child(
            text(night::UI, c(n.ink))
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(name.into()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .children(state.map(|s| div().flex_none().size(px(6.)).bg(s)))
                .child(text(night::CAPTION, c(n.muted)).truncate().child(sub)),
        )
}

/// A heading over a group of rows ("Instances", a group's name, "Servers"), with room for a
/// button on its right.
pub fn heading(label: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(36.))
        .px(px(10.))
        .mt(px(12.))
        .child(
            text(night::CAPTION, c(t.night.muted))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label.into()),
        )
}

/// A compact tab used within a page.
pub fn tab(id: impl Into<SharedString>, label: &str, active: bool, t: &Theme) -> Stateful<Div> {
    let id = id.into();
    let n = t.night;
    let d = div()
        .id(id.clone())
        .relative()
        .flex()
        .items_center()
        .h(px(36.))
        .px(px(14.))
        .rounded(px(9.))
        .cursor_pointer();
    let d = if active {
        d.child(selected(1, t))
    } else {
        d.child(hovered(&id, 1, t))
    };
    keyboard(
        track_hover(
            d.child(
                text(night::UI, c(if active { n.ink } else { n.ink_soft }))
                    .relative()
                    .child(label.to_string()),
            ),
            id,
        ),
        t,
    )
}

/// A full-width item in the launcher's vertical navigation.
pub fn nav_item(
    id: impl Into<SharedString>,
    label: &str,
    icon: &'static str,
    active: bool,
    t: &Theme,
) -> Stateful<Div> {
    let id = id.into();
    let n = t.night;
    let base = div()
        .id(id.clone())
        .relative()
        .flex()
        .items_center()
        .gap(px(12.))
        .h(px(42.))
        .px(px(12.))
        .rounded(px(11.))
        .cursor_pointer()
        .child(crate::blocks::icon(
            icon,
            17.,
            c(if active { n.accent_hi } else { n.muted }),
        ))
        .child(
            text(night::UI, c(if active { n.ink } else { n.ink_soft }))
                .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                .child(label.to_string()),
        );
    let base = if active {
        base.bg(alpha(n.card_hi, n.card_hi_alpha))
            .border_1()
            .border_color(alpha(n.stroke, n.stroke_alpha))
    } else {
        base.hover(|style| style.bg(alpha(n.card_hi, n.card_hi_alpha * 0.62)))
    };
    keyboard(track_hover(base, id), t)
}

/// A compact rounded icon button.
pub fn icon_button(
    id: impl Into<SharedString>,
    icon: &'static str,
    size: f32,
    active: bool,
    t: &Theme,
) -> Stateful<Div> {
    let id = id.into();
    let n = t.night;
    let d = div()
        .id(id.clone())
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(10.))
        .cursor_pointer();
    let d = if active {
        d.child(selected(1, t))
    } else {
        d.child(hovered(&id, 1, t))
    };
    keyboard(
        track_hover(
            d.child(div().relative().child(crate::blocks::icon(
                icon,
                (size * 0.5).round(),
                c(if active { n.ink } else { n.ink_soft }),
            ))),
            id,
        ),
        t,
    )
}

/// The account chip's rounded surface, for the avatar and two lines of account details.
pub fn chip(id: impl Into<SharedString>, t: &Theme) -> Stateful<Div> {
    let id = id.into();
    let n = t.night;
    let d = div()
        .id(id.clone())
        .relative()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(10.))
        .h(px(42.))
        .pl(px(8.))
        .pr(px(14.))
        .rounded(px(12.))
        .bg(alpha(n.card, n.card_alpha))
        .border_1()
        .border_color(alpha(n.stroke, n.stroke_alpha))
        .cursor_pointer()
        .child(hovered(&id, 1, t));
    keyboard(track_hover(d, id), t)
}

/// What a night button is: the one main action (accent, cut in one step), a raised one
/// (`card_hi`), or only its label until the pointer is over it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Main,
    Raised,
    Quiet,
}

/// A night button, its label in the UI step: [`Action::Main`] is [`night::PLAY`] tall, the others
/// [`theme::CONTROL`] and round at [`night::RADIUS_CONTROL`]. Icons and the label go in as
/// children.
pub fn action(id: impl Into<SharedString>, kind: Action, t: &Theme) -> Stateful<Div> {
    let id = id.into();
    let n = t.night;
    let d = div()
        .id(id.clone())
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .px(px(16.))
        .font_family(theme::FONT)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(night::UI.px))
        .cursor_pointer();
    let fill = |d: Div| d.absolute().top_0().left_0().size_full();
    let round = move || fill(div()).rounded(px(night::RADIUS_CONTROL));
    let d = match kind {
        Action::Main => d
            .h(px(night::PLAY))
            .px(px(24.))
            .rounded(px(13.))
            .text_size(px(night::TITLE.px))
            .font_weight(FontWeight::BOLD)
            .text_color(c(n.on_accent))
            .bg(alpha(n.accent, 1.))
            .child(hover_fade(&id, round, move |d, a| {
                d.bg(alpha(n.on_accent, 0.12 * a))
            })),
        Action::Raised => d
            .h(px(theme::CONTROL))
            .rounded(px(10.))
            .bg(alpha(n.card_hi, n.card_hi_alpha))
            .border_1()
            .border_color(alpha(n.stroke, n.stroke_alpha))
            .text_color(c(n.ink))
            .child(hover_fade(&id, round, move |d, a| {
                d.bg(alpha(n.ink, 0.06 * a))
            })),
        Action::Quiet => d
            .h(px(theme::CONTROL))
            .rounded(px(10.))
            .text_color(c(n.ink_soft))
            .child(hover_fade(&id, round, move |d, a| {
                d.bg(alpha(n.card_hi, n.card_hi_alpha * 0.6 * a))
            })),
    };
    keyboard(track_hover(d, id), t).active(|s| s.opacity(theme::PRESSED))
}

/// A label for an [`action`], over its hover layer.
pub fn label(text_: impl Into<SharedString>) -> Div {
    div().relative().child(text_.into())
}
