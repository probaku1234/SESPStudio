# AI access

An AI app on the same PC can ask the running SESPstudio about the plugins that are loaded in it. It uses the Model Context Protocol (MCP). It can also suggest changes. They do nothing until you approve them, and only you can save.

| Question | Answer |
|---|---|
| `list_open_plugins` | Loaded plugins, masters, unsaved changes, and the plugin and record on screen |
| `plugin_contents` | Masters, flags and the number of records of each type |
| `search_records` | Records by part of the EditorID or name, by FormID, or all of a type |
| `read_record` | Every field, where links lead, unsaved changes with the saved value, whether model and texture files exist, and other loaded plugins with the record |
| `find_references` | Records that use a record |
| `suggest_changes` | Keeps suggested changes for you to review |
| `suggest_copy` | Keeps a suggested copy of records, into a loaded or a new plugin, for you to review |
| `list_suggestions` | Which suggestions wait, and which you approved or rejected |

Answers always include unsaved changes. Try questions such as "Which texture sets does the armor I am looking at use?" or "Which texture files of this plugin are missing?"

What answers do not cover: plugins that are not loaded, files inside BSA archives other than string files, names whose string files are not found, and fields that the editor does not know, which are given as bytes. References are searched in the same record types as in the **Referenced by** tab. Edited plugins above 64 MiB cannot be read.

## Suggested changes

Ask Claude for a change, such as "Make the armors of this plugin weigh half as much". **Review suggestions** then appears at the top of SESPstudio. Its window shows the reason, and the present and new value of each change. Approve or reject them one by one or all together, or decide later.

- An approved change is an unsaved change like your own: it is in the **Changes** and **History** tabs and can be undone.
- A change is checked when it is suggested and again when it is approved. If the value is no longer what the window shows, it is not changed, and the window shows the new situation.
- If one change of a group is wrong, none of the group is suggested, and Claude is told why.
- A new suggestion for the same value replaces one that waits. At most 100 can wait, and 128 fields can have unsaved changes.
- What can be suggested: EditorIDs, names, descriptions, numbers, flags, model and texture paths, race, armature and other links that the editor can change, armor keywords, and the values of existing alternate textures. Names and descriptions take any letters; EditorIDs and paths are ASCII only, as in the editor.
- What cannot: adding a field, adding or removing alternate textures, removing records, and links to a plugin that is not a master yet.
- Plugins of the game cannot be changed, see [SUPPORT_STATUS.md](SUPPORT_STATUS.md).
- Copies follow the rules of the copy window: armor, armor addon and texture set records only, up to 128 at once, into an `.esp` plugin. The window shows the old and new EditorIDs, the links between the new records, the masters, and linked records that are not part of the copy. A copy is approved or rejected as a whole and is one step in **History**.
- For a variant, such as another color, Claude first suggests the copy. After you approve it, it can suggest changes to the new records. Texture files have to exist or be made elsewhere.
- **Approve all** works from top to bottom. When a suggestion no longer fits after an earlier one, it stays with the reason.
- Suggestions are not kept when SESPstudio closes or another Data directory is opened.

## Set up Claude Desktop

1. Build the whole project with `cargo build`. This makes `sesp-desktop.exe` and the helper `sespstudio-mcp.exe` in the same folder.
2. Start SESPstudio through MO2, click **AI access** in the top bar, and choose **Copy the text**.
3. In Claude Desktop, open **Settings**, then **Developer**, and choose **Edit Config**. Put the text into the file. If the file has other servers already, tick **The file has other servers already** first and put the text inside the existing `mcpServers`, after a comma. A second `mcpServers` inside the first does not work.
4. Quit Claude Desktop completely, also in the notification area, and start it again.
5. In SESPstudio, tick **Allow AI access**. Then ask Claude which plugins are open in SESPstudio.

Access is off whenever SESPstudio starts. Claude Desktop does not need a restart when it is turned on or off.

## When it does not work

- **Claude does not know SESPstudio.** On some Windows installations of Claude Desktop, **Edit Config** opens a file that the app does not read. Put the same text into `%LOCALAPPDATA%\Packages\Claude_pzs8sxrjxfjjc\LocalCache\Roaming\Claude\claude_desktop_config.json` if that folder exists, and restart Claude Desktop.
- **"SESPstudio is not running."** Start it through MO2.
- **"AI access is off."** It turns off each time SESPstudio starts. Click **AI access** and tick **Allow AI access**. Claude Desktop does not need a restart.
- **"SESPstudio is running, but cannot be reached."** Turn AI access off and on again. If that does not help, security software may block connections inside the PC.
- **"It is on in another SESPstudio window."** Only one window at a time can have AI access. Turn it off in the other one, or close it.
- **"From different versions", or new questions are missing after an update.** Quit Claude Desktop, build the whole project again, and start both programs.
- **`cargo build` cannot replace `sespstudio-mcp.exe`.** Claude Desktop is using it. Quit Claude Desktop first.

## Security

- SESPstudio listens on 127.0.0.1 only, on a port that Windows chooses, and only while access is allowed.
- Each time access is allowed there is a new random key. It is kept with the port in `%LOCALAPPDATA%\SESPstudio\ai-access.json` and removed when access is turned off or the app closes. After a crash the file stays behind, but its key no longer opens anything.
- `running.lock` in the same folder is empty. SESPstudio holds it while it runs, so that the helper can tell a closed app from AI access that is off.
- Both sides prove that they know the key without sending it. Messages are not encrypted, since they do not leave the PC.
- Any program that runs as the same Windows user can read the key. This protects against other users and web pages, not against malware in the same account.
- What the AI app is told can be sent to its AI service, for example to Anthropic by Claude Desktop.
- Names and texts in plugins come from mod authors. The helper tells the AI app to treat them as data. Look at each suggestion before you approve it.
