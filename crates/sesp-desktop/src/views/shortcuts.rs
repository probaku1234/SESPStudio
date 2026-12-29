//! Keyboard shortcuts: the commands, their keys, and the Shortcuts page of Settings.
use super::kit::*;
use crate::language::tr;
use crate::*;
use gpui::Keystroke;
use sesp_service::settings;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Command {
    Save,
    Undo,
    Redo,
    EditValue,
    Plugins,
    Settings,
    DeveloperPanel,
}

impl Command {
    const ALL: [Self; 7] = [
        Self::Save,
        Self::Undo,
        Self::Redo,
        Self::EditValue,
        Self::Plugins,
        Self::Settings,
        Self::DeveloperPanel,
    ];

    /// The name in the settings file and in the ids of the page's buttons.
    fn id(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::EditValue => "edit-value",
            Self::Plugins => "plugins",
            Self::Settings => "settings",
            Self::DeveloperPanel => "developer-panel",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Save => tr!("Save"),
            Self::Undo => tr!("Undo"),
            Self::Redo => tr!("Redo"),
            Self::EditValue => tr!("Edit the selected value"),
            Self::Plugins => tr!("Plugins"),
            Self::Settings => tr!("Settings"),
            Self::DeveloperPanel => tr!("Developer panel"),
        }
    }

    fn default_keys(self) -> &'static str {
        match self {
            Self::Save => "secondary-s",
            Self::Undo => "secondary-z",
            Self::Redo => "secondary-y",
            Self::EditValue => "f2",
            Self::DeveloperPanel => "f12",
            Self::Plugins | Self::Settings => "",
        }
    }
}

/// Why keys cannot be given to a command.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The app or its text boxes use these keys already.
    Reserved,
    /// A letter or digit alone would fire while the user means something else.
    NeedsModifier,
    Taken(Command),
}

/// The keys of every command. Only changes are stored, with "" for none.
#[derive(Default)]
pub(crate) struct Shortcuts {
    changed: BTreeMap<Command, String>,
}

fn normal(keys: &str) -> Option<String> {
    let keys = Keystroke::parse(keys).ok()?;
    allowed(&keys).ok().map(|()| keys.unparse())
}

fn function_key(key: &str) -> bool {
    key.strip_prefix('f')
        .is_some_and(|number| number.parse::<u8>().is_ok())
}

fn allowed(keys: &Keystroke) -> Result<(), Refused> {
    const FIXED: [&str; 14] = [
        "escape",
        "enter",
        "tab",
        "space",
        "backspace",
        "delete",
        "up",
        "down",
        "left",
        "right",
        "home",
        "end",
        "pageup",
        "pagedown",
    ];
    let key = keys.key.as_str();
    let held = keys.modifiers;
    let text_box = held.secondary() && !held.alt && matches!(key, "a" | "c" | "v" | "x");
    if FIXED.contains(&key) || text_box || (held.alt && key == "f4") {
        return Err(Refused::Reserved);
    }
    if !(held.control || held.alt || held.platform || function_key(key)) {
        return Err(Refused::NeedsModifier);
    }
    Ok(())
}

impl Shortcuts {
    fn from_saved(saved: &BTreeMap<String, String>) -> Self {
        let changed = Command::ALL.into_iter().filter_map(|command| {
            let keys = saved.get(command.id())?;
            let keys = match keys.as_str() {
                "" => String::new(),
                keys => normal(keys)?,
            };
            Some((command, keys))
        });
        Self {
            changed: changed.collect(),
        }
    }

    fn to_saved(&self) -> BTreeMap<String, String> {
        let changed = self.changed.iter();
        changed
            .map(|(command, keys)| (command.id().to_owned(), keys.clone()))
            .collect()
    }

    fn keys(&self, command: Command) -> String {
        match self.changed.get(&command) {
            Some(keys) => keys.clone(),
            None => normal(command.default_keys()).unwrap_or_default(),
        }
    }

    pub(crate) fn matches(&self, command: Command, pressed: &Keystroke) -> bool {
        let keys = self.keys(command);
        !keys.is_empty() && keys == pressed.unparse()
    }

    /// The user's own choice wins over a command that has these keys from the start.
    pub(crate) fn command_for(&self, pressed: &Keystroke) -> Option<Command> {
        let pressed_keys = pressed.unparse();
        // Some events name no key; they must not match the commands without keys.
        if pressed_keys.is_empty() {
            return None;
        }
        let chosen = self.changed.iter().find(|(_, keys)| **keys == pressed_keys);
        chosen.map(|(command, _)| *command).or_else(|| {
            Command::ALL
                .into_iter()
                .find(|command| self.matches(*command, pressed))
        })
    }

    fn set(&mut self, command: Command, keys: String) {
        if normal(command.default_keys()).unwrap_or_default() == keys {
            self.changed.remove(&command);
        } else {
            self.changed.insert(command, keys);
        }
    }

    fn free(&self, command: Command, keys: &str) -> Result<(), Refused> {
        let taken = Command::ALL
            .into_iter()
            .find(|other| *other != command && !keys.is_empty() && self.keys(*other) == keys);
        taken.map_or(Ok(()), |other| Err(Refused::Taken(other)))
    }

    fn assign(&mut self, command: Command, pressed: &Keystroke) -> Result<(), Refused> {
        allowed(pressed)?;
        let keys = pressed.unparse();
        self.free(command, &keys)?;
        self.set(command, keys);
        Ok(())
    }

    fn reset(&mut self, command: Command) -> Result<(), Refused> {
        let keys = normal(command.default_keys()).unwrap_or_default();
        self.free(command, &keys)?;
        self.changed.remove(&command);
        Ok(())
    }

    /// As written on a keyboard, such as "Ctrl+Z"; `None` without keys.
    pub(crate) fn label(&self, command: Command) -> Option<String> {
        let keys = Keystroke::parse(&self.keys(command)).ok()?;
        if keys.key.is_empty() {
            return None;
        }
        let held = keys.modifiers;
        let mut parts: Vec<String> = [
            (held.control, "Ctrl"),
            (held.alt, "Alt"),
            (held.shift, "Shift"),
            (
                held.platform,
                if cfg!(target_os = "macos") {
                    "Cmd"
                } else {
                    "Win"
                },
            ),
        ]
        .into_iter()
        .filter(|(down, _)| *down)
        .map(|(_, name)| name.to_owned())
        .collect();
        let mut key = keys.key.clone();
        if let Some(first) = key.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        parts.push(key);
        Some(parts.join("+"))
    }
}

fn refusal(refused: &Refused) -> String {
    match refused {
        Refused::Reserved => tr!("The app already uses those keys.").to_owned(),
        Refused::NeedsModifier => {
            tr!("Use Ctrl or Alt with that key, or a function key.").to_owned()
        }
        Refused::Taken(other) => tr!("Those keys are used by {command}.", command = other.name()),
    }
}

impl ProofOfConcept {
    pub(crate) fn load_shortcuts(&mut self) {
        let base = self.view.local_app_data.as_ref();
        let saved = base.and_then(|base| settings::load_shortcuts(Path::new(base)).ok());
        self.view.shortcuts = Shortcuts::from_saved(&saved.unwrap_or_default());
    }

    /// A window that is asking for something has the keys to itself.
    fn asking(&self) -> bool {
        let view = &self.view;
        view.save.is_some()
            || view.copy.is_some()
            || view.masters.is_some()
            || view.unsaved.is_some()
            || view.restore.is_some()
            || view.ai_dialog.is_some()
            || view.review.is_some()
            || view.settings.is_some()
            || view.about.is_some()
    }

    /// Shortcuts work wherever the focus is. While text is typed, only Save and the
    /// developer panel do, so that Ctrl+Z in a box undoes the typing.
    pub(crate) fn key_pressed(
        &mut self,
        event: &gpui::KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pressed = &event.keystroke;
        let recording = self.view.settings.as_ref().and_then(|it| it.recording);
        if let Some(command) = recording {
            self.record_shortcut(command, pressed);
            cx.notify();
            return;
        }
        if pressed.key == "escape" && self.view.app_menu.take().is_some() {
            cx.notify();
        }
        let Some(command) = self.view.shortcuts.command_for(pressed) else {
            return;
        };
        let typing = event.context_stack.iter().any(|it| it.contains("Input"));
        match command {
            Command::DeveloperPanel if self.view.developer.on => self.toggle_panel(),
            Command::Save if !self.loading && !self.asking() => {
                self.open_save(None, false, window, cx);
            }
            // The field table handles this one itself, where a value is selected.
            Command::DeveloperPanel | Command::Save | Command::EditValue => return,
            _ if typing || self.loading || self.asking() => return,
            Command::Undo => self.history_step(false, cx),
            Command::Redo => self.history_step(true, cx),
            Command::Plugins => self.browser = BrowserView::Plugins,
            Command::Settings => self.open_settings(window, cx),
        }
        self.view.app_menu = None;
        cx.notify();
    }

    fn keep_shortcuts(&mut self, result: Result<(), Refused>) {
        let error = match result {
            Err(refused) => Some(refusal(&refused)),
            Ok(()) => match &self.view.local_app_data {
                Some(base) => {
                    settings::save_shortcuts(Path::new(base), &self.view.shortcuts.to_saved())
                        .err()
                        .map(|error| {
                            tr!(
                                "This setting could not be saved: {error}",
                                error = crate::language::reason(&error)
                            )
                        })
                }
                None => Some(
                    tr!("LOCALAPPDATA is unavailable, so this setting is not kept.").to_owned(),
                ),
            },
        };
        if let Some(dialog) = &mut self.view.settings {
            dialog.error = error;
        }
    }

    /// The next keys after a command's button was pressed. Escape keeps the old ones.
    fn record_shortcut(&mut self, command: Command, pressed: &Keystroke) {
        let result = match pressed.key.as_str() {
            "escape" => Ok(()),
            _ => self.view.shortcuts.assign(command, pressed),
        };
        // Refused keys leave the button waiting for others.
        if result.is_ok()
            && let Some(dialog) = &mut self.view.settings
        {
            dialog.recording = None;
        }
        self.keep_shortcuts(result);
    }

    pub(crate) fn shortcut_page(
        &self,
        recording: Option<Command>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let rows = Command::ALL.into_iter().map(|command| {
            let shortcuts = &self.view.shortcuts;
            let id = |what: &str| gpui::SharedString::from(format!("{what} {}", command.id()));
            let keys = match shortcuts.label(command) {
                _ if recording == Some(command) => tr!("Press the keys").to_owned(),
                Some(keys) => keys,
                None => tr!("None").to_owned(),
            };
            let changed = shortcuts.changed.contains_key(&command);
            bar()
                .flex_nowrap()
                .child(div().flex_1().min_w_0().child(command.name()))
                .child(
                    btn(id("shortcut"))
                        .w(px(170.))
                        .child(keys)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(dialog) = &mut this.view.settings {
                                dialog.recording = Some(command);
                                dialog.error = None;
                            }
                            cx.notify();
                        })),
                )
                .child(btn(id("clear-shortcut")).child("✕").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.view.shortcuts.set(command, String::new());
                        this.stop_recording();
                        this.keep_shortcuts(Ok(()));
                        cx.notify();
                    },
                )))
                .child(div().w(px(90.)).flex_none().children(changed.then(|| {
                    btn(id("reset-shortcut"))
                        .child(tr!("Reset"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let result = this.view.shortcuts.reset(command);
                            this.stop_recording();
                            this.keep_shortcuts(result);
                            cx.notify();
                        }))
                })))
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(note(tr!("Press a command's keys button, then the new keys. Escape keeps the old ones.")))
            .children(rows)
            .child(note(tr!("While you type in a box, only Save and the developer panel work, so Ctrl+Z there undoes your typing.")))
            .child(bar().child(
                btn("reset-shortcuts").child(tr!("Reset all")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.view.shortcuts = Shortcuts::default();
                        this.stop_recording();
                        this.keep_shortcuts(Ok(()));
                        cx.notify();
                    },
                )),
            ))
    }

    fn stop_recording(&mut self) {
        if let Some(dialog) = &mut self.view.settings {
            dialog.recording = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Keystroke {
        Keystroke::parse(text).unwrap()
    }

    #[test]
    fn keys_are_given_to_one_command_and_written_as_on_a_keyboard() {
        let mut shortcuts = Shortcuts::default();
        assert_eq!(shortcuts.label(Command::Undo).as_deref(), Some("Ctrl+Z"));
        assert_eq!(shortcuts.label(Command::EditValue).as_deref(), Some("F2"));
        assert_eq!(shortcuts.label(Command::Plugins), None);
        let nothing = Keystroke::default();
        assert_eq!(shortcuts.command_for(&nothing), None);
        assert!(!shortcuts.matches(Command::Plugins, &nothing));
        assert_eq!(
            shortcuts.assign(Command::Plugins, &keys("ctrl-z")),
            Err(Refused::Taken(Command::Undo))
        );
        for reserved in ["escape", "ctrl-enter", "ctrl-c", "alt-f4", "tab"] {
            let result = shortcuts.assign(Command::Plugins, &keys(reserved));
            assert_eq!(result, Err(Refused::Reserved), "{reserved}");
        }
        for bare in ["p", "shift-p"] {
            let result = shortcuts.assign(Command::Plugins, &keys(bare));
            assert_eq!(result, Err(Refused::NeedsModifier), "{bare}");
        }
        shortcuts.set(Command::Undo, String::new());
        shortcuts.assign(Command::Plugins, &keys("ctrl-z")).unwrap();
        assert_eq!(
            shortcuts.command_for(&keys("ctrl-z")),
            Some(Command::Plugins)
        );
        assert_eq!(
            shortcuts.reset(Command::Undo),
            Err(Refused::Taken(Command::Plugins))
        );
        shortcuts.reset(Command::Plugins).unwrap();
        shortcuts.reset(Command::Undo).unwrap();
        assert!(shortcuts.to_saved().is_empty());
        shortcuts
            .assign(Command::Redo, &keys("ctrl-shift-z"))
            .unwrap();
        assert_eq!(
            shortcuts.label(Command::Redo).as_deref(),
            Some("Ctrl+Shift+Z")
        );
    }

    #[test]
    fn saved_keys_that_make_no_sense_are_left_at_their_default() {
        let saved = BTreeMap::from(
            [
                ("undo", "p"),
                ("redo", ""),
                ("save", "ctrl-alt-s"),
                ("gone", "f3"),
            ]
            .map(|(id, keys)| (id.to_owned(), keys.to_owned())),
        );
        let shortcuts = Shortcuts::from_saved(&saved);
        assert_eq!(shortcuts.label(Command::Undo).as_deref(), Some("Ctrl+Z"));
        assert_eq!(shortcuts.label(Command::Redo), None);
        assert_eq!(
            shortcuts.label(Command::Save).as_deref(),
            Some("Ctrl+Alt+S")
        );
    }
}
