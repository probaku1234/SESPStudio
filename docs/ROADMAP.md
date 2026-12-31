# Roadmap

What belongs to each release, and in what order. What works today is in
[SUPPORT_STATUS.md](SUPPORT_STATUS.md).

## Version 0.1

The first release, agreed on 2026-12-25.

| Step | State |
| --- | --- |
| 1. Logs and developer mode | Built |
| 2. English and Korean | Built |
| 3. One shared way to describe records | Built |
| 4. Show all record types that SSEEdit knows | Built, except for what is listed below |
| 5. Edit the common types: weapon, recipe, outfit, head part, NPC, armor, armor addon, texture set | Built and confirmed |
| 6. Release | Open |

Left before the release:

- Clean unused masters on Windows, and run SSEEdit's **Check for Errors** on the result.
- Compare more record types with SSEEdit.
- Show layouts that depend on the record version or on another value.
- Group dialogue responses under their topics.
- Write a short user guide with the known limits.
- Check the README's comparison with SSEEdit.
- Package a zip with the license files. The release must offer the source of
  `crates/sesp-definitions` and say so, because that folder is under MPL-2.0.

## After 0.1

Not agreed in detail, and in no fixed order:

- Copy and clean record types other than armor, armor addon and texture set
- Edit more record types, up to every type
- Edit the string files of localized plugins
- Light plugins: check whether a plugin can be light, renumber its records, and set the flag as a
  separate, confirmed step. It must name dependent plugins, FaceGen, voices and saves that would break,
  and refuse when links cannot be checked. See [REQUIREMENTS.md](REQUIREMENTS.md).
- Conflict detection

SESPstudio aims for broad compatibility with SSEEdit's records and features in the long term.
