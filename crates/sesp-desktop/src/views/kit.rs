//! Shared colors and small widgets. docs/design-system.html shows them.

use gpui::{ElementId, SharedString, Stateful, div, prelude::*, px, rgb};

pub(crate) const INK: u32 = 0x253247;
pub(crate) const PAGE: u32 = 0xe8edf3;
pub(crate) const PANEL: u32 = 0xffffff;
pub(crate) const HEADER: u32 = 0x243b55;
pub(crate) const HEADER_MUTED: u32 = 0xcad9eb;
pub(crate) const HEADER_BADGE: u32 = 0x425c77;
pub(crate) const HEADER_ON: u32 = 0x8fe3a8;
pub(crate) const TOOLBAR: u32 = 0xf7f9fc;
pub(crate) const LINE: u32 = 0xced8e4;
pub(crate) const ROW_LINE: u32 = 0xe7ecf1;
pub(crate) const HEAD: u32 = 0xf2f5f8;
pub(crate) const MUTED: u32 = 0x56697d;
pub(crate) const PRIMARY: u32 = 0x246499;
pub(crate) const PRIMARY_DARK: u32 = 0x1c547f;
pub(crate) const SELECTED: u32 = 0xdcecfb;
pub(crate) const HINT: u32 = 0xf1f6fb;
pub(crate) const STATUS: u32 = 0xe8eef5;
pub(crate) const WARN: u32 = 0x98510f;
pub(crate) const ATTENTION: u32 = 0xffd98a;
/// A path that cannot be right, and one that was found.
pub(crate) const WRONG: u32 = 0xb3261e;
pub(crate) const FOUND: u32 = 0x286e2c;
/// Over the app, behind a modal. The last two digits are its opacity.
pub(crate) const BACKDROP: u32 = 0x1b2a3b80;
/// Opacity of what cannot be used now.
pub(crate) const DISABLED: f32 = 0.5;

#[cfg(test)]
thread_local! {
    /// Names in the frame that is drawn now. GPUI also keeps those of earlier frames.
    pub(crate) static ON_SCREEN: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::default();
}

/// Pass on an element's name, for tests that look for it. Other builds never ask for one.
pub(crate) fn on_screen(name: String) -> String {
    #[cfg(test)]
    ON_SCREEN.with_borrow_mut(|names| names.insert(name.clone()));
    name
}

/// Something to click. Tests find it on the screen by its ID.
pub(crate) fn named(id: impl Into<ElementId>) -> Stateful<gpui::Div> {
    let id = id.into();
    let name = id.clone();
    div()
        .id(id)
        .debug_selector(move || on_screen(name.to_string()))
}

/// A bordered button. The caller adds the label and click handler.
pub(crate) fn btn(id: impl Into<ElementId>) -> Stateful<gpui::Div> {
    button_frame(id)
        .border_color(rgb(LINE))
        .bg(rgb(PANEL))
        .text_color(rgb(INK))
        .hover(|style| style.bg(rgb(HINT)))
}

/// Shared button shape. GPUI allows one hover style, so callers add it once.
fn button_frame(id: impl Into<ElementId>) -> Stateful<gpui::Div> {
    named(id)
        .flex_none()
        .max_w(px(640.))
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .cursor_pointer()
}

/// The main action of a step.
pub(crate) fn primary(id: impl Into<ElementId>) -> Stateful<gpui::Div> {
    button_frame(id)
        .border_color(rgb(PRIMARY))
        .bg(rgb(PRIMARY))
        .text_color(rgb(PANEL))
        .hover(|style| style.bg(rgb(PRIMARY_DARK)))
}

/// A horizontal group of controls that wraps when the window is narrow.
pub(crate) fn bar() -> gpui::Div {
    div().flex().flex_wrap().items_center().gap_2()
}

/// Explanatory text shown under or above a control.
pub(crate) fn note(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(MUTED))
        .child(text.into())
}

/// A strong heading inside a pane.
pub(crate) fn title(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(18.))
        .font_weight(gpui::FontWeight::BOLD)
        .child(text.into())
}

/// The shaded strip above a pane or table.
pub(crate) fn pane_head() -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap_2()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(rgb(LINE))
        .bg(rgb(HEAD))
}

/// One cell of a table header or body with a fixed width.
pub(crate) fn cell(width: f32) -> gpui::Div {
    div().w(px(width)).flex_none().overflow_hidden()
}

/// A text box with a definite width, so it cannot collapse to its padding.
pub(crate) fn field(
    name: &'static str,
    input: &gpui::Entity<gpui_component::input::InputState>,
) -> gpui::Div {
    div()
        .debug_selector(|| on_screen(name.into()))
        .w(px(520.))
        .max_w_full()
        .flex_none()
        .child(gpui_component::input::Input::new(input))
}

/// A long list with an always visible scroll bar, filling the space left over.
pub(crate) fn scrolled<H: gpui_component::scroll::ScrollbarHandle + Clone>(
    list: impl IntoElement,
    handle: &H,
) -> gpui::Div {
    use gpui_component::scroll::{Scrollbar, ScrollbarShow};
    div().flex_1().min_h_0().relative().child(list).child(
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .child(Scrollbar::vertical(handle).scrollbar_show(ScrollbarShow::Always)),
    )
}

/// The strip between two panes that is dragged to resize them.
pub(crate) fn divider(id: &'static str) -> Stateful<gpui::Div> {
    named(id)
        .flex_none()
        .bg(rgb(LINE))
        .hover(|style| style.bg(rgb(PRIMARY)))
}

/// Paths and names as they are, but nothing that hides or moves text.
pub(crate) fn visible(value: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let mut shown = String::new();
    for c in value.chars() {
        match hidden(c) {
            true => shown.extend(c.escape_default()),
            false => shown.push(c),
        }
    }
    shown
}

/// A window over the whole app for one task with its own inputs, such as copying.
/// Clicks outside do nothing, so typed text is not lost; the caller handles Escape.
pub(crate) fn modal(
    heading: impl Into<SharedString>,
    close: Stateful<gpui::Div>,
    body: gpui::Div,
    foot: gpui::Div,
) -> gpui::Div {
    modal_frame(div().w(px(860.)).h(px(640.)), heading, close, body, foot)
}

/// The same for a short question: only as high as its text.
pub(crate) fn small_modal(
    heading: impl Into<SharedString>,
    close: Stateful<gpui::Div>,
    body: gpui::Div,
    foot: gpui::Div,
) -> gpui::Div {
    modal_frame(div().w(px(560.)), heading, close, body, foot)
}

fn modal_frame(
    frame: gpui::Div,
    heading: impl Into<SharedString>,
    close: Stateful<gpui::Div>,
    body: gpui::Div,
    foot: gpui::Div,
) -> gpui::Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::rgba(BACKDROP))
        .child(
            frame
                .max_w(gpui::relative(0.94))
                .max_h(gpui::relative(0.9))
                .flex()
                .flex_col()
                .overflow_hidden()
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(LINE))
                .rounded_lg()
                .shadow_lg()
                .child(pane_head().child(title(heading)).child(close))
                .child(body)
                .child(
                    foot.flex_none()
                        .px_5()
                        .py_3()
                        .border_t_1()
                        .border_color(rgb(LINE)),
                ),
        )
}

/// The bottom of a modal: what is missing or wrong, then its buttons.
pub(crate) fn modal_foot(message: Option<(String, bool)>, buttons: gpui::Div) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13.))
                .children(message.map(|(text, warn)| {
                    div()
                        .text_color(rgb(if warn { WARN } else { MUTED }))
                        .child(text)
                })),
        )
        .child(buttons)
}

/// An empty context menu.
pub(crate) fn menu_box() -> gpui::Div {
    div()
        .occlude()
        .min_w(px(250.))
        .py_1()
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(LINE))
        .rounded_md()
        .shadow_md()
        .text_size(px(14.))
        .text_color(rgb(INK))
}

pub(crate) fn menu_item(id: &'static str, label: impl Into<SharedString>) -> Stateful<gpui::Div> {
    named(id)
        .px_3()
        .py_1()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(HINT)))
        .child(label.into())
}

/// Show a menu at the pointer, moved back inside the window if needed.
pub(crate) fn menu_at(position: gpui::Point<gpui::Pixels>, menu: gpui::Div) -> gpui::Deferred {
    gpui::deferred(
        gpui::anchored()
            .position(position)
            .snap_to_window_with_margin(px(8.))
            .child(menu),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: u32) -> f64 {
        [(16, 0.2126), (8, 0.7152), (0, 0.0722)]
            .map(|(shift, weight)| {
                let part = f64::from(color >> shift & 0xff) / 255.;
                weight
                    * match part <= 0.04045 {
                        true => part / 12.92,
                        false => ((part + 0.055) / 1.055).powf(2.4),
                    }
            })
            .iter()
            .sum()
    }

    #[test]
    fn text_can_be_read_on_every_surface() {
        let light = [PANEL, TOOLBAR, HEAD, STATUS, HINT, SELECTED];
        let on_light = [INK, MUTED, PRIMARY, PRIMARY_DARK, WARN, WRONG, FOUND]
            .into_iter()
            .flat_map(|ink| light.map(|under| (ink, under)));
        let others = [
            (INK, ATTENTION),
            (PANEL, PRIMARY),
            (PANEL, PRIMARY_DARK),
            (PANEL, HEADER),
            (PANEL, HEADER_BADGE),
            (HEADER_MUTED, HEADER),
            (HEADER_ON, HEADER_BADGE),
        ];
        for (ink, under) in on_light.chain(others) {
            let (a, b) = (luminance(ink), luminance(under));
            let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(contrast >= 4.5, "{ink:06x} on {under:06x}: {contrast:.2}");
        }
    }
}
