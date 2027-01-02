# What the tests cover

Made by `python scripts/test_scenarios.py` from the test code. Do not edit it; run the script again.

It shows what is tested, not what is missing: [FEATURE_MAP.md](FEATURE_MAP.md) says what should
work. A name is what its author promised. Only the checks show what is looked at.

517 tests, of which 60 are user stories.

## User stories

Each one starts the app in a simulated window and uses only the mouse and the keyboard. Names such as
`save-all` are the names of buttons in the code. Open a story to see its steps.

<details>
<summary>An armor gets addons an enchantment and an icon</summary>

`an_armor_gets_addons_an_enchantment_and_an_icon`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `PlateCuirass` (`ARMO`) of `Forge.esp`
- **Check:** the rows `run:MODL/` show `["PlateAA [ARMA:00000841]"]`
- *The list is shown once, not also as the record's own rows.*
- **Check:** the rows `MODL#` show `[""; 0]`
- **Check:** the rows `group:MODL` show `[""; 0]`
- *A second addon is added below, then the first is removed.*
- Click `field Armature`
- *The records to add are not cut off under the box.*
- **Check:** `add-entry-0` is on the screen; `add-entry-1` is on the screen
- Fill `pick-text` with `HeroAA`
- Click `add-entry-0`
- **Check:** the rows `run:MODL/1` show `["HeroAA [ARMA:00000842]"]`
- Click `remove-entry-0`
- **Check:** the rows `run:MODL/` show `["HeroAA [ARMA:00000842]"]`
- *The armor has no enchantment; its row is there to give it one.*
- Double-click `field Object Effect`
- Type `FireShield`
- Click `row-choice-0`
- **Check:** the rows `add:EITM` show `["FireShield [ENCH:00000843]"]`
- *The icon is a path, typed in its row.*
- Double-click `field Icon Image`
- Press `ctrl-a`
- Type `plate\new.dds`
- Press `enter`
- **Check:** the rows `ICON#1` show `["plate\\new.dds"]`
- Save everything
- **Check:** `saved(b"MODL")` is `0x842u32.to_le_bytes()`
- **Check:** `saved(b"EITM")` is `0x843u32.to_le_bytes()`
- **Check:** `saved(b"ICON")` is `plate\new.dds\0`
- Open the record `PlateCuirass` (`ARMO`) of `Forge.esp`
- **Check:** `app.signatures(0x840)` is `["EDID", "EITM", "ICON", "RNAM", "MODL", "DATA", "DNAM"]`
- *An addon takes extra races, which it starts without.*
- Open the record `PlateAA` (`ARMA`) of `Forge.esp`
- **Check:** the rows `run:MODL` show `["None"]`
- **Check:** the rows `MODL#` show `[""; 0]`
- Click `field Additional Races`
- Fill `pick-text` with `ElfRace`
- Click `add-entry-0`
- **Check:** the rows `run:MODL/` show `["ElfRace [RACE:00000825]"]`
- Save everything
- **Check:** in the file `Forge.esp`, `MODL` of `0x841` is `0x825u32.to_le_bytes()`

</details>

<details>
<summary>Buttons of an armor addon work on the Korean screen</summary>

`buttons_of_an_armor_addon_work_on_the_korean_screen`

- Start at the list of plugins
- Click `open-settings`
- Click `language-ko`
- Click `settings-done`
- Double-click `select Forge.esp`
- Open the record `PlateAA` (`ARMA`) of `Forge.esp`
- *The older body template is changed like the newer one.*
- Click `field 신체 슬롯`
- Click `body-slot-1`
- Click `armor-type-1`
- Click `field 남성 우선순위`
- Click `weight-slider-2`
- **Check:** the number of unsaved changes is `2`
- Save everything
- **Check:** in the file `Forge.esp`, `BODT` of `0x841` is `[6, 0, 0, 0, 16, 0, 0, 0, 1, 0, 0, 0]`
- **Check:** `app.saved("Forge.esp", 0x841, b"DNAM")[2]` is `2`

</details>

<details>
<summary>A texture set gets new slots and decal values</summary>

`a_texture_set_gets_new_slots_and_decal_values`

- Start at the list of plugins
- For each `value` in `[1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 0.5]`:
- Click `open-settings`
- Click `language-ko`
- Click `settings-done`
- Double-click `select Unused.esm`
- Open the record `Skin` (`TXST`) of `Unused.esm`
- *A later slot first, then an earlier one: each still lands in its place.*
- Double-click `field 환경`
- Press `ctrl-a`
- Type `skin\e.dds`
- Press `enter`
- **Check:** the number of unsaved changes is `1`
- Double-click `field 노멀/광택`
- Type `skin\x.png`
- Press `enter`
- **Check:** the number of unsaved changes is `1`
- Press `ctrl-a`
- Type `skin\n.dds`
- Press `enter`
- **Check:** the number of unsaved changes is `2`
- *Decal data: a number, the passes, which stop at 30, and a flag.*
- Double-click `field 최소 너비`
- Press `ctrl-a`
- Type `1.5`
- Press `enter`
- Double-click `field 시차 패스`
- Press `ctrl-a`
- Type `31`
- Press `enter`
- **Check:** the number of unsaved changes is `3`
- Press `escape`
- Click `field 데칼 플래그`
- Click `flag-choice-1`
- Save everything
- **Check:** `saved[..4]` is `1.5f32.to_le_bytes()`
- *The bits that have no name stay as they were.*
- **Check:** `saved[28..32]` is `[4, 0x73, 9, 9]`
- **Check:** in the file `Unused.esm`, `TX01` of `0x800` is `skin\n.dds\0`
- **Check:** in the file `Unused.esm`, `TX05` of `0x800` is `skin\e.dds\0`
- **Check:** `place(b"TX00") < place(b"TX01")`; `place(b"TX01") < place(b"TX05")`
- **Check:** `place(b"TX05") < place(b"DODT")`

</details>

<details>
<summary>The fields are filtered by name and value</summary>

`the_fields_are_filtered_by_name_and_value`

- Start at the list of plugins
- Click `open-settings`
- Click `language-ko`
- Click `settings-done`
- Double-click `select Forge.esp`
- Open the record `PlateAA` (`ARMA`) of `Forge.esp`
- *A folded group does not hide what the filter finds.*
- Click `collapse-fields`
- *English names are found on the Korean screen too.*
- Fill `field-filter-name` with `male`
- **Check:** `field 남성 우선순위` is on the screen
- **Check:** `field 여성 우선순위` is on the screen
- **Check:** `field Editor ID` is not on the screen
- Fill `field-filter-name` with `dnam`
- **Check:** `field 남성 우선순위` is not on the screen
- Click `keep-children`
- **Check:** `field 남성 우선순위` is on the screen
- Click `keep-children`
- Fill `field-filter-name` with `nothing here`
- **Check:** `field-filter-empty` is on the screen
- Click `field-filter-join`
- Fill `field-filter-value` with `PlateAA`
- **Check:** `field Editor ID` is on the screen
- *A changed value keeps its row, although it no longer matches.*
- Click `field-filter-clear`
- Fill `field-filter-value` with `PlateAA`
- Double-click `field Editor ID`
- Press `ctrl-a`
- Type `LightAA`
- Press `enter`
- **Check:** the number of unsaved changes is `1`
- **Check:** `field Editor ID` is on the screen
- *The filter stays on the next record, until it is cleared.*
- Open the record `PlateCuirass` (`ARMO`) of `Forge.esp`
- **Check:** `field Editor ID` is not on the screen
- **Check:** `keep-children` is on the screen
- Click `field-filter-clear`
- **Check:** `field-filter-empty` is not on the screen
- **Check:** `keep-children` is not on the screen
- **Check:** `field Editor ID` is on the screen

</details>

<details>
<summary>A link is picked from a dropdown of all records</summary>

`a_link_is_picked_from_a_dropdown_of_all_records`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardNpc` (`NPC_`) of `Forge.esp`
- *The ▾ opens the whole list without typing, with the value it has highlighted.*
- Click `open-list Race`
- **Check:** `ids.len() > 1`
- **Check:** `ids` is `sorted`
- *Enter on the current value changes nothing, and Escape needs one press.*
- Press `enter`
- **Check:** the number of unsaved changes is `0`
- Click `open-list Race`
- Press `escape`
- **Check:** `row-choice-0` is not on the screen
- *Typing narrows it; emptying the box lists everything again.*
- Click `open-list Race`
- Press `ctrl-a`
- Type `Elf`
- **Check:** `listed(&mut app).0` is `["ElfRace"]`
- Press `ctrl-a backspace`
- **Check:** `listed(&mut app).0` is `ids`
- Click `row-choice-{other}`
- **Check:** the number of unsaved changes is `1`
- **Check:** `app.values("") .iter() .any(|value| value.contains(&ids[other]))`

</details>

<details>
<summary>The apps commands are in the menu bar and toolbar</summary>

`the_apps_commands_are_in_the_menu_bar_and_toolbar`

- Start at the list of plugins
- *The toolbar is always there; what cannot run now is greyed out in its place.*
- For each `tool` in `[ "tool-plugins", "save-all-off", "tool-undo-off", "tool-redo-off", ]`:
  - **Check:** `tool` is on the screen
- Click `save-all-off`
- **Check:** `save-done` is not on the screen
- **Check:** `open-settings` is not on the screen
- *A name opens its menu; the name, Escape and a click elsewhere close it.*
- Click `bar-edit`
- **Check:** `undo-draft-off` is on the screen; `discard-drafts-off` is on the screen
- Click `bar-edit`
- **Check:** `undo-draft-off` is not on the screen
- Click `bar-tools`
- Press `escape`
- **Check:** `open-settings` is not on the screen
- Click `bar-tools`
- Click `select Forge.esp`
- **Check:** `open-settings` is not on the screen
- *Moving onto another name while a menu is open shows that menu, and the click that follows keeps it.*
- Click `bar-file`
- Click `bar-help`
- **Check:** `open-about` is on the screen; `choose-directory` is not on the screen
- Click `open-about`
- **Check:** `about-close` is on the screen; `open-about` is not on the screen
- Press `escape`
- **Check:** `about-close` is not on the screen
- Click `bar-help`
- Click `open-about`
- Click `about-close`
- **Check:** `about-close` is not on the screen
- Click `bar-view`
- **Check:** `menu-developer-panel-off` is on the screen
- Click `bar-tools`
- Click `open-settings`
- **Check:** `settings-done` is on the screen
- Click `settings-done`
- *The toolbar's buttons run their commands.*
- Double-click `select Forge.esp`
- Open the record `GuardHairline` (`HDPT`) of `Forge.esp`
- Double-click `field Name`
- Press `ctrl-a`
- Type `Steel`
- Press `enter`
- Click `tool-undo`
- **Check:** the number of unsaved changes is `0`
- Click `tool-redo`
- **Check:** the number of unsaved changes is `1`
- Click `save-all`
- **Check:** `"save-done") || app.sees("save-cancel"` is on the screen

</details>

<details>
<summary>The menu bar and toolbar are shown in Korean</summary>

`the_menu_bar_and_toolbar_are_shown_in_korean`

- Start at the list of plugins
- Click `bar-tools`
- Click `open-settings`
- Click `language-ko`
- Click `settings-done`
- Click `tool-plugins`
- Click `bar-file`
- **Check:** `choose-directory` is on the screen; `menu-save-off` is on the screen
- Press `escape`
- Click `bar-help`
- Click `open-about`
- **Check:** `about-close` is on the screen

</details>

<details>
<summary>A change is undone and redone with the keyboard</summary>

`a_change_is_undone_and_redone_with_the_keyboard`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardHairline` (`HDPT`) of `Forge.esp`
- Double-click `field Name`
- Press `ctrl-a`
- Type `Steel`
- Press `enter`
- **Check:** the rows `FULL#1` show `["Steel"]`
- Press `ctrl-z`
- **Check:** the rows `FULL#1` show `["경비병 머리선"]`
- **Check:** the number of unsaved changes is `0`
- Press `ctrl-y`
- **Check:** the rows `FULL#1` show `["Steel"]`
- *While text is typed, Ctrl+Z belongs to the box and leaves the record alone.*
- Double-click `field Name`
- Type `x`
- Press `ctrl-z`
- **Check:** the number of unsaved changes is `1`
- Press `escape`
- *A window that is asking for something keeps the keys too.*
- Click `bar-tools`
- Click `open-settings`
- Press `ctrl-z`
- **Check:** the number of unsaved changes is `1`

</details>

<details>
<summary>Shortcuts are changed in settings and kept</summary>

`shortcuts_are_changed_in_settings_and_kept`

- Start at the list of plugins
- Click `bar-tools`
- Click `open-settings`
- Click `settings-shortcuts`
- Click `shortcut undo`
- *Escape keeps the old keys and leaves the window open.*
- Press `escape`
- **Check:** `shortcut undo` is on the screen; `saved().is_empty()`
- *Keys of another command are refused, and the button goes on waiting.*
- Click `shortcut undo`
- Press `ctrl-s`
- **Check:** `saved().is_empty()`
- Press `ctrl-u`
- **Check:** `saved()["undo"]` is `ctrl-u`
- Click `shortcut plugins`
- Press `ctrl-p`
- Click `clear-shortcut redo`
- **Check:** `saved()["redo"]` is ``
- Click `settings-done`
- Double-click `select Forge.esp`
- Open the record `GuardHairline` (`HDPT`) of `Forge.esp`
- Double-click `field Name`
- Press `ctrl-a`
- Type `Steel`
- Press `enter`
- Press `ctrl-z`
- Press `ctrl-y`
- **Check:** the number of unsaved changes is `1`
- Press `ctrl-u`
- **Check:** the number of unsaved changes is `0`
- Press `ctrl-p`
- **Check:** `select Forge.esp` is on the screen
- Click `bar-tools`
- Click `open-settings`
- Click `settings-shortcuts`
- Click `reset-shortcut undo`
- **Check:** `!saved().contains_key("undo")`
- **Check:** `reset-shortcut undo` is not on the screen
- Click `reset-shortcuts`
- **Check:** `saved().is_empty()`
- Click `settings-general`
- **Check:** `developer-mode` is on the screen; `reset-shortcuts` is not on the screen

</details>

<details>
<summary>Buttons in table rows fit their text and line up</summary>

`buttons_in_table_rows_fit_their_text_and_line_up`

- Start at the list of plugins
- Click `select Forge.esp`
- Double-click `select Forge.esp`
- Open the record `GuardHairline` (`HDPT`) of `Forge.esp`
- Double-click `field Name`
- Press `ctrl-a`
- Type `Steel`
- Press `enter`
- Click `tab-changes`
- **Check:** `width(&mut app, "discard-session-draft-0") < px(80.)`
- Find `discard-session-draft-0` on the screen
- Find `open-session-draft-0` on the screen
- **Check:** `(button.y - record.y).abs() < px(1.)`

</details>

<details>
<summary>The tabs show how many records use it and how many steps</summary>

`the_tabs_show_how_many_records_use_it_and_how_many_steps`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardHairline` (`HDPT`) of `Forge.esp`
- *Counted when the record is opened, without going to the tab.*
- **Check:** `first.ends_with(')')`; `!first.contains('…')`
- **Check:** `steps(&mut app)` is `0`
- Double-click `field Name`
- Press `ctrl-a`
- Type `Steel`
- Press `enter`
- **Check:** `steps(&mut app)` is `1`
- Click `tab-referrers`
- **Check:** `label(&mut app)` is `first`
- **Check:** `first.ends_with(&shown.unwrap())`

</details>

<details>
<summary>An entry is added from the list with keys or a click</summary>

`an_entry_is_added_from_the_list_with_keys_or_a_click`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Open the record `DressAA` (`ARMA`) of `Outfit.esp`
- Click `field Alternate textures`
- Click `choose-new-alternate-texture`
- *Every record that may be added is listed before anything is typed.*
- **Check:** `all > 0`; `alternate-texture-suggestion-0` is on the screen
- Fill `pick-text` with `nothing like this`
- **Check:** `listed(&mut app)` is `0`
- Press `enter`
- **Check:** `remove-alternate-entry-1` is not on the screen
- Fill `pick-text` with `Text`
- Press `down`
- Press `up`
- Press `enter`
- **Check:** `remove-alternate-entry-1` is on the screen
- *The next list starts unfiltered.*
- Click `choose-new-alternate-texture`
- **Check:** `listed(&mut app)` is `all`

</details>

<details>
<summary>A Korean name is shown and changed</summary>

`a_korean_name_is_shown_and_changed`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardHairline` (`HDPT`) of `Forge.esp`
- **Check:** the rows `FULL#1` show `["경비병 머리선"]`
- *Another Korean name is typed in its row and saved as UTF-8.*
- Double-click `field Name`
- Press `ctrl-a`
- Type `강철 머리선 뷁`
- Press `enter`
- **Check:** the rows `FULL#1` show `["강철 머리선 뷁"]`
- **Check:** the number of unsaved changes is `1`
- Save everything
- **Check:** `name` is `"강철 머리선 뷁\0".as_bytes()`

</details>

<details>
<summary>Extra parts are added to and removed from a head part</summary>

`extra_parts_are_added_to_and_removed_from_a_head_part`

- Start at the list of plugins
- Double-click `select Forge.esp`
- *This one has none, and the row is there to add the first.*
- Open the record `ScoutHairline` (`HDPT`) of `Forge.esp`
- **Check:** the rows `group:Extra Parts` show `["None"]`
- Click `field Extra Parts`
- Fill `pick-text` with `GuardHairline`
- Click `add-keyword-0`
- Fill `pick-text` with `GuardHair`
- Click `add-keyword-0`
- **Check:** `shown.contains("[HDPT:00000811]")`
- **Check:** `shown.contains("[HDPT:00000810]")`
- **Check:** the number of unsaved changes is `1`
- *A part that is not in the file yet has nothing to follow.*
- Click `&button`
- **Check:** the open record is `Forge.esp ScoutHairline`
- **Check:** `app.status().contains("original values")`
- *The list of changes leads back to the parts.*
- Open the record `GuardHair` (`HDPT`) of `Forge.esp`
- Click `tab-changes`
- Click `open-session-draft-0`
- **Check:** the open record is `Forge.esp ScoutHairline`
- **Check:** `remove-keyword-1` is on the screen
- *An entry can be swapped in its row and removed in the panel.*
- Click `remove-keyword-1`
- Double-click `field #1`
- Press `ctrl-a`
- Type `GuardHair`
- Click `row-choice-0`
- **Check:** `shown.contains("[HDPT:00000810]")`
- Save everything
- **Check:** in the file `Forge.esp`, `HNAM` of `0x812` is `0x810u32.to_le_bytes()`
- *A saved part is followed like any other link.*
- Open the record `ScoutHairline` (`HDPT`) of `Forge.esp`
- Click `&button`
- **Check:** the open record is `Forge.esp GuardHair`
- *Removing the last one leaves the row, saying so.*
- Open the record `ScoutHairline` (`HDPT`) of `Forge.esp`
- Click `field Extra Parts`
- Click `remove-keyword-0`
- **Check:** the rows `group:Extra Parts` show `["None"]`
- **Check:** the number of unsaved changes is `1`

</details>

<details>
<summary>An NPC has its appearance edited</summary>

`an_npc_has_its_appearance_edited`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardNpc` (`NPC_`) of `Forge.esp`
- *What the face is made from says that it has to be exported again.*
- Click `field Race`
- **Check:** `facegen-note` is on the screen
- Click `field Height`
- **Check:** `facegen-note` is not on the screen
- Double-click `field Race`
- Press `ctrl-a`
- Type `ElfRace`
- Click `row-choice-0`
- Double-click `field Height`
- Press `ctrl-a`
- Type `1.05`
- Press `enter`
- Double-click `field Weight`
- Press `ctrl-a`
- Type `80`
- Press `enter`
- Double-click `field Red`
- Press `ctrl-a`
- Type `128`
- Press `enter`
- *Head parts are a list: add one, then remove the one it had.*
- **Check:** `app.values("Head Parts#1/")[0].contains("[HDPT:00000810]")`
- Click `field Head Parts`
- Fill `pick-text` with `GuardHairline`
- Click `add-keyword-0`
- Click `remove-keyword-0`
- For each `value` in `[ "ElfRace [RACE:00000825]", "1.05", "80", "128", "[HDPT:00000811]", ]`:
  - **Check:** `shown.contains(value)`
- **Check:** `!shown.contains("[HDPT:00000810]")`
- *The skills stand before the list and are still edited.*
- Double-click `field OneHanded`
- Press `ctrl-a`
- Type `70`
- Press `enter`
- Save everything
- **Check:** `saved(b"RNAM")` is `0x825u32.to_le_bytes()`
- **Check:** `saved(b"NAM6")` is `1.05f32.to_le_bytes()`
- **Check:** `saved(b"NAM7")` is `80.0f32.to_le_bytes()`
- **Check:** `saved(b"QNAM")[..4]` is `(128.0f32 / 255.0).to_le_bytes()`
- **Check:** `saved(b"PNAM")` is `0x811u32.to_le_bytes()`
- **Check:** `saved(b"DNAM")[0]` is `70`
- *With no head part left, the row is there to add one again.*
- Open the record `GuardNpc` (`NPC_`) of `Forge.esp`
- Click `field Head Parts`
- Click `remove-keyword-0`
- **Check:** the rows `group:Head Parts` show `["None"]`

</details>

<details>
<summary>Fields that an NPC lacks are added</summary>

`fields_that_an_npc_lacks_are_added`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardNpc` (`NPC_`) of `Forge.esp`
- For each `field` in `["add:WNAM", "add:SOFT", "add:FTST"]`:
  - **Check:** the rows `field` show `["None"]`
- *A field that the record has is not offered twice.*
- **Check:** `app.values("add:HCLF").is_empty()`
- Double-click `field Skin`
- Press `ctrl-a`
- Type `00000809`
- Click `row-choice-0`
- **Check:** the rows `add:WNAM` show `["GuardBoots [ARMO:00000809]"]`
- **Check:** the number of unsaved changes is `1`
- *The panel has no bytes to show: the ones at hand are another field's.*
- **Check:** `toggle-raw-bytes` is not on the screen
- *Choosing again replaces the choice, and Undo goes back one.*
- Double-click `field Skin`
- Press `ctrl-a`
- Type `0000080A`
- Click `row-choice-0`
- **Check:** `app.values("add:WNAM")[0].contains("[ARMO:0000080A]")`
- Click `undo-draft`
- **Check:** `app.values("add:WNAM")[0].contains("[ARMO:00000809]")`
- Double-click `field Sleeping outfit`
- Press `ctrl-a`
- Type `0000080C`
- Click `row-choice-0`
- Double-click `field Head texture`
- Press `ctrl-a`
- Type `00000813`
- Click `row-choice-0`
- **Check:** the number of unsaved changes is `3`
- *Reset takes one away again.*
- Click `reset-field`
- **Check:** the rows `add:FTST` show `["None"]`
- Double-click `field Head texture`
- Press `ctrl-a`
- Type `00000813`
- Click `row-choice-0`
- *The list of changes leads back to the added field.*
- Open the record `GuardHair` (`HDPT`) of `Forge.esp`
- Click `tab-changes`
- Click `open-session-draft-0`
- **Check:** the open record is `Forge.esp GuardNpc`
- **Check:** the rows `"add:SOFT").len(` show `1`
- Save everything
- **Check:** `saved(b"WNAM")` is `0x809u32.to_le_bytes()`
- **Check:** `saved(b"SOFT")` is `0x80Cu32.to_le_bytes()`
- **Check:** `saved(b"FTST")` is `0x813u32.to_le_bytes()`
- *They are ordinary fields now, each in its place.*
- Open the record `GuardNpc` (`NPC_`) of `Forge.esp`
- **Check:** `app.values("add:").is_empty()`
- **Check:** `at("RNAM") < at("WNAM")`; `at("WNAM") < at("AIDT")`
- **Check:** `at("DOFT") < at("SOFT")`; `at("SOFT") < at("FTST")`
- **Check:** `at("FTST") < at("QNAM")`

</details>

<details>
<summary>An NPC gets factions spells and items</summary>

`an_npc_gets_factions_spells_and_items`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardNpc` (`NPC_`) of `Forge.esp`
- *The record has none of the three lists; each has its row all the same.*
- For each `list` in `["run:SNAM", "run:SPLO", "run:CNTO"]`:
  - **Check:** the rows `list` show `["None"]`
- Click `field Factions`
- Fill `pick-text` with `GuardFaction`
- Click `add-entry-0`
- **Check:** the rows `run:SNAM/` show `["GuardFaction [FACT:00000830]", "0"]`
- Double-click `field Rank`
- Press `ctrl-a`
- Type `2`
- Press `enter`
- **Check:** `app.values("run:SNAM/")[1]` is `2`
- Click `field Actor Effects`
- Fill `pick-text` with `Flames`
- Click `add-entry-0`
- **Check:** the rows `run:SPLO/` show `["Flames [SPEL:00000832]"]`
- Click `field Inventory`
- Fill `pick-text` with `IngotIron`
- Click `add-entry-0`
- Click `field Inventory`
- Fill `pick-text` with `Leather`
- Click `add-entry-0`
- *Room for both entries' rows above the panel.*
- Drag `editor-divider` by `gpui::point(px(0.), px(300.))`
- Double-click `field Count`
- Press `ctrl-a`
- Type `5`
- Press `enter`
- *Of rows with one name, the one drawn last is pressed: the second entry's.*
- **Check:** the rows `run:CNTO/0` show `["IngotIron [MISC:00000801]", "1"]`
- **Check:** the rows `run:CNTO/1` show `["Leather [MISC:00000802]", "5"]`
- *A count of nothing is refused.*
- Double-click `field Count`
- Press `ctrl-a`
- Type `0`
- Press `enter`
- **Check:** `app.values("run:CNTO/1")[1]` is `5`
- Press `escape`
- Drag `editor-divider` by `gpui::point(px(0.), px(-300.))`
- **Check:** the number of unsaved changes is `3`
- *An entry is swapped in its row and keeps its count.*
- Double-click `field #2`
- Press `ctrl-a`
- Type `LeatherStrips`
- Click `row-choice-0`
- **Check:** the rows `run:CNTO/1` show `["LeatherStrips [MISC:00000803]", "5"]`
- Click `undo-draft`
- **Check:** the rows `run:CNTO/1` show `["Leather [MISC:00000802]", "5"]`
- *Reset puts the whole list back.*
- Click `field Actor Effects`
- Click `reset-field`
- **Check:** the rows `run:SPLO` show `["None"]`
- Click `undo-draft`
- **Check:** the rows `run:SPLO/` show `["Flames [SPEL:00000832]"]`
- *The list of changes leads back to the list.*
- Open the record `GuardHair` (`HDPT`) of `Forge.esp`
- Click `tab-changes`
- Click `open-session-draft-0`
- **Check:** the open record is `Forge.esp GuardNpc`
- Save everything
- **Check:** `saved(b"SNAM")` is `[0x30, 0x08, 0, 0, 2, 0, 0, 0]`
- **Check:** `saved(b"SPCT")` is `1u32.to_le_bytes()`
- **Check:** `saved(b"SPLO")` is `0x832u32.to_le_bytes()`
- **Check:** `saved(b"COCT")` is `2u32.to_le_bytes()`
- **Check:** `saved(b"CNTO")` is `[1, 8, 0, 0, 1, 0, 0, 0]`
- Open the record `GuardNpc` (`NPC_`) of `Forge.esp`
- **Check:** `at("ACBS") < at("SNAM")`; `at("SNAM") < at("RNAM")`
- **Check:** `at("RNAM") < at("SPCT")`; `at("SPCT") < at("SPLO")`
- **Check:** `at("SPLO") < at("COCT")`; `at("COCT") < at("CNTO")`
- **Check:** `at("CNTO") < at("AIDT")`
- *Removing every entry takes the count away with them.*
- Click `field Inventory`
- Click `remove-entry-1`
- Click `remove-entry-0`
- **Check:** the rows `run:CNTO` show `["None"]`
- Save everything
- Open the record `GuardNpc` (`NPC_`) of `Forge.esp`
- **Check:** `!order.iter().any(|one| one == "COCT" || one == "CNTO")`

</details>

<details>
<summary>An NPC has its name stats and flags edited</summary>

`an_npc_has_its_name_stats_and_flags_edited`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardNpc` (`NPC_`) of `Forge.esp`
- Double-click `field Name`
- Press `ctrl-a`
- Type `Watch woman`
- Press `enter`
- Double-click `field Short Name`
- Press `ctrl-a`
- Type `Watch`
- Press `enter`
- Double-click `field Level`
- Press `ctrl-a`
- Type `12`
- Press `enter`
- Double-click `field Health Offset`
- Press `ctrl-a`
- Type `-10`
- Press `enter`
- *Flags are clicked, each list of them on its own row.*
- Click `field Flags`
- *The last of the 32 flags is inside the window too, not off its right edge.*
- **Check:** `flag-choice-2147483648` is on the screen
- Click `flag-choice-2`
- Click `field Template Flags`
- Click `flag-choice-2`
- Click `field Aggression`
- Click `value-choice-1`
- Click `field Assistance`
- Click `value-choice-2`
- Double-click `field OneHanded`
- Press `ctrl-a`
- Type `70`
- Press `enter`
- Double-click `field Class`
- Press `ctrl-a`
- Type `GuardScout`
- Click `row-choice-0`
- For each `value` in `[ "Watch woman", "Female, Essential", "Stats", "Aggressive", "Helps Friends and Allies", "-10", "70", "GuardScout [CLAS:00000822]", ]`:
  - **Check:** `shown.contains(value)`
- *With the level taken from the player, the number is a multiplier.*
- Click `field Flags`
- Click `flag-choice-128`
- *As in SSEEdit, 12 is below the smallest multiplier and becomes 0.1.*
- **Check:** the rows `ACBS#1/Level` show `["0.1"]`
- Double-click `field Level Mult`
- Press `ctrl-a`
- Type `50`
- Press `enter`
- **Check:** the rows `ACBS#1/Level` show `["10"]`
- Double-click `field Level Mult`
- Press `ctrl-a`
- Type `1.5`
- Press `enter`
- **Check:** the rows `ACBS#1/Level` show `["1.5"]`
- Save everything
- **Check:** `saved(b"FULL")` is `Watch woman\0`
- **Check:** `saved(b"SHRT")` is `Watch\0`
- **Check:** `saved(b"CNAM")` is `0x822u32.to_le_bytes()`
- **Check:** `configuration[..4]` is `0x83u32.to_le_bytes()`
- **Check:** `configuration[8..10]` is `1500u16.to_le_bytes()`
- **Check:** `configuration[18..20]` is `2u16.to_le_bytes()`
- **Check:** `configuration[20..22]` is `(-10i16).to_le_bytes()`
- **Check:** `saved(b"AIDT")[..8]` is `[1, 0, 50, 0, 0, 2, 0, 0]`
- **Check:** `saved(b"DNAM")[..2]` is `[70, 15]`

</details>

<details>
<summary>A head part is edited row by row</summary>

`a_head_part_is_edited_row_by_row`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardHair` (`HDPT`) of `Forge.esp`
- Double-click `field Name`
- Press `ctrl-a`
- Type `Watch hair`
- Press `enter`
- *Flags are set one by one and the type is one of a list.*
- Click `field Flags`
- Click `flag-choice-2`
- Click `flag-choice-4`
- Click `field Type`
- Click `value-choice-4`
- **Check:** the number of unsaved changes is `3`
- *A link takes another record from the list.*
- Double-click `field Texture Set`
- Press `ctrl-a`
- Type `HairBlack`
- Click `row-choice-0`
- *The parts are numbered too, so they are folded away to reach the extra part.*
- Double-click `field Parts`
- *Double-clicking a heading opens no box for the field selected before.*
- **Check:** `app.view .read_with(app.cx, |view, _| view.view.row_edit.is_none())`
- Double-click `field #1`
- Press `ctrl-a`
- Type `Scout`
- Click `row-choice-0`
- Double-click `field Parts`
- *A morph file has to be one.*
- Double-click `field Filename`
- Press `ctrl-a`
- Type `guard\short.nif`
- Press `enter`
- **Check:** `app.status().contains(".tri")`
- Press `escape`
- Double-click `field Filename`
- Press `ctrl-a`
- Type `guard\short.tri`
- Press `enter`
- Click `field Part Type`
- Click `value-choice-2`
- For each `value` in `[ "Watch hair", "Facial Hair", "HairBlack [TXST:00000814]", "ScoutHairline [HDPT:00000812]", "guard\\short.tri", "Chargen Morph", ]`:
  - **Check:** `shown.contains(value)`
- Save everything
- **Check:** `saved(b"FULL")` is `Watch hair\0`
- **Check:** `saved(b"DATA")` is `[3]`
- **Check:** `saved(b"PNAM")` is `4u32.to_le_bytes()`
- **Check:** `saved(b"TNAM")` is `0x814u32.to_le_bytes()`
- **Check:** `saved(b"HNAM")` is `0x812u32.to_le_bytes()`
- **Check:** `saved(b"NAM1")` is `guard\short.tri\0`
- **Check:** `saved(b"NAM0")` is `2u32.to_le_bytes()`

</details>

<details>
<summary>Change a weight save it and restore the backup</summary>

`change_a_weight_save_it_and_restore_the_backup`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- **Check:** `save-all` is not on the screen
- Change `Weight` to `2.5`
- *Nothing is written before saving.*
- **Check:** the file `Outfit.esp` is as it was at the start
- Click `save-all`
- Click `save-ticked`
- **Check:** `weight(&app.saved("Outfit.esp", 0x0100_0800, b"DATA"))` is `2.5`
- **Check:** `backups.len()` is `1`
- **Check:** `fs::read(&backups[0]).unwrap()` is `original`
- Click `save-done`
- **Check:** `save-all` is not on the screen; `save-done` is not on the screen
- *The backup comes back as an unsaved change, and only saving writes it.*
- Right-click `plugin Outfit.esp`
- Click `menu-restore`
- Click `backup-0`
- *It says which value changes, before anything does.*
- **Check:** `restores Value and weight · Weight: 2.5 → 4` is on the screen
- Click `restore-picked`
- **Check:** the file `Outfit.esp` is `changed`
- *The record and the value that came back are marked, and nothing else.*
- Open the record `Dress` (`ARMO`) of `Outfit.esp`
- **Check:** `record-not-saved` is on the screen
- **Check:** the fields marked as changed: `["Value and weight", "Weight"]`
- **Check:** `changed Value and weight` is on the screen
- *An edit on top of it is marked as well, and undo takes both away.*
- Change `Value` to `60`
- **Check:** the fields marked as changed: `["Value and weight", "Value", "Weight"]`
- Click `undo-draft`
- **Check:** the fields marked as changed: `["Value and weight", "Weight"]`
- Click `undo-draft`
- Open the record `Dress` (`ARMO`) of `Outfit.esp`
- **Check:** `record-not-saved` is not on the screen; `app.marked().is_empty()`
- Click `redo-draft`
- Open the record `Dress` (`ARMO`) of `Outfit.esp`
- **Check:** `record-not-saved` is on the screen
- Press `ctrl-s`
- Click `save-ticked`
- **Check:** the file `Outfit.esp` is as it was at the start
- **Check:** `app.backups().len()` is `2`
- Click `save-done`
- Open the record `Dress` (`ARMO`) of `Outfit.esp`
- **Check:** `record-not-saved` is not on the screen; `app.marked().is_empty()`

</details>

<details>
<summary>Copy a dress with what it uses into a new plugin</summary>

`copy_a_dress_with_what_it_uses_into_a_new_plugin`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Right-click `record Outfit.esp Dress`
- Click `menu-copy`
- Click `copy-to-new`
- Click `new-file-name`
- Type `Red Dress`
- Click `copy-linked-records`
- Click `copy-preview`
- Click `copy-save`
- *The new plugin is listed, and there is no file yet.*
- **Check:** `plugin Red Dress.esp` is on the screen
- **Check:** `!app.data.path().join("Red Dress.esp").exists()`
- Open the record `DressText_Copy` (`TXST`) of `Red Dress.esp`
- Change `Diffuse` to `dress\red.dds`
- Click `save-all`
- Click `save-ticked`
- Click `save-done`
- *The dress uses the new addon, and that uses the new textures.*
- **Check:** in the file `Red Dress.esp`, `TX00` of `texture` is `dress\red.dds\0`
- **Check:** the file `Outfit.esp` is as it was at the start
- **Check:** `app.backups().is_empty()`

</details>

<details>
<summary>An AI app suggests and the user decides</summary>

`an_ai_app_suggests_and_the_user_decides`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- **Check:** `ask(&base, lighter.clone()).is_err()`
- Click `ai-access`
- Click `ai-toggle`
- Click `ai-done`
- **Check:** `matches!(ask(&base, lighter), Ok(Reply::Data(_)))`
- An AI app asks the app
- **Check:** `matches!(copied, Ok(Reply::Data(_)))`
- Click `review-suggestions`
- Click `reject-2`
- Click `approve-1`
- **Check:** `approve-all` is on the screen; `approve-1` is not on the screen
- Click `approve-all`
- Click `review-done`
- **Check:** `plugin Red.esp` is on the screen; `review-suggestions` is not on the screen
- *Taking the copy back leaves the approved value.*
- Click `undo-draft`
- **Check:** `plugin Red.esp` is not on the screen
- **Check:** the file `Outfit.esp` is as it was at the start
- Click `save-all`
- Click `save-ticked`
- **Check:** `(weight(&saved), saved[0])` is `(1., 50)`

</details>

<details>
<summary>Closing with unsaved changes asks first</summary>

`closing_with_unsaved_changes_asks_first`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Change `Name` to `Day Dress`
- **Check:** `!app.cx.simulate_close()`
- Click `save-cancel`
- **Check:** in the file `Outfit.esp`, `FULL` of `0x0100_0800` is `Night Dress\0`
- **Check:** `save-all` is on the screen

</details>

<details>
<summary>Saving while closing writes the change</summary>

`saving_while_closing_writes_the_change`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Change `Name` to `Day Dress`
- **Check:** `!app.cx.simulate_close()`
- Find `save-ticked` on the screen
- Click there
- **Check:** in the file `Outfit.esp`, `FULL` of `0x0100_0800` is `Day Dress\0`
- **Check:** `app.cx.windows().is_empty()`

</details>

<details>
<summary>A plugin of the game cannot be typed into</summary>

`a_plugin_of_the_game_cannot_be_typed_into`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Click `arrow Skyrim.esm`
- Open the record `DefaultRace` (`RACE`) of `Skyrim.esm`
- Double-click `field Editor ID`
- Type `Mine`
- Press `enter`
- **Check:** `save-all` is not on the screen
- Right-click `plugin Skyrim.esm`
- **Check:** `menu-restore` is not on the screen

</details>

<details>
<summary>A type that is only shown has named values that cannot be typed into</summary>

`a_type_that_is_only_shown_has_named_values_that_cannot_be_typed_into`

- Start at the list of plugins
- Double-click `select Arrows.esp`
- Open the record `Arrow` (`AMMO`) of `Arrows.esp`
- **Check:** the open record is `Arrows.esp Arrow`
- For each `field` in `["Sound - Pick Up", "Damage", "Value"]`:
  - **Check:** `field {field}` is on the screen
- Double-click `field Damage`
- Type `99`
- Press `enter`
- **Check:** `save-all` is not on the screen
- **Check:** the number of unsaved changes is `0`

</details>

<details>
<summary>A record far down a large group is found by its editor ID</summary>

`a_record_far_down_a_large_group_is_found_by_its_editor_id`

- Start at the list of plugins
- Double-click `select Arrows.esp`
- Fill `tree-filter` with `Arrow5001`
- Click `record Arrows.esp Arrow5001`
- **Check:** the open record is `Arrows.esp Arrow5001`

</details>

<details>
<summary>Cells and placed records without names say where they are</summary>

`cells_and_placed_records_without_names_say_where_they_are`

- Start at the list of plugins
- Double-click `select World.esp`
- *What stands in cells has no list of its own.*
- **Check:** `group World.esp REFR` is not on the screen
- Click `group World.esp CELL`
- Click `open World.esp 00000010`
- Click `folder World.esp Temporary`
- **Check:** `told` is `["<19, 28>", "Wall [STAT:00000012]"]`
- *Opening the record inside works as anywhere else, and folding hides it.*
- Click `record World.esp `
- Click `folder World.esp Temporary`
- **Check:** `told` is `["<19, 28>"]`

</details>

<details>
<summary>Cells stand in blocks and worlds as they do in the file</summary>

`cells_stand_in_blocks_and_worlds_as_they_do_in_the_file`

- Start at the list of plugins
- Double-click `select Maps.esp`
- *Interior cells are listed by block and sub-block.*
- Click `group Maps.esp CELL`
- Click `folder Maps.esp Block 5`
- Click `folder Maps.esp Sub-Block 9`
- Click `open Maps.esp 00000020`
- Click `folder Maps.esp Persistent`
- *Every level stands one step further in than the one that holds it.*
- Find `name` on the screen
- *Arrows of records are wider than those of folders, so compare left edges.*
- For each `at` in `1..left.len()`:
  - **Check:** `(step - 16.).abs() < 1.5`
- Click `record Maps.esp DoorInBathroom`
- **Check:** the open record is `Maps.esp DoorInBathroom`
- Click `folder Maps.esp Temporary`
- **Check:** `record Maps.esp TowelOnFloor` is on the screen
- *Outdoor cells are inside their world, not in the list of cells.*
- **Check:** `record Maps.esp Beach` is not on the screen
- Click `group Maps.esp WRLD`
- Double-click `record Maps.esp Island`
- Click `folder Maps.esp Block -1, 0`
- Click `folder Maps.esp Sub-Block -1, 2`
- **Check:** `record Maps.esp Beach` is on the screen
- Click `open Maps.esp 00000031`
- Click `folder Maps.esp Visible when distant`
- **Check:** `record Maps.esp Lighthouse` is on the screen
- *A search lists matches by type, wherever they stand.*
- Fill `tree-filter` with `lighthouse`
- **Check:** `group Maps.esp REFR` is on the screen
- **Check:** `record Maps.esp Lighthouse` is on the screen
- *Clearing it leaves what was open as it was.*
- Click `tree-filter`
- Press `ctrl-a backspace`
- **Check:** `record Maps.esp TowelOnFloor` is on the screen
- *It stays open beside another plugin and after being worked on again.*
- Click `plugin Maps.esp`
- **Check:** `record Maps.esp Lighthouse` is on the screen

</details>

<details>
<summary>Lists inside a record open and close as groups</summary>

`lists_inside_a_record_open_and_close_as_groups`

- Start at the list of plugins
- Double-click `select Lists.esp`
- Open the record `Chest` (`CONT`) of `Lists.esp`
- **Check:** `chest.iter().any(|row| row == "Items 2 entries")`
- **Check:** `chest.iter().any(|row| row.starts_with(" #1 "))`
- *Folded away, a list takes one row.*
- **Check:** `folded >= 6`
- Open the record `Potion` (`ALCH`) of `Lists.esp`
- For each `row` in `["Effects 2 entries", " Conditions 2 entries"]`:
  - **Check:** `potion.iter().any(|it| it.starts_with(row))`
- Open the record `Guard` (`OTFT`) of `Lists.esp`
- For each `row` in `["Items 2 entries", " #1", " #2"]`:
  - **Check:** `guard.iter().any(|it| it.starts_with(row))`

</details>

<details>
<summary>Parts of a quest stand inside their stage and alias</summary>

`parts_of_a_quest_stand_inside_their_stage_and_alias`

- Start at the list of plugins
- Double-click `select Lists.esp`
- Open the record `Errand` (`QUST`) of `Lists.esp`
- For each `row` in `[ "Stages", "Aliases", " #1 Reference Alias", " #2 Location Alias", ]`:
  - **Check:** `rows.iter() .any(|it| it.trim_start_matches(' ') == row.trim_start())`

</details>

<details>
<summary>A placed object says what it is and where it stands</summary>

`a_placed_object_says_what_it_is_and_where_it_stands`

- Start at the list of plugins
- Double-click `select Lists.esp`
- Open the record `AppleOnTable` (`REFR`) of `Lists.esp`
- For each `part` in `[ "Apple \"Red apple\" [MISC:00000801]", "Position X: 10", "Rotation Z: 180", ]`:
  - **Check:** `rows.iter().any(|row| row.contains(part))`

</details>

<details>
<summary>Links in a record show what they lead to</summary>

`links_in_a_record_show_what_they_lead_to`

- Start at the list of plugins
- Double-click `select Lists.esp`
- Open the record `Chest` (`CONT`) of `Lists.esp`
- **Check:** `told(&chest, "Apple \"Red apple\" [MISC:00000801]")`
- **Check:** `told(&chest, "Bread [MISC:00000802] · 1")`
- *A list of links names every one of them.*
- Open the record `Guard` (`OTFT`) of `Lists.esp`
- **Check:** `told(&guard, "Boots [ARMO:00000805]")`
- *Each link says the type of the record it leads to. Bread is not something an outfit can hold, so it is not named as if it were.*
- **Check:** `told(&guard, "[MISC:00000802]")`

</details>

<details>
<summary>Conditions say what they check</summary>

`conditions_say_what_they_check`

- Start at the list of plugins
- Double-click `select Lists.esp`
- Open the record `Potion` (`ALCH`) of `Lists.esp`
- For each `row` in `[ ": GetIsID(Guard) = 1 OR", ": Reference: GetScriptVariable(00000014, \"::count_var\") >= Boots", "Function: GetIsID", "Comparison: >= Boots [ARMO:00000805]", "Parameter #1: Guard [OTFT:00000804]", …`:
  - **Check:** `potion.iter().any(|it| it.ends_with(row))`
- Click `open-settings`
- Click `language-ko`
- Click `settings-done`
- **Check:** `korean.iter().any(|it| it == "함수: GetIsID")`

</details>

<details>
<summary>Names from string files follow the chosen language</summary>

`names_from_string_files_follow_the_chosen_language`

- Start at the list of plugins
- Double-click `select Words.esp`
- Open the record `Blade` (`WEAP`) of `Words.esp`
- **Check:** `names(&mut app)` is `["Sword"]`
- Click `open-settings`
- Click `language-ko`
- Click `settings-done`
- **Check:** `names(&mut app)` is `["검"]`

</details>

<details>
<summary>Unfolding another plugin stays on the record screen</summary>

`unfolding_another_plugin_stays_on_the_record_screen`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- *Look at the screen before the plugin has been read.*
- **Check:** `view.loading`
- **Check:** `!list`; `waiting > 0`
- **Check:** `group Skyrim.esm KYWD` is on the screen; `reading-plugin` is not on the screen

</details>

<details>
<summary>Plugins are filtered ticked and searched</summary>

`plugins_are_filtered_ticked_and_searched`

- Start at the list of plugins
- **Check:** `select Outfit.esp` is on the screen; `load-selected` is not on the screen
- Click `select-all`
- Click `select-none`
- Click `filter-errors`
- **Check:** `select Outfit.esp` is not on the screen
- Click `filter-active`
- Click `filter-all`
- Click `select Patch.esp`
- Click `filter-selected`
- *What a ticked plugin needs is loaded with it.*
- **Check:** `select Outfit.esp` is on the screen; `select Unused.esm` is on the screen
- Fill `find-text` with `Dress`
- Click `search-selection-editor-ids`
- Click `result 0`
- **Check:** `app.shown().contains("Dress")`
- Click `back-selection-results`
- Click `search-first-selection-batch`
- Click `selection-back-plugins`
- Click `back-to-records`
- Click `toolbar-plugins`
- Click `load-selected`
- **Check:** `app.shown().starts_with("Patch.esp")`

</details>

<details>
<summary>Records are found by name and form ID</summary>

`records_are_found_by_name_and_form_id`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Click `tree-search`
- Fill `find-form-id` with `01000801`
- Click `search-all-form-ids`
- Click `result 0`
- **Check:** the open record is `Outfit.esp DressAA`
- Click `tree-search`
- Click `back-form-search`
- Click `tree-search`
- Fill `find-text` with `DressText`
- Click `search-all-editor-ids`
- Click `result 0`
- **Check:** the open record is `Outfit.esp DressText`
- Click `tree-search`
- Click `back-plugin-search`
- Click `tree-search`
- *Or by type.*
- Fill `find-form-id` with ``
- Click `result {armors}`
- Fill `find-text` with `Dress`
- Click `search-editor-id`
- Click `clear-editor-results`
- Fill `find-form-id` with `nonsense`
- **Check:** `result 0` is not on the screen
- Fill `find-form-id` with `01000800`
- Click `result 0`
- **Check:** the open record is `Outfit.esp Dress`

</details>

<details>
<summary>Links are followed in both directions</summary>

`links_are_followed_in_both_directions`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Open the record `DressAA` (`ARMA`) of `Outfit.esp`
- Click `tab-referrers`
- Click `open-referrer-0`
- **Check:** the open record is `Outfit.esp Dress`
- Click `tab-fields`
- Click `overview-back-reference`
- **Check:** the open record is `Outfit.esp DressAA`
- Click `record-actions`
- Click `menu-referrers`
- **Check:** `open-referrer-0` is on the screen
- Click `tab-fields`
- Click `collapse-fields`
- **Check:** `field Texture` is not on the screen
- Click `expand-fields`
- Drag `explorer-divider` by `gpui::point(px(80.), px(0.))`
- **Check:** `width.is_some()`

</details>

<details>
<summary>Two versions of a record are compared</summary>

`two_versions_of_a_record_are_compared`

- Start at the list of plugins
- Click `select Patch.esp`
- Double-click `select Outfit.esp`
- Open the record `Dress` (`ARMO`) of `Outfit.esp`
- Right-click `record Outfit.esp Dress`
- Click `menu-matches`
- Click `result {patched}`
- For each `row` in `0..4`:
  - Click `result {row}`
- Click `toggle-comparison-drafts`
- Click `inspect-compared-record`
- **Check:** the open record is `Patch.esp Dress`
- Click `back-override-results`
- Click `overrides-back-record`
- **Check:** the open record is `Outfit.esp Dress`

</details>

<details>
<summary>Texture lists are extended and made</summary>

`texture_lists_are_extended_and_made`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Open the record `DressAA` (`ARMA`) of `Outfit.esp`
- Click `field Alternate textures`
- Click `choose-new-alternate-texture`
- Fill `pick-text` with `nothing like this`
- **Check:** `alternate-texture-suggestion-0` is not on the screen
- Fill `pick-text` with `DressText`
- Click `alternate-texture-suggestion-0`
- **Check:** `remove-alternate-entry-1` is on the screen
- Click `remove-alternate-entry-1`
- **Check:** `remove-alternate-entry-1` is not on the screen
- *The dress on the ground has no list yet.*
- Open the record `Dress` (`ARMO`) of `Outfit.esp`
- Click `field Model filename`
- Drag `editor-divider` by `gpui::point(px(0.), px(-200.))`
- Click `choose-new-alternate-texture`
- Fill `pick-text` with `DressText`
- Click `alternate-texture-suggestion-0`
- Click `edit-alternate-entry-0`
- Fill `alternate-value-0` with `Ground`
- Click `apply-alternate-0`
- Fill `alternate-value-1` with `2`
- Click `apply-alternate-1`
- Click `choose-alternate-texture-0`
- Click `back-overview-fields`
- Save everything
- **Check:** `list` is `expected`

</details>

<details>
<summary>A weapon is renamed and balanced in its rows</summary>

`a_weapon_is_renamed_and_balanced_in_its_rows`

- Start at the list of plugins
- Double-click `select Armory.esp`
- Open the record `Sword` (`WEAP`) of `Armory.esp`
- Change `Name` to `Steel sword`
- Change `Speed` to `1.25`
- Change `Reach` to `0.75`
- Change `Stagger` to `0.5`
- Change `Value` to `40`
- Change `% Mult` to `1.5`
- *Picked from the list with the mouse.*
- Double-click `field Attack Sound`
- Press `ctrl-a`
- Type `SwingNe`
- Click `row-choice-0`
- *A folder in the list of paths opens, and a file is taken.*
- Double-click `field Model`
- Press `ctrl-a`
- Type `bla`
- Click `row-choice-0`
- Click `row-choice-0`
- Press `enter`
- Click `field Keywords`
- Fill `pick-text` with `Iron`
- Click `add-keyword-0`
- Click `field Description`
- Fill `long-text` with `Sharp`
- Click `apply-text`
- **Check:** the number of unsaved changes is `8`
- Save everything
- **Check:** `saved(b"FULL")` is `Steel sword\0`
- **Check:** `saved(b"DESC")` is `Sharp\0`
- **Check:** `saved(b"MODL")` is `blades\long.nif\0`
- **Check:** `saved(b"SNAM")` is `0x802u32.to_le_bytes()`
- **Check:** `saved(b"KWDA")` is `keywords`
- **Check:** `saved(b"KSIZ")` is `2u32.to_le_bytes()`
- **Check:** `got` is `[1.25, 0.75, 0.5]`
- **Check:** `saved(b"DATA")[..4]` is `40u32.to_le_bytes()`
- *The rest of the critical data, its effect too, is as it was.*
- **Check:** `(critical.len(), number(&critical, 4))` is `(24, 1.5)`
- **Check:** `critical[16..20]` is `0x805u32.to_le_bytes()`

</details>

<details>
<summary>Keywords flags and long texts have a panel</summary>

`keywords_flags_and_long_texts_have_a_panel`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Click `field Keywords`
- Fill `pick-text` with `Jewelry`
- Click `add-keyword-0`
- Click `remove-keyword-0`
- Click `field Biped body template`
- Click `body-slot-3`
- Click `armor-type-2`
- Click `field Description`
- Fill `long-text` with `A long dress`
- Click `apply-text`
- Click `toggle-raw-bytes`
- Click `back-overview-fields`
- Open the record `DressAA` (`ARMA`) of `Outfit.esp`
- Click `field Priority and weight`
- Click `weight-slider-2`
- Click `weight-slider-3`
- Click `reset-field`
- **Check:** the number of unsaved changes is `3`
- Save everything
- **Check:** `saved(b"KWDA")` is `keywords`
- **Check:** `saved(b"BOD2")` is `body`
- **Check:** `saved(b"DESC")` is `A long dress\0`

</details>

<details>
<summary>Changes are listed taken back and discarded</summary>

`changes_are_listed_taken_back_and_discarded`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Change `Weight` to `2`
- Change `Name` to `Day Dress`
- Open the record `DressAA` (`ARMA`) of `Outfit.esp`
- Click `tab-changes`
- Click `open-session-draft-0`
- **Check:** the open record is `Outfit.esp Dress`
- Click `overview-toggle-values`
- Click `overview-toggle-values`
- Click `tab-history`
- Click `history-step-1`
- **Check:** the number of unsaved changes is `1`
- Click `redo-draft`
- **Check:** the number of unsaved changes is `2`
- Click `tab-changes`
- Click `discard-session-draft-0`
- **Check:** the number of unsaved changes is `1`
- Click `save-plugin-0`
- Click `save-row-0`
- **Check:** `save-ticked` is not on the screen
- Click `save-cancel`
- Click `tab-fields`
- Right-click `record Outfit.esp Dress`
- Click `menu-discard`
- Change `Weight` to `3`
- Click `toolbar-plugins`
- Click `review-drafts`
- Click `discard-drafts`
- **Check:** the number of unsaved changes is `0`
- **Check:** the file `Outfit.esp` is as it was at the start

</details>

<details>
<summary>An unused master is removed and the change dropped</summary>

`an_unused_master_is_removed_and_the_change_dropped`

- Start at the list of plugins
- Double-click `select Patch.esp`
- Right-click `plugin Patch.esp`
- Click `menu-check-masters`
- Click `masters-preview`
- Click `masters-back`
- Click `masters-preview`
- Click `masters-save`
- **Check:** `save-all` is on the screen
- *Dropping it asks, since more than one field is lost.*
- Right-click `plugin Patch.esp`
- Click `menu-drop-plugin`
- Press `escape`
- Right-click `plugin Patch.esp`
- Click `menu-drop-plugin`
- Click `unsaved-drop`
- **Check:** `save-all` is not on the screen
- **Check:** the file `Patch.esp` is as it was at the start
- Right-click `plugin Patch.esp`
- Click `menu-check-masters`
- Click `masters-preview`
- Click `masters-save`
- Right-click `plugin Patch.esp`
- Click `menu-save-plugin`
- Click `save-ticked`
- **Check:** `header.masters` is `["Skyrim.esm", "Outfit.esp"]`

</details>

<details>
<summary>An override goes into a loaded plugin</summary>

`an_override_goes_into_a_loaded_plugin`

- Start at the list of plugins
- Click `select Patch.esp`
- Double-click `select Outfit.esp`
- Open the record `DressAA` (`ARMA`) of `Outfit.esp`
- For each `item` in `["menu-editor-id", "menu-form-id"]`:
  - Right-click `record Outfit.esp DressAA`
  - Click `item`
- **Check:** `copied.as_deref()` is `Some("01000801")`
- Right-click `record Outfit.esp DressAA`
- Click `menu-override`
- Click `copy-to-existing`
- Click `copy-destination-0`
- Click `copy-preview`
- Click `copy-back`
- Click `copy-preview`
- Click `copy-save`
- Save everything
- **Check:** in the file `Patch.esp`, `EDID` of `0x0100_0801` is `DressAA\0`
- **Check:** `save-all` is not on the screen

</details>

<details>
<summary>Windows are closed without doing anything</summary>

`windows_are_closed_without_doing_anything`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Right-click `record Outfit.esp Dress`
- Click `menu-copy`
- Click `copy-cancel`
- Right-click `record Outfit.esp Dress`
- Click `menu-copy`
- Click `copy-to-new`
- Click `copy-light`
- Click `copy-linked-records`
- *One linked record is left out, and then all of them.*
- Click `copy-linked-1`
- Click `copy-linked-records`
- Click `copy-close`
- Click `plugin Outfit.esp`
- Click `plugin-actions`
- Click `menu-check-masters`
- Click `masters-close`
- Right-click `plugin Outfit.esp`
- Click `menu-restore`
- Click `restore-close`
- *A click beside a menu only closes it.*
- Right-click `plugin Outfit.esp`
- Click `tab-fields`
- **Check:** `menu-restore` is not on the screen
- Click `ai-access`
- Click `ai-entry-only`
- Click `ai-copy`
- **Check:** `copied.unwrap().starts_with("\"sespstudio\"")`
- Click `ai-close`
- **Check:** the number of unsaved changes is `0`
- **Check:** the file `Outfit.esp` is as it was at the start

</details>

<details>
<summary>Closing without saving leaves the file</summary>

`closing_without_saving_leaves_the_file`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Change `Name` to `Day Dress`
- Close the window
- Find `close-unsaved` on the screen
- Click there
- **Check:** `app.cx.windows().is_empty()`
- **Check:** the file `Outfit.esp` is as it was at the start

</details>

<details>
<summary>A missing master is named before saving</summary>

`a_missing_master_is_named_before_saving`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Change `Weight` to `2`
- *Nothing is said while the master is there.*
- Click `save-all`
- **Check:** `save-row-0` is on the screen; `missing-masters-0` is not on the screen
- *It disappears while the window is open: it is named, and nothing is written.*
- Click `save-ticked`
- **Check:** `missing-masters-0` is on the screen
- **Check:** `app.status().contains("a master is missing")`
- **Check:** the file `Outfit.esp` is as it was at the start
- **Check:** `app.backups().is_empty()`
- *It is named at once when the window opens again, and not any more when it is back.*
- Click `save-cancel`
- Click `save-all`
- **Check:** `missing-masters-0` is on the screen
- Click `save-cancel`
- Click `save-all`
- **Check:** `save-row-0` is on the screen; `missing-masters-0` is not on the screen
- Click `save-cancel`
- *The user can save all the same.*
- Click `save-all`
- Click `save-ticked`
- **Check:** `weight(&app.saved("Outfit.esp", 0x0100_0800, b"DATA"))` is `2.`
- **Check:** `missing-masters-0` is on the screen; `save-done` is on the screen

</details>

<details>
<summary>A changed link to a missing master is not saved</summary>

`a_changed_link_to_a_missing_master_is_not_saved`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Click `field Keywords`
- Fill `pick-text` with `Jewelry`
- Click `add-keyword-0`
- Click `save-all`
- Click `save-ticked`
- *The link cannot be checked. The reason is shown, and the edit is kept.*
- **Check:** `reason.contains("a changed link points to")`
- **Check:** the file `Outfit.esp` is as it was at the start
- **Check:** `app.backups().is_empty()`
- Click `save-cancel`
- **Check:** the number of unsaved changes is `1`

</details>

<details>
<summary>A missing master is named for new plugins and plugins with copies</summary>

`a_missing_master_is_named_for_new_plugins_and_plugins_with_copies`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Right-click `record Outfit.esp Dress`
- Click `menu-copy`
- Click `copy-to-new`
- Click `new-file-name`
- Type `Red Dress`
- Click `copy-preview`
- Click `copy-save`
- Open the record `Dress` (`ARMO`) of `Outfit.esp`
- Right-click `record Outfit.esp Dress`
- Click `menu-copy`
- Click `copy-preview`
- Click `copy-save`
- Click `save-all`
- *One is new, the other a file that got a copy. Each names its own masters.*
- **Check:** `missing-masters-0` is on the screen; `missing-masters-1` is on the screen
- **Check:** `!app.data.path().join("Red Dress.esp").exists()`
- Click `save-ticked`
- **Check:** `save-done` is on the screen
- **Check:** `app.data.path().join("Red Dress.esp").exists()`
- **Check:** the file `Outfit.esp` is not as it was at the start

</details>

<details>
<summary>A missing master is named before writing a copy elsewhere</summary>

`a_missing_master_is_named_before_writing_a_copy_elsewhere`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Change `Weight` to `2`
- Click `tab-changes`
- Click `prepare-plugin-copy-0`
- **Check:** `choose-copy-destination` is on the screen; `copy-missing-masters` is not on the screen
- *It disappears after the preview: nothing is written.*
- Click `choose-copy-destination`
- Pick a place in the system's file window
- Click `confirm-copy-export`
- **Check:** `app.status().contains("no longer in the Data folder")`
- **Check:** `!copy.exists()`
- *Prepared again, it is named, and the copy can be written.*
- Click `prepare-plugin-copy-0`
- **Check:** `copy-missing-masters` is on the screen
- Click `choose-copy-destination`
- Pick a place in the system's file window
- Click `confirm-copy-export`
- **Check:** `copy.exists()`

</details>

<details>
<summary>A changed copy is written to another folder</summary>

`a_changed_copy_is_written_to_another_folder`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Change `Weight` to `2`
- Click `tab-changes`
- Click `prepare-plugin-copy-0`
- Click `choose-copy-destination`
- Pick a place in the system's file window
- Click `confirm-copy-export`
- **Check:** `fs::read(&copy).unwrap()` is not `original`
- **Check:** the file `Outfit.esp` is as it was at the start

</details>

<details>
<summary>Rows links and bytes react to clicks</summary>

`rows_links_and_bytes_react_to_clicks`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Click `field Description`
- Click `toggle-raw-bytes`
- Click `next-bytes`
- Click `previous-bytes`
- Click `toggle-raw-bytes`
- Click `back-overview-fields`
- Click `collapse-fields`
- Click `field-arrow-0`
- **Check:** `field Data size` is on the screen
- Click `field Record header`
- **Check:** `field Data size` is not on the screen
- Click `expand-fields`
- *The link beside the race leads to it.*
- Click `overview-open-reference-{race}`
- **Check:** the open record is `Skyrim.esm DefaultRace`
- Click `overview-back-reference`
- *Records of a plugin beside the open one have the same menu.*
- Click `arrow Skyrim.esm`
- Click `group Skyrim.esm KYWD`
- Open the record `Dress` (`ARMO`) of `Outfit.esp`
- Right-click `record Skyrim.esm ArmorLight`
- **Check:** `menu-editor-id` is on the screen
- Press `escape`
- Click `toolbar-plugins`
- Click `inspect-plugin-{place}`
- **Check:** `plugin-actions` is on the screen

</details>

<details>
<summary>A changed texture entry is listed and suggestions are rejected</summary>

`a_changed_texture_entry_is_listed_and_suggestions_are_rejected`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Open the record `DressAA` (`ARMA`) of `Outfit.esp`
- Change `3D index` to `5`
- Click `tab-changes`
- Click `open-session-draft-0`
- **Check:** the open record is `Outfit.esp DressAA`
- Click `tab-history`
- **Check:** `history-step-1` is on the screen
- *A plugin with edits has to be saved before its masters are cleaned.*
- Right-click `plugin Outfit.esp`
- Click `menu-check-masters`
- Click `masters-close`
- Click `tab-changes`
- Click `discard-session-draft-0`
- **Check:** the number of unsaved changes is `0`
- Click `ai-access`
- Click `ai-toggle`
- Click `ai-done`
- An AI app asks the app
- **Check:** `matches!(copied, Ok(Reply::Data(_)))`
- Click `review-suggestions`
- Click `review-later`
- Click `review-suggestions`
- Click `reject-all`
- Click `review-close`
- **Check:** `review-suggestions` is not on the screen
- **Check:** the number of unsaved changes is `0`

</details>

<details>
<summary>Developer mode shows the log and how long work takes</summary>

`developer_mode_shows_the_log_and_how_long_work_takes`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- **Check:** `developer-panel` is not on the screen
- *Without the mode, F12 does nothing.*
- Press `f12`
- **Check:** `developer-log` is not on the screen
- Click `open-settings`
- Click `developer-mode`
- Click `settings-done`
- **Check:** `developer-mode` is not on the screen; `developer-log` is on the screen
- **Check:** `sesp_service::settings::load_developer_mode(&base).unwrap()`
- Open the record `DressAA` (`ARMA`) of `Outfit.esp`
- Click `developer-performance`
- **Check:** `took open record` is on the screen; `took draw window` is on the screen
- Click `developer-copy`
- **Check:** `copied(&mut app).contains("open record: ")`
- *Questions are logged, and the key is not.*
- Click `ai-access`
- Click `ai-toggle`
- Click `ai-done`
- **Check:** `!secrets.is_empty()`
- **Check:** `matches!(ask(&base, question), Ok(Reply::Error(_)))`
- Click `developer-log`
- Click `developer-copy`
- **Check:** `log.contains(asked)`
- **Check:** `secrets.iter().all(|secret| !log.contains(secret))`
- *The panel is dragged higher, but not over everything.*
- Drag `developer-divider` by `gpui::point(px(0.), px(-60.))`
- **Check:** `(250. ..350.).contains(&first)`
- Drag `developer-divider` by `gpui::point(px(0.), px(-400.))`
- **Check:** `height(&mut app) > first`
- Click `developer-close`
- **Check:** `developer-log` is not on the screen; `developer-panel` is on the screen
- Press `f12`
- **Check:** `developer-log` is on the screen
- Click `developer-panel`
- **Check:** `developer-log` is not on the screen
- Click `open-settings`
- Click `developer-mode`
- Press `escape`
- **Check:** `developer-mode` is not on the screen; `developer-panel` is not on the screen
- **Check:** `!sesp_service::settings::load_developer_mode(&base).unwrap()`
- *A setting that cannot be kept says so and works until the app closes.*
- Click `open-settings`
- Click `developer-mode`
- **Check:** `error.unwrap().contains("could not be saved")`
- Click `settings-close`
- **Check:** `developer-panel` is on the screen
- **Check:** `fs::read(&settings).unwrap()` is `something else`

</details>

<details>
<summary>The app is switched to Korean and back</summary>

`the_app_is_switched_to_korean_and_back`

- Start with `Outfit.esp` loaded and its armor `Dress` open
- Open the record `Dress` (`ARMO`) of `Outfit.esp`
- **Check:** `field Name` is on the screen
- Click `open-settings`
- Click `language-ko`
- **Check:** `saved().as_deref()` is `Some("ko")`
- Click `settings-done`
- *Field names are in Korean; the values stay as in the file.*
- **Check:** `field 이름` is on the screen; `field Name` is not on the screen
- *A message is shown in Korean and logged in English.*
- Change `이름` to `Day Dress`
- **Check:** `app.status().contains("세션에 적용했습니다")`
- **Check:** `log.contains("Text draft applied to this session")`
- **Check:** `!log.contains("세션에")`
- Click `open-settings`
- Click `language-windows`
- **Check:** `saved()` is `None`
- Click `language-en`
- Click `settings-done`
- **Check:** `field Name` is on the screen

</details>

<details>
<summary>A Korean start still reads the folder line</summary>

`a_korean_start_still_reads_the_folder_line`

- Start at the list of plugins
- *The plugin screen builds its one-line summary from these two lines.*
- **Check:** `view.lines[0].starts_with("Directory: ")`
- **Check:** `view.lines[1].starts_with("Visible plugin files: ")`

</details>

<details>
<summary>A recipe gets other ingredients and another result</summary>

`a_recipe_gets_other_ingredients_and_another_result`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `RecipeSword` (`COBJ`) of `Forge.esp`
- *The rows of the last ingredient are the ones found by name.*
- Change `Count` to `3`
- Double-click `field Ingredient`
- Press `ctrl-a`
- Type `Strips`
- Click `row-choice-0`
- **Check:** the number of unsaved changes is `1`
- **Check:** `shown` is `["LeatherStrips [MISC:00000803]", "3"]`
- *Below the rows, one is added and the first is removed.*
- Click `field Ingredient`
- Fill `pick-text` with `Gold`
- Click `add-ingredient-0`
- Click `remove-ingredient-0`
- **Check:** `app.values("Items#1/0/")[1]` is `3`
- **Check:** the rows `Items#1/1/` show `["IngotGold [MISC:00000804]", "1"]`
- *The added one is now the last, and its rows still take changes.*
- Change `Count` to `5`
- *The list of ingredients below the rows closes when another field is taken.*
- Click `field Editor ID`
- Change `Created Object Count` to `2`
- Double-click `field Created item`
- Press `ctrl-a`
- Type `SwordSteel`
- Press `enter`
- Double-click `field Workbench keyword`
- Press `ctrl-a`
- Type `Rack`
- Click `row-choice-0`
- **Check:** the number of unsaved changes is `4`
- Save everything
- **Check:** `saved(b"COCT")` is `2u32.to_le_bytes()`
- *The first that is left, then the added one.*
- **Check:** `saved(b"CNTO")` is `entry(0x803, 3)`
- **Check:** `file.windows(written.len()).any(|at| at == written)`
- **Check:** `saved(b"NAM1")` is `2u16.to_le_bytes()`
- **Check:** `saved(b"CNAM")` is `0x806u32.to_le_bytes()`
- **Check:** `saved(b"BNAM")` is `0x808u32.to_le_bytes()`

</details>

<details>
<summary>An outfit gets other armor</summary>

`an_outfit_gets_other_armor`

- Start at the list of plugins
- Double-click `select Forge.esp`
- Open the record `GuardOutfit` (`OTFT`) of `Forge.esp`
- *A row takes another item, picked with the mouse.*
- Double-click `field #1`
- Press `ctrl-a`
- Type `Hood`
- Click `row-choice-0`
- **Check:** the number of unsaved changes is `1`
- **Check:** `shown` is `["GuardHood [ARMO:0000080D]", "GuardHelmet [ARMO:0000080A]"]`
- *One already in the list is refused and nothing changes.*
- Double-click `field #2`
- Press `ctrl-a`
- Type `Hood`
- Click `row-choice-0`
- **Check:** `app.status().contains("already has")`
- Press `escape`
- *Below the rows, a leveled list is added and the first piece is removed.*
- Click `field #2`
- Fill `pick-text` with `LootGloves`
- Click `add-keyword-0`
- Click `remove-keyword-0`
- **Check:** `shown` is `["GuardHelmet [ARMO:0000080A]", "LootGloves [LVLI:0000080B]"]`
- Save everything
- **Check:** in the file `Forge.esp`, `INAM` of `0x80C` is `written`

</details>

## Other tests

By crate and file. The name in the code is the sentence with `_` between the words.

### sesp-definitions (21)

[`src/conditions.rs`](../crates/sesp-definitions/src/conditions.rs)

- Functions are in number order
- A function says what its parameters are
- Flags turn references into numbers and unknown things stay bytes

[`src/skyrim.rs`](../crates/sesp-definitions/src/skyrim.rs)

- Builders record what they are given

[`src/tests.rs`](../crates/sesp-definitions/src/tests.rs)

- Every record and subrecord is described once
- Fields fit their subrecord and flags fit their field
- Targets are given only where there are links to known types
- Names come from the record and then from the common list
- A model path knows its hashes and alternate textures
- Repeated groups start again at their first subrecord
- A group ends at what it already holds and strays stay alone
- Groups can be nested
- A group that begins with a group is arranged
- A member listed twice stays in its group
- A choice takes whichever alternative starts
- A stray subrecord does not move what follows to an earlier group
- Converted parts of quests scenes and races are grouped
- Every part of cells and placed objects has a name
- Converted records only show and fit their fields
- Converted names fill the gaps and described ones win
- Converted builders record what they are given

### sesp-desktop (90)

[`src/language/tests.rs`](../crates/sesp-desktop/src/language/tests.rs)

- Every language has every sentence of the app with the same places
- A locale picks its language and English covers the rest
- A shown text is translated and its English is kept for the log
- Field and record names are translated
- Values are placed once and unknown places stay
- Only progress messages end with dots

[`src/main.rs`](../crates/sesp-desktop/src/main.rs)

- Renders probe window
- Detected directory waits for user confirmation
- Background game lookup shows candidate without scanning
- Saved directory takes precedence and missing saved path is reported
- Invalid saved settings are reported without registry fallback
- Saved directory is scanned on startup
- Chosen directory replaces the previous selection
- Unreadable settings location reports save failure without losing scan
- Empty scan does not replace previously saved directory
- Background discovery updates the window
- Inspects selected synthetic plugin in background
- Inspects a selected plugin or required master without changing selection
- Follows a known reference into a required plugin
- Model without alternate textures gains a reviewed list
- Field comparison labels distinguish partial unknown and raw references
- Inspector summaries show known fields and preserve unknown data
- Schema text labels keep paths and bound display
- Schema labels render known partial unknown and invalid fields
- Schema labels show flag names and unknown values
- Schema label distinguishes unresolved formid from other hex
- Reference label explains slot without claiming target exists
- Armor addon schema label shows partial fields
- Byte pages cover boundaries and clamp outdated offsets
- Renders non ascii signatures without lossy conversion
- Discovery reports missing input and unreadable paths
- Renders large plugin list
- Search input updates the visible filenames
- Selection preview rejects missing master without changing targets
- Select all is atomic and select none clears selection
- Filters do not change selection and distinguish unreadable entries
- Probe reports plugin headers and errors only
- Probe reports missing directory
- Cancelled discovery does not return partial results
- Measure synthetic header scan *(runs only on request)*
- Profile order is case insensitive and unlisted entries are last
- Plugins list uses official masters and strips activation markers
- Constructs virtual plugins path only with local app data
- Shows list markers without assuming unlisted plugins are inactive

[`src/views/changes.rs`](../crates/sesp-desktop/src/views/changes.rs)

- A step shows only what it changed

[`src/views/developer.rs`](../crates/sesp-desktop/src/views/developer.rs)

- Numbers and crashes are told in words
- Without a folder the app still starts

[`src/views/field_filter.rs`](../crates/sesp-desktop/src/views/field_filter.rs)

- A match is shown with the groups that hold it
- More rows are kept on request
- A row that was just changed stays

[`src/views/field_tree.rs`](../crates/sesp-desktop/src/views/field_tree.rs)

- Value drops only a matching field label
- Folding hides every descendant and nothing else
- Flags are named and unknown bits stay visible

[`src/views/kit.rs`](../crates/sesp-desktop/src/views/kit.rs)

- Text can be read on every surface

[`src/views/menu_bar.rs`](../crates/sesp-desktop/src/views/menu_bar.rs)

- The toolbars pictures are in the program

[`src/views/plugin_header.rs`](../crates/sesp-desktop/src/views/plugin_header.rs)

- Sizes are grouped by thousands

[`src/views/restore.rs`](../crates/sesp-desktop/src/views/restore.rs)

- Differences and sizes are told in words

[`src/views/row_edit.rs`](../crates/sesp-desktop/src/views/row_edit.rs)

- A refusal shows only its reason
- Path marks tell every result apart

[`src/views/shortcuts.rs`](../crates/sesp-desktop/src/views/shortcuts.rs)

- Keys are given to one command and written as on a keyboard
- Saved keys that make no sense are left at their default

[`src/views/suggestions.rs`](../crates/sesp-desktop/src/views/suggestions.rs)

- Values are shown as they are without hidden characters

[`src/views/tests.rs`](../crates/sesp-desktop/src/views/tests.rs)

- Every screen renders and the tree drives editing
- Keywords are named previewed applied and listed
- Unused masters are checked previewed and written as a copy
- Saving over the original needs confirmation and clears its drafts
- Double click opens the plugin and selected filter lists what loads
- The field tree nests names and folds
- Apply drafts in one step and reset restores the file value
- Values and paths are typed in their row
- Long names and values widen their lists
- References are picked in their row
- Alternate textures are edited in their rows
- Several records are selected and have a menu
- Several records are copied in their own window
- Selecting a plugin shows its file header
- A new plugin can be edited saved and removed from the list
- Copying into an existing plugin is undone and saved in the session
- Several plugins stay open in the explorer
- Closing asks which changed plugins to save
- A backup is restored from the plugin menu
- AI access is off until allowed and only lists what is loaded
- Suggested changes wait until the user approves them
- Plugins of the game can be read but not changed
- Suggested copies are made in order and undone
- Listed changes keep Korean quotes and paths readable
- Every hint is set again with the language

[`src/views/widths.rs`](../crates/sesp-desktop/src/views/widths.rs)

- Columns share spare room and never cut text
- Only the longest texts are kept

[`tests/real_app.rs`](../crates/sesp-desktop/tests/real_app.rs)

- The program starts runs and is noticed when it is gone *(runs only on request)*

### sesp-format (49)

[`src/bsa.rs`](../crates/sesp-format/src/bsa.rs)

- One file is found by folder and name without case
- Archives that cannot be read safely are refused

[`src/lib.rs`](../crates/sesp-format/src/lib.rs)

- CRC-32 matches the standard check value
- Arbitrary payloads never panic *(random input)*
- Master names round trip *(random input)*
- Arbitrary node headers never panic *(random input)*
- Arbitrary file bytes do not panic *(random input)*
- Reads TES4 header fields
- Reads record and group headers without decoding their payloads
- Indexes nested groups and skips record payloads
- Rejects bad file structure and accepts empty group
- Rejects a child group that escapes its parent even if file is long enough
- Indexing cancellation returns no partial index
- Resumes at parent level after a group ends
- Avoids unnecessary seeks for empty records
- Indexes real disposable files and rejects malformed files
- Rejects every truncated header
- Rejects other record signatures
- Extracts raw master names and skips unknown subrecords
- Refuses incomplete subrecords and bad master names
- Reads extended subrecord lengths and rejects truncation
- Reads bounded master payload and rejects truncation
- Weapon handling decodes only prefix and rejects bad input
- Weapon data decodes unsigned values and rejects invalid input
- Armor data and rating enforce layout and finite weight
- HEDR requires twelve bytes and finite version
- Reads plain compressed extended and missing
- Lists unknown repeated and extended subrecords in order
- Caps subrecord count
- Arbitrary detail payload never panics *(random input)*
- Rejects bad records and compressed streams

[`src/rewrite.rs`](../crates/sesp-format/src/rewrite.rs)

- Changes nested records and preserves unknown data
- Rewrites fixed subrecords and editor ID in same compressed or plain record
- Replaces a run of subrecords with more or fewer
- Inserts fields with other edits and rejects stale or ambiguous input
- Adds missing fields in the game order and refuses present ones
- Replaces lists that may be empty before or after
- Variable length text preserves extended markers and neighboring bytes
- Malformed subrecord metadata fails closed
- Refuses stale ambiguous and invalid inputs without mutation
- Handles multiple edits empty groups and cancellation boundaries
- Variable text round trips and preserves neighbors *(random input)*
- Replacement round trips for ascii editor IDs *(random input)*

[`src/strings.rs`](../crates/sesp-format/src/strings.rs)

- Texts are read in UTF-8 or the western code page
- Descriptions have their length in front
- Total text is limited for IDs at one position
- Total text is limited for overlapping positions
- Decoded size is counted not the bytes in the file
- Damaged tables are refused

### sesp-ipc (20)

[`src/lib.rs`](../crates/sesp-ipc/src/lib.rs)

- Child process handshake
- Authenticates another process using an inherited test pipe
- Authenticates local peer
- Exchanges bounded frames and rejects oversized messages
- Accepts maximum frame and closes on truncated payload
- Rejects wrong secret and remote address
- Rejects truncated handshake
- Rejects wrong protocol marker even with valid secret
- Rejects replaying a previous client proof
- Rejects invalid server acknowledgement
- Stalled handshake times out

[`src/protocol.rs`](../crates/sesp-ipc/src/protocol.rs)

- Messages round trip and other versions are refused

[`src/server.rs`](../crates/sesp-ipc/src/server.rs)

- Answers until it is dropped
- Callers without an answer are noted
- Several questions are answered at once up to a limit
- Too long answers and missing folders are errors

[`src/session.rs`](../crates/sesp-ipc/src/session.rs)

- The file is found replaced and withdrawn by its owner
- A running app is noticed until its last window closes
- Damaged files are refused without repeating them
- Settings for claude desktop escape windows paths

### sesp-mcp (5)

[`src/main.rs`](../crates/sesp-mcp/src/main.rs)

- Local app data has a fallback

[`tests/stdio.rs`](../crates/sesp-mcp/tests/stdio.rs)

- Lists the open plugins once access is allowed
- Answers apps that use the newer protocol
- Says when the user folder is unknown or damaged
- Passes questions on with their defaults

### sesp-schema (38)

[`src/alternate_textures.rs`](../crates/sesp-schema/src/alternate_textures.rs)

- Rejects truncation excessive counts lengths and trailing bytes
- Edits each field without touching other entries
- Adds and removes entries with bounded lengths
- Round trip entries *(random input)*
- Index edits preserve name and texture *(random input)*
- Appending then removing restores exact bytes *(random input)*

[`src/lib.rs`](../crates/sesp-schema/src/lib.rs)

- Shown text takes any letters in UTF-8
- An NPC level multiplier stays in the range SSEEdit keeps
- One byte choices take only a byte
- Editable text refuses missing or inconsistent schema definitions
- Text edits are limited to known ascii layouts
- Text fields round trip ascii *(random input)*
- Numeric edits preserve other fields and refuse invalid values
- Numeric edit keeps other bytes *(random input)*
- Decodes known fields and preserves signedness and scaling
- Body slots decode and edit preserving armor type
- Outfit references are typed only for known layouts
- Armor addon numeric edits preserve unknown bytes
- Outfit model paths decode and edit only supported layouts
- Text schemas decode only bounded ascii nul strings
- Armor addon schema handles priorities flags and references
- Constructible object schemas show only known references
- Flags and enums keep unknown values visible
- Texture flag edit refuses changes to unknown bits
- Rejects wrong lengths nonfinite numbers and invalid schema
- Arbitrary data never panics *(random input)*
- Recipe references keep exact raw bits *(random input)*
- Texture flags preserve every input bit *(random input)*
- Texture flag edits preserve unknown bits *(random input)*
- Armor scaling matches reference *(random input)*
- Converted records are shown but never edited or trusted
- Every converted entry decodes arbitrary bytes safely
- Rotations of placed objects are told in degrees
- A shorter older form still reads
- A link with values beside it is decoded in full outside armor
- Only whole lists of links are split
- The older body template is read and changed in both lengths

[`src/references.rs`](../crates/sesp-schema/src/references.rs)

- Finds every reference and refuses unknown layouts

### sesp-service (234)

[`src/assets.rs`](../crates/sesp-service/src/assets.rs)

- Refuses only wrong extensions on asset fields
- Suggests bounded files without following unsafe paths
- Checks only relative loose assets and reports unknown

[`src/draft.rs`](../crates/sesp-service/src/draft.rs)

- History lists every step and returns to any of them
- Missing alternate textures require unique model and ordered hash
- Validates exact editor ID and reports ambiguity
- Plans applies undoes redoes and invalidates stale proposals
- Validates targets capacity and new branch clears redo
- Rejected or exhausted transactions leave history unchanged
- Forgetting a saved plugin keeps other drafts and their history
- Caps history and validates defensive subrecord boundaries
- Numeric drafts share revision and history with editor IDs
- Numeric drafts reject stale tampered and exhausted changes
- Numeric displays unsigned and scaled fields and sorts drafts
- Numeric draft capacity and multiple subrecord order are bounded
- Numeric file reads and reopen detect changed source
- Armor names require nonlocalized header even when ID looks like text
- Text drafts support review revert undo and stale detection
- Text proposals are bounded and reject tampering and conflicting drafts
- Text file reads and reopen detect changed source
- Rereads file without writing and rejects stale source
- Proposals reject control and non ascii characters *(random input)*

[`src/draft/items/tests.rs`](../crates/sesp-service/src/draft/items/tests.rs)

- Reads the list with the owner data of each entry
- Lists it cannot keep whole are refused
- Changes that make no sense are refused
- A saved copy has the new list and keeps the rest
- An added item has to be of a type a recipe takes
- A record field takes any of its types

[`src/draft/keywords/tests.rs`](../crates/sesp-service/src/draft/keywords/tests.rs)

- Adds and removes keywords with a matching count and exports a copy
- Returning to the original list drops the draft
- Rejects invalid keyword changes and stale proposals
- Export refuses a keyword that does not resolve
- Requires one consistent keyword pair
- Drafts signed bounds and the description into one copy
- Suggests and names keywords from the master
- Outfit items are added swapped and removed without a count
- Extra parts are added from none swapped and removed
- An extra part is changed only through a sound list

[`src/draft/runs/tests.rs`](../crates/sesp-service/src/draft/runs/tests.rs)

- Reads each list with its numbers and owner data
- Changes every list and saves it where it belongs
- A list back to the files has no draft and can be undone
- Refuses what the game could not use
- Refuses stale work
- Leaves alone a list stored in an unexpected way
- Addon and race lists hold one link each

[`src/draft_export.rs`](../crates/sesp-service/src/draft_export.rs)

- New IDs are monotonic and inside the light range *(random input)*
- Full plugin IDs never wrap or reuse *(random input)*
- Appending source as master preserves every existing reference slot *(random input)*
- Translating slots preserves reference identity *(random input)*
- Duplicates same plugin record with monotonic ID and correct group and header
- New plugin record validation covers outfit field layouts
- New plugin copy preserves master slots and rejects unknown fields
- Copies into existing plugin without changing either source
- New groups follow known order and reject ambiguous layouts
- Adds missing masters and remaps existing destination self references
- Duplicates compressed light record with master slot
- Exports validated copy without changing the source
- Exports all approved drafts for one plugin
- Exports editor ID and multiple numeric fields from the same record
- Exports a numeric only draft without an editor ID
- Texture flag draft undo redo and export preserve other bytes
- Long alternate texture lists are edited and saved
- Alternate texture drafts validate targets and export all entry edits
- Outfit reference drafts require a live typed target through export
- Exports header and texture text with editor ID in one copy
- Export request refuses inconsistent master snapshots
- Rejects stale sources invalid paths and cancelled exports
- Prepare refuses missing invalid or changed drafts
- New alternate texture list is drafted undone and exported

[`src/draft_export/backups/tests.rs`](../crates/sesp-service/src/draft_export/backups/tests.rs)

- Backups are found by name newest first

[`src/draft_export/backups/unsaved/tests.rs`](../crates/sesp-service/src/draft_export/backups/unsaved/tests.rs)

- Fields that the file does not have are found

[`src/draft_export/backups/values/tests.rs`](../crates/sesp-service/src/draft_export/backups/values/tests.rs)

- Only the values that differ are listed
- Bytes that a shown layout does not name are still reported
- Lists show what is taken out and put in
- Texture entries are matched by shape
- Long texts begin near the difference and bytes at it
- Other masters and flags are told apart from values
- Flags and choices are shown by name
- Long lists are cut and counted

[`src/draft_export/clean_masters/tests.rs`](../crates/sesp-service/src/draft_export/clean_masters/tests.rs)

- Reports use and dependencies and writes a verified copy
- An overridden record keeps its master
- Anything unverified blocks every removal
- Long blocker lists are bounded and changes are refused

[`src/draft_export/copy_records.rs`](../crates/sesp-service/src/draft_export/copy_records.rs)

- A whole outfit becomes a new plugin without its source
- A link to a record that stays behind keeps its target
- Copies inside one plugin link to each other and leave the originals
- An existing plugin gains groups masters and translated links
- A plugin receives records that already point into it
- Unverified fields block other plugins and are reported inside one
- Bad names selections and destinations are refused
- Used editor IDs are listed in lowercase
- Linked records are found through each other
- Linked records that cannot be copied are explained
- Overrides keep their identity in a new plugin
- Overrides join an existing plugin once
- An override of a masters record needs only that master
- Impossible overrides are refused
- A light plugin with a counter above its range can be copied into
- A new plugin lives in memory until it is saved
- Copies include edits and undo brings everything back
- Several plugins are saved in an order that works
- A backup is restored as a step that can be undone
- A changed plugin is saved with a backup
- An edit that makes a plugin too large is not saved
- A copy that makes a plugin too large is refused
- Only masters that are nowhere are missing
- A file that appears before saving a new plugin is kept
- A copy never drops edits it does not contain
- Unsaved plugins that need each other are saved and dropped in order

[`src/draft_export/save/tests.rs`](../crates/sesp-service/src/draft_export/save/tests.rs)

- Replaces the plugin and keeps the previous bytes
- Refuses without touching the plugin
- A new plugin has nothing to replace
- Backups are never overwritten
- A moment has room for a limited number of backups
- A file that cannot be written is an error
- A full disk is an error *(never runs on Windows)*
- A backup folder that leads elsewhere is refused *(never runs on Windows)*

[`src/game_files.rs`](../crates/sesp-service/src/game_files.rs)

- Game files are told from mods

[`src/labels.rs`](../crates/sesp-service/src/labels.rs)

- Known names are readable and unknown ones keep their signature

[`src/lib.rs`](../crates/sesp-service/src/lib.rs)

- Selection includes every linked node in a chain *(random input)*
- Scan preserves unreadable entries and ignores other files
- Inspects only bounded synthetic files inside the chosen directory
- Groups raw record locations by signature in file order
- Inspection rejects malformed nested boundaries and resumes after groups
- Game candidate requires executable and data and refuses ambiguity
- Profile order distinguishes explicit markers and official masters
- Plain order does not invent markers or official prefix
- Includes transitive and shared masters without changing order
- Distinguishes explicit required and unselected
- Explains direct selected dependents and propagates invalid selection
- Target proposals validate before returning and keep required masters
- Refuses missing and duplicate names
- Refuses cycles
- Reads master metadata and refuses invalid input
- Selects dependencies from synthetic plugin headers
- Decodes only HEDR inside TES4
- Recognizes only bounded ascii TES4 text
- Armor fields are context sensitive and rating is scaled
- Weapon data is only decoded for the correct record and subrecord
- Weapon handling is context sensitive
- Synthetic plugin flows from index to schema fields
- Record context reads the current header from the open file
- Resolves only valid master slots and nulls
- Relative reference preserves 24 object bits *(random input)*
- Editor search handles matches errors compression and cancellation
- Selected editor search opens hits and reports failures and stale results
- Session editor drafts are searchable and stale drafts are refused
- Selected editor search reports plugin limit
- Selected editor search names partially searched plugin
- Selection search continues without losing matches between types
- Selection search resumes after record scan limit
- Plugin editor search reports skipped records
- Plugin editor search finds multiple types and respects global limit
- Editor search escapes control bytes and truncates long previews
- Editor search reports record scan limit
- Editor labels follow list order and report errors
- Every record of a large group has its name read
- Record labels read inline and localized names
- Plugin kind uses extension and header flags
- Editor search reports match limit
- Follow reference opens only unique selected origin and detects stale data
- Follows outfit armatures and races without misidentifying types
- Finds and compares overrides across file relative slots
- Override search reports match cap and file failures
- Lazily compares supported and unknown subrecords with drafts
- Comparison bounds repeated unknown subrecords
- Parses raw IDs and rejects invalid inputs
- Plugin formid search finds duplicate IDs across types and limits
- Matching IDs preserve file order and duplicates
- Lookup matches linear search *(random input)*
- Reads only matching record and rejects bad names

[`src/logs.rs`](../crates/sesp-service/src/logs.rs)

- Entries go to the file and stay in memory
- Full files are put aside and the oldest is dropped
- A log that cannot be written does not stop the app
- Links are not followed *(never runs on Windows)*
- The name of the user is hidden
- A crash while logging does not wait
- Work is measured
- The app has one log

[`src/places.rs`](../crates/sesp-service/src/places.rs)

- Cells and placed records are told apart

[`src/query/suggest/tests.rs`](../crates/sesp-service/src/query/suggest/tests.rs)

- Every kind of value is checked approved and undone
- Links are written as the plugin needs them and flags are named
- Wrong changes are refused with what to do
- A link needs a plugin that is already a master
- A value that changed after the suggestion is not overwritten
- The inbox keeps what waits and tells what happened
- The inbox is limited
- Reading says what can be changed
- Game files are never changed or written
- A copy into a new plugin is checked approved edited and undone
- Copies that wait together can both be approved
- An override that adds a master does not mislead waiting changes
- Wrong copies are refused with what to do
- Linked records are copied together or named
- An armor addon is swapped as part of the armors list

[`src/query/tests.rs`](../crates/sesp-service/src/query/tests.rs)

- Names in string files are read searched and shown
- Searches names IDs and types in loaded plugins
- A plugin that cannot be read does not hide the others
- Reads fields links and files
- Describes a plugin
- Unsaved edits are read and marked
- Copied records and new plugins are read from the session
- A file that was replaced is read again
- Long texts are cut
- Types that are only shown have named fields and links but no edits
- Links are named from their own plugin and its masters
- Conditions are told with their function and links
- A string file with too much text is named in the search notes

[`src/reference_search.rs`](../crates/sesp-service/src/reference_search.rs)

- Matches only typed origins and maps master slots
- Malformed record origin marks results incomplete
- Caps results and omits deleted targets
- Finds by form ID including records without editor ID
- Form ID hit survives the suggestion cap
- Finds by name and reports names it cannot search
- Localized names are searched when their string file is there
- Loaded targets are ranked and searched without the files
- Other groups are skipped by size
- Labels skip other groups and survive damage
- Record header is read and its identity checked

[`src/referrers.rs`](../crates/sesp-service/src/referrers.rs)

- Every record type with links is searched
- Reads only the listed fields
- Finds users across master slots and reports problems

[`src/settings.rs`](../crates/sesp-service/src/settings.rs)

- Changed shortcuts are kept beside other settings
- Saves reloads and replaces only app owned preference
- A language is kept until following windows is chosen again
- One setting does not change the others
- Malformed unknown and oversized settings are never overwritten
- Rejects relative paths and non directory settings location
- Refuses directory in place of settings file
- Missing settings file in existing app directory is not an error

[`src/string_files.rs`](../crates/sesp-service/src/string_files.rs)

- A file with too much text is not replaced by another and is named
- Loose files come before archives and the chosen language before English
- Plugins of the game use the archives of the game newest first
- Only plain plugin names and readable files are used
