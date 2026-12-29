# Agent instructions for SESPstudio

Read README.md and all documents under docs/ before implementation. Requirements describe the requested behavior; architecture and roadmap contain proposals to validate. Do not silently expand scope or make irreversible changes.

## Development rules

- Rust is the primary implementation language; GPUI is the desktop UI.
- Target Windows and Skyrim SE/AE first. Run through MO2.
- Keep binary parsing, domain rules, application services, GUI and MCP adapters separate. Neither UI nor MCP implements domain rules directly.
- A shared workspace is the source of truth. AI edits are proposed, reviewable and reversible before commit and disk save.
- Preserve unmodified binary records and unknown data. Fail closed when reference coverage is insufficient for safe global transformations.
- Never edit real installed plugins in automated tests or use a user's active mod list as a writable fixture. Use isolated synthetic or authorized disposable copies.
- No silent master removal, ID reuse affecting existing references, ESL flagging, header version upgrades or save overwrite. Report blockers and changes.
- Treat paths and MCP arguments as untrusted. Read/write only explicitly permitted workspace files; require user approval for persistent changes. Keep IPC local and authenticated.
- Use actual game format rules and xEdit as a behavioral reference. Do not translate whole codebases blindly or copy existing UI assets.

## Tests and quality gates

- Extensive unit and integration tests are mandatory; regression tests for every bug fix.
- Maintain line and function coverage strictly above 95% across the workspace and each core crate. Use cargo-nextest and cargo-llvm-cov. Do not exclude production code merely to meet the gate or weaken tests.
- Test errors, boundary conditions, malformed input, collisions, rollback and unknown fields, not just happy paths.
- Use property tests for binary parsing and ID operations, round-trip tests for serialization, and differential tests against xEdit on disposable fixtures.
- Prefer deterministic tests with independent temporary directories; no shared mutable fixture paths.
- Run formatting, Clippy, nextest, doctests and coverage gates before declaring completion. Record Windows/MO2 end-to-end checks separately if unavailable in CI.
- Do not claim tests or coverage pass without results.

See docs/TESTING.md for commands and scope. Performance is a first-class requirement: benchmark critical changes; avoid eager full decoding and blocking the UI; bound memory/cache growth.

## Past mistakes

Read docs/MISTAKES.md before starting work and check its closing list before saying that work is done. Add every new bug that a mistake caused.

## Definition of done

1. Acceptance criteria met and implementation reviewed.
2. Meaningful unit/integration and regression tests as applicable.
3. Quality gates pass; unexecuted platform checks clearly disclosed.
4. No known corruption risks or unexplained performance regressions.
5. Relevant documentation updated.
