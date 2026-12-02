# loadout

**loadout** is a cross-platform (Linux, macOS, Windows) Rust CLI synchronizer that declaratively installs agent skills, commands, rules, agents, and instructions from Git and local sources into coding harness directories.

## Requirements

- Rust / Cargo (`>= 1.82`, edition 2021); `git` on `PATH` for remote `url` sources. Windows uses directory junctions; Unix uses symlinks.

## Subcommands

All commands emit one JSON document on stdout (`0` success, `1` fatal/refusal/error, `2` bad args; no `--help` or `--json`). Common flags (`--repo`, `--decl <file|->`, `--home <dir>`, `--harnesses <file>`) go before or after the subcommand.

| Command | Action |
|---|---|
| `fetch` | Partial-clone and checkout pinned 40-hex Git sources into `.sources/<owner>/<repo>` |
| `catalog` | List available `skills`, `commands`, `rules`, `agents`, `instructions`, and plugin manifests |
| `plan` | Compute `{version, repo, windows, plan}` without writing |
| `apply [--dry-run]` | Fetch, plan, validate, and reconcile links/copies |
| `apply-plan <file\|-> [--dry-run]` | Revalidate a `plan` JSON offline against `setup.json` + live FS, then apply |
| `observe` | Inspect live window entries, copy ledgers, and diagnostics |
| `-V` / `--version` | Print `loadout <version>` |

## Files

- `setup.json`: `{sources, disabled, fanout, discover}`.
- `harnesses.json` (or `--harnesses`): target layouts (`skills`, `commands`, `rules`, `agents`, `instructions`, `detect`, `project`).
- `.agents-managed.json` / `.agents/root-managed.json` / `.agents-state.json`: ownership copy ledgers and retired-window state.
- Skills: `skills/loadout/SKILL.md`, `skills/harness-map/SKILL.md`. Tests: `cargo test`.
