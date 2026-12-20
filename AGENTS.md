# Better Mail

A native desktop mail client for Linux, macOS and Windows that keeps several accounts (IMAP/SMTP,
Gmail, Microsoft Graph, Exchange Web Services, CalDAV calendars) side by side, with private
conversations, piles, tags, a calendar and contacts.

- **Glossary**: `docs/glossary.md`. Name things with its terms, in code and prose; add a term when
  you introduce a concept.
- **Decisions**: `docs/adr/`, one record per area (index in its `README.md`). Read the area's
  record before changing it, and update it in place when a decision changes; only a new area
  gets a new record.
- **Skills**: `.agents/skills/`. Load the skill for the area you touch: Rune, Rust best practices,
  Rust async, or Turborepo.

## Layout

- `apps/desktop` (Cargo `better-mail-desktop`, binary `better-mail`): the desktop app, Rune UI.
- `packages/mail-core`: the protocol-neutral model (`Letter`, `Mailbox`, `Outbox`, body parsing).
  No UI code.
- `packages/mail-engine`: the blocking engine: routing to providers, SQLite cache, search,
  filing, tags.
- `packages/mail-imap`, `mail-smtp`, `mail-gmail`, `mail-exchange`, `mail-caldav`, `mail-oauth`,
  `mail-http`, `mail-discovery`: providers, sign-in and account discovery.
- `packages/litehtml`, `packages/litehtml-sys`: the vendored HTML renderer for designed letters.
  Local changes are marked `Better Mail:` in their doc comments.
- `docs/`: glossary, ADRs, README images. `scripts/`: Bun and Python scripts.
- `packaging/` and `.github/`: icons, desktop entry and per-platform packaging; CI and release.

## Commands

Scripts live in `package.json`; Turborepo maps Rust tasks to Cargo. Run `bun run lint` and
`bun run test` before calling work done; `bun run format` formats.

- Start the app with `bun run dev:desktop` (`dev` profile). `bun run build:release` builds what
  ships; `build:quick` and `build:perf` are optimized builds for local speed checks and profilers.
- Headless UI check: `cargo run -p better-mail-desktop -- --snap shot.png --scene <scene>`, then
  look at the PNG. Scenes are listed in `apps/desktop/src/main.rs` (`mailbox`, `html-mail`,
  `settings`, …). `--tree` dumps the element tree.
  Debug builds only: an optimized build ignores these flags and opens the app on the real mail store.
- Live network tests are `#[ignore]`d: `cargo test -p <crate> -- --ignored`.
- Build cache: with `cargo-reapi` installed (Linux, macOS), Turbo's Cargo tasks restore library
  compiles from one cache shared by every worktree. Run other Cargo commands as
  `bun scripts/cargo.ts <args>` to use it too; `bun run cache:gc` trims it.

## Build general

Build general internal APIs and put features on top of them. A feature arrives as a variant of
an existing vocabulary flowing through the existing paths (engine call on a worker, `State`
methods, shared components), with tests at each layer. When a feature needs a path that doesn't
exist yet, build the path generally and record it in its area's ADR.

## Conventions

- Rust: `thiserror` in libraries; `unwrap`/`expect` only in tests (clippy enforces it);
  `#[expect(lint, reason)]` over `#[allow]`.
- Async: channels over shared state; network, storage and keyring work runs on workers, never on
  the UI thread.
- Rune: stable keys on interactive elements; modes as explicit state machines.
- Text: every user-facing string is a `Label` in the catalog in `apps/desktop/src/i18n.rs`, with
  English, German and French entries; element keys use stable IDs, never translated labels.
- Tests: names read as sentences (`a_failed_sign_in_should_show_its_error`), one behaviour each.
  UI behaviour is tested headless with `rune::Runtime`.
- Reading HTML mail: a designed letter (its own stylesheet, layout tables, remote images,
  backgrounds or sizing, decided by `mail_core::designed_html`) is drawn as authored by litehtml;
  HTML that only marks up text reads in the app's theme through the structured reader. ADR 0001
  records the details.

## Dependencies

- Rune is pinned to one rev in `[workspace.dependencies]`; `rune-notify` and every
  `[patch.crates-io]` entry use the same rev, and the patch table mirrors Rune's own. When
  bumping, update every rev and compare with Rune's root `Cargo.toml`.
- `rust-toolchain.toml` matches Rune's toolchain.
