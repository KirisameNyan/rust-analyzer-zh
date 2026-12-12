# rust-analyzer-zh · 中文诊断（架构与契约）

本文件是**唯一契约来源**。三个子代理各自只读本文件 + 自己目录，不得修改本文件。

## 1. 目标与范围（已与用户确认，不再讨论）

- 范围：`publishDiagnostics.message`（诊断）+ `textDocument/codeAction` 的 `title`（assist/quickfix 标签）+ `window/showMessage`。
- **不做**：悬停/补全里的文档（来自 rustdoc/std，属另一工程）、源码注释、标识符、类型名一律**原样保留**。
- 路线：**LSP 代理层**，不改 rust-analyzer 本体。
- 时机：**预先全部译好成词典**，运行时零推理、零网络、零依赖。
- 目标平台：MVP 只保证 `linux-x64`。
- 设置项说明 / 命令名的中文（官方扩展 `package.json`）**不在本 MVP 的 VSIX 内**——VS Code 不允许跨扩展覆盖，另由 `tools/` 里的可选 patch 脚本处理。

## 2. 目录与归属（互不越界）

```
proxy/      # A 代理：Rust，产出单文件二进制 ra-zh-proxy
catalog/    # C 词条：zh-CN.json + 校验脚本
extension/  # B 扩展：TypeScript + vsce 打包
tools/      # 可选：设置项中文 patch 脚本（由 B 负责）
ARCHITECTURE.md  # 仅总控修改
```

## 3. 词条契约 `catalog/zh-CN.json`

```json
{
  "version": 1,
  "diagnostic": [
    { "id": "type-mismatch", "pattern": "^expected `(?<a>[^`]+)`, found `(?<b>[^`]+)`$",
      "zh": "类型不匹配：期望 `${a}`，实际是 `${b}`", "note": "E0308" }
  ],
  "codeAction": [
    { "id": "replace-with", "pattern": "^Replace `(?<a>[^`]+)` with `(?<b>[^`]+)`$",
      "zh": "用 `${b}` 替换 `${a}`" }
  ]
}
```

规则语义（**Rust `regex` crate 支持 = 上限**）：

1. 模式必须**整串锚定**（`^...$`），对 `message` 原始字符串（未 trim、未换行拆分）匹配。
2. **禁止** lookahead / lookbehind / 反向引用；允许 `(?<name>...)` 命名捕获与字符类。
3. 数组顺序即优先级，**首个命中生效**。
4. `zh` 里 `${name}` 按同名捕获组原文替换；其它字符原样输出。
5. `zh` 必须含至少一个 CJK 字符；必须不丢失任何"像代码"的片段——反引号包裹的捕获组在 `zh` 中必须以反引号包裹出现。
6. `id` 全局唯一（跨两个数组）。
7. 无法命中任何规则的消息：**原样透传**，并（若配置了）追加到 `RA_ZH_UNKNOWN_LOG`。

## 4. 代理契约 `proxy/`

- 二进制名 `ra-zh-proxy`，无参数，`stdin/stdout` 走 LSP，`stderr` 透传子进程。
- 环境变量：
  - `RA_ZH_SERVER`（必填）真实 rust-analyzer 绝对路径
  - `RA_ZH_CATALOG`（可选）默认依次找 `<exe_dir>/catalog/zh-CN.json`、`<exe_dir>/../catalog/zh-CN.json`
  - `RA_ZH_UNKNOWN_LOG`（可选）JSONL 追加，按消息哈希去重
  - `RA_ZH_DISABLE=1`（可选）纯透传
- 仅当内容真的被改写时才重新序列化该报文；**未命中的报文必须字节不变**（header 与 body 原样转发）。
- 改写点：`publishDiagnostics` 的 `params.diagnostics[].message`、`codeAction` 响应 `result[].title`、`window/showMessage` 的 `params.message`。
- `id` 关联、`$/progress`、服务端发起的请求一律语义不变。
- 必须有 `cargo test`：分帧往返、多报文粘包、少报文半包、诊断改写、codeAction 改写、未知报文透传字节一致。

## 5. 扩展契约 `extension/`

- 扩展 id `rust-analyzer-zh`，`main: dist/extension.js`（esbuild 打包），不引第三方运行时依赖。
- 定位真实 server 顺序：设置 `rust-analyzerZh.serverPath` → 现有 `rust-analyzer.server.path`（若不是自己）→ 已安装 `rust-lang.rust-analyzer` 的 `server/rust-analyzer`。
- 命令：`rustAnalyzerZh.enable` / `.restore` / `.showUnknown` / `.openCatalog`；状态栏 `Rust 中文`。
- `enable`：把原有 `rust-analyzer.server.path`、`rust-analyzer.server.extraEnv` 备份进 `context.globalState`，然后**只在 workspace 作用域**写入代理路径与 `extraEnv`；`restore` 精确还原（原本不存在的键要删除）。不改全局设置，不改官方扩展目录文件。
- 打包：`npm run package` → `esbuild` + `vsce package --target linux-x64`，产物内含 `bin/ra-zh-proxy` 与 `catalog/zh-CN.json`。

## 6. 验收（总控执行）

真实 Rust 项目里制造 `E0308` 等错误 → Problems 面板与行内提示显示中文；非诊断报文逐字节不变；VSIX 产出且可装。

## 7. 修订记录（总控裁决，2026-12-12）

1. `RA_ZH_SERVER` 是**纯可执行路径**，不接受命令行参数（`Command::new(path)` 语义）。
2. `RA_ZH_CATALOG` 被显式指定但不可读时：**不回退**默认查找，警告一次并纯透传。
3. `window/showMessage` 复用 `diagnostic` 数组匹配，且其未命中**不写入** `RA_ZH_UNKNOWN_LOG`（避免 "Loading proc-macro server" 之类灌日志）。
4. 被改写报文只重写 `Content-Length` 的数字，其余 header 原样保留。
5. §3.1 的"整串锚定"由代理**运行时强制**（`caps.get(0)` 必须覆盖整串），即使词条漏写锚点也不会部分替换。
6. 扩展必须有 `onLanguage:rust` 激活事件，否则状态栏与命令在打开 Rust 项目时不存在。
7. **覆盖率以 RA 自身语料为准**：`crates/ide-diagnostics/**` 的 404 条诊断注释（去重 234 条）是基准语料，词条覆盖率不得低于 70%，且高频项优先。

## 8. 缝合第三方成果（MIT / Apache-2.0 来源）

**来源与授权（已核实）**：`rust-analyzer-lingo` 0.3.1（MIT，Copyright (c) 2026 rust-analyzer-lingo contributors）自带 518 条错误码中文标题与解释；`rust-lang-cn/std-cn`（Apache-2.0）为悬停文档中文，**本 MVP 不使用**（RA 只读本地 rust-src，无法消费网页译文）。

### 8.1 错误码中文说明表 `catalog/error-codes-zh.json`
```json
{ "version": 1, "codes": { "E0004": { "title": "模式匹配不完整", "explanation": "match 表达式没有覆盖所有可能的情况。" } } }
```
- `title` 必填，`explanation` 可选；键为大写 `E` + 4 位数字。
- 由 `catalog/stitch.mjs` 从 lingo 的 `out/dist/catalog.json` 归一化生成，**不手改生成物**；`catalog/ATTRIBUTION.md` 记录来源、版本、许可证原文与本项目修改说明。
- `node catalog/validate-errors.mjs` 校验：JSON 可解析、键格式、`title` 非空含中文、无重复键、条数 ≥500。

### 8.2 代理的说明注入（`RA_ZH_ERRCODE_NOTES`）
- `RA_ZH_ERRCODES`（可选）说明表路径；默认依次找 `<exe_dir>/catalog/error-codes-zh.json`、`<exe_dir>/../catalog/error-codes-zh.json`。
- `RA_ZH_ERRCODE_NOTES=0` 关闭注入；其它值或未设置=开启（表不存在时静默不注入，stderr 警告一次）。
- 注入方式：若 `publishDiagnostics` 的某条诊断带 `code`（字符串或 `{value}`，形如 `E0308`），且说明表有该码，则**向其 `relatedInformation` 数组追加**一项：
  `{ "location": { "uri": <同该诊断所在文件的 uri>, "range": <同该诊断 range> }, "message": "<title>：<explanation>（<code>）" }`
- 规则：**不改 `message`**；数组已存在则追加不覆盖；已有同 `message` 文本则跳过（幂等）；无 `code`/无条目则报文**字节不变**。

## 9. 多行诊断消息（真实 rust-analyzer 实测后补）

**事实**：rust-analyzer 的 `publishDiagnostics` 里 `message` 常为多行——首行是 rustc 主句，其后一行或多行是 span 标签，例如
`"field `hidden` of struct `Inner` is private\nprivate field"`、`"unused variable: `unused_variable`\n`#[warn(unused_variables)]` … on by default"`。

**规则**：
1. 规则匹配只作用于**首个 `\n` 之前的首行**；命中则只替换首行，其后的换行与各行**原样逐字节保留**。
2. 首行为空（消息以 `\n` 开头）时不做替换。
3. 未命中则整条 `message` 不变，报文按既有"未改写即原样转发"处理。
4. 单行消息行为不变，既有全部测试不得回归。
5. 词典需补 RA 常见的 span 标签句（`value borrowed here after move`、`mutable borrow occurs here`、`immutable borrow occurs here`、`remove this `mut``、`original diagnostic` 之外的标签等），因为它们会作为独立诊断出现。

## 10. `relatedInformation[].message` 也要翻

**事实**：`crates/rust-analyzer/src/diagnostics/flycheck_to_proto.rs:466` 会往 `relatedInformation` 写英文标签（如 `"original diagnostic"`），cargo check 的标签也会落到 `message` 的额外行——两层英文都要处理。

**规则**：
1. `publishDiagnostics` 中每条诊断的 `relatedInformation[].message` 也按 `diagnostic` 规则表翻译（整串锚定，不套用 §9 的首行逻辑——这些通常是单行）。
2. 处理顺序：先翻 `relatedInformation`，再按 §8.2 追加中文说明（自己追加的说明不能被再翻一次）。
3. 未命中任何规则时该字段不变；整帧无任何变化时仍走"未改写即原样转发"。
4. 幂等：重复经过代理不得产生重复内容。

## 11. 逐行翻译（修订 §9.1）

**实测**：§9 只翻首行会留下半中半英——
```
结构体 `Inner` 的字段 `hidden` 是私有的
private field
```
而 `private field` 这类标签行词典本就能翻。

**规则（取代 §9.1）**：
1. `message` 按 `\n` 切分为行，**每一行**各自套 `diagnostic` 规则（整串锚定）。
2. 命中的行用译文替换；**未命中的行与所有换行符逐字节保留**；`\r` 若存在于行尾，匹配前剥离、替换后补回。
3. 空行跳过。
4. 整个 `message` 无任何行命中时，报文仍按"未改写即原样转发"。
5. 幂等：已含中文的行不会再次被改动（规则不含中文，天然成立，但要有测试钉住）。

## 12. 命令行参数透传（与官方扩展的启动校验兼容）

**事实**：官方扩展 `rust-lang.rust-analyzer` 在启动前会执行 `<server.path> --version` 并**要求退出码为 0**（`main.js` 的 `d$()`：合入 `server.extraEnv` 后 `execFile(path, ["--version"])`），启动后用该输出显示服务器版本。代理此前忽略一切参数，把这个调用当成正常 LSP 启动去等 stdin，导致校验挂死/失败，官方报「Failed to execute … --version」并拒绝启动。

**规则**：
1. 参数为空（正常 LSP 启动）：行为不变——必须有 `RA_ZH_SERVER`，否则沿用现有诊断信息（英文 `RA_ZH_SERVER is not set`，面向开发者、不进用户界面）并以非 0 退出。
2. 参数非空（如 `--version`、`--help`）：**纯转发模式**——把参数原样交给真实 rust-analyzer，stdin/stdout/stderr 直通，退出码与子进程一致（子进程被信号杀死时退出码 1）；不启动任何代理逻辑、不加载词典。
3. 转发模式下的服务器解析顺序：`RA_ZH_SERVER` → 同目录旁挂文件 `ra-zh-server.txt`（首行=真实服务器路径）→ 在 `~/.vscode/extensions/rust-lang.rust-analyzer-*/server/rust-analyzer` 与 `~/.vscode-server/extensions/...` 中按版本目录名取最高者。都找不到则不输出到 stdout，在 stderr 说明原因并退出 1。
4. 任何情况下都不许把非 0 退出码当作"正常"掩盖掉。
