<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/hero-light.svg">
  <img alt="loadout" src="assets/hero-dark.svg" width="100%">
</picture>

# loadout

[English](README.md) / [简体中文](README.zh-CN.md)

声明式 Rust CLI：将本地目录或固定 Git 提交 SHA 中的 `SKILL.md`、命令、规则与指令同步到目标目录（复制、符号链接、Windows junction）。

* `sources`：本地 `path` 或绑定 40 位提交 SHA 的 Git `url`（检出至 `.sources/<owner>/<repo>`），从 `SKILL.md` 解析技能名
* `fanout`：显式路径或按 `harnesses.json`（[`tests/fixtures/harnesses.json`](tests/fixtures/harnesses.json)）目标名分发
* 子命令 `catalog`、`plan`、`apply-plan --dry-run`：输出 UTF-8 JSON 计划；遇未纳管同名文件返回非零退出码
* `.agents-managed.json` 与 `.agents-state.json` 记录归属，`observe` 核对状态并移除失效目标

## 快速开始

Rust 1.82+（Linux / macOS / Windows；远程源需 `git`）。保存 `preview.json`：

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
