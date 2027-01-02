<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/hero-light.svg">
  <img alt="loadout" src="assets/hero-dark.svg" width="100%">
</picture>

# loadout

[English](README.md) / [简体中文](README.zh-CN.md)

Declarative Rust CLI syncing `SKILL.md`, commands, rules, agents, and instructions from local paths, Git branches or fixed commits via copies, symlinks, or Windows junctions.

* `sources`: local paths or Git URLs with optional `track` and `revision`; skill names parsed from `SKILL.md`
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

## Track a Git branch

```json
{
  "sources": {
    "skills": { "url": "https://github.com/HeBtcd/skills.git", "select": ["skills"] }
  },
  "fanout": ["{repo}/preview/skills"]
}
```

Save this as `setup.json` and run `loadout apply`. Each run resolves `main`, including for older entries that only specify `revision`. Set `"track": "release/stable"` to follow another branch. To keep a fixed commit, set `"track": false` and supply the full 40-character `revision`. A missing branch fails the run.

`apply` and offline `apply-plan` update all tracked revisions together after installation and state saving succeed. A saved plan uses the exact commits it recorded. Regenerate older plans after upgrading. With `--decl FILE`, only that file receives pins. With `--decl -`, read the resolved commits from `tracked` in the JSON report.

`fetch`, `catalog`, `plan` and dry runs can populate `.sources/.tracked/<owner>/<repo>/<sha>` without moving live links or writing pins. Old snapshots remain available for links and saved plans. `observe` reads the last pins offline.

[`src/main.rs`](src/main.rs) · [`src/config.rs`](src/config.rs) · [`tests/cli.rs`](tests/cli.rs) · [`skills/loadout/SKILL.md`](skills/loadout/SKILL.md) · [`skills/harness-map/SKILL.md`](skills/harness-map/SKILL.md) · [MIT](LICENSE)
