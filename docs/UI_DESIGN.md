# UI design

How the screens look and behave. The app is a GPUI desktop program that keeps SSEEdit's familiar
workflow with a look of its own. Colors, sizes and components are in [design-system.html](design-system.html).
The code is in `crates/sesp-desktop/src/views/`. `mockups/outfit-editor.html` was the first draft and is no longer kept up to date.

## Design rules

- A task with its own inputs, such as copying records, opens in a separate modal window. Do not put its form in the fields area or the edit strip.
- Editing the values of the open record is not such a task: it stays in the record's own rows.
- A modal has a heading that names the task and what it applies to, a ✕, and its buttons at the bottom right. ✕, Cancel and Esc close it. Clicking outside does nothing, so typed input is not lost by accident.
- What is missing or wrong is said next to the buttons and at the input, before the user presses the button.
- A task that writes files shows a review in the same window first, with a way back. Nothing is written before an explicit save.
- A command for a whole record or plugin belongs in its right-click menu. **Actions ▾** opens the same menu. Results of a command never replace the page the user was on.
- Use `modal` in `views/kit.rs` so that all of them look and behave the same. A short question uses `small_modal`, which is only as high as its text.
- Buttons and menu items have no trailing dots. Only messages about work in progress do.
- A command that cannot run now stays in its place, greyed out.
- Colors come from the named ones in `views/kit.rs`.

## Layout

From top to bottom: title bar with **AI access**, menu bar, toolbar, the main area, and a status bar. The main
area shows the plugin selection first. After loading, it has the record list on the left and the open record on the right.
The dividers can be dragged. Sizes are not saved between launches.

Long lists always show a scroll bar and draw only the rows in view. Long work runs in the background,
shows progress and can be stopped.

## Menu bar and toolbar

The menu bar (**File**, **Edit**, **View**, **Tools**, **Help**) has every app command with its shortcut. The toolbar has the
frequent ones, with an icon and a label: **Plugins**, **Save**, **Undo**, **Redo**, **Search**. While a menu is open, moving onto another name shows that menu.
Escape or a click elsewhere closes it. **Help** holds About.

The icons are our own, in `crates/sesp-desktop/icons`. The app icon, a horned Nordic helmet with a quill, is
`assets/sespstudio.svg`, with a simpler `assets/sespstudio-small.svg` for 16 pixels. `build.rs` puts
`resources/sespstudio.ico` into the Windows program.

## Plugin selection

One line shows the number of plugins and the Data folder, with load-order problems below it. Then come a filename search,
filters (all, selected, marked active, unreadable) and the list.

- A plugin is selected, required by a selected one, or available. What requires it is shown.
- Double-click ticks and opens a plugin.
- A selection with missing masters cannot be loaded.
- The EditorID search appears once something is ticked.
- MO2's activation and load order are never changed.

## Record list

- Plugins, record types and records form a tree, with the columns FormID, Editor ID and Name. Cells and worlds are
  grouped as in SSEEdit. FormIDs are shown as stored in the file, unlike SSEEdit's.
- Any number of plugins can be unfolded, each with its own unfolded groups. The arrow or a double click folds and
  unfolds. A plugin that was only visited by following a link closes again afterwards.
- Name is the in-game name, with `*` for an unsaved change. A localized plugin shows the name from its string files in the app
  language, or in English, and otherwise the string ID.
- A record without a name says in grey where it is: an outdoor cell its grid position, such as `<19, 28>`, and a placed
  object or actor what it places and in which cell.
- The filter matches all three columns, also in folded groups and in every open plugin. It does not search the grey texts.

### Selecting records and the record menu

A click opens a record. Ctrl+click adds or removes a record and Shift+click selects a range, both without opening anything. The head of the record list shows how many are selected. Rows hidden by a filter or a folded group are left out of every action.

Right-clicking a record opens a menu; a selection that contains the record is kept, any other record is selected alone. **Actions ▾** above the fields opens the same menu for the open record.

- One record: **Copy as new record into**; **Copy as override into**; find matching records; referenced by; copy EditorID or FormID as text; discard its unsaved changes.
- Several records: **Copy as new record into** and **Copy as override into**, when all of them are armor, armor addons or texture sets (at most 128); copy EditorIDs or FormIDs as text, one per line; discard their unsaved changes.

An action on a record that is not open opens it first. Discarding can be undone, one field at a time.

## File header

Selecting a plugin in the record list shows its file header in the fields area, as SSEEdit does: flags, header version, record count, next object ID, author, description, masters and unknown fields. The heading shows the file's CRC32 and size. Author and description are edited in their rows like any other text; the other header fields are read-only.

A click on the name shows the header. The arrow, or a double click on the name, folds and unfolds the plugin. **Search** still opens the search page.

Right-clicking a plugin, or **Actions ▾** above its header, opens the plugin's menu with **Check unused masters**. It works for any listed plugin without opening it. The result, the preview of the cleaned plugin and applying it all happen in one modal window, and what was shown behind it does not change.

## Fields

- Fields are a tree: record header, then each field with its values below. Models group their filename, information and
  alternate textures. Entries that repeat are numbered under one row, which shows how many there are. A folded entry shows its first values.
- A link shows the EditorID, the in-game name in quotes, then the type and FormID. Until that is read, or when there is none, only
  the FormID. **Open** goes to the record.
- A condition is one line, `Function(parameters) = value`, with **OR** at the end when the next one is an alternative and the
  target in front when it is not the subject. The rows below give each part.
- Folding is kept while moving between records of a type, with **Expand all** and **Collapse all**.
- The field filter works on names and values, joined with "and" or "or", with SSEEdit's three choices to keep children, siblings or the
  parent's siblings. It stays until it is cleared. A row that was just changed stays while it is selected.
- A row that shows **None** stands for a field that the record lacks and that can be added.

### Editing in the row

Text, numbers, file paths and links are edited in their row. Double-click the value, or select it and press F2. A pencil appears when the mouse is over a row that can be edited this way. The old value starts selected.

- **Enter** applies in one step. An unchanged value adds nothing.
- **Esc**, or a click elsewhere, cancels. Switching to another program keeps the edit open.
- A refused value stays in its box with the reason beside it.

Selecting such a field shows a short strip under the tree with the old value, the file check, **Reset** and **Advanced**. It has no input box, so a value has one place to edit it. The strip fits its text until its divider is dragged.

### Edit panel

Keywords, body slots, flags, descriptions and lists of entries have a panel under the tree.

- **Apply** or Enter applies typed values. Flags, armor type and list entries apply on click.
- **Reset** appears when the field has an unsaved change, and takes it back. The saved value is shown as "Was:".
- **Advanced** holds the raw bytes and the explanation of the link.
- When a field that an NPC's face is made from is selected, the panel says to export FaceGen again.

### Picking a record

There is one way to pick a record: a list of every record that may be chosen, in EditorID order with the current one highlighted. Rows open it with ▾, a double click or F2. The panels that add
entries show it under their entries, with those already in the list greyed out. There is no Search button. A panel that holds such a list opens full and scrolls.

Typing narrows the list by EditorID, in-game name or FormID to the best 50: FormID hits first, then whole matches, then texts that start with the typed text, then the rest. Up and Down move. Enter on a highlighted entry, Tab or a click takes it at once. Without a highlight, Enter takes the only match, or the only record with exactly that EditorID, name or eight-digit FormID; otherwise it asks for a pick.

The records are read once when the edit starts. Taking one still checks it against the whole file, which takes a moment for large masters.

### Path list

Typing in a path row lists the folder being typed, under `Data\textures` or `Data\meshes`: folders first, then only `.dds` or `.nif` files. Up and Down move, Tab or a click takes an entry, and Enter takes the highlighted one. Taking a folder lists its contents; taking a file fills the box, and the next Enter applies it. Esc closes the list before it cancels the edit.

The list shows at most 200 entries from the first 20,000 in a folder and says when some are missing. It skips links, names with non-ASCII characters, and files inside BSA archives.

A texture path that does not end in `.dds`, or a model path that does not end in `.nif`, is refused. An empty value is allowed.

### File symbols

Each path row is checked when the record opens, when its paths change and when the window becomes active again. Hovering shows the reason.

| Symbol | Meaning |
| --- | --- |
| ✓ green | Found as a loose file in Data |
| ! orange | Not found; it may be inside a BSA archive, which is not checked |
| ✕ red | Wrong file extension |
| ? gray | The path could not be checked |

### Alternate textures

The 3D name, new texture and 3D index of every stored entry are edited in their rows; the texture is picked from the list of records. The panel keeps **Remove** and **+ Add entry**. A list created in this session has no rows until it is saved, so its values are still edited in the panel of the model field. While original values are shown and the list has a change, its rows cannot be edited, because entry numbers may differ. Names with non-ASCII characters are not editable.

### Sideways scrolling

The record list and the field table show a horizontal scroll bar while a row is wider than the pane. Shift and the mouse wheel, or a touchpad, also work. Column headings move with the rows. In the record list, Editor ID and Name are never cut off: they share spare room, and each is at least as wide as its longest shown text, so filtering can narrow them. In the field table, "changed" and "Open" stay at the right edge of the pane. Opening another record or editing a row returns the table to the left. The preview beside a folded row can still be cut off; unfold it to read everything.

## Change marks

Bold means changed and not yet saved. In the field tree, a changed value and its parent rows are bold and tagged **changed**. In the record list, the changed record, its group and its plugin are bold with an orange dot. The marks disappear on Undo, Reset or saving over the original; saving a copy keeps them. Values that a restored backup, a copy or an approved suggestion brought are marked in the same way, compared with the plugin's file, and the record's heading says **not saved**. Fields that only the file has are named under the heading. In a record that is new, only the heading is marked.

## Tabs of a record

Referenced by, Changes and History show how many they hold.

- **Fields**: the record, or the current result list.
- **Referenced by**: records that use the open one, with EditorID and FormID, type, the fields that hold the link, and
  plugin. Click a row to open it; **Back to source record** returns. The count is found when a record is opened, without locking the screen: "…" while searching, "+" when the list is not complete, "?" when the search failed.
  The tab says what it did not search; see [SUPPORT_STATUS.md](SUPPORT_STATUS.md).
- **Changes**: what will be saved, grouped by plugin, one row per value with before and after. Click a record to open it. **Discard** takes a change back. **Save** opens the save window.
- **History**: every step of this session, newest first. Click a step to return to it; steps after it stay listed as undone until a new change replaces them. The oldest steps are dropped after 128. History is not kept after the app closes, and saving a plugin removes its steps.

## Copying records as new

One modal window copies one or several records.

- **Copy to**: this plugin, another loaded plugin from a list, or a new plugin with a filename and a Light (ESL) flag.
- **New names**: every copy starts as the current EditorID plus `_Copy`. Text added before or after the names changes all of them, except names typed by hand. A name that is taken in the source or destination, or used twice, is marked at its row.
- **Also copy linked records** is off at first. Ticking it adds the armor addons and texture sets that the selected records use, directly or through an addon, when this plugin adds them itself. Each one shows what uses it and has its own box to leave it out; its link then keeps pointing to the original. A linked record that nothing copied uses any more is not copied. Records that cannot be added are listed with the reason.
- **Preview** shows, in the same window, the new records with their FormIDs, the links between them, the masters, and any links that could not be checked. **Back** keeps everything that was typed.
- **Add to <plugin>**, or **Add to plugin list** for a new plugin, applies the copy without writing a file; see "Unsaved plugins" below.

Links between copied records point to the copies. Links to records that are not copied keep pointing to the originals. Unsaved changes of the source and destination are included, so nothing has to be saved before copying.

## Copying records as override

**Copy as override into** opens the same window without the parts it does not need: no "this plugin", no new names and no linked records. It starts at another loaded plugin, or at a new plugin when no other one is loaded. The window says that the destination has to load after the source. The review lists the records with their FormIDs in the destination, the masters and the same button to add them.

## Unsaved plugins

Like in SSEEdit, copying does not write a file. The changed or new plugin stays in the list, is opened, and is marked **not saved** there, in its header and on the start page. New and changed records have a dot. The top bar counts the plugins to save.

- It behaves like any other plugin: open, search and edit its records, and copy more records into it or out of it.
- A copy is one step in **Changes** and **History** and can be undone and redone. Edits that it took over are listed with it, and undoing the copy brings them back as edits. Going through the steps does not leave the tab.
- The right-click menu adds **Save plugin** and **Discard changes**, or **Remove from the list** for a new plugin. Each asks in a small window first.
- Saving includes the plugin's edits. A new plugin becomes a file in the Data folder and never replaces one. An existing plugin is replaced after a backup. The undo steps of that plugin are cleared.
- Removing unused masters also stays in the session until the plugin is saved.
- **Discard all changes** asks first when plugins are not saved.
- The Data directory cannot be changed while a plugin is unsaved.

## Save window

One window saves everything. It opens from **Save** in the toolbar or the File menu (greyed out while there is nothing to save), Ctrl+S, **Save plugin** in a plugin's menu or header, and **Save** in the Changes tab.

- It lists every plugin with changes, with a checkbox, the number of changes, whether a file is created or replaced, and what was copied. Opened for one plugin, only that one is ticked.
- A master that is not in Data is named under its plugin, in orange, and next to the buttons. It does not stop saving. It is looked for when the window opens and again when saving starts; one that was not named yet is named first, and nothing is written.
- The result is shown in the same rows: where the plugin was saved, its backup, or why it was not saved. A failure does not stop the others, and that plugin keeps its changes.
- A plugin with edits only is saved in the same way, over its file with a backup. The record that was open is shown again afterwards. **Save a copy elsewhere** in the Changes tab still writes such a plugin to another folder.
- Closing the app with unsaved work opens the window as a question: **Cancel**, **Close without saving**, or **Save and close**. The app closes only when every ticked plugin was saved. Undone steps alone do not keep it from closing.

MO2 can put a new file into Overwrite or into a configured mod. The window shows where the plugin was saved and does not promise more.

## Restoring a backup

**Restore a backup** in a plugin's menu opens a window with the plugin's backups on the left, newest first, by local date and size. The newest one is picked at once. The right side says what restoring does compared with the plugin as it is now, unsaved edits included: which records are removed, changed or added back, changed masters, and how many unsaved edits are replaced.

Under each changed record, a small table lists only the values that differ: **Field**, **Now** and **After restoring**. Keywords, armatures and texture entries that are taken out or put in get a row each, with `(none)` on the other side. Links show the EditorID when it can be read. Long texts start near their first difference, and data without a readable form shows its bytes from there. A record whose values are the same but are stored in another way says so.

**Restore** makes the backup the plugin's content in the list, marked **not saved**, as one step in History that can be undone; undo also brings replaced edits back. Only saving writes the file, and keeps a backup of the version it replaces. A backup that is the same as the plugin has no **Restore** button.

## Plugins of the game

They have **read-only** beside their name in the record list. Their values cannot be typed into, the edit panel says how to change a record in another plugin instead, their menu has no restore or master commands, and **This plugin** is not offered when copying their records.

## AI access

The top bar shows **AI access: on** or **off**. A click opens a window with the switch, how often an AI app has asked and when, and the steps and text for Claude Desktop. Access is off when the app starts.

While suggestions wait, the top bar also shows **Review suggestions** with their number. It never opens by itself, so it does not interrupt typing. The window groups suggestions by the reason the AI app gave, with **Now** and **New** for each, **Reject** and **Approve** per row, and **Decide later**, **Reject all** and **Approve all** below. Values are shown as they are, but hidden characters are spelled out.

A suggested copy is one entry in **Review suggestions**: source and destination, each record with its new EditorID, links between the new records, masters, and in orange what needs attention, such as added masters or linked records that stay shared. The open record stays open after approving; a new plugin appears in the list, marked **not saved**.

A suggestion that no longer fits is not applied, and the window shows the new situation. An approved one is an unsaved change like the user's own.

## Settings and developer mode

**Settings** in the Tools menu opens a window with a **General** and a **Shortcuts** page. General has the **Language** choice and the switch for developer mode, says what the log files hold, and opens their folder.

Developer mode adds a panel above the status bar, over the whole width, so the open record stays where it is. Its top edge is dragged to resize it. **Log** lists the newest entries first; **Performance** shows memory use and, for each kind of work, how often it ran and its last, average and longest time. **Copy** copies the open tab as text for a bug report. The panel is closed with **✕** and opened again with F12 or **Developer** in the status bar, which also shows memory use. The mode is kept between starts; the size of the panel is not.

## Shortcuts

Every command on the **Shortcuts** page can be given new keys, lose its keys or be reset, and **Reset all** restores the defaults. Keys used by another command or by text boxes are refused. A letter or digit needs Ctrl or Alt. While text is typed, only Save and the developer panel work, so Ctrl+Z in a box undoes the typing. The menu shows each command's keys.

Defaults: Save Ctrl+S, Undo Ctrl+Z, Redo Ctrl+Y, Edit the selected value F2, Developer panel F12. Plugins and Settings have none.

## Languages

The app is in English or Korean. **Language** in Settings offers **Same as Windows**, the default, and each language by its own name; a change applies at once. A message already on screen keeps its language until the next one.

Field and record type names are translated; the code is printed beside them as before. These stay in English: record types and field codes, EditorIDs, file paths, values taken from the record (such as flag and body slot names), logs, and answers to AI apps. Error reasons from the plugin engine are translated only when the language file lists the whole sentence.

### Adding or changing texts

English sentences in the code are the source, written as `tr!("…")`. `crates/sesp-desktop/locales/en.json` and `ko.json` list each sentence with what to show. To add a language, copy `en.json`, translate the right-hand side, and add one line to `LANGUAGES` in `language.rs`. Keep every `{name}` place. A test fails when a file lacks a sentence or a place.
