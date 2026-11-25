---
name: loadout
description: "Drive the loadout synchronizer: declare sources and windows in setup.json, then compose its JSON verbs to catalog, plan, apply, and observe skill installs. Use when installing, updating, or auditing agent skills across harness directories."
---

# Loadout

loadout installs skills, commands, rules, agents, and instructions from declared sources into harness window directories (the folders agent tools load skills from). One binary, algebraic subcommands, and every command prints one JSON document to stdout. Exit codes: 0 success, 1 failure (fatal diagnostics, refusal, error), 2 bad arguments. There is no --help and no --json.

## Declare

`<repo>/setup.json` holds the declaration; `--repo` selects the repo (default `.`), `--decl <file>` reads another file (`-` reads stdin), `--home <dir>` overrides the home directory for `~` and machine-scope targets, and `--harnesses <file>` supplies an explicit harness map path. `--repo`, `--decl`, `--home`, and `--harnesses` may appear before or after the subcommand.

```json
{
  "sources": {
    "upstream": {
      "url": "https://github.com/HeBtcd/skills",
      "revision": "0123456789abcdef0123456789abcdef01234567",
      "select": ["writing", "commands"]
    },
    "local": { "path": "skills", "select": ["*"] }
  },
  "disabled": ["scratch"],
  "fanout": [
    { "target": "claude" },
    { "path": "~/.amp/skills", "commands": false }
  ]
}
```

- A source sets exactly one of `url` with a full 40-hex `revision` (fetched to `.sources/<owner>/<repo>`) or a local `path` relative to the repo.
- `select` is `"*"` for everything, or paths: a skill directory holding `SKILL.md`, or a subtree taking every skill, `commands/*.md`, `rules/*.md`, `agents/*.md`, and `instructions/AGENTS.md` under it. The channel scopes `commands`, `rules`, `agents`, and `instructions` select those root channel directories. An unmatched select is fatal; so is a skill, command, rule, agent, or instructions collision across sources. Skill names come from `name:` in frontmatter (lowercase letters, digits, dashes).
- `disabled` drops skills, commands, rules, agents, and instructions (`"AGENTS"` / `"AGENTS.md"`) by name.
- A fanout entry is a path string, `{"path": ...}`, or `{"target": id}`; `{repo}` and `~` expand inside paths. Unknown keys in `setup.json` are rejected. Options: `only`/`exclude` filter names (including `"AGENTS"` for instructions), `commands` overrides the commands directory name or `false` disables it, `copies: true` copies skill trees instead of linking (commands, rules, agents, and instructions are always copied). `base` is valid only on `{"target": id}` entries (`"home"` default, or `"repo"`). Harness targets are data-driven: explicit `--harnesses <file>` wins, otherwise `<repo>/harnesses.json` is read (no implicit global `~/.agents/harnesses.json` fallback); if neither is present, harness fanout is fatal while literal paths still work. The harness map supplies skills, commands, rules, agents, and instructions locations plus target extensions. A target entry resolves home-relative by default; `"base": "repo"` resolves it against the repo instead, using the harness's `project` layout (a target without one warns and writes nothing). Project windows copy by default because links into machine state break on other machines; `copies: false` opts back into links. Project instructions can reach repository root files such as `CLAUDE.md`, with ownership recorded under `.agents/root-managed.json` instead of polluting the repository root; commit both the copies and `.agents/root-managed.json` so a fresh clone keeps ownership proof consistent. Unsupported channels warn and are skipped. Empty `fanout` with `discover` off targets zero windows and retires previously managed windows.
- `discover` enables passive management: `true` detects every harness in the map, a list of target names limits detection to those. Discovery inspects the `detect` evidence each harness carries in the map (PATH binaries and harness-created files outside the write surface; either kind marks it installed) and manages detected harnesses as if declared with default options, unless an explicit fanout entry already names that target. When evidence disappears the window retires and managed entries are removed on the next apply, so uninstalling a harness restores the pre-install state. Discovery is off by default.

## Subcommands

- `apply [--dry-run]` fetches, plans, applies; prints `{"outcome": "applied"|"planned"|"refused", "changes", "diagnostics", "installed"}`. `--dry-run` stops at planned.
- `fetch` clones and pins the git sources; prints `{"diagnostics"}`.
- `catalog` reports what each source offers, ignoring declared select: `{version, sources: [{name, kind, url, revision, path, manifests, skills, commands, rules, agents, instructions}], diagnostics}`.
- `plan` prints a plan document `{version, repo, windows, plan}`: wanted entries plus per-directory install/replace/remove changes.
- `apply-plan <file> [--dry-run]` revalidates a plan document against the declaration and the live filesystem, then writes (`-` reads stdin, `--dry-run` validates only).
- `observe` prints current window contents: `{version, windows, dirs, diagnostics}`.
- `-V`/`--version` prints the version.

Diagnostics are `{level: "fatal"|"warn", msg}`; a fatal exits 1 and a write is refused. `catalog`, `plan`, `fetch`, and `apply` fetch git sources; `observe` and `apply-plan` work offline. `--dry-run` is only accepted by `apply` and `apply-plan`; `--decl -` and `apply-plan -` cannot share stdin.

## Compose

```sh
loadout --repo . fetch
loadout --repo . catalog > catalog.json   # read offerings, refine select
loadout --repo . plan > plan.json
loadout --repo . apply-plan plan.json --dry-run
loadout --repo . apply-plan plan.json
loadout --repo . observe                  # verify the windows
```

Feed `plan` output to `apply-plan` unchanged: apply refuses a document whose repo, windows, or change targets do not match the declaration and managed roots, so treat the document as inspectable, not as a template.

## Ownership

An entry is owned when it links into a managed root (`.sources`, `.generated`, source paths, roots from earlier runs) or when its name is recorded in its receiving directory's `.agents-managed.json` copy ledger (or `.agents/root-managed.json` for repository-root instructions). Commands, rules, agents, and instructions each use their copy ledger; ledger keys are target filenames after harness extension rename. Ledger-recorded copies remain managed even when their bytes drift, and apply corrects that drift by overwriting them. Foreign entries that were never ledger-recorded are never touched; a foreign entry sitting where a declared name belongs is a fatal diagnostic to resolve by hand. A window dropped from the declaration is remembered in `.agents-state.json` and reconciled by removal only, so retired windows clean up on the next apply.
