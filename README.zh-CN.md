# loadout

[English](README.md) / [简体中文](README.zh-CN.md)

Rust 命令行工具，按声明把本地目录或固定 Git 提交里的技能、命令、规则和指令同步到各编程助手目录。

* `sources` 支持本地 `path` 或绑定 40 位提交号的 Git `url`（检出到 `.sources/<owner>/<repo>`），从 `SKILL.md` 读取技能名
* `fanout` 可填路径或借助 `harnesses.json`（[`tests/fixtures/harnesses.json`](tests/fixtures/harnesses.json)）按客户端名分发，支持复制、符号链接和 Windows 目录联接
* 先生成可审阅的 JSON 变更计划（`catalog`、`plan`、`apply-plan --dry-run`），目标存在未纳管同名文件时直接拒绝写入
* 用 `.agents-managed.json` 与 `.agents-state.json` 记录归属，`observe` 可核对状态，移除目标后自动清理旧受管项

## 快速开始

需要 Rust 1.82+（Linux、macOS 或 Windows；远程来源需 `git`）。在仓库根目录保存 `preview.json`：

```json
{"sources":{"bundled":{"path":"skills","select":["*"]}},"fanout":[{"path":"{repo}/preview/skills"}]}
```

```sh
cargo run --locked -- catalog --decl preview.json
cargo run --locked -- plan --decl preview.json > plan.json
cargo run --locked -- apply-plan plan.json --decl preview.json --dry-run
cargo test --locked
```

源码与布局见 [`src/main.rs`](src/main.rs)、[`src/config.rs`](src/config.rs)、[`tests/cli.rs`](tests/cli.rs)、[`skills/loadout/SKILL.md`](skills/loadout/SKILL.md) 与 [`skills/harness-map/SKILL.md`](skills/harness-map/SKILL.md)。[MIT](LICENSE)。
