# UI design

GPUI is required. Build a distinct, IDE-style desktop interface while retaining the familiar xEdit workflow. Dark/light theme choice and exact styling are open.

## Design rules

- A task with its own inputs, such as copying records, opens in a separate modal window. Do not put its form in the fields area or the edit strip.
- Editing the values of the open record is not such a task: it stays in the record's own rows.
- A modal has a heading that names the task and what it applies to, a ✕, and its buttons at the bottom right. ✕, Cancel and Esc close it. Clicking outside does nothing, so typed input is not lost by accident.
- What is missing or wrong is said next to the buttons and at the input, before the user presses the button.
- A task that writes files shows a review in the same window first, with a way back. Nothing is written before an explicit save.
- A command for a whole record or plugin belongs in its right-click menu. **Actions ▾** opens the same menu. Results of a command never replace the page the user was on.
- Use `modal` in `views/kit.rs` so that all of them look and behave the same. A short question uses `small_modal`, which is only as high as its text.

## Startup

MO2 > launch SESPstudio > discover plugins in current virtual profile > select plugins > resolve master closure > load/index asynchronously > editor ready.

Selection dialog:

- Search by filename, type, flags; profile load order and file type/ESL badges.
- Active/inactive status distinct from session checkbox.
- Checkbox status: selected explicitly, included implicitly as a required master, unselected, unavailable (missing dependency).
- Select all/none; quick-load one plugin; optionally selection presets.
- Counts of selected targets and required masters; show dependency problems and disable unsafe load.
- Do not change MO2 activation or load order. Show progress, cancel, and errors.

## Main editor

```
+---------------------------------------------------------------------+
| SESPstudio | Plugins | Save | Tools | Search | Session / MCP status |
+-------------------------------+-------------------------------------+
| Record explorer               | Record inspector                    |
| FormID / EditorID filter      | Header / signature / record name    |
| > Skyrim.esm                  | Field            Value              |
| v CustomArmor.esp             | Editor ID         MyArmor           |
|   File Header                 | Name              Custom Armor      |
|   > Armor Addon               | Body slots        [32]               |
|   v Armor                     | Weight            5.0               |
|     FE000800 MyArmor          | References        [expand]          |
|     FE000801 MyOtherArmor     | Raw / decoded view, diagnostics      |
+-------------------------------+-------------------------------------+
| AI change review (collapsible) | pending | approve / reject | diff  |
| Name: Old Armor -> Custom Armor | FormIDs / masters / warnings     |
+---------------------------------------------------------------------+
| Load progress | record count | memory/status | dirty | MCP session  |
+---------------------------------------------------------------------+
```

Tree on left: plugin, header, record signature/group, FormID, EditorID and optional display name. Nested groups remain navigable; display missing/unknown data honestly. Right: typed fields, expandable structures, jump to reference, validation feedback, raw fallback. Editing uses typed controls; localized strings require explicit supported behavior. Context actions: copy as new, choose/create target, clean masters, check/compact for ESL. Show plan and risks before destructive operations.

Performance: flatten expanded nodes and render only the viewport using the selected GPUI virtual list implementation; avoid drawing all records. Debounce/cancel searches; keep selection and scroll stable after background updates. Use background progress/cancellation. Test large trees on the target OS.

## AI review workflow

1. Agent reads loaded workspace and proposes one or more changes.
2. Pending panel lists operations and their status, affected plugins and base revision.
3. Field-level before/after, new records, allocated IDs, cursor changes, required master additions/removals, compact mapping and warnings. Page very large diffs.
4. Review and approve or reject; individual approval only for independent parts. Reject stale/incomplete plans and keep current state unchanged.
5. Applied changes are dirty in memory and undoable; save is explicit and shows destination, backup and validation results.
6. Failed validation or denied save leaves original files unchanged where possible and reports recovery steps.

MO2: existing virtual files may map to original mods; new files may go to Overwrite or a configured output mod. Display actual validated destination and avoid assuming all changes go to Overwrite. Never overwrite unapproved files.

## Current product direction

The agreed outfit-creation MVP and broad long-term SSEEdit compatibility goal are defined in [MVP.md](MVP.md). Where older proposals in this document differ, the MVP direction takes precedence. The UI mockup is a design prototype, not implemented application behavior.

## Implemented desktop layout

The desktop follows `mockups/outfit-editor.html`: header with its app menu, plugin selection table, record explorer, field table and status bar. Code is in `crates/sesp-desktop/src/views/`.

Differences from the mockup:

- A field is edited in a panel below the field table, not inline in its row. A previewed change shows **Apply to session** and **Reject** in a strip under that panel.
- The explorer has one group per record type.
- Copy forms open in place of the field table, not as a modal dialog.
- The explorer reads the EditorIDs and names of every record in a group, in the background, when the group is opened or a filter is typed.
- A record without a name says in the Name column where it is, in grey: an outdoor cell its grid position, such as `<19, 28>`, and a placed object or actor what it places and in which cell. A base from a master is shown as the master's name and the object ID, since masters are not read for this. The filter box does not search these texts.

## Plugin selection screen (2026-12-24)

Changed from the mockup at the user's request: a one-line header (plugin count and Data folder; load-order problems shown below it), a full-width filename search, an added **Selected** filter, a scroll bar on the plugin list, and double-click to tick and open a plugin. The EditorID search moved to its own bar, shown only once something is ticked.

## Record screen (2026-12-24)

Changed at the user's request to follow SSEEdit's hierarchy:

- Fields are a tree: record header, then each field with its values nested below. Models group their filename, information and alternate textures; armature, additional races and textures are groups. A link shows the EditorID, the in-game name in quotes, then the type and FormID of the record it leads to; until that is read, or when there is none, only the FormID. A condition is one line, `Function(parameters) = value`, with **OR** at the end when the next one is an alternative and the target in front when it is not the subject; the rows below give each part. Folding is kept while moving between records of a type, with **Expand all** and **Collapse all**.
- References show `EditorID [TYPE:FormID]`, including keywords and alternate textures, and each has its own **Open** link. FormIDs stay file-relative, unlike SSEEdit's load-order FormIDs.
- The open plugin's row in the explorer folds and unfolds. One plugin is loaded at a time.
- The explorer width and the edit panel height are changed by dragging the dividers. Sizes are not saved between launches.
- Long lists have an always visible scroll bar.
- Repeating subrecords are one row with the number of entries; each entry is numbered and opens to its values. A folded entry shows its first values.
- The explorer has FormID, Editor ID and Name columns. Name is the record's FULL text, with `*` for a session draft. Bytes that are not UTF-8 appear as replacement characters. A localized plugin shows the name from its string files in the app language, or in English; the string ID is shown when no file has it. Long text is cut off; widen the panel to see it. The filter matches all three columns, but only reads names and EditorIDs of groups that have been opened.

## Edit panel (2026-12-25)

Changed at the user's request, because the preview-then-apply buttons were confusing:

- Each field has one box per value with **Apply** (or Enter). Apply prepares the change, rechecks the file and drafts it in one step; Undo takes it back. Nothing is written to a plugin.
- **Reset** appears when the field has a draft and discards it. The previous value is shown as "Was:".
- Flags, armor type, keywords, search results and alternate texture entries apply on click.
- Asset paths are checked among loose files as they are typed. Archives are not checked.
- Raw bytes and the reference explanation are under **Advanced**.
- Copying records, removing unused masters and saving over the original keep their review step. Proposed AI edits will need approval when added.

## Changes and History tabs (2026-12-25)

Tabs above the record replace the separate draft list:

- **Fields**: the record and its editor, or the current result list.
- **Changes (n)**: what will be saved, grouped by plugin, one row per changed value with before and after. Click a record to open it. **Discard** drops that field's draft. **Save** prepares the plugin, then offers a new copy or saving over the original with a backup.
- **History**: every step this session, newest first. Click a step to return to it; steps after it stay listed as undone until a new change replaces them. The oldest steps are dropped after 128. History is not kept after the app closes, and saving over an original removes that plugin's steps.

The app menu keeps Undo, Redo and Discard all changes.

## Referenced by tab (2026-12-25)

The tab between Fields and Changes lists records that use the open record: EditorID and FormID, type, the fields that hold the reference, and plugin. Click a row to open it; **Back to source record** returns.

The search reads the saved files of the selected plugins and their masters, and only these record types: ARMO, ARMA, OTFT, LVLI, COBJ, FLST, CONT, NPC_ and RACE. It does not see unsaved changes, scripts, quests, other record types or config files, and the tab says so. An empty list is not proof that a record is unused. It stops at 200 results or 200,000 records and reports that the list is incomplete.


## Change marks (2026-12-25)

Bold means changed and not yet saved. In the field tree, a changed value and its parent rows are bold and tagged **changed**. In the record list, the changed record, its group and its plugin are bold with an orange dot. The marks disappear on Undo, Reset or saving over the original; saving a copy keeps them. Values that a restored backup, a copy or an approved suggestion brought are marked in the same way, compared with the plugin's file, and the record's heading says **not saved**. Fields that only the file has are named under the heading. In a record that is new, only the heading is marked.

A texture path that does not end in `.dds`, or a model path that does not end in `.nif`, is refused on Apply. An empty value is allowed. A file that is not found in the Data folder only warns, because it may be inside an archive.

## Editing in the row (2026-12-25)

Text, numbers, file paths and single references are typed in their row of the field tree. Double-click the value or select it and press F2. A pencil appears when the mouse is over a row that can be edited this way. The old value starts selected.

- **Enter** applies in one step, with the same checks and history as before. An unchanged value adds nothing.
- **Esc**, or a click elsewhere, cancels. Switching to another program keeps the edit open.
- A refused value stays in its box with the reason beside it.

Selecting such a field shows a short strip under the tree with the old value, the file check, **Reset** and **Advanced**. It has no input box, so a value has one place to edit it. The strip fits its text until its divider is dragged, and its height is kept separately from the full panel's. Keywords, body slots, flags and descriptions keep the full panel.

### Path list

Typing in a path row lists the folder being typed, under `Data\textures` or `Data\meshes`: folders first, then only `.dds` or `.nif` files. Up and Down move, Tab or a click takes an entry, and Enter takes the highlighted one. Taking a folder lists its contents; taking a file fills the box, and the next Enter applies it. Esc closes the list before it cancels the edit.

The list shows at most 200 entries from the first 20,000 in a folder and says when some are missing. It skips links, names with non-ASCII characters, and files inside BSA archives.

### Alternate textures

The 3D name, new texture and 3D index of every stored entry are edited in their rows; the texture is picked from the reference list below. The panel keeps **Remove** and **+ Add entry**. A list created in this session has no rows until it is saved, so its values are still edited in the panel of the model field. While original values are shown and the list has a change, its rows cannot be edited, because entry numbers may differ. Names with non-ASCII characters are not editable.

### Reference list

Race, armature, template armor, skin textures and additional races are picked in their row. The box starts with the current record's EditorID. Typing lists records of the right type from the plugin and its masters by EditorID, in-game name or FormID: FormID hits first, then whole matches, then texts that start with the typed text, then the rest, 50 at most. Up and Down move; Enter on a highlighted entry, Tab or a click applies it at once. Without a highlight, Enter applies the only match, or the only record with exactly that EditorID, name or eight-digit FormID; otherwise it asks for a pick.

The records are read once when the edit starts, skipping other record types by group size, and typing searches them in memory. Applying still checks the target against the whole file, which takes a moment for large masters. In-game names in localized plugins are searched when their string files are found.

### File symbols

Each path row is checked when the record opens, when its paths change and when the window becomes active again. Hovering shows the reason.

| Symbol | Meaning |
| --- | --- |
| ✓ green | Found as a loose file in Data |
| ! orange | Not found; it may be inside a BSA archive, which is not checked |
| ✕ red | Wrong file extension |
| ? gray | The path could not be checked |

## Sideways scrolling (2026-12-25)

The record list and the field table show a horizontal scroll bar while a row is wider than the pane. Shift and the mouse wheel, or a touchpad, also work. Column headings move with the rows. In the record list, Editor ID and Name are never cut off: they share spare room, and each is at least as wide as its longest shown text, so filtering can narrow them. In the field table, "changed" and "Open" stay at the right edge of the pane. Opening another record or editing a row returns the table to the left. The preview beside a folded row can still be cut off; unfold it to read everything.

## Plugin file header (2026-12-25)

Selecting a plugin in the record list shows its file header in the fields area, as SSEEdit does: flags, header version, record count, next object ID, author, description, masters and unknown fields. The heading shows the file's CRC32 and size. Author and description are edited in their rows like any other text; the other header fields are read-only.

A click on the name shows the header. The arrow, or a double click on the name, folds and unfolds the plugin. **Search** still opens the search page.

Right-clicking a plugin, or **Actions ▾** above its header, opens the plugin's menu with **Check unused masters**. It works for any listed plugin without opening it. The result, the preview of the cleaned plugin and applying it all happen in one modal window, and what was shown behind it does not change. The former buttons on the header and the search page are gone.

## Several open plugins (2026-12-25)

Any number of plugins can be unfolded in the record list at the same time, each with its own unfolded groups. Opening another plugin no longer closes the previous one. The arrow of a plugin that is already open, and its groups, fold and unfold without changing the right side; the first unfolding of a plugin opens it. Clicking a record in any open plugin shows it, and its right-click menu also opens it. The filter looks into every open plugin, folded ones included. Ctrl+click and Shift+click work inside one plugin at a time. A plugin that was only visited by following a link closes again afterwards.

## Selecting records and the record menu (2026-12-25)

A click opens a record. Ctrl+click adds or removes a record and Shift+click selects a range, both without opening anything. The head of the record list shows how many are selected. Rows hidden by a filter or a folded group are left out of every action.

Right-clicking a record opens a menu; a selection that contains the record is kept, any other record is selected alone. **Actions ▾** above the fields opens the same menu for the open record and replaces the former copy and match buttons.

- One record: **Copy as new record into**; **Copy as override into**; find matching records; referenced by; copy EditorID or FormID as text; discard its unsaved changes.
- Several records: **Copy as new record into** and **Copy as override into**, when all of them are armor, armor addons or texture sets (at most 128); copy EditorIDs or FormIDs as text, one per line; discard their unsaved changes.

An action on a record that is not open opens it first. Discarding can be undone, one field at a time.

## Copying records as new (2026-12-25)

One modal window copies one or several records. It replaces the three copy forms that used to appear in the fields area.

- **Copy to**: this plugin, another loaded plugin from a list, or a new plugin with a filename and a Light (ESL) flag.
- **New names**: every copy starts as the current EditorID plus `_Copy`. Text added before or after the names changes all of them, except names typed by hand. A name that is taken in the source or destination, or used twice, is marked at its row.
- **Also copy linked records** is off at first. Ticking it adds the armor addons and texture sets that the selected records use, directly or through an addon, when this plugin adds them itself. Each one shows what uses it and has its own box to leave it out; its link then keeps pointing to the original. A linked record that nothing copied uses any more is not copied. Records that cannot be added are listed with the reason.
- **Preview** shows, in the same window, the new records with their FormIDs, the links between them, the masters, and any links that could not be checked. **Back** keeps everything that was typed.
- **Add to <plugin>**, or **Add to plugin list** for a new plugin, applies the copy without writing a file; see "Unsaved plugins" below.

Links between copied records point to the copies. Links to records that are not copied keep pointing to the originals. Unsaved changes of the source and destination are included, so nothing has to be saved before copying.

## Copying records as override (2026-12-25)

**Copy as override into** opens the same window without the parts it does not need: no "this plugin", no new names and no linked records. It starts at another loaded plugin, or at a new plugin when no other one is loaded. The window says that the destination has to load after the source. The review lists the records with their FormIDs in the destination, the masters and the same button to add them.

## Unsaved plugins (2026-12-25)

Like in SSEEdit, copying does not write a file. The changed or new plugin stays in the list, is opened, and is marked **not saved** there, in its header and on the start page. New and changed records have a dot. The top bar counts the plugins to save.

- It behaves like any other plugin: open, search and edit its records, and copy more records into it or out of it.
- A copy is one step in **Changes** and **History** and can be undone and redone. Edits that it took over are listed with it, and undoing the copy brings them back as edits. Going through the steps does not leave the tab.
- The right-click menu adds **Save plugin** and **Discard changes**, or **Remove from the list** for a new plugin. Each asks in a small window first.
- Saving includes the plugin's edits. A new plugin becomes a file in the Data folder and never replaces one. An existing plugin is replaced after a backup. The undo steps of that plugin are cleared.
- Removing unused masters also stays in the session until the plugin is saved.
- **Discard all changes** asks first when plugins are not saved.
- The Data directory cannot be changed while a plugin is unsaved.

## Save window (2026-12-25)

One window saves everything. It opens from **Save** in the toolbar or the File menu (greyed out while there is nothing to save), Ctrl+S, **Save plugin** in a plugin's menu or header, and **Save** in the Changes tab.

- It lists every plugin with changes, with a checkbox, the number of changes, whether a file is created or replaced, and what was copied. Opened for one plugin, only that one is ticked.
- The result is shown in the same rows: where the plugin was saved, its backup, or why it was not saved. A failure does not stop the others, and that plugin keeps its changes.
- A plugin with edits only is saved in the same way, over its file with a backup. The record that was open is shown again afterwards. **Save a copy elsewhere** in the Changes tab still writes such a plugin to another folder.
- Closing the app with unsaved work opens the window as a question: **Cancel**, **Close without saving**, or **Save and close**. The app closes only when every ticked plugin was saved. Undone steps alone no longer keep it from closing.

## Restoring a backup (2026-12-25)

**Restore a backup** in a plugin's menu opens a window with the plugin's backups on the left, newest first, by local date and size. The newest one is picked at once. The right side says what restoring does compared with the plugin as it is now, unsaved edits included: which records are removed, changed or added back, changed masters, and how many unsaved edits are replaced.

Under each changed record, a small table lists only the values that differ: **Field**, **Now** and **After restoring**. Keywords, armatures and texture entries that are taken out or put in get a row each, with `(none)` on the other side. Links show the EditorID when it can be read. Long texts start near their first difference, and data without a readable form shows its bytes from there. A record whose values are the same but are stored in another way says so.

**Restore** makes the backup the plugin's content in the list, marked **not saved**, as one step in History that can be undone; undo also brings replaced edits back. Only saving writes the file, and keeps a backup of the version it replaces. A backup that is the same as the plugin has no **Restore** button.

## Settings and developer mode (2026-12-25)

**Settings** in the app menu opens a window. It has a switch for developer mode, says what the log files hold, and opens their folder. The same window has the **Language** choice.

Developer mode adds a panel above the status bar, over the whole width, so the open record stays where it is. Its top edge is dragged to resize it. **Log** lists the newest entries first; **Performance** shows memory use and, for each kind of work, how often it ran and its last, average and longest time. **Copy** copies the open tab as text for a bug report. The panel is closed with **✕** and opened again with F12 or **Developer** in the status bar, which also shows memory use. The mode is kept between starts; the size of the panel is not.

## Languages (2026-12-26)

The app is in English or Korean. **Language** in Settings offers **Same as Windows**, the default, and each language by its own name; a change applies at once. A message already on screen keeps its language until the next one.

Field and record type names are translated; the code is printed beside them as before. These stay in English: record types and field codes, EditorIDs, file paths, values taken from the record (such as flag and body slot names), logs, and answers to AI apps. Error reasons from the plugin engine are translated only when the language file lists the whole sentence.

### Adding or changing texts

English sentences in the code are the source, written as `tr!("…")`. `crates/sesp-desktop/locales/en.json` and `ko.json` list each sentence with what to show. To add a language, copy `en.json`, translate the right-hand side, and add one line to `LANGUAGES` in `language.rs`. Keep every `{name}` place. A test fails when a file lacks a sentence or a place.

## AI access (2026-12-25)

The top bar shows **AI access: on** or **off**. A click opens a window with the switch, how often an AI app has asked and when, and the steps and text for Claude Desktop. Access is off when the app starts.

While suggestions wait, the top bar also shows **Review suggestions** with their number. It never opens by itself, so it does not interrupt typing. The window groups suggestions by the reason the AI app gave, with **Now** and **New** for each, **Reject** and **Approve** per row, and **Decide later**, **Reject all** and **Approve all** below. Values are shown as they are, but hidden characters are spelled out.

## Plugins of the game (2026-12-25)

They have **read-only** beside their name in the record list. Their values cannot be typed into, the edit panel says how to change a record in another plugin instead, their menu has no restore or master commands, and **This plugin** is not offered when copying their records.

A suggested copy is one entry in **Review suggestions**: source and destination, each record with its new EditorID, links between the new records, masters, and in orange what needs attention, such as added masters or linked records that stay shared. The open record stays open after approving; a new plugin appears in the list, marked **not saved**.

## Menu bar and toolbar

Buttons and menu items have no trailing dots; only messages about work in progress do. Under the title bar are a menu bar (**File**, **Edit**, **View**, **Tools**, **Help**) with every app command and its shortcut, and a toolbar with the frequent ones: **Plugins**, **Save**, **Undo**, **Redo**, **Search**. Toolbar buttons have an icon and a label. A command that cannot run now stays in its place, greyed out. While a menu is open, moving onto another name shows that menu. Escape or a click elsewhere closes it. **Help** holds About. The icons are our own, in `crates/sesp-desktop/icons`. The app icon (three stacked layers, the top one amber) is `assets/sespstudio.svg`; `build.rs` puts `resources/sespstudio.ico` into the Windows program, for the file, the window and the taskbar.

## Shortcuts

Settings has a **General** and a **Shortcuts** page. Every command there can be given new keys, lose its keys or be reset, and **Reset all** restores the defaults. Keys used by another command or by text boxes are refused. A letter or digit needs Ctrl or Alt. While text is typed, only Save and the developer panel work, so Ctrl+Z in a box undoes the typing. The menu shows each command's keys.

Defaults: Save Ctrl+S, Undo Ctrl+Z, Redo Ctrl+Y, Edit the selected value F2, Developer panel F12. Plugins and Settings have none.

## Tab counts

Referenced by, Changes and History show how many they hold. The Referenced by count is found when a record is opened, without locking the screen: "…" while searching, "+" when the list is not complete, "?" when the search failed.

## Picking a record

There is one way to pick a record: a list of every record that may be chosen, narrowed by typing, taken by a click or with the arrows and Enter. Rows show it as a dropdown; the panels that add entries show it under their entries. No Search button. A panel that holds such a list opens full and scrolls.
