---
name: loadout
description: "Drive the loadout synchronizer: declare sources and windows in setup.json, then compose its JSON verbs to catalog, plan, apply, and observe skill installs. Use when installing, updating, or auditing agent skills across harness directories."
---

# Loadout

Single-binary JSON CLI (`0` ok, `1` fatal/refusal/error, `2` bad args; no `--help` or `--json`). Common flags (`--repo`, `--decl <file|->`, `--home <dir>`, `--harnesses <file>`) work before or after any subcommand.

## Declaration (`<repo>/setup.json`)

- `sources`: `{name: {url, track?, revision?, select}}` or `{name: {path, select}}`. `select`: `["*"]` or paths (`SKILL.md` dirs, subtrees, or root scopes `commands`, `rules`, `agents`, `instructions`). Unmatched `select` or cross-source name collisions are fatal. Skill names come from frontmatter `name:`.
- Git sources follow `main` on each online resolution, even with an existing `revision`. Use `"track": "branch/name"` for another branch or `"track": false` with a 40-hex `revision` for a fixed install. Tracked checkouts are isolated by commit. Only successful `apply` and `apply-plan` write resolved SHAs back to the declaration. With `--decl -` use the JSON report instead.
- `disabled`: drop skills, commands, rules, agents, and instructions (`"AGENTS"` / `"AGENTS.md"`) by name.
- `fanout`: path string, `{path}`, or `{target, base?: "home"|"repo", only, exclude, commands?: name|false, copies?: bool}`. `{repo}` and `~` expand in paths; unknown keys are rejected. Target entries require `--harnesses` or `<repo>/harnesses.json` (no implicit `~/.agents/harnesses.json` fallback). `base: "repo"` uses `project` layout and defaults `copies: true`. Empty `fanout` with `discover` off retires managed windows.
- `discover`: `true` or target list; matches `detect.bins` on `PATH` and `detect.paths` under home unless explicitly listed in `fanout`. Missing evidence retires the window on next apply.

## Subcommands

- `fetch`: clones/checkouts Git sources; prints `{"diagnostics"}`.
- `catalog`: ignores `select`; prints `{version, sources: [{name, kind, url, track, revision, path, manifests, skills, commands, rules, agents, instructions}], diagnostics}`.
- `plan`: prints `{version, repo, windows, tracked, plan}`.
- `apply [--dry-run]`: prints `{outcome: "applied"|"planned"|"refused", tracked, changes, diagnostics, installed}`.
- `apply-plan <file|-> [--dry-run]`: offline revalidate + install the planned revisions + write pins (`--decl -` and `apply-plan -` cannot both use stdin).
- `observe`: offline window inspection `{version, windows, dirs, diagnostics}`.
- `-V`/`--version`: prints version.

## Ownership

Owned entries link into managed roots (`.sources`, `.generated`, source paths, prior roots) or appear in `.agents-managed.json` (`.agents/root-managed.json` for repo-root instructions). Managed copies overwrite drift; foreign collisions are fatal; dropped windows retire via `.agents-state.json`.
