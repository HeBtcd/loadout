---
name: harness-map
description: "Regenerate the loadout harnesses.json table from vendor documentation with deterministic extraction, normalization, and verification steps. Use when harness layouts change or a new coding agent harness must be mapped."
---

# Harness Map

Generate `harnesses.json` directly from official vendor documentation; never patch from memory.

## Targets

Required keys: `agents`, `amp`, `cline`, `claude`, `codex`, `copilot`, `cursor`, `devin`, `gemini`, `github`, `goose`, `grok`, `junie`, `kiro`, `opencode`, `warp`, `windsurf`, `zed` (`agents` and `github` are compatibility targets).

## Evidence URLs

- Claude: `https://code.claude.com/docs/en/claude-directory`, `.../memory`, `.../mcp`, `.../sub-agents`
- Cursor: `https://cursor.com/docs/customize-cursor`, `.../context/rules`, `.../context/model-context-protocol`
- Windsurf / Devin: `https://docs.devin.ai/windsurf/plugins/cascade/{memories,rules,workflows}`, `https://docs.devin.ai/cli/{extensibility/overview,skills/overview,rules,mcp/configuration}`
- Codex: `https://developers.openai.com/codex/cli/{agents-md,config}`, `https://learn.chatgpt.com/docs/build-skills`
- Gemini: `https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/{skills.md,custom-commands.md,gemini-md.md,settings.md}`
- Copilot: `https://docs.github.com/en/copilot/how-tos/{copilot-on-github/customize-copilot/add-custom-instructions/add-repository-instructions,copilot-cli/customize-copilot/add-agent-skills}`
- opencode: `https://opencode.ai/docs/{skills,commands/,rules/,mcp-servers,agents/}`
- Amp: `https://ampcode.com/docs/{customize/skills,agents-md,mcp}`
- Cline: `https://docs.cline.bot/{getting-started/config,customization/cline-rules,customization/skills}`
- goose: `https://block.github.io/goose/docs/guides/{context-files,context-engineering/skills}`, `https://github.com/block/goose/blob/main/documentation/docs/guides/config-files.md`
- Kiro: `https://kiro.dev/docs/{steering/,skills/,agents-md/,mcp/}`
- Junie: `https://junie.jetbrains.com/docs/{junie-memory.html,custom-slash-commands.html,junie-cli-mcp-configuration.html}`
- Warp: `https://docs.warp.dev/{knowledge-and-collaboration/agents-md,agents/capabilities/skills,agents/capabilities/mcp/}`
- Zed: `https://zed.dev/docs/{agent-skills,rules,context-servers}`
- Grok: `https://docs.x.ai/build/features/{skills-plugins-marketplaces,local-instructions,mcp}`
- Shared: `https://agentskills.io/specification`, `https://agents.md/`

## Rules

- **Slots**: `skills` (dir of skill subdirs), `commands`/`rules`/`agents` (`{dir, ext}` where `ext` starts with `.` and contents are byte-compatible markdown), `instructions` (paths actually read; omit legacy/uncertain slots).
- **Project**: optional `project` object with the same slot shape relative to repo root, derived strictly from repo-level vendor docs (root files like `CLAUDE.md`/`AGENTS.md`/`GEMINI.md` belong only here; omit `project` if uncertain).
- **Detect**: optional `detect` (`bins` bare commands on `PATH`, `paths` fanout-relative harness-created files outside loadout's write surface); omit if unreliable.
- **Normalize**: `{"version": 1, "harnesses": {...}}` (2-space indent, trailing newline, sorted harness keys, slot order `skills`, `commands`, `rules`, `agents`, `instructions`, `detect`, `project`; relative non-escaping paths; sorted deduplicated `instructions`; no comments). Verify all 18 targets, paths/extensions, and evidence URLs before writing.
