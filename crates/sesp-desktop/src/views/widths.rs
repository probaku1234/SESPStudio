//! Content widths of the lists that also scroll sideways.
use super::kit::*;
use crate::*;
use gpui::{TextRun, UniformListScrollHandle};
use gpui_component::scroll::{Scrollbar, ScrollbarShow};

/// Texts shaped per column. The rest are ruled out by a cheap estimate.
const CANDIDATES: usize = 8;
/// Kept free for the vertical scroll bar.
pub(crate) const BAR: f32 = 16.;

/// Rough width in half-width letters; Korean and similar letters count twice.
fn estimate(text: &str) -> usize {
    text.chars()
        .map(|letter| if letter < '\u{1100}' { 1 } else { 2 })
        .sum()
}

/// Collects the longest texts of a column.
#[derive(Default)]
pub(crate) struct Longest(Vec<(usize, String)>);

impl Longest {
    pub(crate) fn add(&mut self, text: &str) {
        let size = estimate(text);
        if self.0.len() == CANDIDATES && self.0.last().is_some_and(|(least, _)| size <= *least) {
            return;
        }
        if self.0.iter().any(|(_, known)| known == text) {
            return;
        }
        let at = self.0.partition_point(|(other, _)| *other >= size);
        self.0.insert(at, (size, text.to_owned()));
        self.0.truncate(CANDIDATES);
    }

    /// Width of the widest text in bold, which marks unsaved changes.
    pub(crate) fn width(&self, window: &Window) -> f32 {
        let mut font = window.text_style().font();
        font.weight = gpui::FontWeight::BOLD;
        self.0
            .iter()
            .map(|(_, text)| {
                let text = text.replace(['\n', '\r'], " ");
                let run = TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window
                    .text_system()
                    .layout_line(&text, px(14.), &[run], None);
                f32::from(line.width).ceil()
            })
            .fold(0., f32::max)
    }
}

/// Split a row between two columns: evenly when both fit, else at full width.
pub(crate) fn split_columns(room: f32, first: f32, second: f32) -> (f32, f32) {
    if first + second > room {
        return (first, second);
    }
    let first = (room / 2.).clamp(first, room - second);
    (first, room - first)
}

pub(crate) fn list_width(handle: &UniformListScrollHandle) -> f32 {
    f32::from(handle.0.borrow().base_handle.bounds().size.width)
}

pub(crate) fn scrolled_left(handle: &UniformListScrollHandle) -> f32 {
    f32::from(handle.0.borrow().base_handle.offset().x)
}

pub(crate) fn scroll_to_left(handle: &UniformListScrollHandle) {
    let handle = &handle.0.borrow().base_handle;
    handle.set_offset(gpui::point(px(0.), handle.offset().y));
}

/// A list with an always visible vertical scroll bar, and a horizontal one below
/// it while its rows are wider than the pane.
pub(crate) fn scrolled_both(
    id: &'static str,
    list: impl IntoElement,
    handle: &UniformListScrollHandle,
    content: f32,
) -> gpui::Div {
    let shown = list_width(handle);
    let bar = |bar: Scrollbar| bar.scrollbar_show(ScrollbarShow::Always);
    let root = div().flex_1().min_h_0().flex().flex_col().child(
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(list)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(bar(Scrollbar::vertical(handle).id((id, 0usize)))),
            )
            // Rows are sized from the last painted width, so draw again after a resize.
            .child(
                gpui::canvas(
                    move |bounds, window, cx| {
                        if (f32::from(bounds.size.width) - shown).abs() > 0.5 {
                            window.defer(cx, |window, _| window.refresh());
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            ),
    );
    if shown <= 0. || content <= shown + 0.5 {
        return root;
    }
    root.child(
        div()
            .flex_none()
            .h(px(BAR))
            .relative()
            .border_t_1()
            .border_color(rgb(ROW_LINE))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(bar(Scrollbar::horizontal(handle).id((id, 1usize)))),
            ),
    )
}

/// Column headings that move sideways with the list below them.
pub(crate) fn headings(
    handle: &UniformListScrollHandle,
    content: f32,
    row: gpui::Div,
) -> gpui::Div {
    div().flex_none().w_full().overflow_hidden().child(
        row.relative()
            .left(px(scrolled_left(handle)))
            .w(px(content))
            .min_w_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_spare_room_and_never_cut_text() {
        assert_eq!(split_columns(400., 100., 100.), (200., 200.));
        assert_eq!(split_columns(400., 300., 50.), (300., 100.));
        assert_eq!(split_columns(400., 50., 300.), (100., 300.));
        assert_eq!(split_columns(400., 300., 200.), (300., 200.));
        assert_eq!(split_columns(0., 0., 0.), (0., 0.));
    }

    #[test]
    fn only_the_longest_texts_are_kept() {
        let mut longest = Longest::default();
        for size in 1..50 {
            longest.add(&"a".repeat(size));
            longest.add(&"a".repeat(size));
        }
        longest.add(&"갑".repeat(40));
        assert_eq!(longest.0.len(), CANDIDATES);
        assert_eq!(longest.0[0].0, 80);
        assert_eq!(longest.0[1].0, 49);
        assert_eq!(longest.0.last().unwrap().0, 43);
    }
}
