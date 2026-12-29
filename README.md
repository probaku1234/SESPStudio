<p align="center">
  <img src="assets/sespstudio.png" alt="SESPstudio icon" width="96">
</p>

<h1 align="center">SESPstudio</h1>

<p align="center">
  A Skyrim Special Edition plugin editor written in Rust, with review-before-save AI access.
</p>

> **Status:** early development, working toward version 0.1. There is no download yet; build it from source. SESPstudio does **not** replace SSEEdit. Keep backups of your plugins, and check them in SSEEdit and in the game before you share them.

![SESPstudio showing an armor record](docs/images/screenshot.png)

## Contents

- [About](#about)
- [Features](#features)
- [SESPstudio and SSEEdit](#sespstudio-and-sseedit)
- [Limitations](#limitations)
- [Getting started](#getting-started)
- [AI access](#ai-access)
- [Development](#development)
- [Roadmap](#roadmap)
- [Contributing](#contributing)
- [License](#license)
- [Acknowledgments](#acknowledgments)

## About

[SSEEdit (xEdit)](https://github.com/TES5Edit/TES5Edit) is the established, very capable tool for Bethesda plugins. SESPstudio is a separate, smaller editor inspired by it. It concentrates on everyday mod work, such as outfits, weapons, recipes, head parts and NPCs, with values edited in place and every change reviewable before it is saved.

## Features

- **Browse** plugins in a record tree, with cells and worlds grouped as in SSEEdit. All 134 record types show named fields.
- **Read in-game names** from string files and BSA archives of localized plugins.
- **Edit in the row**, with lists of valid records for links, path suggestions and a check that model and texture files exist.
- **Review changes** in the Changes and History tabs, with undo and redo.
- **Copy records** (armor, armor addons, texture sets) as new records or overrides, into the same, another or a new plugin, optionally with the records they link to.
- **Save safely:** replacing a plugin first writes a backup, which you can restore from the app.
- **Game plugins are read-only.** `Skyrim.esm`, the DLC masters and Creation Club files cannot be changed.
- **Mod Organizer 2:** run it from MO2 to work with your virtual `Data` folder.
- **AI access** through MCP: an AI app can read your loaded plugins and suggest changes, which you approve or reject.
- **English and Korean** interface.

### What you can edit

| Record | Editable |
| --- | --- |
| Armor (`ARMO`) | Name, description, value, weight, rating, body slots, armor type, models, alternate textures, keywords, addons, sounds, enchantment and other links, bounds |
| Armor addon (`ARMA`) | Priorities, body slots, models, alternate textures, races, skin textures, sounds, art object |
| Texture set (`TXST`) | Texture paths, decal data, flags, bounds |
| Weapon (`WEAP`) | Name, description, model, damage and other numbers, keywords, most links |
| Recipe (`COBJ`) | Ingredients and counts, created item and count, workbench |
| Outfit (`OTFT`) | Items |
| Head part (`HDPT`) | Name, model, flags, type, texture set, color, races, extra parts, part files |
| NPC (`NPC_`) | Name, class, race, stats, skills, AI data, appearance, outfits, factions, spells, inventory |
| Misc item (`MISC`) | Value and weight |
| File header (`TES4`) | Author and description |

Other record types are view only. Some fields of the types above are too; see [support status](docs/SUPPORT_STATUS.md).

## SESPstudio and SSEEdit

The SSEEdit column summarizes its [documentation](https://tes5edit.github.io/docs/).

| Task | SESPstudio | SSEEdit |
| --- | --- | --- |
| Games | Skyrim SE/AE | Oblivion, Fallout and Skyrim games, and more |
| Browse records | Yes | Yes |
| Edit records | The types listed above | Broad |
| Create records from scratch | No (copies only) | Yes |
| Delete records | No | Yes |
| Copy as new record or override | Armor, armor addons, texture sets | Yes |
| Referenced by | Selected record types | Yes |
| Conflict detection and filters | No (only a raw comparison of one record across plugins) | Yes |
| Merged patches | No | Yes |
| Clean identical-to-master and deleted records | No | Yes |
| Remove unused masters | Only plugins made of armor, armor addons and texture sets | Yes |
| Check for errors | No | Yes |
| Renumber FormIDs, convert to ESM | No | Yes |
| Scripts | No | Yes |
| LOD and SEQ generation | No | Yes |
| Undo and redo | Yes | No general undo |
| AI access with approval | Yes | Not built in |

**Use SSEEdit** for conflict resolution, patches, cleaning, scripts and error checks. **Try SESPstudio** for focused editing of the record types above.

## Limitations

- Windows and Skyrim SE/AE only. It has been used with Mod Organizer 2; other mod managers are untested.
- Localized plugins can be viewed but not edited.
- EditorIDs and file paths must be ASCII. Names and descriptions can use any language, saved as UTF-8.
- No load-order calculation, winning overrides or runtime FormIDs.
- **Referenced by** reads armor, armor addon, outfit, leveled list, recipe, form list, container, NPC, race and weapon records, in the selected plugins and their masters.
- Adding and removing fields is possible only in some cases.
- No FaceGen files are made. After changing an NPC's face, export FaceGen in the Creation Kit.
- Very large edited plugins (above 64 MiB) are not supported.
- Unsaved changes are lost if the app crashes.

The full list is in [support status](docs/SUPPORT_STATUS.md).

## Getting started

### Requirements

- Windows
- Skyrim Special Edition or Anniversary Edition
- [Rust](https://rustup.rs/) (tested with 1.95) with the Visual Studio C++ build tools and a Windows SDK

### Build

```powershell
git clone https://github.com/probaku1234/SESPStudio.git
cd SESPStudio
cargo build --release
```

This makes `target\release\sesp-desktop.exe` (the editor) and `target\release\sespstudio-mcp.exe` (the helper for AI access).

If the release build stops with `Failed to find fxc.exe`, point to the shader compiler of your Windows SDK and build again. Change the version number to one you have:

```powershell
$env:GPUI_FXC_PATH = "C:\Program Files (x86)\Windows Kits\10\bin\10.0.19041.0\x64\fxc.exe"
cargo build --release
```

### Run

1. In Mod Organizer 2, add `target\release\sesp-desktop.exe` as an executable and start it from MO2. Without MO2, start the file directly.
2. Confirm the `Data` folder, or pick another with **File > Choose Data directory**.
3. Tick the plugins you want and load them.
4. Select a record, then double-click a value to edit it.
5. Check the **Changes** tab, then save with **Ctrl+S**.

Settings, logs and backups are kept in `%LOCALAPPDATA%\SESPstudio`.

## AI access

With AI access on, an app such as Claude Desktop can search and read the loaded plugins and suggest changes and copies. Nothing changes until you approve it, and the AI cannot save.

It is off each time the app starts and listens only on your own PC. What the AI app reads can be sent to its AI service. Setup and security notes are in [AI access](docs/AI_ACCESS.md).

## Development

| Crate | Contents |
| --- | --- |
| `sesp-format` | Reading and writing plugin, string and archive files |
| `sesp-definitions` | Record layouts (MPL-2.0) |
| `sesp-schema` | Decoding records with those layouts |
| `sesp-service` | Editing, copying, saving and search |
| `sesp-desktop` | The [GPUI](https://github.com/zed-industries/gpui) interface |
| `sesp-ipc`, `sesp-mcp` | Local connection and MCP server for AI apps |

```powershell
cargo build -p sesp-desktop                      # debug build
cargo nextest run --all-features                 # tests (needs cargo-nextest)
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --all
cargo llvm-cov nextest --all-features --workspace  # coverage (needs cargo-llvm-cov)
```

More detail: [architecture](docs/ARCHITECTURE.md), [UI design](docs/UI_DESIGN.md), [testing](docs/TESTING.md).

## Roadmap

Before 0.1: compare more record types with SSEEdit, handle layouts that depend on the record version, and package a release. See the [roadmap](docs/ROADMAP.md).

## Contributing

Bug reports, translations and code are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## License

SESPstudio is under the [MIT License](LICENSE), except for one folder.

[`crates/sesp-definitions`](crates/sesp-definitions) is under the [Mozilla Public License 2.0](https://mozilla.org/MPL/2.0/), because parts of it are converted from xEdit's record definitions.

## Acknowledgments

- [xEdit](https://github.com/TES5Edit/TES5Edit) by ElminsterAU and the xEdit team, for years of format research
- [Mod Organizer 2](https://github.com/ModOrganizer2/modorganizer)
- [GPUI](https://github.com/zed-industries/gpui) and [gpui-component](https://github.com/longbridge/gpui-component)
- [Best-README-Template](https://github.com/othneildrew/Best-README-Template), for the layout

SESPstudio is not affiliated with Bethesda Softworks or the xEdit team. Skyrim is a trademark of its owner.
