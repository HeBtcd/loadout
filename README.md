# loadout

[English](README.md) / [简体中文](README.zh-CN.md)

Rust CLI that syncs skills, commands, rules, agents, and instructions from local folders or pinned Git revisions into each coding assistant's directory.

* Pulls `sources` from local paths or Git URLs pinned to 40-char commits (`.sources/<owner>/<repo>`), reading skill names from `SKILL.md`
* Fans out to explicit paths or named assistant layouts via `harnesses.json` ([`tests/fixtures/harnesses.json`](tests/fixtures/harnesses.json)) using copies, symlinks, or Windows junctions
* Generates inspectable UTF-8 plans (`catalog`, `plan`, `apply-plan --dry-run`) and exits non-zero if a target hits an unmanaged file
* Tracks ownership in `.agents-managed.json` and `.agents-state.json` so `observe` audits destinations and retired targets clean up safely

## Getting Started

Requires Rust 1.82+ (Linux, macOS, or Windows; `git` on `PATH` for remote sources). Save `preview.json` in a checkout:

```json
{"sources":{"bundled":{"path":"skills","select":["*"]}},"fanout":[{"path":"{repo}/preview/skills"}]}
```

```sh
cargo run --locked -- catalog --decl preview.json
cargo run --locked -- plan --decl preview.json > plan.json
cargo run --locked -- apply-plan plan.json --decl preview.json --dry-run
cargo test --locked
```

See [`src/main.rs`](src/main.rs), [`src/config.rs`](src/config.rs), [`tests/cli.rs`](tests/cli.rs), [`skills/loadout/SKILL.md`](skills/loadout/SKILL.md), and [`skills/harness-map/SKILL.md`](skills/harness-map/SKILL.md). [MIT](LICENSE).
