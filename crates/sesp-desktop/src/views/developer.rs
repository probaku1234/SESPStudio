//! The Settings window and what developer mode adds: a panel with the log, how long
//! work took, and memory use. The log itself is in `sesp_service::logs`.
use super::kit::*;
use super::shortcuts::Command;
use crate::language::{self, tr};
use crate::*;
use sesp_service::{
    logs::{self, Entry, Level, Timing},
    settings,
};
use std::{
    backtrace::Backtrace,
    collections::BTreeMap,
    panic,
    time::{Duration, Instant},
};

/// Log entries that the panel draws.
const SHOWN: usize = 200;
const HEIGHT: f32 = 240.;
const DRAW: &str = "draw window";

/// Dragging the top of the panel. Nothing is drawn at the pointer.
pub(crate) struct PanelDrag;
impl Render for PanelDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Log,
    Performance,
}

#[derive(Default)]
pub(crate) struct Developer {
    pub(crate) on: bool,
    /// The panel is shown; it can be closed while the mode stays on.
    pub(crate) open: bool,
    pub(crate) tab: Tab,
    pub(crate) height: Option<f32>,
    /// Bytes in use now, and the most that was seen.
    memory: Option<(usize, usize)>,
    /// A loop looks for new entries.
    watching: bool,
    copied: bool,
    /// The last message of each place that shows one.
    logged: BTreeMap<&'static str, String>,
    scroll: gpui::ScrollHandle,
}

pub(crate) struct SettingsDialog {
    pub(crate) error: Option<String>,
    shortcuts: bool,
    /// The command that waits for its new keys.
    pub(crate) recording: Option<Command>,
    focus: gpui::FocusHandle,
}

fn clock(time: std::time::SystemTime) -> String {
    let time = chrono::DateTime::<chrono::Local>::from(time);
    time.format("%Y-%m-%d %H:%M:%S%.3f %:z").to_string()
}

/// Start the log file and write crashes into it. Without one the app works as usual.
pub(crate) fn start_log(base: Option<&Path>) {
    let home = env::var("USERPROFILE").or_else(|_| env::var("HOME")).ok();
    if let Some(base) = base
        && let Err(error) = logs::app().start(base, home, clock)
    {
        logs::warning(&tr!(
            "There is no log file: {error}",
            error = crate::language::reason(&error)
        ));
    }
    logs::info(&format!(
        "SESPstudio {} started on {} {}",
        env!("CARGO_PKG_VERSION"),
        env::consts::OS,
        env::consts::ARCH
    ));
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |crash| {
        logs::app().crash(&crash_text(&crash.to_string()));
        usual(crash);
    }));
}

fn crash_text(crash: &str) -> String {
    let thread = std::thread::current();
    format!(
        "Crash in thread {}: {crash}\n{}",
        thread.name().unwrap_or("without a name"),
        Backtrace::force_capture()
    )
}

fn megabytes(bytes: usize) -> String {
    format!("{:.0} MB", bytes as f64 / 1_048_576.)
}

/// The log as text, oldest first, for a bug report.
fn as_text(entries: &[Entry]) -> String {
    let lines = entries.iter().rev();
    lines.map(|entry| entry.line() + "\n").collect()
}

impl ProofOfConcept {
    /// Developer mode as it was when the app closed.
    pub(crate) fn load_developer_mode(&mut self, cx: &mut Context<Self>) {
        let base = self.view.local_app_data.clone();
        let on = base.is_some_and(|base| {
            settings::load_developer_mode(Path::new(&base)).unwrap_or_default()
        });
        self.use_developer_mode(on, cx);
    }

    fn use_developer_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        self.view.developer.on = on;
        self.view.developer.open = on;
        logs::app().set_detailed(on);
        if on {
            self.watch_log(cx);
        }
    }

    fn toggle_developer_mode(&mut self, cx: &mut Context<Self>) {
        let on = !self.view.developer.on;
        let saved = match &self.view.local_app_data {
            Some(base) => settings::save_developer_mode(Path::new(base), on).map_err(|error| {
                tr!(
                    "This setting could not be saved: {error}",
                    error = crate::language::reason(&error)
                )
            }),
            None => {
                Err(tr!("LOCALAPPDATA is unavailable, so this setting is not kept.").to_owned())
            }
        };
        self.use_developer_mode(on, cx);
        logs::info(match on {
            true => "Developer mode on",
            false => "Developer mode off",
        });
        if let Some(dialog) = &mut self.view.settings {
            dialog.error = saved.err();
        }
    }

    /// Entries come from other threads too, so the panel looks for them.
    fn watch_log(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.view.developer.watching, true) {
            return;
        }
        cx.spawn(async move |view, cx| {
            let mut seen = 0;
            loop {
                let goes_on = view.update(cx, |this, cx| {
                    let developer = &mut this.view.developer;
                    let memory = memory_stats::memory_stats().map(|it| it.physical_mem);
                    let before = developer.memory;
                    developer.memory = memory.map(|now| {
                        let most = before.map_or(now, |(_, most)| most.max(now));
                        (now, most)
                    });
                    let now = logs::app().count();
                    let shown = |memory: Option<(usize, usize)>| memory.map(|it| megabytes(it.0));
                    if now != seen || shown(before) != shown(developer.memory) {
                        seen = now;
                        cx.notify();
                    }
                    developer.watching = developer.on;
                    developer.on
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
    }

    /// Log what the user is told, wherever that is.
    pub(crate) fn sync_log(&mut self) {
        let view = &self.view;
        let failed = |error: Option<&String>| error.cloned();
        let shown = [
            ("status", Level::Info, self.inspection.clone()),
            ("error", Level::Error, self.error.clone()),
            ("edit", Level::Warning, failed(view.edit_error.as_ref())),
            (
                "copy window",
                Level::Warning,
                failed(view.copy.as_ref().and_then(|it| it.error.as_ref())),
            ),
            (
                "masters window",
                Level::Warning,
                failed(view.masters.as_ref().and_then(|it| it.error.as_ref())),
            ),
            (
                "restore window",
                Level::Warning,
                failed(view.restore.as_ref().and_then(|it| it.error.as_ref())),
            ),
            (
                "AI access window",
                Level::Warning,
                failed(view.ai_dialog.as_ref().and_then(|it| it.error.as_ref())),
            ),
        ];
        let logged = &mut self.view.developer.logged;
        for (place, level, text) in shown {
            let Some(text) = text else {
                logged.remove(place);
                continue;
            };
            if logged.get(place) != Some(&text) {
                let english = language::english(&text);
                logs::app().write(level, &format!("Shown ({place}): {english}"));
                logged.insert(place, text);
            }
        }
    }

    /// Only preparing the window is measured, not what the graphics card does.
    pub(crate) fn drew(&self, start: Instant) {
        if self.view.developer.on {
            logs::app().measured(DRAW, start.elapsed());
        }
    }

    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        focus.focus(window);
        self.view.settings = Some(SettingsDialog {
            error: None,
            shortcuts: false,
            recording: None,
            focus,
        });
    }

    pub(crate) fn close_settings(&mut self, window: &mut Window) {
        if self.view.settings.take().is_some() {
            self.focus_fields(window);
        }
    }

    pub(crate) fn toggle_panel(&mut self) {
        let developer = &mut self.view.developer;
        developer.open = developer.on && !developer.open;
        developer.copied = false;
    }

    pub(crate) fn resize_panel(&mut self, height: f32, available: f32) {
        let most = (available * 0.7).max(100.);
        self.view.developer.height = Some(height.clamp(100., most));
    }

    pub(crate) fn settings_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let dialog = self.view.settings.as_ref()?;
        let close = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            btn(id)
                .child(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_settings(window);
                    cx.notify();
                }))
        };
        let folder = self.view.local_app_data.as_ref();
        let folder = folder.map(|base| logs::folder(Path::new(base)));
        let on = self.view.developer.on;
        let heading = |text: &'static str| div().font_weight(gpui::FontWeight::BOLD).child(text);
        let general = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(heading(tr!("Language")))
            .child(self.language_choices(cx))
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(heading(tr!("For developers"))),
            )
            .child(
                bar().child(
                    btn("developer-mode")
                        .child(tr!("{a} Developer mode", a = if on { "☑" } else { "☐" }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_developer_mode(cx);
                            cx.notify();
                        })),
                ),
            )
            .child(note(tr!("Shows a panel with the log, how long work takes, and memory use. The log file gets more details while this is on.")))
            .children(
                self.view
                    .shortcuts
                    .label(Command::DeveloperPanel)
                    .map(|key| note(tr!("{key} opens and closes the panel.", key = key))),
            )
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(heading(tr!("Log files"))),
            )
            .child(note(tr!("The app always writes a short log, also of crashes. It has names of plugins, records and folders. Your user folder is written as ~, and the AI access key is never written. The files stay on this PC, and take up to 8 MB.")))
            .children(folder.map(|folder| {
                bar()
                    .child(note(visible(&folder.display().to_string())).flex_1().min_w_0())
                    .child(btn("open-log-folder").child(tr!("Open folder")).on_click(
                        cx.listener(move |_, _, _, cx| cx.reveal_path(&folder)),
                    ))
            }));
        let shortcuts = dialog.shortcuts;
        let page = |id: &'static str, label: &'static str, keys: bool, cx: &mut Context<Self>| {
            let tab = if keys == shortcuts {
                primary(id)
            } else {
                btn(id)
            };
            tab.child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(dialog) = &mut this.view.settings {
                        dialog.shortcuts = keys;
                        dialog.recording = None;
                        dialog.error = None;
                    }
                    cx.notify();
                }))
        };
        let tabs = bar()
            .child(page("settings-general", tr!("General"), false, cx))
            .child(page("settings-shortcuts", tr!("Shortcuts"), true, cx));
        let body = div().flex().flex_col().gap_3().px_5().py_4().child(tabs);
        let body = body.child(match shortcuts {
            true => self.shortcut_page(dialog.recording, cx),
            false => general,
        });
        let message = dialog.error.clone().map(|error| (error, true));
        let buttons = bar()
            .justify_end()
            .child(close("settings-done", tr!("Close"), cx));
        Some(
            small_modal(
                tr!("Settings"),
                close("settings-close", "✕", cx),
                body,
                modal_foot(message, buttons),
            )
            .track_focus(&dialog.focus)
            .on_key_down(cx.listener(
                |this, event: &gpui::KeyDownEvent, window, cx| {
                    // While keys are being chosen, Escape only stops that.
                    let recording = this
                        .view
                        .settings
                        .as_ref()
                        .is_some_and(|it| it.recording.is_some());
                    if event.keystroke.key == "escape" && !recording {
                        this.close_settings(window);
                        cx.notify();
                    }
                },
            )),
        )
    }

    fn language_choices(&self, cx: &mut Context<Self>) -> gpui::Div {
        let windows = language::matching(self.view.windows_language.as_deref());
        let windows = language::LANGUAGES
            .iter()
            .find(|language| language.code == windows)
            .map_or("", |language| language.name);
        let mut choices = vec![(
            None,
            tr!("Same as Windows ({language})", language = windows),
        )];
        choices.extend(
            language::LANGUAGES
                .iter()
                .map(|language| (Some(language.code), language.name.to_owned())),
        );
        choices
            .into_iter()
            .fold(bar().flex_wrap(), |row, (code, name)| {
                let chosen = self.view.chosen_language.as_deref() == code;
                let mark = if chosen { "●" } else { "○" };
                let id = match code {
                    Some(code) => format!("language-{code}"),
                    None => "language-windows".to_owned(),
                };
                row.child(
                    div().child(
                        btn(gpui::SharedString::from(id))
                            .child(format!("{mark} {name}"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose_language(code, window, cx);
                                cx.notify();
                            })),
                    ),
                )
            })
    }

    /// Reads the language chosen earlier. Without one the app follows Windows.
    pub(crate) fn load_language(&mut self, windows: Option<String>) {
        let base = self.view.local_app_data.as_ref();
        self.view.chosen_language =
            base.and_then(|base| settings::load_language(Path::new(&base)).unwrap_or_default());
        self.view.windows_language = windows;
        self.use_language();
    }

    fn use_language(&self) {
        language::choose(
            self.view.chosen_language.as_deref(),
            self.view.windows_language.as_deref(),
        );
    }

    fn choose_language(
        &mut self,
        code: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = match self.view.local_app_data.as_ref() {
            Some(base) => settings::save_language(Path::new(base), code)
                .map_err(|error| tr!("This setting could not be saved: {error}", error = error)),
            None => {
                Err(tr!("LOCALAPPDATA is unavailable, so this setting is not kept.").to_owned())
            }
        };
        self.view.chosen_language = code.map(str::to_owned);
        self.use_language();
        self.relabel_inputs(window, cx);
        self.reload_labels(cx);
        logs::info(&format!("Language: {}", language::current()));
        if let Some(dialog) = &mut self.view.settings {
            dialog.error = saved.err();
        }
    }

    /// The hints inside text boxes are set when a box is made, so they are set again.
    pub(crate) fn relabel_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        let long_text = tr!("New text (up to 255 bytes)");
        let boxes = [
            (&self.search, tr!("Search plugin filenames")),
            (&self.record_search, tr!("Raw file-relative FormID (hex)")),
            (&self.editor_input, tr!("Type here to search")),
            (
                &self.view.filter_input,
                tr!("Filter by EditorID, name or FormID"),
            ),
            (
                &self.view.picker_input,
                tr!("Filter by EditorID, name or FormID"),
            ),
            (&self.draft_input, tr!("New draft value")),
            (&self.text_draft_input, long_text),
            (&self.view.long_text_input, long_text),
        ];
        for (input, hint) in boxes {
            if let Some(input) = input {
                input.update(cx, |input, cx| input.set_placeholder(hint, window, cx));
            }
        }
        let filters = self.view.field_filter_inputs.iter().flatten();
        for (input, hint) in filters.zip(super::field_filter::field_filter_hints()) {
            input.update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        }
    }

    /// The button in the status bar that shows and hides the panel.
    pub(crate) fn developer_badge(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let developer = &self.view.developer;
        let memory = developer.memory.map(|(now, _)| megabytes(now));
        developer.on.then(|| {
            named("developer-panel")
                .flex_none()
                .cursor_pointer()
                .text_color(rgb(PRIMARY))
                .child(match memory {
                    Some(memory) => format!("Developer · {memory}"),
                    None => tr!("Developer").to_owned(),
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_panel();
                    cx.notify();
                }))
        })
    }

    pub(crate) fn developer_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let developer = &self.view.developer;
        if !developer.on || !developer.open {
            return None;
        }
        let tab = |id: &'static str, label: &'static str, tab: Tab, cx: &mut Context<Self>| {
            let open = developer.tab == tab;
            named(id)
                .px_3()
                .py_1()
                .cursor_pointer()
                .border_b_2()
                .border_color(rgb(if open { PRIMARY } else { TOOLBAR }))
                .when(!open, |it| it.text_color(rgb(MUTED)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.view.developer.tab = tab;
                    this.view.developer.copied = false;
                    cx.notify();
                }))
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_4()
            .bg(rgb(TOOLBAR))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(tab("developer-log", tr!("Log"), Tab::Log, cx))
            .child(tab(
                "developer-performance",
                tr!("Performance"),
                Tab::Performance,
                cx,
            ))
            .child(div().flex_1())
            .children(developer.copied.then(|| note(tr!("Copied."))))
            .child(
                btn("developer-copy")
                    .text_size(px(12.))
                    .child(tr!("Copy"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let text = this.developer_text();
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        this.view.developer.copied = true;
                        cx.notify();
                    })),
            )
            .child(
                btn("developer-close")
                    .text_size(px(12.))
                    .child("✕")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_panel();
                        cx.notify();
                    })),
            );
        let content = match developer.tab {
            Tab::Log => log_rows(&logs::app().recent(SHOWN).1),
            Tab::Performance => performance_rows(developer.memory, &logs::app().timings()),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .h(px(developer.height.unwrap_or(HEIGHT)))
                .bg(rgb(PANEL))
                .child(
                    divider("developer-divider")
                        .h(px(5.))
                        .w_full()
                        .cursor_row_resize()
                        .on_drag(PanelDrag, |_, _, _, cx| cx.new(|_| PanelDrag)),
                )
                .child(head)
                .child(scrolled(
                    div()
                        .id("developer-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&developer.scroll)
                        .child(content),
                    &developer.scroll,
                )),
        )
    }

    /// What the open tab shows, as text.
    pub(crate) fn developer_text(&self) -> String {
        match self.view.developer.tab {
            Tab::Log => as_text(&logs::app().recent(usize::MAX).1),
            Tab::Performance => {
                let mut text = memory_text(self.view.developer.memory) + "\n";
                for (what, timing) in logs::app().timings() {
                    let [times, last, average, longest] = timing_cells(&timing);
                    text.push_str(&format!(
                        "{what}: {times} times, last {last}, average {average}, longest {longest}\n"
                    ));
                }
                text
            }
        }
    }
}

fn row() -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_start()
        .gap_3()
        .px_4()
        .py(px(2.))
        .border_b_1()
        .border_color(rgb(ROW_LINE))
        .text_size(px(12.))
}

/// Newest first, so that new entries need no scrolling.
fn log_rows(entries: &[Entry]) -> gpui::Div {
    let mut rows = div().flex().flex_col().w_full().pr_4();
    for entry in entries {
        let color = match entry.level {
            Level::Error | Level::Warning => WARN,
            Level::Info => INK,
            Level::Detail => MUTED,
        };
        // The date and zone are in the file.
        let time = entry.time.split(' ').nth(1).unwrap_or(&entry.time);
        rows = rows.child(
            row()
                .child(cell(88.).text_color(rgb(MUTED)).child(time.to_owned()))
                .child(cell(56.).text_color(rgb(color)).child(entry.level.name()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(rgb(color))
                        .child(visible(&entry.text)),
                ),
        );
    }
    rows
}

fn memory_text(memory: Option<(usize, usize)>) -> String {
    match memory {
        Some((now, most)) => {
            format!(
                "Memory: {} now, {} at most",
                megabytes(now),
                megabytes(most)
            )
        }
        None => "Memory: not known on this system".into(),
    }
}

fn timing_cells(timing: &Timing) -> [String; 4] {
    [
        timing.times.to_string(),
        logs::shown(timing.last),
        logs::shown(timing.average()),
        logs::shown(timing.longest),
    ]
}

fn performance_rows(
    memory: Option<(usize, usize)>,
    timings: &[(&'static str, Timing)],
) -> gpui::Div {
    let line = |what: &str, cells: [String; 4]| {
        row()
            .child(cell(220.).child(what.to_owned()))
            .children(cells.map(|text| cell(90.).child(text)))
    };
    let heads = [tr!("Times"), tr!("Last"), tr!("Average"), tr!("Longest")].map(str::to_owned);
    let mut rows = div()
        .flex()
        .flex_col()
        .w_full()
        .pr_4()
        .child(row().py_1().child(memory_text(memory)))
        .child(
            line(tr!("Work"), heads)
                .bg(rgb(HEAD))
                .text_color(rgb(HEAD_INK)),
        );
    for (what, timing) in timings {
        rows = rows.child(
            line(what, timing_cells(timing)).debug_selector(|| on_screen(format!("took {what}"))),
        );
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_crashes_are_told_in_words() {
        assert_eq!(megabytes(150 * 1_048_576), "150 MB");
        assert_eq!(
            memory_text(Some((1_048_576, 2_097_152))),
            "Memory: 1 MB now, 2 MB at most"
        );
        assert!(memory_text(None).contains("not known"));
        let crash = crash_text("it broke at x.rs:1");
        assert!(crash.starts_with("Crash in thread ") && crash.contains("it broke at x.rs:1\n"));
        assert!(crash.lines().count() > 2);
        // Local time with the zone, such as 2026-12-25 23:15:04.123 +09:00.
        let time = clock(std::time::SystemTime::now());
        assert_eq!(time.len(), 30, "{time}");
        let entry = |text: &str| Entry {
            time: "now".into(),
            level: Level::Info,
            text: text.into(),
        };
        let text = as_text(&[entry("second"), entry("first")]);
        assert_eq!(text, "now INFO   first\nnow INFO   second\n");
    }

    #[test]
    fn without_a_folder_the_app_still_starts() {
        start_log(Some(Path::new("relative")));
        start_log(None);
        let (_, entries) = logs::app().recent(usize::MAX);
        let has = |text: &str| entries.iter().any(|entry| entry.text.contains(text));
        assert!(has("There is no log file") && has("started on"));
        let crash = std::thread::spawn(|| panic!("on purpose")).join();
        assert!(crash.is_err());
        let (_, entries) = logs::app().recent(usize::MAX);
        assert!(
            entries
                .iter()
                .any(|entry| entry.text.contains("on purpose"))
        );
    }
}
