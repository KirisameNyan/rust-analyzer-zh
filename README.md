# rust-analyzer-zh · Rust 中文诊断

把 **rust-analyzer / rustc 的报错文案翻成简体中文**的编辑器扩展与 LSP 代理。

不联网、不调用任何模型、运行时零推理——译文是**预先译好、可人工审校的词典**，同一条消息永远得到同一个译法。

## 效果

同一条诊断给你两层信息：

```
message:  类型不匹配：期望 `u32`，实际是 `&str`
note:     类型不匹配：检查等号两边、函数参数和返回值的类型，让实际值的类型与要求一致。（E0308）
```

- 第一层：把诊断正文（含多行消息的每一行、span 标签）翻成中文。
- 第二层：按错误码（`E0308` 等）追加一段中文说明，放在 LSP 标准的 `relatedInformation` 里，不污染正文。

## 安装

需要官方 [rust-analyzer 扩展](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer) 与 Rust 工具链。

1. 从 [Releases](../../releases) 下载对应平台的 `.vsix`，或本地 `npm run package` 自己打。
2. `code --install-extension rust-analyzer-zh-linux-x64-0.1.0.vsix`
3. 打开 Rust 项目 → 状态栏出现 **Rust 中文** → 点它 → 启用 → 提示里重启 rust-analyzer。

要还原：点 **Rust 中文：恢复原始诊断**，会把 `rust-analyzer.server.path` 与 `rust-analyzer.server.extraEnv` **精确写回原值**（原本没设过的键会被删除，不是写 null）。

## 它做了什么

在编辑器与真实 rust-analyzer 之间插一层透明代理：

```
VS Code ──LSP──> ra-zh-proxy ──LSP──> 真正的 rust-analyzer
                      │
                      ├─ 改写 publishDiagnostics.message（逐行）
                      ├─ 改写 codeAction.title
                      ├─ 翻译 relatedInformation[].message
                      └─ 按 E0xxx 追加中文说明
```

**未命中的报文逐字节原样转发**——代理不碰任何它不认识的东西。这条有专门的测试盯着。

## 规模与实测

| 项 | 数字 |
|---|---|
| 诊断规则 | 316 |
| 代码操作规则 | 75 |
| 错误码中文说明 | 518 |
| 代理测试 | 62 项（分帧 / 多行 / 逐行 / `relatedInformation` / 说明注入 / 字节透传） |
| rust-analyzer 自测语料覆盖率 | 100%（去重 234 条 / 按次 404 条） |
| 真实项目实测 | 22 条真实诊断中 **21 条**行级全中文 |

## 已知边界

- **只翻诊断**。悬停与补全里的 rustdoc 文档仍是英文（那是 rustc 侧十几万行 std 注释，代理层够不到）。
- 只提供 `linux-x64` 包。
- 多根工作区里「文件夹级」的 `rust-analyzer.server.path` 会覆盖本扩展写入的 workspace 级设置（扩展会检测并给出中文警告）。
- 过短或含未闭合反引号的文案（如 `not covered`）按保守原则不译，宁可保留英文也不误改你的代码片段。
- 设置项说明与命令名的中文需另跑 `node tools/patch-settings.mjs`（会写官方扩展目录，带备份与 `--restore`）。

## 故障排查

**启动时提示 `Failed to execute .../ra-zh-proxy --version`**

官方 rust-analyzer 扩展在启动前会执行 `<server.path> --version` 并要求退出码为 0，用它显示服务器版本。如果你看到这条错误，说明代理没能把该调用转给真实 rust-analyzer。手动复现一下即可定位：

```bash
RA_ZH_SERVER=<官方 rust-analyzer 路径> <扩展目录>/bin/ra-zh-proxy --version
# 正常应输出：rust-analyzer 0.3.3146-standalone（退出码 0）
```

- 输出正确 → 是设置没生效，重载窗口（`Developer: Reload Window`）。
- 报 `RA_ZH_SERVER is not set` → 你的 `rust-analyzer.server.extraEnv` 没被写入，重新执行一次「启用」命令。

**中文没生效**：确认 `rust-analyzer.server.path` 指向代理，并且状态栏 **Rust 中文** 显示为已启用；改完设置必须重启 rust-analyzer。

## 开发

```bash
cargo test --manifest-path proxy/Cargo.toml   # 代理 62 项
node catalog/validate.mjs                     # 词条合规
node catalog/validate-errors.mjs              # 错误码表合规
node catalog/coverage.mjs                     # 语料覆盖率（需本地一份 rust-analyzer 源码）
cd extension && npm install && npm run package # 打包 VSIX
```

`ARCHITECTURE.md` 是契约文件：词典格式、代理改写点、多行与逐行语义、环境变量全在里面，改动前先读它。

## 致谢与许可

本项目自身代码为 MIT。其中 **518 条错误码中文说明**来自
[rust-analyzer-lingo](https://github.com/AreChen/rust-analyzer-lingo) 0.3.1（MIT，
Copyright (c) 2026 rust-analyzer-lingo contributors），完整许可证与修改说明见
[`catalog/ATTRIBUTION.md`](catalog/ATTRIBUTION.md)。

与 Rust 官方、rust-analyzer 官方均无隶属关系。
