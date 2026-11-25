---
name: harness-map
description: "Regenerate the loadout harnesses.json table from vendor documentation with deterministic extraction, normalization, and verification steps. Use when harness layouts change or a new coding agent harness must be mapped."
---

# Harness Map

This skill is the program that produces `harnesses.json`; the JSON file is the output, not handwritten configuration. Execute the procedure anew whenever vendor layout evidence changes. Do not patch individual entries by preference or memory.

## Targets

Produce exactly these target keys: `agents`, `amp`, `cline`, `claude`, `codex`, `copilot`, `cursor`, `devin`, `gemini`, `github`, `goose`, `grok`, `junie`, `kiro`, `opencode`, `warp`, `windsurf`, `zed`.

`agents` and `github` are compatibility targets needed by loadout. The other keys name vendor harnesses. If a vendor disappears or a new vendor must be added, change the engine contract deliberately rather than silently changing this list.

## Evidence inputs

Use these official documentation locations as the evidence base. Fetch the current pages; do not rely on cached summaries, examples in third-party posts, or inference from another harness.

- Claude: https://code.claude.com/docs/en/claude-directory , https://code.claude.com/docs/en/memory , https://code.claude.com/docs/en/mcp , https://code.claude.com/docs/en/sub-agents
- Cursor: https://cursor.com/docs/customize-cursor , https://cursor.com/docs/context/rules , https://cursor.com/docs/context/model-context-protocol
- Windsurf and Devin: https://docs.devin.ai/windsurf/plugins/cascade/memories , https://docs.devin.ai/windsurf/plugins/cascade/rules , https://docs.devin.ai/windsurf/plugins/cascade/workflows , https://docs.devin.ai/cli/extensibility/overview , https://docs.devin.ai/cli/skills/overview , https://docs.devin.ai/cli/rules , https://docs.devin.ai/cli/mcp/configuration
- Codex: https://developers.openai.com/codex/cli/agents-md , https://developers.openai.com/codex/cli/config , https://learn.chatgpt.com/docs/build-skills
- Gemini: https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/skills.md , https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/custom-commands.md , https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/gemini-md.md , https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/settings.md
- Copilot: https://docs.github.com/en/copilot/how-tos/copilot-on-github/customize-copilot/add-custom-instructions/add-repository-instructions , https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-agent-skills
- opencode: https://opencode.ai/docs/skills , https://opencode.ai/docs/commands/ , https://opencode.ai/docs/rules/ , https://opencode.ai/docs/mcp-servers , https://opencode.ai/docs/agents/
- Amp: https://ampcode.com/docs/customize/skills , https://ampcode.com/docs/agents-md , https://ampcode.com/docs/mcp
- Cline: https://docs.cline.bot/getting-started/config , https://docs.cline.bot/customization/cline-rules , https://docs.cline.bot/customization/skills
- goose: https://block.github.io/goose/docs/guides/context-files , https://block.github.io/goose/docs/guides/context-engineering/skills , https://github.com/block/goose/blob/main/documentation/docs/guides/config-files.md
- Kiro: https://kiro.dev/docs/steering/ , https://kiro.dev/docs/skills/ , https://kiro.dev/docs/agents-md/ , https://kiro.dev/docs/mcp/
- Junie: https://junie.jetbrains.com/docs/junie-memory.html , https://junie.jetbrains.com/docs/custom-slash-commands.html , https://junie.jetbrains.com/docs/junie-cli-mcp-configuration.html
- Warp: https://docs.warp.dev/knowledge-and-collaboration/agents-md , https://docs.warp.dev/agents/capabilities/skills , https://docs.warp.dev/agents/capabilities/mcp/
- Zed: https://zed.dev/docs/agent-skills , https://zed.dev/docs/rules , https://zed.dev/docs/context-servers
- Grok: https://docs.x.ai/build/features/skills-plugins-marketplaces , https://docs.x.ai/build/features/local-instructions , https://docs.x.ai/build/mcp
- Shared specifications: https://agentskills.io/specification , https://agents.md/

## Extraction rules

1. Treat vendor documentation as evidence only for the harness it describes. Shared specifications may support a location but never override a vendor-specific read path.
2. Prefer vendor-native locations over compatibility locations. Prefer current locations over legacy or deprecated locations.
3. Record paths relative to the fanout base. Dotdir-backed locations therefore begin with a dot, such as `.claude/skills`.
4. Fill only these slots: `skills`, `commands`, `rules`, `agents`, `instructions`.
5. Omit a slot when the harness does not read that channel. An empty instructions result is represented by omission.
6. `skills` is the directory whose immediate children are skill directories.
7. `commands`, `rules`, and `agents` are objects containing `dir` and `ext`. `ext` is the exact extension the harness reads in that directory and must start with a dot. Source markdown bytes are copied unchanged; only the final extension is replaced. `agents` is the directory whose markdown files the harness loads as subagent definitions; omit it when the harness has no file-based subagent contract or when the format is not byte-compatible markdown.
8. Omit a commands slot when the harness command format is not byte-compatible with markdown content. A format requiring another syntax or required structural keys is not a copy target.
9. `instructions` lists only files the harness actually reads. Do not list project-root files that are not relative to a dotdir-backed fanout location when the fanout base would make the write incorrect. Do not list merely conventional or compatibility locations.
10. When evidence is incomplete or contradictory, omit the slot. Absence is recoverable because a later regeneration can add it; wrong writes are not recoverable.

## Project layouts

Each harness may carry a `project` object with the same slot shape, describing locations relative to a repository root. Project support is a separate fact, never a derivation: machine slots do not imply project slots, because vendors document project behavior independently and shared conventions differ between the two scopes. Extract project slots from vendor evidence about repository-level reading alone.

1. Root files such as `CLAUDE.md`, `AGENTS.md`, or `GEMINI.md` belong only in project instructions. They have no machine-scope meaning.
2. When a harness reads the same contract at both project root and a project dotdir, prefer the location the vendor documents as primary. Listing both writes duplicate bytes the harness may concatenate twice.
3. Omit `project` entirely when project-level evidence is missing or contradictory. A fanout entry requesting a project base then warns and writes nothing, which is recoverable.

## Detection evidence

Each harness may carry a `detect` object listing how discovery recognizes an installation: `bins` names bare commands looked up on PATH, `paths` names fanout-base-relative files or directories. Either kind of evidence marks the harness as installed.

1. Evidence must sit outside the loadout write surface. loadout creates window directories such as `.claude/skills`; a directory loadout can create is never evidence, because discovery would then feed itself. Binaries are safe because loadout never writes to PATH entries. Files the harness itself creates, such as `.claude.json`, are safe when no channel writes them.
2. Prefer binaries. Use paths only for harnesses without a command-line entry point or with a well-documented harness-created file.
3. `bins` entries are bare command names without extension, directory, or dot.
4. Omit `detect` when no reliable evidence exists. Plugin-only harnesses without a binary often have none. Omission means the harness can only be managed through an explicit fanout target, which is recoverable; false detection is not.

## Migration invariant

Version 1 of the table must preserve the historical loadout skills and commands windows for existing targets even when newer research would prefer another location. These entries are compatibility pins, not extraction mistakes:

```json
{
  "agents": { "skills": ".agents/skills", "commands": ".agents/commands" },
  "amp": { "skills": ".agents/skills" },
  "cline": { "skills": ".agents/skills" },
  "claude": { "skills": ".claude/skills", "commands": ".claude/commands" },
  "codex": { "skills": ".agents/skills", "commands": ".agents/commands" },
  "copilot": { "skills": ".github/skills" },
  "cursor": { "skills": ".cursor/skills", "commands": ".cursor/commands" },
  "devin": { "skills": ".devin/skills" },
  "gemini": { "skills": ".agents/skills" },
  "github": { "skills": ".github/skills" },
  "goose": { "skills": ".agents/skills" },
  "grok": { "skills": ".grok/skills" },
  "junie": { "skills": ".agents/skills" },
  "kiro": { "skills": ".kiro/skills" },
  "opencode": { "skills": ".config/opencode/skills", "commands": ".config/opencode/commands" },
  "warp": { "skills": ".agents/skills" },
  "windsurf": { "skills": ".windsurf/skills", "commands": ".windsurf/workflows" },
  "zed": { "skills": ".agents/skills" }
}
```

Use the evidence extraction for `rules`, `agents`, `instructions`, `detect`, and `project`, and for any harness added after the version 1 migration. Do not use the migration invariant to add a commands slot where the historical target had none.

## Normalization

Emit one UTF-8 JSON document with two-space indentation and a trailing newline. The top level is `{"version": 1, "harnesses": {...}}`. Sort harness keys lexically. Inside each harness use the slot order `skills`, `commands`, `rules`, `agents`, `instructions`, `detect`, `project`; omit absent slots. Every path must be relative, normalized, and non-escaping: no absolute paths, no `.` or `..` components, no empty segments with meaning beyond ordinary separators. Every extension must begin with `.` and have at least one following character. Sort and deduplicate instruction lists. Do not put comments, evidence notes, or undocumented fields in the output.

## Procedure

1. Start with the target list and the migration invariant.
2. Fetch every evidence URL for a vendor before extracting that vendor's slots.
3. For each vendor, identify the currently documented `skills` directory, `commands`/`rules`/`agents` directory and extension, `instructions` file list, `detect` evidence (`paths`/`bins`), and `project` overrides.
4. Reject `commands`, `rules`, or `agents` channels whose content is not byte-compatible with markdown copies.
5. Drop uncertain, legacy-only, compatibility-only, or non-dotdir machine instruction locations according to the extraction rules.
6. Overlay the version 1 migration invariant for `skills` and `commands` on the existing target list (keeping project `.opencode/...` layouts strictly under `project`).
7. Normalize the result into the schema.
8. Verify before use:
   - the JSON parses strictly as version 1;
   - every required target appears exactly once;
   - every path and extension satisfies the normalization rules;
   - every machine `skills` and `commands` location matches the migration invariant for existing targets;
   - every emitted `rules`, `agents`, `instructions`, `detect`, or `project` slot can be traced to a fetched vendor evidence URL;
   - every omitted uncertain slot is intentional.
9. Write the verified document as `harnesses.json`. Place it in the fanout repo for repo-local use or at `~/.agents/harnesses.json` for user-level use.
