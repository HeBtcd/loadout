<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/hero-light.svg">
  <img alt="loadout" src="assets/hero-dark.svg" width="100%">
</picture>

# loadout

[English](README.md) / [简体中文](README.zh-CN.md)

Declarative Rust CLI syncing `SKILL.md`, commands, rules, agents, and instructions from local paths or pinned Git SHAs via copies, symlinks, or Windows junctions.

* `sources`: local paths or Git URLs pinned to 40-char commit SHAs (`.sources/<owner>/<repo>`); skill names parsed from `SKILL.md`
* `fanout`: explicit paths or named targets via `harnesses.json` ([`tests/fixtures/harnesses.json`](tests/fixtures/harnesses.json)) using copy, symlink, or junction
* Subcommands `catalog`, `plan`, `apply-plan --dry-run`: UTF-8 JSON plans; non-zero exit on unmanaged file collision
* State manifests `.agents-managed.json` and `.agents-state.json`; `observe` audit and retired-target pruning

## Getting Started

Rust 1.82+ (Linux, macOS, Windows; `git` on `PATH` for remote sources). Save `preview.json`:

```json
{"sources":{"bundled":{"path":"skills","select":["*"]}},"fanout":[{"path":"{repo}/preview/skills"}]}
```

```sh
cargo run --locked -- catalog --decl preview.json
cargo run --locked -- plan --decl preview.json > plan.json
cargo run --locked -- apply-plan plan.json --decl preview.json --dry-run
cargo test --locked
```

[`src/main.rs`](src/main.rs) · [`src/config.rs`](src/config.rs) · [`tests/cli.rs`](tests/cli.rs) · [`skills/loadout/SKILL.md`](skills/loadout/SKILL.md) · [`skills/harness-map/SKILL.md`](skills/harness-map/SKILL.md) · [MIT](LICENSE)
