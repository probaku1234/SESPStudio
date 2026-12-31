# Outfit creation MVP

Outfit creation is the first complete workflow of SESPstudio. This page says what belongs to it.
What works today is in [SUPPORT_STATUS.md](SUPPORT_STATUS.md), and what is left is in [ROADMAP.md](ROADMAP.md).

## Workflow

1. Start through MO2, and select plugins with their required masters.
2. Copy `ARMO`, `ARMA` and `TXST` records as new into an existing or new plugin.
3. Edit fields and links, and review the changes.
4. Check for unused masters and remove them.
5. Save explicitly.

Users may copy step by step, and keep the original plugin as a master while links still need it.

## Fields

| Record | Fields |
| --- | --- |
| `ARMO` | Record header, `EDID`, `OBND`, `FULL`, model paths and alternate textures, `BOD2`, `RNAM`, keywords, `DESC`, armature links, `DATA`, `DNAM` |
| `ARMA` | Record header, `EDID`, `BOD2`, `RNAM`, `DNAM`, male and female world and first-person models, alternate textures with shape name, texture set and index, additional races |
| `TXST` | Record header, `EDID`, `OBND`, texture paths and flags |
| `TES4` | Plugin metadata and masters |
| `RACE`, `KYWD` | Lookup for links |

Check variants and format rules against SSEEdit. Keep unknown data, and show clearly what is not supported.

## Copying, masters and saving

- New records go into existing plugins, new ESP files and new light ESP files, with valid IDs that collide with nothing.
- Needed masters are added. Links between copied records can point to the copies.
- Removing masters needs complete knowledge of the plugin's links, names what prevents it, shows a preview, and never drops a dependency silently.
- Saving checks the result, writes a backup and notices changes made by other programs.
- Meshes and textures are not copied.

## AI access

Reading and suggesting use the same workspace as the window. Suggestions need the user's approval, and
saving stays with the user. See [AI_ACCESS.md](AI_ACCESS.md).

## Help while editing

- Path suggestions and checks for models and textures. A path may be entered before the file exists. The
  check tells apart found, not found where it looked, and not checked.
- Links are picked by EditorID, name or FormID.
- Body slots have their own controls, and each field checks its values.
- Suggestions and scans do not block the window.

Replacing in many records at once and automatic repairs can follow later.

## Done when

The whole workflow has been carried out through MO2 and checked in SSEEdit and in Skyrim, with disposable
data. The gates in [TESTING.md](TESTING.md) apply throughout.

Not part of it: all record types, conflict resolution, mesh editing and changing FormIDs of existing plugins.
