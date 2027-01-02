# Current support and limitations

What SESPstudio can do today, what it cannot, and how each part was confirmed. It is an early
version and does not replace SSEEdit.

How to read the confirmations: *in game* and *in SSEEdit* mean that the user saw a saved plugin
work there. *On Windows* means that the user used it there. *Automated tests only* means that
no one has tried it on a real setup. Counts from the user's `Skyrim.esm` are in
[research/skyrim-esm-checks.md](research/skyrim-esm-checks.md).

## Editing

Only plugins that are not part of the game can be changed. The EditorID of a record can be changed too. All other record types, and the
fields not named here, are view only.

| Record | Can be changed | Confirmed |
| --- | --- | --- |
| Armor (`ARMO`) | Name, description, value, weight, rating, body slots, armor type, model and icon paths, alternate textures, keywords, bounds, addons, race, template, enchantment, pick-up and put-down sounds, equip type, bash impact set, block material | In SSEEdit and in game (2026-12-27). Not checked separately: keywords, bounds, description. |
| Armor addon (`ARMA`) | Body slots, armor type, priorities, weight slider, detection sound, weapon adjustment, models, alternate textures, race and extra races, skin textures and swap lists, footstep sound, art object | In SSEEdit and in game (2026-12-27) |
| Texture set (`TXST`) | Texture paths, also in empty slots, decal data, flags, bounds | A filled slot in SSEEdit and in game (2026-12-27). Not checked separately: decal data, flags, bounds. |
| Weapon (`WEAP`) | Name, description, model, bounds, value, weight, damage, speed, reach, stagger, range and the other `DNAM` numbers, critical damage and multiplier, enchantment amount, keywords, links to the enchantment, equip type, sounds, impact data, material, first-person model and template | In SSEEdit and in game (2026-12-26) |
| Recipe (`COBJ`) | Ingredients and counts, created item and count, workbench keyword | In SSEEdit and in game (2026-12-26) |
| Outfit (`OTFT`) | Items | In SSEEdit and in game (2026-12-26) |
| Head part (`HDPT`) | Name, model, flags, type, texture set, color, valid races, extra parts, morph type and `.tri` file of each part | In SSEEdit and in game (2026-12-26) |
| NPC (`NPC_`) | Name, short name, class, race, flags, level and level limits, speed, health, magicka and stamina offsets, template flags, AI data, skills and offsets, height, weight, skin, outfits, head parts, hair color, head texture, skin tone, factions, spells, inventory | In SSEEdit and in game (2026-12-27) |
| Misc item (`MISC`) | Value and weight | In SSEEdit |
| File header (`TES4`) | Author and description | In SSEEdit |

### Adding fields and list entries

- A row that shows **None** takes a value and adds the field where the game expects it. This works for:
  - armor: enchantment, both sounds, equip type, bash impact set, block material and template
  - armor addon: skin textures, swap lists, footstep sound and art object
  - texture set: texture slots
  - NPC: skin, both outfits, hair color and head texture (*automated tests only*)
- Other missing fields cannot be added, such as a missing name, model, keyword list or decal data.
- An added field can be undone, but not removed again after saving.
- A missing alternate-texture list can be created from a model field (*automated tests only*).

| List | Most entries | Can be empty |
| --- | --- | --- |
| Keywords | 64 | No |
| Outfit items | 64, none twice | No |
| Ingredients | 128 | No |
| Head parts, extra parts | 64, none twice | Yes |
| Factions, spells, inventory | 128, none twice | Yes |

### Limits by record

- **Weapon:** view only are animation type, attack animation, skill, resist, flags, critical effect,
  alternate textures and the first-person scope model. A link cannot be emptied.
- **Recipe:** view only are conditions and owner data. A recipe without ingredients cannot get one.
- **Outfit:** SSEEdit sorts the items, so their order can differ there.
- **Head part:** morph parts cannot be added or removed. Extra parts are refused when the file
  does not keep them together after the type.
- **NPC:** face morphs, face parts and tint layers are view only. SESPstudio makes no FaceGen files;
  after a change to the face, export FaceGen in the Creation Kit. A list or field that the template
  flags take from the template is not marked. With **PC Level Mult**, the level is a multiplier from 0.1 to 10.
- **Texture set:** a saved slot can be emptied, but not removed. Flag bits without a name are kept.

### Texts

- Names and descriptions take any letters, saved as UTF-8 with at most 255 bytes (85 Korean
  letters). *In game*, and typed with the Windows Korean keyboard (2026-12-27).
- EditorIDs, file paths, 3D names, author and description of the file header take ASCII only.
- A name stored in another encoding, such as CP949, shows garbled and cannot be edited.
- Texts of localized plugins are shown from their string files, but cannot be edited.

### Links and paths

- A link is picked from a list of every record that may stand there, from the plugin and its direct
  masters. Typing narrows it to the best 50. The list stops after 100,000 records. A link to another
  plugin needs that plugin as a master first.
- The target is checked again when the change is applied and when the plugin is saved.
- Paths are checked among loose files only, not in BSA archives. The result is advice and
  never prevents saving. Suggestions skip links and names that are not ASCII.

### Unsaved changes

- At most 128 fields can have unsaved changes, with 128 undo steps and 512 MiB of undo data.
- Unsaved changes are lost if the app crashes or is ended from outside.
- A record with an added field or a changed list cannot be compared with another plugin until it is saved.

## Browsing

- **Plugins:** filename search, filters, and automatic selection of required masters. The order
  shown is approximate, not the full Skyrim load order. *On Windows*, through MO2.
- **All 134 record types** show named fields, converted from SSEEdit's definitions. Not covered:
  layouts that depend on the record version or on another value. These parts show as bytes. *Not compared with SSEEdit.*
- **Lists inside records** are grouped, such as the stages of a quest. How the procedure branches of a
  package nest is not shown. *Not compared with SSEEdit.*
- **Conditions** show function, parameters, comparison and target. Quest aliases, package data and
  some engine values show as numbers, and the third parameter is missing. *Not compared with SSEEdit.*
- **Cells and worlds** are grouped as in SSEEdit. Dialogue responses are not grouped under their
  topics. Reading the base names of placed records keeps the master in memory, about 150 MB for `Skyrim.esm`.
- **Links** show the EditorID and name from the plugin that owns the record. Overrides in other
  plugins and unsaved changes to the linked record are not reflected.
- **In-game names** of localized plugins come from loose string files, then `<plugin>.bsa`, and for the
  game's plugins also `Skyrim - Patch.bsa` and `Skyrim - Interface.bsa`. The app language is used when there
  is a file for it, otherwise English. Compressed archive files are not read. A string file
  whose texts add up to more than 32 MiB once decoded (each text is cut at 32 KiB) is not used: its names stay IDs, no archive or English file takes its place, and the field and the search say which file it was. A string file
  that is added while the app runs may not be used until a restart. Other texts, such as book text, stay IDs.
- **File header:** values and CRC-32 match SSEEdit for a real light plugin. *On Windows.*
- **FormIDs** are shown as stored in the file. There are no load-order FormIDs.
- Records above 16 MiB cannot be opened.

## Search and references

- **Field filter:** by name and value, like SSEEdit's. *Not compared with SSEEdit; not tried on Windows.*
- **EditorID search:** in batches of 32 plugins, 100,000 records and 10,000 matches, with a button to go on.
  It says what was skipped. *On Windows*, through MO2.
- **Referenced by** reads armor, armor addon, outfit, leveled item, recipe, form list, container, NPC,
  race, weapon and head part records, in saved files of the selected plugins and their masters. It stops at 200 results or 200,000
  records. It does not look into scripts, quests, conditions or configuration files, so an empty list does not
  prove that a record is unused.
- **Matching records:** finds the same record in up to 2,048 plugins and compares bytes and known fields.
  It does not name the winning override or translate FormIDs that differ. *On Windows*, through MO2.

## Copying records

Armor, armor addons and texture sets can be copied, up to 128 at once.

| Way | Confirmed |
| --- | --- |
| As new, into a new plugin | In SSEEdit and in game: an armor with its addon and texture set in a new light plugin (2026-12-25) |
| As new, into the same or an existing plugin | An earlier version in SSEEdit. The present copy window: *automated tests only*. |
| As override, into a new or existing plugin | *Automated tests only* |
| With linked addons and texture sets | *Automated tests only* |

- Links between copied records point to the copies. Other links keep their target, and the
  masters they need are added.
- A field whose links are not known, such as a script, prevents a copy into another plugin. Inside
  one plugin it is copied unchanged and named in the preview.
- An override is refused when the destination already has the record, owns it, or is a master of a
  plugin that the copy needs. Overrides are never merged.
- Records of localized plugins, such as `Skyrim.esm`, cannot be copied into another plugin.
- Linked records are followed only inside the same plugin, and only to armor addons and texture sets.
- New EditorIDs are checked in the source and the destination, not in other plugins.
- Masters cannot be added to a plugin with an `ONAM` header field, or to one that
  holds records whose links are not all known.
- When the next free ID of a light plugin is past its range, IDs after its highest record are used.
- Meshes and textures are not copied.

## Unused masters

**Check unused masters** works only for plugins that hold nothing but armor, armor addon and texture set
records with known links. Anything else, such as other record types, scripts, `ONAM` or a localized
plugin, is named as the reason and nothing is removed. Save or discard edits first. It cannot tell
whether a master was listed only to control load order. *Automated tests only.*

## Saving and backups

- Saving replaces the plugin after writing a backup to `%LOCALAPPDATA%\SESPstudio\backups`. A new
  plugin never replaces a file. *On Windows*, through MO2.
- Backups are never deleted by the app.
- Several plugins are saved one after the other. When one fails, those saved before it stay saved.
- Refused: read-only files, a file that another program changed since it was read, and a plugin whose master is
  not saved yet, unless both are saved together.
- A master that is not in Data is named before anything is written. The plugin can still be saved, except for
  changed links to that master, because they cannot be checked. *Automated tests only*, 2027-01-01.
- Another program that writes the file between the last check and the replacement is not noticed.
- **Restore a backup** changes the plugin in the list; saving writes it. *On Windows*: the old
  values came back and were marked. It needs all masters in Data. Backups are matched by filename
  only, so those of another profile are listed too. It lists at most 500 records, and 50 values for each.
- To restore a plugin that is missing or cannot be read, copy its `.bak` file by hand.
- Plugins above 64 MiB cannot be edited, copied from or restored. A copy, edit or master cleanup that would make
  a plugin larger than that is refused. For edits this is known only when saving; they are kept. *Automated tests
  only*, 2026-12-31; no test covers it for a master cleanup.

## Plugins of the game

`Skyrim.esm`, `Update.esm`, `Dawnguard.esm`, `HearthFires.esm`, `Dragonborn.esm`, `SkyrimVR.esm`,
`_ResourcePack.esl` and Creation Club `.esm` and `.esl` files cannot be changed, and no new plugin can
take such a name. This cannot be switched off. *On Windows.*

## AI access

An AI app can read the loaded plugins and suggest changes and copies, which the user approves. See
[AI_ACCESS.md](AI_ACCESS.md) for what it covers.

- *On Windows* with Claude Desktop, through MO2: reading, suggesting, approving and rejecting. A
  suggested new light plugin was saved, had no errors in SSEEdit and worked in game (2026-12-25).
- Suggested copies into existing plugins, and saving a suggested value: *automated tests only*.
- An AI app cannot change ingredients, outfit items, head parts, extra parts, factions, spells or
  inventory. It can replace an armor's addon or an extra race, but not add or remove one. It
  cannot add a field or a texture slot.

## The app

| Part | Confirmed |
| --- | --- |
| English and Korean | Korean wording accepted by the user. *Not checked:* all Korean screens on Windows. Record values, logs, AI answers and many error reasons stay in English. |
| Record dropdown, menu bar, toolbar, shortcuts, tab counts | On Linux. *Not checked* on Windows, including shortcuts with the Korean input method on. Menus have no Alt keys. |
| Colors and sizes | On Windows in English: plugin list, record view, right-click menu, About and copy window. *Not checked:* other windows, Korean menus, MO2. |
| App icon | Title bar on Windows. *Not checked:* taskbar, MO2. |
| Logs and developer mode | The panel was opened on Windows. *Not checked:* the log file and its folder button there. A crash in a graphics driver, or a program ended from outside, is not logged. The AI helper does not write into the log. |

## Not supported

- Creating records from nothing, and deleting records
- Winning overrides, conflict detection, merged patches and load-order FormIDs
- Cleaning identical-to-master and deleted records, and SSEEdit's error check
- Changing FormIDs, and converting a plugin to light or master
- Editing scripts, conditions and string files
- Making or changing meshes, textures and FaceGen files
