# loadout

[English](README.md) / [简体中文](README.zh-CN.md)

用一份配置管理多个编程助手的技能、命令、规则、子代理和指令文件。指定本地目录或 Git 提交和安装位置，先查看变更计划再执行。目标位置已有未纳管的同名文件时，同步会停止。

## 预览仓库自带的技能

在 Linux、macOS 或 Windows 上使用 Rust 1.82 或更高版本。在新检出的仓库根目录将下列内容保存为 `preview.json`。示例读取 [skills/](skills/) 中的两个技能，目标指向仓库内的预览目录。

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

检查 `catalog` 是否列出 `loadout` 和 `harness-map`，再查看 UTF-8 格式计划文件中的 `windows` 和 `plan`。预演应返回 `planned` 并保持目标目录不变。确认诊断信息和退出码后再去掉 `--dry-run`。安装后可通过 `observe --decl preview.json` 检查实际文件。

## 配置

[命令行工具](src/main.rs)默认读取当前目录的 `setup.json`。用 `--repo` 更改基准目录，`--decl <file|->` 指定配置来源，`--home` 指定主目录，`--harnesses` 指定布局文件。`--decl -` 和 `apply-plan -` 不能同时占用标准输入。

- `sources` 可使用 `path`，也可使用 `url` 和完整的 40 位十六进制提交号 `revision`。远程来源要求 `PATH` 中有 Git，检出位置为 `.sources/<owner>/<repo>`。`["*"]` 表示全选，也可指定来源中的路径。技能名取自 `SKILL.md` 文件头。
- `fanout` 接受路径或目标名称。按名称指定目标或启用 `discover` 时，需提供 `harnesses.json` 或通过 `--harnesses` 指定[布局文件](tests/fixtures/harnesses.json)。目标使用 `base: "repo"` 时采用项目布局，默认复制文件。`disabled` 按名称排除条目。
- 目录链接在 Windows 上使用目录联接，在 Unix 上使用符号链接。[同步逻辑](src/engine.rs)通过 `.agents-managed.json` 和 `.agents/root-managed.json` 记录受管副本。直接修改副本可能被覆盖，应在源文件中修改。移除目标后，下次执行可能根据 `.agents-state.json` 清理其中的受管条目。

## 执行计划

用 `observe` 确认文件归属。`apply` 会重新生成计划，`apply-plan` 则在执行前核对已保存的计划。确认目标路径后再移除 `--dry-run`。

[生成计划](src/ops.rs)和执行 `apply --dry-run` 时可能拉取 Git 来源并更新本地缓存。要离线复核现有计划，可使用 [apply-plan](src/planio.rs)。各操作返回 JSON 报告。`-V` 或 `--version` 输出版本号。退出码 `0` 表示成功，`1` 表示拒绝执行或发生错误，`2` 表示参数错误。

用 `cargo test --locked` 运行[命令行测试](tests/cli.rs)。更多布局和参数见[配置解析](src/config.rs)、[loadout 技能](skills/loadout/SKILL.md)和[客户端布局说明](skills/harness-map/SKILL.md)。

[MIT](LICENSE)
