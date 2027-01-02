<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/hero-light.svg">
  <img alt="loadout" src="assets/hero-dark.svg" width="100%">
</picture>

# loadout

[English](README.md) / [简体中文](README.zh-CN.md)

声明式 Rust CLI：将本地目录、Git 分支或指定提交 中的 `SKILL.md`、命令、规则与指令同步到目标目录（复制、符号链接、Windows junction）。

* `sources`：本地 `path` 或Git `url`，可设置 `track` 和 `revision`，从 `SKILL.md` 解析技能名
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

## 跟踪 Git 分支

```json
{
  "sources": {
    "skills": { "url": "https://github.com/HeBtcd/skills.git", "select": ["skills"] }
  },
  "fanout": ["{repo}/preview/skills"]
}
```

将上面的内容保存为 `setup.json`，运行 `loadout apply`。每次执行默认跟踪 `main`，只写了 `revision` 的旧配置也适用。用 `"track": "release/stable"` 指定其他分支。若要固定版本，设置 `"track": false` 并提供 40 位提交号 `revision`。分支不存在时会报错。

`apply` 和离线的 `apply-plan` 在安装和状态保存都成功后，一次写回所有跟踪源的 `revision`。离线安装使用计划记录的提交，升级后请重新生成旧计划。`--decl FILE` 只更新指定文件。`--decl -` 时可从 JSON 报告的 `tracked` 读取解析结果。

`fetch`、`catalog`、`plan` 和预览可以下载到 `.sources/.tracked/<owner>/<repo>/<sha>`，不会切换已安装的跟踪源链接或写回版本。旧快照会保留，供已有链接和计划使用。`observe` 离线读取已记录的版本。

[`src/main.rs`](src/main.rs) · [`src/config.rs`](src/config.rs) · [`tests/cli.rs`](tests/cli.rs) · [`skills/loadout/SKILL.md`](skills/loadout/SKILL.md) · [`skills/harness-map/SKILL.md`](skills/harness-map/SKILL.md) · [MIT](LICENSE)
