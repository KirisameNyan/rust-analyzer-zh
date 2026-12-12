# catalog — 中文词条表

`zh-CN.json` 是 rust-analyzer 中文代理的**全部运行时知识**：命中即替换，未命中即**逐字节透传**。
契约见 `../ARCHITECTURE.md` §3（本目录只实现，不改契约）。

```
catalog/
  zh-CN.json     # 词条表（diagnostic + codeAction）
  validate.mjs   # 零依赖校验器，node >= 18
  coverage.mjs   # 零依赖覆盖率基准脚本（对 RA 官方语料实测），node >= 18
  README.md      # 本文件
```

## 1. 覆盖范围

| 数组 | 改写点 | 当前条数 | 覆盖内容 |
| --- | --- | --- | --- |
| `diagnostic` | `publishDiagnostics` 的 `params.diagnostics[].message` | 266 | rustc / rust-analyzer 高频诊断：类型不匹配与 `expected … found …` 各形态、找不到名称/路径/导入/宏/派生宏、未使用（变量 / `mut` / 导入 / 字段 / 函数 / 生命周期 / 标签）、可变性 E0384/E0596、借用 E0499/E0502/E0505/E0506、移动 E0382、生命周期 E0106/E0515/E0597/E0716、私有性 E0603/E0616/E0624、参数个数 E0061/E0050/E0107、match 未覆盖 E0004 与不可达、语法期望、trait 约束 E0277、以及 rust-analyzer 独有文案（`missing unsafe block` / `unnecessary braces` / `code is inactive due to …` / `missing match arm` / `unresolved import` 等） |
| `codeAction` | `codeAction` 响应 `result[].title` | 75 | assist / quickfix 标题：`Replace … with …`、`Import …`、`Add `mut``、`Add `&` / `&mut``、`Remove unnecessary `mut``、`Add missing match arms`、`Fill struct fields`、`Convert … to …`、`Extract into …`、`Inline …`、`Add `#[derive(Debug)]``、`Change visibility to `pub(crate)``、`Make … pub`、`Add missing `use``、`Generate …`、`Wrap in …`、`Apply …`、`Qualify path as …`、`Implement …` 等 |

`diagnostic` 的 **266 条**对基准语料（`crates/ide-diagnostics/**` 的 404 条诊断注释、去重 234 条）覆盖率 **100%**，
由 `node catalog/coverage.mjs` 实测（见 §6；契约见 `../ARCHITECTURE.md` §7.7 的 ≥70% 基准条款）。

**不在本 MVP 范围**：`window/showMessage` 里的自由文案（逐条锚定不现实，宁可不译）、悬停/补全里的 rustdoc 内容、设置项说明（由 `tools/` 的 patch 脚本负责）。

## 2. 词条结构

```json
{ "id": "type-mismatch", "pattern": "^expected `(?<a>[^`]+)`, found `(?<b>[^`]+)`$",
  "zh": "期望 `${a}`，实际是 `${b}`", "note": "E0308 / 语法期望" }
```

- `id`：全局唯一（跨两个数组），小写 kebab-case。
- `pattern`：**必须整串锚定**（`^...$`），对原始 message 匹配（未 trim、未拆分）。
- `note`：可选，给人看的备注（错误码、来源），运行时不读。
- `zh`：译文，`${name}` 按同名命名捕获组原文替换。

## 3. 如何新增一条

1. 在 `diagnostic` 或 `codeAction` 数组里加一条对象（顺序 = 优先级，**首个命中生效**，更具体的规则放更前面）。
2. 用**真实消息原文**跑一遍：

   ```sh
   node -e 'const d=require("./catalog/zh-CN.json");
     const r=[...d.diagnostic,...d.codeAction].find(x=>new RegExp(x.pattern).test(process.argv[1]));
     const m=r&&new RegExp(r.pattern).exec(process.argv[1]);
     console.log(m? r.zh.replace(/\$\{(\w+)\}/g,(_,n)=>m.groups[n]) : "(未命中，会原样透传)")' \
     'expected `String`, found `&str`'
   ```

3. 跑校验器，必须退出码 0：

   ```sh
   node catalog/validate.mjs      # 通过时打印 diagnostic / codeAction / 合计 条数
   ```

`validate.mjs` 逐条强制以下约束，任一不满足即 `process.exitCode = 1` 并打印 `文件:序号 id 原因`：

- JSON 可解析、`version === 1`、两个数组都存在且非空；
- `id` 全局唯一、kebab-case；`pattern` 不重复；
- `pattern` 能被 `new RegExp(pattern)` 编译，且**整串锚定**；
- **禁止 lookahead `(?=` / lookbehind `(?<=` / 反向引用 `\1` / `\k<`**（Rust `regex` crate 不支持），允许 `(?<name>...)` 与字符类；
- `zh` 非空、含 CJK、反引号成对；
- `zh` 里每个 `${name}` 都在 `pattern` 里有同名捕获组；反之 `pattern` 里每个命名捕获组都必须在 `zh` 里被引用（否则丢信息）；
- **被反引号包裹的捕获组，在 `zh` 里必须仍写成 `` `${name}` ``**；
- `zh` 中不得残留未替换的英文句子（反引号片段和 `${}` 之外的连续英文词）；
- 防误伤：`pattern` 不得以 `.*`/`.+` 开头、长度 ≥ 9、且至少有一段 ≥ 4 字符的字面量。

## 4. 用 `RA_ZH_UNKNOWN_LOG` 收集未命中消息并补词条

代理在无法命中任何规则时原样透传，并把消息追加进日志（JSONL，按消息哈希去重）。**前提**：日志文件所在目录可写。

```sh
export RA_ZH_SERVER=/path/to/rust-analyzer
export RA_ZH_UNKNOWN_LOG=$HOME/.local/state/ra-zh/unknown.jsonl
mkdir -p "$(dirname "$RA_ZH_UNKNOWN_LOG")"
# 之后在 VS Code 里正常写代码，制造真实的报错与快速修复
```

```sh
# 统计出现最多的前 20 条未命中消息
grep -o '"message":"[^"]*"' ~/.local/state/ra-zh/unknown.jsonl \
  | sed 's/"message":"//; s/"$//' | sort | uniq -c | sort -rn | head -20
```

补词条的流程：

1. 拿一条真实原文，判断它是**单行**还是**多行**（多行消息先看第一行是否能独立锚定，不要用 `.*` 去跨行硬吃）。
2. 只锚定**稳定部分**，把可变部分做成命名捕获组，一个字面量都不猜。
3. 加进 `zh-CN.json` → 跑 `node catalog/validate.mjs` → 用上面的 `node -e` 单测确认命中与译文可读。
4. 清空日志再观察（日志按哈希去重，不会重复刷同一条）。

## 5. 红线：**不许翻译代码片段**

- 反引号包起来的一切（类型名、标识符、路径、字面量、运算符、宏、属性）**原样保留在反引号内**，一个字都不许改。
- `zh-CN.json` 里被反引号包裹的捕获组，`zh` 中必须写成 `` `${name}` ``；校验器会拒绝丢掉反引号的译文。
- 术语统一：`expected/found` → `期望/实际`，`unresolved` → `无法解析`，`borrow` → `借用`，`moved` → `移动`，`trait bound` → `trait 约束`，`not satisfied` → `未满足`，`mismatched types` → `类型不匹配`，`unused` → `未使用`，`never read` → `从未被读取`。
- 语气简洁、面向中文 Rust 学习者：**一条译文一行**，不写教学长文。
- **保守优先**：拿不准的文案宁可不收录——漏译只是看到英文，误译会把用户代码改坏/看错。

## 6. 覆盖率基准 `coverage.mjs`

**语料就是基准**：`crates/ide-diagnostics/**/*.rs` 里 `//^^^ error: <文案>` 注释是 rust-analyzer 真实发出的诊断。
脚本扫描该目录、抽出去重后的 message，逐条按「首个命中生效 + 整串覆盖」的代理语义匹配，输出实测覆盖率。

```sh
node catalog/coverage.mjs                       # 用默认语料 .scratch/ra-src/crates/ide-diagnostics
node catalog/coverage.mjs /path/to/ide-diagnostics   # 或指定语料目录（也可用 RA_ZH_CORPUS）
```

输出与退出码：

- 打印 `总数 / 去重 / 命中数(去重+按次) / 覆盖率(去重+按次) / 未命中 Top 20`；
- **误伤护栏自动断言**：`Aborted`、`error`、`request cancelled`、`still loading workspace`、
  `Failed to load workspace`、`cancelled`、`let x = some_user_code(1, 2);` 这 7 条经 `diagnostic` +
  `codeAction` **全部规则**后必须逐字不变；
- 退出码 0 = 去重与按次覆盖率均 ≥ 70% 且护栏全过；否则非 0。

补词条的正确姿势：先跑 `coverage.mjs` 看「未命中 Top 20」，按**出现次数从高到低**补，
而不是凭印象挑样例。语料里的文案**不一定带反引号**（如 `expected i32, found ()`、
`expected 1 argument, found 0`），这类要补不带反引号的变体，且**不能**用
`^.*`、`^.+`、`^expected ` 这类宽前缀兜底——每条规则都要有足够长的字面量骨架；
语料里极短的文案（`no such field`、`unresolved extern crate`）整串精确匹配。
