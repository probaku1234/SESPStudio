# Mistakes that became bugs

Read this before starting work and again before saying that work is done. When a mistake
of yours causes a bug, add it here in the same change as the fix and its regression test.

Written 2026-12-26 from the project documents and the working history that was still at
hand. Older bugs may be missing.

## Comparing with SSEEdit

| Bug | The mistake | Do this from now on |
|---|---|---|
| Cells and placed objects were one flat list per type. | Built the list from record types only, without looking at how SSEEdit arranges the file's groups. | Before building a view that SSEEdit also has, write down its levels, order, columns and texts from SSEEdit or the user's screenshot, and match each. |
| Levels of the cell tree did not step in evenly; a record stood left of its group. | Chose a separate offset for folders, records and groups, and judged one screenshot by eye as good enough. | Take every indent from one function of the depth. Test that each level is one step further in. |
| Placed records showed `Skyrim.esm 0CC7B3` instead of the base record, and no `Placed Object`. | Did not read masters, and checked with test plugins whose bases were all in the same file. | Test every link and name with its target in the same file, in a master and in a missing master. Never show a stand-in where the master can be read. |

## Reading records

| Bug | The mistake | Do this from now on |
|---|---|---|
| Records past the first 5,000 of a type had no EditorID. | A limit that cut results without saying so. | No silent limits. Show what was left out, and test one past every limit. |
| Cells and placed records had no field names. | The converter skipped definitions it did not understand and said nothing. | A converter or reader must list or fail on what it skips. After converting, count unnamed and wrong-sized fields per type on real data. |
| Parts of quests, scenes, packages and races stood loose or in the wrong group. | Flattened alternative layouts and assumed a field code appears once. | Test repeated field codes, alternatives and stray fields, and count loose fields on a copy of `Skyrim.esm`. |
| Some list entries showed raw bytes, and condition values that are not links were treated as links. | Assumed one shape for every list and parameter. | Test each shape: one field or several, and each kind of parameter. |
| A string file with too much text was refused without a word, and the next archive or English file then gave other names in its place. Found by review of the fix. | Added a limit that returned an error the loader read as "file missing". | A limit must be told to the user with its cause, and a file that was refused is not a missing file: nothing replaces it. Test the limit through the loader, not only the parser. |

## Saving

| Bug | The mistake | Do this from now on |
|---|---|---|
| A plugin just below 64 MiB was saved larger than that, and could then not be edited or restored in the app. | Checked the size when reading a plugin, but not what the app makes itself. | A limit on what the app can read also applies to what it writes. Test exactly the limit and one byte more. |
| A plugin was saved without a word when one of its masters was no longer in Data. | Checked only that masters were not unsaved, and took it for granted that the others were there. | Before writing, check everything the file needs to load. Test it for every way of saving. |

## The window

| Bug | The mistake | Do this from now on |
|---|---|---|
| After restoring a backup, only the record list said **not saved**. | Each view decided by itself what was changed. | After a change to shared state, check every place that shows it: list, heading, fields, tabs, plugin list. |
| Unfolding `Skyrim.esm` showed the plugin list while it was being read. | Did not think about what the screen shows during a slow read. | Look at the screen before a background read ends. Try the largest real plugin. |
| Only one plugin could be unfolded at a time. | Kept the list's open state for one plugin only. | Ask what happens with two or more of everything. |
| Panels could not be resized in every state, long lists had no scroll bars, and some values could not be edited in their row. | Checked only the usual state of the screen. | Try each panel open and closed, with long and wide content, and every kind of value. |
| Clicking a record or file in the list under a value closed the box without taking it. | Tested the lists with the keyboard only. The remembered place of the list was lower than the list, so a click counted as outside. | Test every list and button with the mouse as well as the keyboard. An absolute element needs its corner set. |
| After changing a recipe's ingredients, the rows still showed the old values. Found on screen before release. | Matched the group by a name typed from memory (`Ingredient`, it is `Items`), and the test read only the saved file. | A story test for an edit reads the values the rows show, not only the saved bytes. |
| The Changes and History tabs showed backslashes around names and in paths, and Korean text as byte codes. Found on screen. | Escaped a text byte by byte to make it safe, and tried it only with plain English values. | Show user text with only control characters escaped, and test it with Korean, quotes and a path. |
| A Korean armor or weapon name showed as "unavailable" in the record, though the list showed it. Found on screen. | Showed a name with the rule made for editing it (English letters only), and no test had a Korean name in that place. | Showing text and allowing a change to it are separate rules; test the record view with Korean names. |
| The list of extra parts did not open its panel, and its picker offered nothing. Caught by tests before release. | The row stands on another subrecord (`PNAM`), and some code read that subrecord's signature. | A row that stands on another subrecord gets its signature in one place (`selected_signature`); try its panel and its picker in a story test. |
| Most of an NPC's 32 flag buttons ran off the right edge of the panel. Found on screen before release. | Reused a one-line row of buttons made for a few choices, and the story clicked only the first ones. | When a list of choices is longer than any before, look at it in the window and test that the last one is inside it. |
| The new FaceGen note pushed a button of the hint bar onto a second line. Found on screen before release. | Put a much longer text into a bar that had only held a short one. | When a text on screen becomes longer, look at everything beside it, in each language. |
| An added skin showed only its FormID, and the panel below showed another field's raw bytes. Found on screen before release. | A row for a field that is not in the file borrows a neighbor's row; only the value and saving were thought about. | For a row that stands on another, check everything that reads the row: names, panel, menu. Assert the whole value text. |
| Searching for an item to add to an NPC's inventory did nothing. Caught by a story test before release. | Gave link types only to entries with no other description, and `CNTO` has one that names no type, so the search stopped without a word. | Run the search of every new list in a story test, down to adding what it finds. |
| An armor showed its addon list twice. Seen on screen before release. | Added the list's own rows and did not hide the record's rows in the screen layout that armor has for itself. The story test read only the new rows. | When a field gets new rows, test that its old rows are gone, and look at every record type's own layout. |
| After any unsaved change, empty rows for fields a record lacks were marked as changed, for NPCs and then armors. Caught by a story test. | Built those rows for the screen but not for the saved version they are compared with, and counted a changed neighbor as their change. | Build both sides of a comparison the same way; assert which rows are marked, not only that some are. |
| In Korean, the body slot, armor type, weight slider and texture flag buttons failed to apply. Found while adding `BODT`. | Passed the translated label to the editor as the field name. Tests pressed these buttons only in English. | Field names stay in English; translate only what is shown. Press new buttons in Korean in a test. |
| Empty texture slots offered for adding were marked as a wrong file type. Caught by an existing test before release. | Gave the new rows the path check while their value was the word "None". | A check reads only real values; assert the marks of empty rows. |
| The hints in the new filter boxes stayed English after switching to Korean. Seen on screen before release; no automated test reads a hint. | Gave new text boxes their hint once and did not add them to the list that is set again on a language change. | Add every new text box to `relabel_inputs`, and look at it after switching the language. |
| Double-clicking a group heading opened a box for the field selected before. Harmless to look at until the record dropdown covered the rows below; caught by a story test. | A double click edits the selected field without asking what was clicked. | A double click acts on what is under the pointer; test double-clicking a heading with a field selected. |
| A key event without a key name matched the commands that had no shortcut, so typing on a game plugin jumped to the plugin list. Caught by a story test before release. | Compared key strings without excluding the empty one, which also meant "no shortcut". | Never let "none" be a value that can match; test it with an empty key event. |
| Checking unused masters replaced the page below. | Put a result where the user was working. | Results never replace the page; see UI_DESIGN.md. |
| On armor addons, factions, spells and inventory the records to add were cut off under the search box, with no way to scroll. Found by a story test when the list moved into the panel. | Gave these lists the short strip made for one value; tests searched for one name, so one result fitted. | A panel with a list opens full and scrolls. Test a list with more than one entry and check that the second is on screen. |
| The hint of the new record-list box stayed English in Korean, the same mistake as the filter boxes. Seen on screen before release. | Added a box and not its line in `relabel_inputs`. | A test now counts the hinted boxes against that list. |
| Buttons in a table row, such as Discard, were much wider than their text, with the text at the left, and the row's texts sat above the button's middle. Seen by the user. | Put a button in a fixed-width cell that stretched it, and aligned rows at the top. | A button's cell is a flex box, and rows with buttons are centered. A test measures the button and the row. |

## Before saying that work is done

1. Compare with SSEEdit, or with the user's screenshot, item by item: levels, indent,
   columns, texts, order.
2. Try it with data shaped like the user's: masters, names from string files, large
   types, and Korean.
3. Look at the real window in every state that changed, including while loading.
4. Add a regression test that fails without the fix.
5. Say what was not tried on Windows, through MO2 or against SSEEdit.
