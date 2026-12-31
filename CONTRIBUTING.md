# Contributing to SESPstudio

Thank you for helping. The project is young, so please **open an issue before starting a large change**.

By contributing, you agree that your contribution is under the [MIT License](LICENSE), or under the MPL-2.0 for files in `crates/sesp-definitions`.

## Report a bug

Include:

- What you did, what you expected and what happened
- SESPstudio version or commit, Windows version, and whether you used Mod Organizer 2
- The record type and field, and what SSEEdit shows for the same record
- A screenshot, and the log if the app failed (turn on developer mode in **Tools > Settings**, which also opens the log folder)

Check logs and screenshots for personal information before you post them. Do not attach game files, other authors' mods, or `ai-access.json`. A small plugin that you made yourself and that shows the problem is very helpful.

## Ask for a feature

Say what you are trying to make, the record types involved, and how you do it today.

## Change the code

1. Fork the repository and make a branch.
2. Read [AGENTS.md](AGENTS.md), which holds the development rules, and [docs/MISTAKES.md](docs/MISTAKES.md), which lists past mistakes and a checklist.
3. Make the change with tests.
4. Run the checks:

   ```powershell
   cargo fmt --all
   cargo clippy --all-targets --all-features -- -D warnings
   cargo nextest run --all-features
   cargo test --doc --all-features
   ```

   GitHub runs these and the coverage check for every pull request.

5. Open a pull request. Say what you tested and what you did not, for example on Windows, through MO2 or against SSEEdit.

### Rules that matter most

- Keep file parsing, domain rules, services, the interface and the MCP server separate.
- Keep unknown data and unchanged records byte for byte. When something cannot be checked, refuse the change.
- Never make game plugins writable. AI changes are suggestions that the user approves; the AI cannot save.
- Test with synthetic plugins or disposable copies, never with a mod list you use.
- Every bug fix gets a test that fails without it. Line and function coverage stay above 95%.
- Update the documentation that your change affects.

## Translate

Screen texts are in `crates/sesp-desktop/locales`. To add a language, copy `en.json`, translate the right-hand side, keep every `{name}` place, and add one line to `LANGUAGES` in `crates/sesp-desktop/src/language.rs`. A test reports missing sentences.

## Record definitions

Files in `crates/sesp-definitions` are under MPL-2.0. Keep the notice at the top of each file, and say where a definition came from.
