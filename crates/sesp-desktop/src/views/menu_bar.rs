//! The menu bar with every command, the toolbar with the frequent ones, and About.
use super::kit::*;
use super::shortcuts::Command;
use crate::language::tr;
use crate::*;
use gpui::SharedString;
use gpui_component::tooltip::Tooltip;
use std::borrow::Cow;

pub(crate) const BAR_HEIGHT: f32 = 26.;
const TOOLBAR_HEIGHT: f32 = 36.;

/// The toolbar's pictures, built into the program.
const ICONS: [(&str, &[u8]); 5] = [
    (
        "icons/plugins.svg",
        include_bytes!("../../icons/plugins.svg"),
    ),
    ("icons/save.svg", include_bytes!("../../icons/save.svg")),
    ("icons/undo.svg", include_bytes!("../../icons/undo.svg")),
    ("icons/redo.svg", include_bytes!("../../icons/redo.svg")),
    ("icons/search.svg", include_bytes!("../../icons/search.svg")),
];

pub(crate) struct Icons;

impl gpui::AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let found = ICONS.iter().find(|(name, _)| *name == path);
        Ok(found.map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let names = ICONS.iter().map(|(name, _)| *name);
        let under = names.filter(|name| name.starts_with(path));
        Ok(under.map(SharedString::from).collect())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    File,
    Edit,
    View,
    Tools,
    Help,
}

/// The open menu, and whether the pointer moved onto it from another one.
#[derive(Clone, Copy)]
pub(crate) struct OpenMenu {
    menu: Menu,
    hovered: bool,
}

type Run = fn(&mut ProofOfConcept, &mut Window, &mut Context<ProofOfConcept>);

/// One command of a menu or the toolbar. A command that cannot run now stays in
/// its place, greyed out, under its id with "-off" added.
struct Entry {
    id: &'static str,
    label: String,
    keys: Option<Command>,
    enabled: bool,
    run: Run,
}

fn entry(id: &'static str, label: impl Into<String>, enabled: bool, run: Run) -> Entry {
    Entry {
        id,
        label: label.into(),
        keys: None,
        enabled,
        run,
    }
}

impl Entry {
    fn keys(mut self, command: Command) -> Self {
        self.keys = Some(command);
        self
    }

    fn name(&self) -> String {
        if self.enabled {
            self.id.to_owned()
        } else {
            format!("{}-off", self.id)
        }
    }
}

fn plugins(this: &mut ProofOfConcept, _: &mut Window, _: &mut Context<ProofOfConcept>) {
    this.browser = BrowserView::Plugins;
}

fn save(this: &mut ProofOfConcept, window: &mut Window, cx: &mut Context<ProofOfConcept>) {
    this.open_save(None, false, window, cx);
}

fn undo(this: &mut ProofOfConcept, _: &mut Window, cx: &mut Context<ProofOfConcept>) {
    this.history_step(false, cx);
}

fn redo(this: &mut ProofOfConcept, _: &mut Window, cx: &mut Context<ProofOfConcept>) {
    this.history_step(true, cx);
}

fn search(this: &mut ProofOfConcept, _: &mut Window, _: &mut Context<ProofOfConcept>) {
    this.browser = BrowserView::Types;
}

impl ProofOfConcept {
    fn can_save(&self) -> bool {
        !self.loading && self.has_unsaved_work()
    }

    /// The groups of a menu; a line is drawn between them.
    fn entries(&self, menu: Menu) -> Vec<Vec<Entry>> {
        let idle = !self.loading;
        let history = &self.draft_workspace;
        match menu {
            Menu::File => vec![
                vec![
                    entry("toolbar-plugins", tr!("Plugins"), idle, plugins).keys(Command::Plugins),
                    entry(
                        "choose-directory",
                        tr!("Choose Data directory"),
                        idle,
                        |this, _, cx| this.choose_directory(cx),
                    ),
                ],
                vec![entry("menu-save", tr!("Save"), self.can_save(), save).keys(Command::Save)],
            ],
            Menu::Edit => vec![
                vec![
                    entry("undo-draft", tr!("Undo"), idle && history.can_undo(), undo)
                        .keys(Command::Undo),
                    entry("redo-draft", tr!("Redo"), idle && history.can_redo(), redo)
                        .keys(Command::Redo),
                ],
                vec![
                    entry(
                        "review-drafts",
                        tr!("Changes {a}", a = self.change_count()),
                        self.can_save(),
                        |this, _, _| {
                            this.clear_proposals();
                            this.browser = BrowserView::Drafts;
                        },
                    ),
                    entry(
                        "discard-drafts",
                        tr!("Discard all changes"),
                        idle && (self.has_unsaved_work()
                            || history.can_undo()
                            || history.can_redo()),
                        Self::discard_everything,
                    ),
                ],
            ],
            Menu::View => vec![vec![
                entry(
                    "back-to-records",
                    tr!("Back to records"),
                    idle && self.browser == BrowserView::Plugins && self.inspected.is_some(),
                    search,
                ),
                entry(
                    "menu-developer-panel",
                    tr!("Developer panel"),
                    self.view.developer.on,
                    |this, _, _| this.toggle_panel(),
                )
                .keys(Command::DeveloperPanel),
            ]],
            Menu::Tools => vec![vec![
                entry(
                    "open-settings",
                    tr!("Settings"),
                    true,
                    |this, window, cx| this.open_settings(window, cx),
                )
                .keys(Command::Settings),
            ]],
            Menu::Help => vec![vec![entry(
                "open-about",
                tr!("About SESPstudio"),
                true,
                |this, window, cx| this.open_about(window, cx),
            )]],
        }
    }

    fn menu_line(&self, entry: Entry, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let name = entry.name();
        let keys = entry
            .keys
            .and_then(|command| self.view.shortcuts.label(command));
        let line = named(SharedString::from(name))
            .px_3()
            .py_1()
            .flex()
            .justify_between()
            .gap_6()
            .whitespace_nowrap()
            .child(entry.label)
            .children(keys.map(|keys| div().text_color(rgb(MUTED)).child(keys)));
        if !entry.enabled {
            return line.text_color(rgb(MUTED)).opacity(DISABLED);
        }
        let run = entry.run;
        line.cursor_pointer()
            .hover(|style| style.bg(rgb(HINT)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.view.app_menu = None;
                run(this, window, cx);
                cx.notify();
            }))
    }

    /// The open menu under its name.
    fn drop_down(&self, menu: Menu, cx: &mut Context<Self>) -> gpui::Div {
        let mut list = menu_box().on_mouse_down_out(cx.listener(
            |this, event: &gpui::MouseDownEvent, _, cx| {
                // The names in the menu bar open and close menus themselves.
                let top = px(super::shell::HEADER_HEIGHT);
                if event.position.y < top || event.position.y >= top + px(BAR_HEIGHT) {
                    this.view.app_menu = None;
                    cx.notify();
                }
            },
        ));
        for (group, entries) in self.entries(menu).into_iter().enumerate() {
            if group > 0 {
                list = list.child(div().my_1().h(px(1.)).bg(rgb(LINE)));
            }
            for entry in entries {
                list = list.child(self.menu_line(entry, cx));
            }
        }
        div().absolute().top_full().left_0().child(gpui::deferred(
            gpui::anchored()
                .snap_to_window_with_margin(px(8.))
                .child(list),
        ))
    }

    pub(crate) fn menu_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut bar = div()
            .flex()
            .flex_none()
            .px_2()
            .h(px(BAR_HEIGHT))
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(LINE))
            .text_size(px(13.));
        for (menu, id, label) in [
            (Menu::File, "bar-file", tr!("File")),
            (Menu::Edit, "bar-edit", tr!("Edit")),
            (Menu::View, "bar-view", tr!("View")),
            (Menu::Tools, "bar-tools", tr!("Tools")),
            (Menu::Help, "bar-help", tr!("Help")),
        ] {
            let open = self.view.app_menu.is_some_and(|open| open.menu == menu);
            bar = bar.child(
                div()
                    .relative()
                    .child(
                        named(id)
                            .h_full()
                            .px_3()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .when(open, |name| name.bg(rgb(HINT)))
                            .hover(|style| style.bg(rgb(HINT)))
                            .child(label)
                            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                                let other =
                                    this.view.app_menu.is_some_and(|open| open.menu != menu);
                                if *over && other {
                                    this.view.app_menu = Some(OpenMenu {
                                        menu,
                                        hovered: true,
                                    });
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                // A click on the menu the pointer just opened keeps it.
                                let close = this
                                    .view
                                    .app_menu
                                    .is_some_and(|open| open.menu == menu && !open.hovered);
                                this.view.app_menu = (!close).then_some(OpenMenu {
                                    menu,
                                    hovered: false,
                                });
                                cx.notify();
                            })),
                    )
                    .children(open.then(|| self.drop_down(menu, cx))),
            );
        }
        bar
    }

    fn tool(&self, entry: Entry, icon: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = if entry.enabled { INK } else { MUTED };
        let hint = match entry
            .keys
            .and_then(|command| self.view.shortcuts.label(command))
        {
            Some(keys) => format!("{} ({keys})", entry.label),
            None => entry.label.clone(),
        };
        let button = named(SharedString::from(entry.name()))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_md()
            .text_size(px(13.))
            .text_color(rgb(ink))
            .child(gpui::svg().path(icon).size(px(16.)).text_color(rgb(ink)))
            .child(entry.label)
            .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx));
        if !entry.enabled {
            return button.opacity(DISABLED);
        }
        let run = entry.run;
        button
            .cursor_pointer()
            .hover(|style| style.bg(rgb(HINT)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.view.app_menu = None;
                run(this, window, cx);
                cx.notify();
            }))
    }

    pub(crate) fn toolbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let idle = !self.loading;
        let history = &self.draft_workspace;
        let line = || div().w(px(1.)).h(px(20.)).mx_1().bg(rgb(LINE));
        let plugins = entry("tool-plugins", tr!("Plugins"), idle, plugins).keys(Command::Plugins);
        let save = entry("save-all", tr!("Save"), self.can_save(), save).keys(Command::Save);
        let undo =
            entry("tool-undo", tr!("Undo"), idle && history.can_undo(), undo).keys(Command::Undo);
        let redo =
            entry("tool-redo", tr!("Redo"), idle && history.can_redo(), redo).keys(Command::Redo);
        let search = entry(
            "tree-search",
            tr!("Search"),
            idle && self.inspected.is_some(),
            search,
        );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(TOOLBAR_HEIGHT))
            .bg(rgb(TOOLBAR))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(self.tool(plugins, "icons/plugins.svg", cx))
            .child(self.tool(save, "icons/save.svg", cx))
            .child(line())
            .child(self.tool(undo, "icons/undo.svg", cx))
            .child(self.tool(redo, "icons/redo.svg", cx))
            .child(line())
            .child(self.tool(search, "icons/search.svg", cx))
    }

    fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        focus.focus(window);
        self.view.about = Some(focus);
    }

    pub(crate) fn about_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let focus = self.view.about.as_ref()?;
        let card = div()
            .track_focus(focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.view.about = None;
                    this.focus_fields(window);
                    cx.notify();
                }
            }))
            .occlude()
            .w(px(460.))
            .max_w_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .bg(rgb(PANEL))
            .rounded_md()
            .shadow_lg()
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("SESPstudio"),
            )
            .child(tr!("Version {a}", a = env!("CARGO_PKG_VERSION")))
            .child(tr!("A plugin editor for Skyrim Special Edition."))
            .child(note(tr!(
                "Record definitions are ported from xEdit and are under the Mozilla Public License 2.0."
            )))
            .child(
                bar().justify_end().child(
                    btn("about-close")
                        .child(tr!("Close"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.view.about = None;
                            this.focus_fields(window);
                            cx.notify();
                        })),
                ),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::rgba(BACKDROP))
                .child(card),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AssetSource;

    #[test]
    fn the_toolbars_pictures_are_in_the_program() {
        for (path, _) in ICONS {
            let bytes = Icons.load(path).unwrap().unwrap();
            assert!(bytes.starts_with(b"<svg "), "{path}");
        }
        assert!(Icons.load("icons/none.svg").unwrap().is_none());
        assert_eq!(Icons.list("icons/").unwrap().len(), ICONS.len());
        assert!(Icons.list("fonts/").unwrap().is_empty());
    }
}
