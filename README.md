# loadout

[English](README.md) / [简体中文](README.zh-CN.md)

Keep skills, commands, rules, agents and instructions in sync across coding assistants. Declare the local folders or Git revisions to use and where each item should go. Review the plan before installing it. A collision with an unmanaged file blocks the operation.

## Preview the bundled skills

Use Rust 1.82 or newer on Linux, macOS or Windows. In a fresh checkout, save this as `preview.json` at the repository root. The example uses the two skills in [skills/](skills/) and points the output at a local preview folder.

```json
{
  "sources": {
    "bundled": {"path": "skills", "select": ["*"]}
  },
  "fanout": [{"path": "{repo}/preview/skills"}]
}
```

```sh
cargo run --locked -- catalog --decl preview.json
cargo run --locked -- plan --decl preview.json > plan.json
cargo run --locked -- apply-plan plan.json --decl preview.json --dry-run
```

Check that `catalog` lists `loadout` and `harness-map`. Inspect `windows` and `plan` in the UTF-8 JSON file. The dry run should report a `planned` outcome and leave the destination untouched. Check diagnostics and the exit code before removing `--dry-run`. Use `observe --decl preview.json` to inspect the installed entries afterward.

## Configuration

By default the [CLI](src/main.rs) reads `setup.json` from the current directory. Use `--repo` to change the base, `--decl <file|->` to supply a declaration, `--home` to override the home directory and `--harnesses` to set the layout file. Do not use standard input for both `--decl -` and `apply-plan -`.

- `sources` takes either `path` or `url` with a full 40-digit hexadecimal `revision`. Git sources need Git on `PATH` and are checked out under `.sources/<owner>/<repo>`. Select all entries with `["*"]` or name paths within the source. The skill name comes from the `SKILL.md` header.
- `fanout` accepts paths or named targets. For named targets and `discover`, provide [a layout file](tests/fixtures/harnesses.json) as `harnesses.json` or pass `--harnesses`. A target with `base: "repo"` uses its project layout and defaults to copies. `disabled` excludes entries by name.
- Directory links use junctions on Windows and symbolic links on Unix. [The synchronizer](src/engine.rs) tracks managed copies in `.agents-managed.json` and `.agents/root-managed.json`. Changes to those copies can be overwritten. Edit the source instead. Removing a target can retire its managed entries on the next apply, using `.agents-state.json`.

## Applying a plan

Use `observe` to check ownership. `apply` recomputes the plan. `apply-plan` checks a saved plan before applying it. Remove `--dry-run` only after reviewing the destinations.

[Planning](src/ops.rs) and `apply --dry-run` can fetch Git sources and change the source cache. Use [apply-plan](src/planio.rs) to review an existing plan offline. Commands return JSON reports. `-V` or `--version` prints the version. Exit codes are `0` for success, `1` for refusal or error and `2` for invalid arguments.

Run `cargo test --locked` for the [CLI tests](tests/cli.rs). See the [configuration parser](src/config.rs), [loadout skill](skills/loadout/SKILL.md) and [harness map](skills/harness-map/SKILL.md) for additional layouts and options.

[MIT](LICENSE)
