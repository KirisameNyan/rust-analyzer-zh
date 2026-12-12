# Rust 中文诊断（rust-analyzer-zh）

给官方 **rust-analyzer** 加一层中文皮肤：在客户端与真正的 rust-analyzer 之间插一个小代理
（`bin/ra-zh-proxy`），按预先译好的词典把**诊断消息**、**assist / quickfix 标题**和
**弹窗通知**改写成中文。rust-analyzer 本体、官方扩展目录里的文件都不动。

## 能做什么

- Problems 面板与行内波浪线里的诊断文案变中文，例如
  ``expected `u32`, found `&str` `` → 「类型不匹配：期望 `u32`，实际是 `&str`」。
- 灯泡里的 code action 标题（`Replace ... with ...`、`Add `mut`` 之类）变中文。
- rust-analyzer 的 `window/showMessage` 弹窗变中文。
- 一键启用、一键还原；状态栏有 **Rust 中文** 项，点它就出菜单。
- 词典没覆盖到的消息**原样透传**（不会更糟），并可选写入未命中日志，用命令
  「查看未命中的消息日志」收集。

## 不能做什么

- **不翻译悬停文档**（hover 里的 rustdoc / std 文档）、**不翻译补全详情**。
- **不翻译源码**：注释、标识符、类型名、字符串一律原样保留。
- 不翻译 VS Code 设置界面里 rust-analyzer 的设置项说明与命令名——VS Code 不允许跨扩展覆盖
  文本，这需要另一个可选脚本 `tools/patch-settings.mjs`（不在本 VSIX 内，见下）。
- 只保证 **linux-x64**。
- 代理只认得词典里已有的句式；全新的、措辞变了的消息会透传英文。

## 怎么用

1. 安装本 VSIX（或从 `extension/` 里 `npm install && npm run package` 自己打一个）。
2. 打开任意 Rust 项目（任意 `.rs` 文件即会激活本扩展），状态栏左侧就会出现 **Rust 中文**。
3. 命令面板执行 **「Rust 中文：启用：把诊断改写成中文」**，或点状态栏 **Rust 中文** → 启用。
4. 提示里点「重启 rust-analyzer」（等价于命令 `rust-analyzer: Restart Server`）。

启用时本扩展只改 **workspace 作用域**的两个设置：

| 设置 | 写入的值 |
| --- | --- |
| `rust-analyzer.server.path` | 本扩展内的 `bin/ra-zh-proxy` 绝对路径 |
| `rust-analyzer.server.extraEnv` | 在原有内容基础上叠加 `RA_ZH_SERVER`、`RA_ZH_CATALOG`、`RA_ZH_ERRCODES`、`RA_ZH_UNKNOWN_LOG`；错误码说明关闭时再叠加 `RA_ZH_ERRCODE_NOTES=0` |

### 错误码中文说明

代理还会给**带错误码**的诊断（如 `E0308`）追加一条中文说明（写进该诊断的
`relatedInformation`，`message` 本身不动）。说明表是本扩展内的
`catalog/error-codes-zh.json`，通过 `RA_ZH_ERRCODES` 传给代理。

命令面板执行 **「Rust 中文：开关错误码说明」**（或状态栏菜单里的第二项）可关闭/重新开启：
关闭时注入 `RA_ZH_ERRCODE_NOTES=0`，重新开启时把这个变量去掉。开关状态存在扩展的
`globalState` 里，**执行后需要重启 rust-analyzer 才生效**。

真实 rust-analyzer 的定位顺序：设置 `rustAnalyzerZh.serverPath` → 已生效的
`rust-analyzer.server.path`（若它不是本扩展的代理）→ 已安装的 `rust-lang.rust-analyzer`
自带的 `server/rust-analyzer`。三者都找不到会给出中文提示，让你装官方扩展或填
`rustAnalyzerZh.serverPath`。

## 如何还原

命令面板执行 **「Rust 中文：还原：恢复官方 rust-analyzer 设置」**（或状态栏菜单里的还原），
再重启一次 rust-analyzer。还原会：把 `rust-analyzer.server.path` 与
`rust-analyzer.server.extraEnv` 的 **workspace 作用域**值写回**启用前**的样子，
**启用前不存在的键直接删掉**（而不是写 `null`）。全局设置与官方扩展目录全程未被改动。

> 备份保存在扩展的 `globalState` 里。还原后备份即清除；想彻底恢复，也可以直接删掉
> `.vscode/settings.json`（或 workspace 文件）里那两个键。

## 升级官方扩展之后

**要重新 enable 一次。** 官方 `rust-lang.rust-analyzer` 升级会换掉它自带的
`server/rust-analyzer`，旧的 `RA_ZH_SERVER` 可能指向已不存在的路径；重新启用会重新定位
并把 `RA_ZH_SERVER` 刷新到当前版本。升级本扩展（rust-analyzer-zh）之后同理——扩展安装目录
带版本号，再次 enable 会把 `server.path` 刷新到新的代理位置（原始备份不会被覆盖）。

## 可选：让设置项说明与命令名也变中文

```bash
node tools/patch-settings.mjs --dry-run   # 只看会写什么，不动文件
node tools/patch-settings.mjs             # 先备份，再写 package.nls.zh-cn.json + 改写 %key%
node tools/patch-settings.mjs --restore   # 从备份还原
```

脚本直接改**已安装的官方扩展目录**，因此**官方扩展每次升级都会被覆盖，升级后需要重新跑一遍**。
它不属于本 VSIX 的主流程。

## 开发

```bash
npm install
npm run compile      # esbuild -> dist/extension.js（单文件，运行时不依赖 node_modules）
npm run typecheck    # tsc --noEmit
npm run package      # 编译 + 复制上游产物 + vsce package --target linux-x64
```

`npm run package` 会尝试把并行开发的另外两份产物拷进 VSIX：
`../proxy/target/release/ra-zh-proxy` → `bin/ra-zh-proxy`（并 `chmod +x`）、
`../catalog/zh-CN.json` → `catalog/zh-CN.json`、
`../catalog/error-codes-zh.json` → `catalog/error-codes-zh.json`。**这些上游产物暂时不存在时打包依然成功**，
只打印警告并跳过，方便并行开发与先行验证 VSIX 结构。
