#!/usr/bin/env node
// 可选工具（不属于 VSIX 主流程）：把已安装的官方 rust-lang.rust-analyzer 扩展的
// 设置项说明（description / markdownDescription）与命令标题（title）换成中文。
//
// 做法：package.json 里的文本改写成 `%key%` 引用，中文放进 package.nls.zh-cn.json，
// 英文原文放进 package.nls.json（否则非中文界面会直接显示 `%key%`）。
//
// 官方扩展每次升级都会覆盖这些文件，升级后需要重新跑一遍。
// 用法：
//   node tools/patch-settings.mjs --dry-run     # 只统计并打印将写入的内容，不改任何文件
//   node tools/patch-settings.mjs               # 先备份，再打补丁
//   node tools/patch-settings.mjs --restore     # 从备份还原
//   --ext-dir <path> 可显式指定官方扩展目录
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const PREFIX = 'rust-analyzer.';
const NLS_ZH = 'package.nls.zh-cn.json';
const NLS_EN = 'package.nls.json';
const BACKUP_ROOT = path.join(os.homedir(), '.rust-analyzer-zh', 'backup');

const argv = process.argv.slice(2);
const dryRun = argv.includes('--dry-run');
const doRestore = argv.includes('--restore');
const extDirArg = (() => {
  const i = argv.findIndex((a) => a === '--ext-dir' || a.startsWith('--ext-dir='));
  if (i < 0) return undefined;
  return argv[i].includes('=') ? argv[i].slice(argv[i].indexOf('=') + 1) : argv[i + 1];
})();

// ---------------------------------------------------------------- 词典
// 键是去掉 "rust-analyzer." 前缀的设置键；命令键是去掉前缀的命令 id。
const SETTINGS = {
  "restartServerOnConfigChange": "更改需要重启的设置时自动重启服务器。",
  "showUnlinkedFileNotification": "存在未链接的文件时弹出通知，提示你把对应的 Cargo.toml 加入 linkedProjects 设置。",
  "showOutdatedToolchainNotification": "工作区使用的工具链低于 rust-analyzer 支持的最低版本时弹出通知。",
  "showRequestFailedErrorNotification": "请求失败时弹出错误通知。",
  "showDependenciesExplorer": "在资源管理器视图里显示 Rust 依赖。",
  "showSyntaxTree": "在资源管理器视图里显示语法树。",
  "testExplorer": "显示测试资源管理器视图。",
  "initializeStopped": "扩展激活时不启动 rust-analyzer 服务器。",
  "projectCreation.openAfterCreate": "控制 `rust-analyzer: Create New Project...` 创建完 Cargo 项目后的行为。",
  "runnables.extraEnv": "传给由 `Test` / `Debug` 透镜或 `rust-analyzer.run` 命令启动的 runnable 的环境变量。",
  "runnables.problemMatcher": "供 `rust-analyzer.run` 命令使用的问题匹配器，例如 `[\"$rustc\", \"$rust-panic\"]`。",
  "runnables.askBeforeUpdateTest": "运行测试前询问是否更新测试。",
  "statusBar.clickAction": "点击扩展状态栏项时执行的动作。",
  "statusBar.showStatusBar": "何时显示扩展状态栏。\n\n`\"always\"` 始终显示状态栏。\n\n`\"never\"` 从不显示状态栏。\n\n`{ documentSelector: <DocumentSelector>[] }` 当打开的文件匹配给定的任一文档选择器时显示状态栏。\n\n详见 [VS Code -- DocumentSelector](https://code.visualstudio.com/api/references/document-selector)。",
  "server.path": "rust-analyzer 可执行文件的路径（默认指向内置二进制）。",
  "server.extraEnv": "传给 rust-analyzer 可执行文件的额外环境变量。例如用 `RA_LOG` 调试。",
  "trace.server": "跟踪发往 rust-analyzer 的请求（通常过于冗长，不建议普通用户开启）。",
  "trace.extension": "记录 VS Code 扩展自身的日志。",
  "debug.engine": "首选的调试引擎。",
  "debug.sourceFileMap": "传给调试引擎的可选源文件映射。",
  "debug.buildBeforeRestart": "再次调试同一测试前是否重建项目模块。",
  "debug.engineSettings": "传给调试引擎的可选设置。例如 `{ \"lldb\": { \"terminal\":\"external\"} }`",
  "typing.continueCommentsOnNewline": "在注释后换行时是否补上对应的注释前缀。",
  "diagnostics.previewRustcOutput": "是否显示诊断消息中 rustc 渲染输出的主体部分。",
  "diagnostics.useRustcErrorCode": "是否使用 rustc 原始错误码显示诊断。为 false 时所有 rustc 诊断的错误码都是 'rustc(Click for full compiler diagnostics)'",
  "assist.emitMustUse": "为枚举变体生成 `as_` 方法时插入 #[must_use]。",
  "assist.expressionFillDefault": "assist 中填补缺失表达式时使用的占位表达式。",
  "assist.preferSelf": "插入类型时优先使用 `Self` 而非类型名（例如在 \"fill match arms\" assist 中）。",
  "assist.termSearch.fuel": "assist 的 term search 燃料（以「工作单元」计，默认 1800）。",
  "cachePriming.enable": "加载项目时预热缓存。",
  "cachePriming.numThreads": "处理缓存预热的工作线程数。默认 `0` 表示自动选择。",
  "cargo.allTargets": "调用 cargo 时传 `--all-targets`。",
  "cargo.autoreload": "当 `Cargo.toml` 或 `.cargo/config.toml` 变化时，通过 `cargo metadata` 自动刷新项目信息。",
  "cargo.buildScripts.enable": "运行构建脚本（`build.rs`）以获得更精确的代码分析。",
  "cargo.buildScripts.invocationStrategy": "运行 build scripts 命令时使用的调用策略。\n若为 `per_workspace`，每个 Rust 工作区各执行一次，并以该工作区为工作目录。\n若为 `once`，只执行一次，并以打开的项目为工作目录。\n仅在设置了 `#rust-analyzer.cargo.buildScripts.overrideCommand#` 时生效。",
  "cargo.buildScripts.overrideCommand": "覆盖 rust-analyzer 用来运行 build scripts 与构建过程宏的命令。该命令必须输出 json，\n因此应包含 `--message-format=json` 或类似选项。\n\n若有多个链接的项目 / 工作区，会为每一个调用该命令，工作目录为工作区根目录\n（即包含 `Cargo.toml` 的文件夹）。可通过修改 `#rust-analyzer.cargo.buildScripts.invocationStrategy#`\n改变这一点。\n\n默认会根据配置的 targets 与 features 构造 cargo 调用，基础命令行如下：\n\n```bash\ncargo check --quiet --workspace --message-format=json --all-targets --keep-going\n```\n\n注意：该选项必须写成命令行参数数组，第一个元素是要运行的程序名。",
  "cargo.buildScripts.rebuildOnSave": "当过程宏或 build script 的源码被修改并保存时，重新运行过程宏构建 / build script。",
  "cargo.buildScripts.useRustcWrapper": "运行 build scripts 时使用 `RUSTC_WRAPPER=rust-analyzer`，避免检查不必要的内容。",
  "cargo.cfgs": "要启用的 cfg 选项及其值列表。\n\n启用没有值的名称用 `\"key\"`。\n启用带值的名称用 `\"key=value\"`。\n禁用则在条目前面加 `!`。",
  "cargo.configPath": "一个 `.cargo/config.toml` 风格文件的路径，会通过 `--config` 传给每次 cargo 调用\n（metadata、build scripts、配置发现）。适合让 rust-analyzer 得到一致的项目配置视图。",
  "cargo.extraArgs": "传给每次 cargo 调用的额外参数。",
  "cargo.extraEnv": "在工作区内运行 cargo、rustc 或其它命令时设置的额外环境变量。适合设置 RUSTFLAGS。",
  "cargo.features": "要启用的 feature 列表。\n\n设为 `\"all\"` 表示向 cargo 传 `--all-features`。",
  "cargo.metadataExtraArgs": "只传给 `cargo metadata`、不传给其它 cargo 调用的额外参数。\n适合 `cargo metadata` 支持的 `--config` 之类选项。",
  "cargo.noDefaultFeatures": "是否向 cargo 传 `--no-default-features`。",
  "cargo.noDeps": "是否跳过获取依赖。设为 \"true\" 时完全离线分析，不获取依赖的 Cargo 元数据。",
  "cargo.sysroot": "sysroot 的相对路径，或 \"discover\" 表示通过\n\"rustc --print sysroot\" 自动查找。\n\n不设置则禁用 sysroot 加载。\n\n该选项需要重启 rust-analyzer 才生效。",
  "cargo.sysrootSrc": "sysroot 库源码的相对路径。不设置时默认为\n`{cargo.sysroot}/lib/rustlib/src/rust/library`。\n\n该选项需要重启 rust-analyzer 才生效。",
  "cargo.target": "编译目标覆盖（target triple）。",
  "cargo.targetDir": "rust-analyzer 专用 target 目录的可选路径。\n可避免 rust-analyzer 的 `cargo check` 以及初始的 build script / 过程宏构建锁住 `Cargo.lock`，\n代价是构建产物重复。\n\n设为 `true` 表示使用现有 target 目录的子目录；\n设为相对工作区的路径则直接使用该路径。",
  "cfg.setTest": "为本地 crate 设置 `cfg(test)`。默认 true。",
  "checkOnSave": "保存时运行检查命令以获得诊断。",
  "check.allTargets": "检查所有目标与测试（`--all-targets`）。默认取\n`#rust-analyzer.cargo.allTargets#`。",
  "check.command": "用于 `cargo check` 的 Cargo 命令。",
  "check.extraArgs": "`cargo check` 的额外参数。",
  "check.extraEnv": "运行 `cargo check` 时设置的额外环境变量。\n会扩展 `#rust-analyzer.cargo.extraEnv#`。",
  "check.features": "要启用的 feature 列表。默认取\n`#rust-analyzer.cargo.features#`。\n\n设为 `\"all\"` 表示向 Cargo 传 `--all-features`。",
  "check.ignore": "要忽略的 `cargo check`（或 `check.command` 指定的其它命令）诊断列表。\n\n例如对 `cargo check` 可用：`dead_code`、`unused_imports`、`unused_variables` 等。",
  "check.invocationStrategy": "运行 check 命令时使用的调用策略。\n若为 `per_workspace`，每个工作区各执行一次。\n若为 `once`，只执行一次。\n仅在设置了 `#rust-analyzer.check.overrideCommand#` 时生效。",
  "check.noDefaultFeatures": "是否向 Cargo 传 `--no-default-features`。默认取\n`#rust-analyzer.cargo.noDefaultFeatures#`。",
  "check.overrideCommand": "覆盖 rust-analyzer 保存时用于诊断的、替代 `cargo check` 的命令。该命令必须输出 json，\n因此应包含 `--message-format=json` 或类似选项\n（若客户端支持 `colorDiagnosticOutput` 实验能力，可用 `--message-format=json-diagnostic-rendered-ansi`）。\n\n若你因为使用了某层封装 Cargo 的工具而修改此项，可能还需要修改\n`#rust-analyzer.cargo.buildScripts.overrideCommand#`。\n\n若有多个链接的项目 / 工作区，会为每一个调用该命令，工作目录为工作区根目录\n（即包含 `Cargo.toml` 的文件夹）。可通过修改\n`#rust-analyzer.check.invocationStrategy#` 改变这一点。\n\n它支持两种插值语法，两者主要用于\n[非 Cargo 构建系统](./non_cargo_based_projects.md)：\n\n- 若命令中包含 `{saved_file}`，rust-analyzer 会把已保存文件的绝对路径传给该命令。\n    （旧写法 `$saved_file` 也仍然可用。）\n- 若命令中包含 `{label}`，rust-analyzer 会传入 Cargo 包 ID（可用于 `cargo check -p`），\n    或 `rust-project.json` 里的构建标签。若包含 `{label}`，其行为类似\n    [`\"rust-analyzer.check.workspace\": false`](#check.workspace)。\n\n\n\n一个示例命令：\n\n```bash\ncargo check --workspace --message-format=json --all-targets\n```\n\n注意：该选项必须写成命令行参数数组，第一个元素是要运行的程序名。",
  "check.targets": "检查特定目标。为空时默认取 `#rust-analyzer.cargo.target#`。\n\n可以是单个目标，如 `\"x86_64-unknown-linux-gnu\"`；也可以是目标列表，如\n`[\"aarch64-apple-darwin\", \"x86_64-apple-darwin\"]`。\n\n别名 `\"checkOnSave.targets\"`。",
  "check.workspace": "是否向 `cargo check` 传 `--workspace`。\n为 false 时若适用会改传 `-p <package>`；若也不适用，则不执行检查。",
  "completion.addColonsToModule": "补全模块时自动补上 `::`。\n\n在 `use` 中不生效。",
  "completion.addSemicolonToUnit": "补全返回单元类型的函数时自动补上分号。\n\n在 `match` 分支中补的是逗号。",
  "completion.autoAwait.enable": "在 future 上补全时，为方法调用与字段访问补全加上 `await` 前缀。",
  "completion.autoDyn.enable": "在类型位置补全时，为 trait 补全加上 `dyn` 前缀。",
  "completion.autoIter.enable": "在拥有 `iter()` / `into_iter()` 的类型上补全时，为方法调用补全加上这些前缀。",
  "completion.autoimport.enable": "显示补全时自动添加 import 的补全项。\n\n注意客户端必须声明 `additionalTextEdits` LSP 能力，该功能才真正生效。",
  "completion.autoimport.exclude": "要从自动导入补全中排除的条目完整路径列表。\n\n列表中的 trait 若不在作用域内，其方法不会出现在补全中。\n\n既可以写字符串路径（类型默认为 \"always\"），也可以用更详细的形式\n`{ \"path\": \"path::to::item\", type: \"always\" }`。\n\n对 trait 可用类型 \"methods\" 只排除方法、保留 trait 本身。\n\n对模块可用类型 \"sub_items\" 只排除其中的条目、保留模块本身。嵌套模块中定义的条目不含在内。\n\n对枚举可用类型 \"variants\" 只排除变体、保留枚举本身。\n\n该设置同时继承 `#rust-analyzer.completion.excludeTraits#`。",
  "completion.autoself.enable": "在方法内部补全时，为方法调用与字段访问补全加上 `self` 前缀。",
  "completion.callable.snippets": "补全函数时添加括号与参数片段。",
  "completion.excludeTraits": "要排除其方法补全的 trait 完整路径列表。\n\n这些 trait 的方法不会被补全，即使 trait 在作用域内。但在类型为 `dyn Trait`、`impl Trait` 或\n`T where T: Trait` 的表达式上仍会提示。\n\n注意 trait 本身仍可被补全。",
  "completion.fullFunctionSignatures.enable": "在补全文档中显示完整的函数 / 方法签名。",
  "completion.hideDeprecated": "从补全中略去已废弃的条目。默认只标记为已废弃而不隐藏。",
  "completion.limit": "返回补全项的最大数量。为 `None` 时无限制。",
  "completion.postfix.enable": "显示 `dbg`、`if`、`not` 之类的后缀片段。",
  "completion.privateEditable.enable": "补全当前工作区中定义的私有条目与字段，\n即使它们在当前位置不可见。",
  "completion.snippets.custom": "自定义补全片段。",
  "completion.termSearch.enable": "启用基于 term search 的片段，如 `Some(foo.bar().baz())`。",
  "completion.termSearch.fuel": "自动补全的 term search 燃料（以「工作单元」计，默认 1000）。",
  "completion.turbofish.enable": "在调用处补全 turbofish（`::<>`）（如需要）。",
  "diagnostics.disabled": "要禁用的 rust-analyzer 诊断列表。",
  "diagnostics.enable": "显示 rust-analyzer 原生诊断。",
  "diagnostics.experimental.enable": "显示实验性的 rust-analyzer 诊断，其误报可能比通常更多。",
  "diagnostics.remapPrefix": "解析诊断文件路径时替换用的前缀映射。它应是传给 `rustc` 的\n`--remap-path-prefix` 的反向映射。",
  "diagnostics.styleLints.enable": "运行额外的风格检查（style lints）。",
  "diagnostics.warningsAsHint": "应以 hint 级别显示的警告列表。\n\n这些警告在代码中以淡色文本或省略号标出，不出现在\n`问题面板` 中。",
  "diagnostics.warningsAsInfo": "应以 info 级别显示的警告列表。\n\n这些警告在代码中以蓝色波浪线下划线标出，并在\n`问题面板` 中显示蓝色图标。",
  "disableFixtureSupport": "禁用对 `#[rust_analyzer::rust_fixture]` 片段的支持。\n\n若不是在开发 rust-analyzer 本身，请忽略此配置。",
  "document.symbol.search.excludeLocals": "从文档符号搜索中排除所有局部变量。",
  "files.exclude": "要忽略的文件列表。\n\n这些路径（文件 / 目录）会被 rust-analyzer 忽略。它们相对于\n工作区根目录，不支持 glob。你可能还需要把文件夹加入\nCode 的 `files.watcherExclude`。",
  "files.watcher": "控制文件监视的实现方式。",
  "gotoImplementations.filterAdjacentDerives": "若为 `true`，在 `struct`、`enum` 或 `union` 上触发\n\"Goto Implementations\" 与 \"Implementations\" 透镜时，\n会过滤掉类型上方 `derive` 产生的 trait 实现。",
  "highlightRelated.branchExitPoints.enable": "光标位于任意 `match`、`if` 或 match 分支箭头（`=>`）上时，\n高亮相关的返回值。",
  "highlightRelated.breakPoints.enable": "光标位于 `break`、`loop`、`while` 或 `for` 关键字上时，\n高亮相关引用。",
  "highlightRelated.closureCaptures.enable": "光标位于闭包的 `|` 或 move 关键字上时，高亮闭包的所有捕获。",
  "highlightRelated.exitPoints.enable": "光标位于任意 `return`、`?`、`fn` 或返回类型箭头（`->`）上时，\n高亮所有退出点。",
  "highlightRelated.references.enable": "光标位于任意标识符上时，高亮相关引用。",
  "highlightRelated.yieldPoints.enable": "光标位于任意 `async` 或 `await` 关键字上时，\n高亮循环或块上下文的所有中断点。",
  "hover.actions.debug.enable": "显示 `Debug` 动作。仅在设置了 `#rust-analyzer.hover.actions.enable#` 时生效。",
  "hover.actions.enable": "在 Rust 文件中显示悬停动作（HoverActions）。",
  "hover.actions.gotoTypeDef.enable": "显示 `Go to Type Definition` 动作。仅在设置了\n`#rust-analyzer.hover.actions.enable#` 时生效。",
  "hover.actions.implementations.enable": "显示 `Implementations` 动作。仅在设置了 `#rust-analyzer.hover.actions.enable#`\n时生效。",
  "hover.actions.references.enable": "显示 `References` 动作。仅在设置了 `#rust-analyzer.hover.actions.enable#` 时\n生效。",
  "hover.actions.run.enable": "显示 `Run` 动作。仅在设置了 `#rust-analyzer.hover.actions.enable#` 时生效。",
  "hover.actions.updateTest.enable": "显示 `Update Test` 动作。仅在设置了 `#rust-analyzer.hover.actions.enable#` 与\n`#rust-analyzer.hover.actions.run.enable#` 时生效。",
  "hover.documentation.enable": "悬停时显示文档。",
  "hover.documentation.keywords.enable": "显示关键字悬停弹窗。仅在设置了\n`#rust-analyzer.hover.documentation.enable#` 时生效。",
  "hover.dropGlue.enable": "悬停时显示 drop glue 信息。",
  "hover.links.enable": "悬停中的链接使用 markdown 语法。",
  "hover.maxSubstitutionLength": "悬停时显示调用等场景中作为泛型实参的类型，并限制显示长度，超出部分以省略号显示。\n\n可取三种值：`null` 表示「不限」，字符串 `\"hide\"` 表示完全不显示泛型替换，\n数字表示限制为 X 个字符。\n\n默认 20 个字符。",
  "hover.memoryLayout.alignment": "内存布局悬停中如何渲染对齐（alignment）信息。",
  "hover.memoryLayout.enable": "悬停时显示内存布局数据。",
  "hover.memoryLayout.niches": "内存布局悬停中如何渲染 niche 信息。",
  "hover.memoryLayout.offset": "内存布局悬停中如何渲染偏移（offset）信息。",
  "hover.memoryLayout.padding": "内存布局悬停中如何渲染填充（padding）信息。",
  "hover.memoryLayout.size": "内存布局悬停中如何渲染大小（size）信息。",
  "hover.show.enumVariants": "悬停枚举时显示多少个变体。留空则不显示。",
  "hover.show.fields": "悬停结构体、变体或 union 时显示多少个字段。留空则不显示。",
  "hover.show.traitAssocItems": "悬停 trait 时显示多少个关联条目。",
  "imports.granularity.enforce": "对所有文件强制使用 import 粒度设置。为 false 时 rust-analyzer 会\n尽量保持每个文件原有的 import 风格。",
  "imports.granularity.group": "import 应按何种方式合并进 use 语句。",
  "imports.group.enable": "按[以下顺序](https://rust-analyzer.github.io/book/features.html#auto-import)对插入的 import 分组。\n组之间用空行分隔。",
  "imports.merge.glob": "允许插入 import 时把新 import 合并进单个 path glob 导入，例如\n`use std::fmt::*;`。",
  "imports.preferNoStd": "优先无条件使用 core 与 alloc crate 的 import，而非 std crate。",
  "imports.preferPrelude": "优先使用包含 `prelude` 模块的 import 路径。",
  "imports.prefix": "新插入路径使用的路径结构。",
  "imports.prefixExternPrelude": "给外部 crate（含 std、core）的 import 加上 `::` 前缀。\n\n例如 `use ::std::io::Read;`。",
  "inlayHints.bindingModeHints.enable": "显示绑定模式（binding mode）的类型内联提示。",
  "inlayHints.chainingHints.enable": "显示方法链的类型内联提示。",
  "inlayHints.closingBraceHints.enable": "在闭合 `}` 之后显示内联提示，指明它属于哪个条目。",
  "inlayHints.closingBraceHints.minLines": "显示 `}` 提示所需的最少行数（设为 0 或 1 表示总是显示）。",
  "inlayHints.closureCaptureHints.enable": "显示闭包与协程捕获的内联提示。",
  "inlayHints.closureReturnTypeHints.enable": "显示闭包返回类型的类型内联提示。",
  "inlayHints.closureStyle": "类型内联提示与方法链内联提示中的闭包写法。",
  "inlayHints.discriminantHints.enable": "显示枚举变体判别值的内联提示。",
  "inlayHints.expressionAdjustmentHints.disableReborrows": "在表达式调整内联提示中禁用 reborrow。\n\nreborrow 是一次内建解引用加一次借用的组合，即 `&*`。它由编译器插入，但对程序员基本无用。\n\n注意：若解引用不是内建的（重载解引用），或借用是 `&raw const`/`&raw mut`，则不会移除。",
  "inlayHints.expressionAdjustmentHints.enable": "显示类型调整的内联提示。",
  "inlayHints.expressionAdjustmentHints.hideOutsideUnsafe": "隐藏 `unsafe` 块之外的表达式调整内联提示。",
  "inlayHints.expressionAdjustmentHints.mode": "以内联提示形式显示后置操作（例如用 `.*` 代替 `*` 等）。",
  "inlayHints.genericParameterHints.const.enable": "显示常量泛型参数名的内联提示。",
  "inlayHints.genericParameterHints.lifetime.enable": "显示生命周期泛型参数名的内联提示。",
  "inlayHints.genericParameterHints.type.enable": "显示类型泛型参数名的内联提示。",
  "inlayHints.implicitDrops.enable": "显示隐式 drop 提示。",
  "inlayHints.implicitSizedBoundHints.enable": "显示隐含的 `Sized` 类型参数约束的内联提示。",
  "inlayHints.impliedDynTraitHints.enable": "显示 trait object 类型中隐含 `dyn` 关键字的内联提示。",
  "inlayHints.lifetimeElisionHints.enable": "显示函数签名中被省略生命周期的类型内联提示。",
  "inlayHints.lifetimeElisionHints.useParameterNames": "尽可能用参数名作为被省略生命周期提示的名字。",
  "inlayHints.maxLength": "内联提示的最大长度。设为 null 表示不限长度。\n\n**注意：** 这只是一个提示，不保证严格遵循该长度限制。",
  "inlayHints.parameterHints.enable": "在调用处显示函数参数名内联提示。",
  "inlayHints.parameterHints.missingArguments.enable": "在调用处为缺失的实参显示参数名内联提示。",
  "inlayHints.rangeExclusiveHints.enable": "显示排他性 range 的内联提示。",
  "inlayHints.reborrowHints.enable": "显示编译器插入的 reborrow 内联提示。\n\n此设置已废弃，请改用\n#rust-analyzer.inlayHints.expressionAdjustmentHints.enable#。",
  "inlayHints.renderColons": "类型提示是否渲染前导冒号、参数提示是否渲染尾随冒号。",
  "inlayHints.typeHints.enable": "显示变量的类型内联提示。",
  "inlayHints.typeHints.hideClosureInitialization": "对初始化为闭包的 `let` 语句隐藏类型内联提示。\n\n仅适用于带块的闭包，与\n`#rust-analyzer.inlayHints.closureReturnTypeHints.enable#` 相同。",
  "inlayHints.typeHints.hideClosureParameter": "对闭包隐藏参数类型内联提示。",
  "inlayHints.typeHints.hideInferredTypes": "对推断类型隐藏类型内联提示。",
  "inlayHints.typeHints.hideNamedConstructor": "对构造函数隐藏类型内联提示。",
  "inlayHints.typeHints.location": "类型提示相对其绑定模式渲染的位置。",
  "interpret.tests": "启用对测试进行解释执行的实验性支持。",
  "joinLines.joinAssignments": "合并行时把连续的赋值声明与其初始化合并。",
  "joinLines.joinElseIf": "合并行时在连续的 if 之间插入 else。",
  "joinLines.removeTrailingComma": "合并行时移除尾随逗号。",
  "joinLines.unwrapTrivialBlock": "合并行时展开无意义的块。",
  "lens.debug.enable": "显示 `Debug` 透镜。仅在设置了 `#rust-analyzer.lens.enable#` 时生效。",
  "lens.enable": "在 Rust 文件中显示 CodeLens。",
  "lens.implementations.enable": "显示 `Implementations` 透镜。仅在设置了 `#rust-analyzer.lens.enable#` 时生效。",
  "lens.location": "渲染标注的位置。",
  "lens.references.adt.enable": "为 struct、enum 与 union 显示 `References` 透镜。仅在设置了\n`#rust-analyzer.lens.enable#` 时生效。",
  "lens.references.enumVariant.enable": "为枚举变体显示 `References` 透镜。仅在设置了\n`#rust-analyzer.lens.enable#` 时生效。",
  "lens.references.method.enable": "显示 `Method References` 透镜。仅在设置了 `#rust-analyzer.lens.enable#` 时生效。",
  "lens.references.trait.enable": "为 trait 显示 `References` 透镜。仅在设置了 `#rust-analyzer.lens.enable#` 时\n生效。",
  "lens.run.enable": "显示 `Run` 透镜。仅在设置了 `#rust-analyzer.lens.enable#` 时生效。",
  "lens.updateTest.enable": "显示 `Update Test` 透镜。仅在设置了 `#rust-analyzer.lens.enable#` 与\n`#rust-analyzer.lens.run.enable#` 时生效。",
  "linkedProjects": "禁用项目自动发现，改为显式指定项目集合。\n\n元素必须是路径，指向 `Cargo.toml`、`rust-project.json`、`.rs` 文件（会被当作\n独立文件处理），或是 `rust-project.json` 格式的 JSON 对象。",
  "lru.capacity": "rust-analyzer 在内存中保留的语法树数量。默认 128。",
  "lru.query.capacities": "指定查询的 LRU 容量。",
  "notifications.cargoTomlNotFound": "显示 `can't find Cargo.toml` 错误消息。",
  "numThreads": "主循环的工作线程数。默认 `null` 表示自动选择。",
  "procMacro.attributes.enable": "展开属性宏。需要同时设置 `#rust-analyzer.procMacro.enable#`。",
  "procMacro.enable": "启用对过程宏的支持，蕴含 `#rust-analyzer.cargo.buildScripts.enable#`。",
  "procMacro.ignored": "尝试展开时会忽略这些过程宏。\n\n该配置是一个映射：crate 名 -> 要忽略的导出宏名列表。",
  "procMacro.processes": "要启动的过程宏服务器进程数。\n\n控制 rust-analyzer 并行运行多少个独立的 `proc-macro-srv` 进程来处理宏展开。",
  "procMacro.server": "内部配置：过程宏服务器可执行文件的路径。",
  "profiling.memoryProfile": "保存内存剖析输出的路径。\n\n**注意：** rust-analyzer 的发行版默认未开启内存剖析，需要从源码自行构建。",
  "references.excludeImports": "在查找所有引用时排除 import。",
  "references.excludeTests": "在查找所有引用与调用层次时排除测试。",
  "rename.showConflicts": "重命名会导致冲突（改变代码含义）时是否警告。",
  "runnables.bench.command": "用于 bench runnable 的子命令（替代 `bench`）。",
  "runnables.bench.overrideCommand": "覆盖 bench runnable 使用的命令。\n数组第一个元素应是要执行的程序（例如 `cargo`）。\n\n可使用以下占位符：\n- `${package}`：包名。\n- `${target_arg}`：目标选项，如 `--bin`、`--test`、`--lib` 等。\n- `${target}`：目标名（`--lib` 时为空）。\n- `${test_name}`：测试路径过滤器，例如 `module::bench_func`。\n- `${exact}`：单个基准时为 `--exact`，模块时为空。\n- `${include_ignored}`：基准时始终为空。\n- `${executable_args}`：以上所有二进制参数合并在一起\n    （含 `rust-analyzer.runnables.extraTestBinaryArgs`）。",
  "runnables.command": "runnable 中用来替代 'cargo' 的命令。",
  "runnables.doctest.overrideCommand": "覆盖 doc-test runnable 使用的命令。\n数组第一个元素应是要执行的程序（例如 `cargo`）。\n\n可使用以下占位符：\n- `${package}`：包名。\n- `${target_arg}`：目标选项，如 `--bin`、`--test`、`--lib` 等。\n- `${target}`：目标名（`--lib` 时为空）。\n- `${test_name}`：测试路径过滤器，例如 `module::func`。\n- `${exact}`：doc-test 时始终为空。\n- `${include_ignored}`：doc-test 时始终为空。\n- `${executable_args}`：以上所有二进制参数合并在一起\n    （含 `rust-analyzer.runnables.extraTestBinaryArgs`）。",
  "runnables.extraArgs": "传给 cargo 的额外参数，用于测试或二进制等 runnable。例如 `--release`。",
  "runnables.extraTestBinaryArgs": "经由 Cargo 传给被启动的测试、基准或 doc-test 的额外参数。\n\n除非被启动的目标使用了\n[自定义测试 harness](https://doc.rust-lang.org/cargo/reference/cargo-targets.html#the-harness-field)，\n否则它们会被当作\n[`rustc` 内建测试 harness（“libtest”）](https://doc.rust-lang.org/rustc/tests/index.html#cli-arguments)\n的选项来解释。",
  "runnables.test.command": "用于 test runnable 的子命令（替代 `test`）。",
  "runnables.test.overrideCommand": "覆盖 test runnable 使用的命令。\n数组第一个元素应是要执行的程序（例如 `cargo`）。\n\n可用占位符：\n- `${package}`：包名。\n- `${target_arg}`：目标选项，如 `--bin`、`--test`、`--lib` 等。\n- `${target}`：目标名（`--lib` 时为空）。\n- `${test_name}`：测试路径过滤器，例如 `module::test_func`。\n- `${exact}`：单个测试时为 `--exact`，模块时为空。\n- `${include_ignored}`：单个测试时为 `--include-ignored`，其它情况为空。\n- `${executable_args}`：以上所有二进制参数合并在一起\n    （含 `rust-analyzer.runnables.extraTestBinaryArgs`）。",
  "rustc.source": "rust 编译器工作区 Cargo.toml 的路径，供 rustc_private 项目使用；或 \"discover\" 表示在\n安装了 `rustc-dev` 组件时自动查找。\n\n任何要在 rustcPrivate crate 上使用 rust-analyzer 的项目，都必须设置\n`[package.metadata.rust-analyzer] rustc_private=true` 才能使用。\n\n该选项需要重启 rust-analyzer 才生效。",
  "rustfmt.extraArgs": "传给 `rustfmt` 的额外参数。",
  "rustfmt.overrideCommand": "高级选项：完全覆盖 rust-analyzer 用于格式化的命令。它应等价于此处的\n`rustfmt`，而不是 `cargo fmt`。文件内容会从标准输入传入，格式化结果从\n标准输出读取。\n\n注意：该选项必须写成命令行参数数组，第一个元素是要运行的程序名。",
  "rustfmt.rangeFormatting.enable": "允许对 `textDocument/rangeFormatting` 请求使用 rustfmt 不稳定的区间格式化命令。\n该 rustfmt 选项不稳定，仅在 nightly 构建上可用。",
  "semanticHighlighting.comments.enable": "对注释使用语义 token。\n\n在某些编辑器（如 vscode）中，语义 token 会覆盖其它高亮语法。\n禁用注释的语义 token 后，可用其它语法来高亮注释内容。",
  "semanticHighlighting.doc.comment.inject.enable": "向文档注释注入额外高亮。\n\n启用后，rust-analyzer 会高亮文档注释中的 Rust 源码以及文档内链接。",
  "semanticHighlighting.nonStandardTokens": "输出非标准 token 与修饰符。\n\n启用后，rust-analyzer 会输出不属于标准语义 token 集合的 token 与修饰符。",
  "semanticHighlighting.operator.enable": "对运算符使用语义 token。\n\n禁用后，rust-analyzer 只为带修饰符的运算符 token 输出语义 token。",
  "semanticHighlighting.operator.specialization.enable": "对运算符使用细化的语义 token。\n\n启用后，rust-analyzer 会为运算符输出专门的 token 类型，而不是通用的 `operator`\ntoken 类型。",
  "semanticHighlighting.punctuation.enable": "对标点使用语义 token。\n\n禁用后，rust-analyzer 只为带修饰符或具有特殊角色的标点 token 输出语义 token。",
  "semanticHighlighting.punctuation.separate.macro.bang": "启用后，rust-analyzer 会为宏调用中的 `!` 输出标点语义 token。",
  "semanticHighlighting.punctuation.specialization.enable": "对标点使用细化的语义 token。\n\n启用后，rust-analyzer 会为标点输出专门的 token 类型，而不是通用的 `punctuation`\ntoken 类型。",
  "semanticHighlighting.strings.enable": "对字符串使用语义 token。\n\n在某些编辑器（如 vscode）中，语义 token 会覆盖其它高亮语法。\n禁用字符串的语义 token 后，可用其它语法来高亮字符串内容。",
  "signatureInfo.detail": "显示可调用对象的完整签名。禁用时只显示参数。",
  "signatureInfo.documentation.enable": "显示文档。",
  "typing.triggerChars": "指定允许触发输入辅助的特殊字符。\n\n- 在 `let` 后输入 `=` 时，若 `=` 后已有表达式，则尝试智能补上 `;`\n- 在两个表达式之间输入 `=` 时，若处于语句位置则补上 `;`\n- 把赋值改成相等比较时输入 `=`，若处于表达式位置则移除 `;`\n- 在链式方法调用中输入 `.` 会自动缩进\n- 在表达式前输入 `{` 或 `(` 会在表达式后插入对应的 `}` 或 `)`\n- 在 use 条目中输入 `{` 会在正确位置补上 `}`\n- 补全返回类型 `->` 时输入 `>` 会在其后插入一个空格\n- 在路径或类型位置输入 `<` 会在路径或类型后插入 `>`。",
  "vfs.extraIncludes": "要加入 VFS 的额外路径。通常用于由 Cargo 之外的构建系统\n生成或管理的代码，虽然这些代码最终也可能由 Cargo 使用。",
  "workspace.discoverConfig": "配置一个 rust-analyzer 可以调用的命令来获取配置。\n\n这是手动生成\n`rust-project.json` 的替代方案：它让 rust-analyzer 能够即时生成\nrust-project.json，并在切换或修改项目时重新生成。\n\n该对象有三个字段：\n\n* `command`：要调用的 shell 命令\n\n* `filesToWatch`：应监视哪些构建系统相关文件以触发重新生成配置\n\n* `progressLabel`：命令名，用于 IDE 中的进度提示\n\n以下是一份有效配置的示例：\n\n```json\n\"rust-analyzer.workspace.discoverConfig\": {\n        \"command\": [\n                \"rust-project\",\n                \"develop-json\",\n                \"{arg}\"\n        ],\n        \"progressLabel\": \"buck2/rust-project\",\n        \"filesToWatch\": [\n                \"BUCK\"\n        ]\n}\n```\n\n## 参数替换\n\n若 `command` 中包含参数 `{arg}`，该参数会被替换为下列枚举的 JSON 序列化形式：\n\n```norun\n#[derive(PartialEq, Clone, Debug, Serialize)]\n#[serde(rename_all = \"camelCase\")]\npub enum DiscoverArgument {\n     Path(AbsPathBuf),\n     Buildfile(AbsPathBuf),\n}\n```\n\nrust-analyzer 会用路径调用来查找并生成 `rust-project.json`，进而得到一个\n工作区。示例：\n\n\n```norun\nrust-project develop-json '{ \"path\": \"myproject/src/main.rs\" }'\n```\n\nrust-analyzer 会用构建文件调用来更新已有的工作区。示例：\n\n或配合上面的配置使用构建文件：\n\n```norun\nrust-project develop-json '{ \"buildfile\": \"myproject/BUCK\" }'\n```\n\n作为实现者的参考，buck2 的 `rust-project` 大概会很有用：\n<https://github.com/facebook/buck2/tree/main/integrations/rust-project>。\n\n## discover 命令的输出\n\n**警告**：该格式是临时的，可能发生变化。\n\ndiscover 命令应向 stdout 输出 JSON 对象，每行一个（JSONL 格式）。这些对象应对应\n如下 Rust 数据类型：\n\n```norun\n#[derive(Debug, Clone, Deserialize, Serialize)]\n#[serde(tag = \"kind\")]\n#[serde(rename_all = \"snake_case\")]\nenum DiscoverProjectData {\n        Finished { buildfile: Utf8PathBuf, project: ProjectJsonData },\n        Error { error: String, source: Option<String> },\n        Progress { message: String },\n}\n```\n\n例如一个进度事件：\n\n```json\n{\"kind\":\"progress\",\"message\":\"generating rust-project.json\"}\n```\n\n一个 finished 事件可能长这样（为便于阅读已展开并加注释）：\n\n```json\n{\n        // the internally-tagged representation of the enum.\n        \"kind\": \"finished\",\n        // the file used by a non-Cargo build system to define\n        // a package or target.\n        \"buildfile\": \"rust-analyzer/BUCK\",\n        // the contents of a rust-project.json, elided for brevity\n        \"project\": {\n                \"sysroot\": \"foo\",\n                \"crates\": []\n        }\n}\n```\n\n只有 finished 事件是必需的，但鼓励输出其它变体，以便给用户更多关于\n进度或错误的反馈。\n\nstderr 不会被当作 JSONL 解析，它会被当作命令日志输出，并转发到 rust-analyzer 自身的日志。",
  "workspace.symbol.search.excludeImports": "从工作区符号搜索中排除所有 import。\n\n除了总是被排除的普通 import，该选项还会移除公开 import（即 re-export），\n以及会重命名被导入符号的 import。",
  "workspace.symbol.search.kind": "工作区符号搜索的类型。",
  "workspace.symbol.search.limit": "限制工作区符号搜索返回的条目数（默认 128）。\n某些客户端（如 vs-code）在过滤结果时会发起新的搜索，不需要初次搜索就返回全部结果；\n另一些客户端需要一次拿到全部结果，可能需要更大的上限。",
  "workspace.symbol.search.scope": "工作区符号搜索的范围。",
};

const COMMANDS = {
  "viewHir": "查看 HIR",
  "viewMir": "查看 MIR",
  "interpretFunction": "解释执行",
  "viewFileText": "查看文件内容（服务器所见）",
  "viewItemTree": "调试 ItemTree",
  "memoryUsage": "内存占用（清空数据库）",
  "viewCrateGraph": "查看 crate 图",
  "viewFullCrateGraph": "查看 crate 图（完整）",
  "expandMacro": "递归展开光标处宏",
  "matchingBrace": "查找匹配的括号",
  "parentModule": "定位父模块",
  "childModules": "定位子模块",
  "joinLines": "合并行",
  "run": "运行",
  "copyRunCommandLine": "复制运行命令行",
  "debug": "调试",
  "newDebugConfig": "生成 launch 配置",
  "analyzerStatus": "状态",
  "reloadWorkspace": "重新加载工作区",
  "newProject": "新建项目...",
  "rebuildProcMacros": "重建过程宏与 build scripts",
  "restartServer": "重启服务器",
  "startServer": "启动服务器",
  "stopServer": "停止服务器",
  "onEnter": "增强回车键",
  "ssr": "结构化搜索替换",
  "serverVersion": "显示 RA 版本",
  "openDocs": "打开文档",
  "openExternalDocs": "打开外部文档",
  "openCargoToml": "打开 Cargo.toml",
  "peekTests": "查看关联测试",
  "moveItemUp": "上移条目",
  "moveItemDown": "下移条目",
  "cancelFlycheck": "取消正在运行的 flycheck",
  "runFlycheck": "运行 flycheck",
  "clearFlycheck": "清除 flycheck 诊断",
  "revealDependency": "定位文件",
  "syntaxTreeReveal": "定位语法元素",
  "syntaxTreeCopy": "复制",
  "syntaxTreeHideWhitespace": "隐藏空白",
  "syntaxTreeShowWhitespace": "显示空白",
  "viewMemoryLayout": "查看内存布局",
  "toggleCheckOnSave": "切换「保存时检查」",
  "toggleLSPLogs": "切换 LSP 日志",
  "openWalkthrough": "打开入门教程",
  "getFailedObligations": "查看未满足的约束",
  "evaluatePredicate": "求值谓词",
};

// ---------------------------------------------------------------- 定位扩展目录
function versionKey(dirName) {
  const m = dirName.match(/^rust-lang\.rust-analyzer-(\d+)\.(\d+)\.(\d+)/);
  return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : [0, 0, 0];
}

function findExtensionDir() {
  if (extDirArg) {
    const dir = path.resolve(extDirArg);
    if (!fs.existsSync(path.join(dir, 'package.json'))) {
      throw new Error(`--ext-dir 指定的目录里没有 package.json：${dir}`);
    }
    return dir;
  }
  const roots = [
    path.join(os.homedir(), '.vscode', 'extensions'),
    path.join(os.homedir(), '.vscode-server', 'extensions'),
    path.join(os.homedir(), '.vscode-insiders', 'extensions'),
  ];
  const found = [];
  for (const root of roots) {
    let entries;
    try {
      entries = fs.readdirSync(root, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      if (!entry.isDirectory() || !/^rust-lang\.rust-analyzer-\d/.test(entry.name)) continue;
      const dir = path.join(root, entry.name);
      if (fs.existsSync(path.join(dir, 'package.json'))) found.push(dir);
    }
  }
  if (found.length === 0) {
    throw new Error('没有找到已安装的 rust-lang.rust-analyzer 扩展目录。可用 --ext-dir <path> 显式指定。');
  }
  found.sort((a, b) => {
    const ka = versionKey(path.basename(a));
    const kb = versionKey(path.basename(b));
    for (let i = 0; i < 3; i += 1) if (ka[i] !== kb[i]) return ka[i] - kb[i];
    return 0;
  });
  return found[found.length - 1];
}

// ---------------------------------------------------------------- 生成补丁内容
function buildPatch(pkg) {
  const nlsZh = {};
  const nlsEn = {};
  const stats = {
    settingsTotal: 0,
    settingsPatched: 0,
    settingsSkipped: [],
    commandsTotal: 0,
    commandsPatched: 0,
    commandsSkipped: [],
  };

  const raw = pkg.contributes?.configuration;
  const blocks = Array.isArray(raw) ? raw : raw ? [raw] : [];
  for (const block of blocks) {
    for (const [key, prop] of Object.entries(block.properties ?? {})) {
      stats.settingsTotal += 1;
      const short = key.startsWith(PREFIX) ? key.slice(PREFIX.length) : key;
      const zh = SETTINGS[short];
      if (!zh) {
        stats.settingsSkipped.push(`${key}（词典未覆盖）`);
        continue;
      }
      const md = typeof prop.markdownDescription === 'string' ? prop.markdownDescription : undefined;
      const desc = typeof prop.description === 'string' ? prop.description : undefined;
      if (md !== undefined && !md.startsWith('%')) {
        const nlsKey = `config.${key}.md`;
        nlsZh[nlsKey] = zh;
        nlsEn[nlsKey] = md;
        prop.markdownDescription = `%${nlsKey}%`;
        stats.settingsPatched += 1;
      } else if (desc !== undefined && !desc.startsWith('%')) {
        const nlsKey = `config.${key}.description`;
        nlsZh[nlsKey] = zh;
        nlsEn[nlsKey] = desc;
        prop.description = `%${nlsKey}%`;
        stats.settingsPatched += 1;
      } else if (md === undefined && desc === undefined) {
        stats.settingsSkipped.push(`${key}（无描述字段）`);
      } else {
        stats.settingsSkipped.push(`${key}（已打过补丁）`);
      }
    }
  }

  for (const cmd of pkg.contributes?.commands ?? []) {
    stats.commandsTotal += 1;
    const short = cmd.command.startsWith(PREFIX) ? cmd.command.slice(PREFIX.length) : cmd.command;
    const zh = COMMANDS[short];
    if (!zh) {
      stats.commandsSkipped.push(`${cmd.command}（词典未覆盖）`);
      continue;
    }
    if (typeof cmd.title === 'string' && !cmd.title.startsWith('%')) {
      const nlsKey = `cmd.${cmd.command}`;
      nlsZh[nlsKey] = zh;
      nlsEn[nlsKey] = cmd.title;
      cmd.title = `%${nlsKey}%`;
      stats.commandsPatched += 1;
    } else {
      stats.commandsSkipped.push(`${cmd.command}（已打过补丁）`);
    }
  }

  return { nlsZh, nlsEn, stats };
}

function readJson(file) {
  return JSON.parse(fs.readFileSync(file, 'utf8'));
}

function writeJson(file, value) {
  fs.writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`, 'utf8');
}

function printStats(stats, nlsZh) {
  console.log(
    `设置项：将翻译 ${stats.settingsPatched}/${stats.settingsTotal} 条` +
      (stats.settingsTotal !== 220 ? `（注意：本次官方扩展共 ${stats.settingsTotal} 条，词典按 220 条编写，官方改版后需复核）` : ''),
  );
  console.log(`命令：  将翻译 ${stats.commandsPatched}/${stats.commandsTotal} 条`);
  console.log(`package.nls.zh-cn.json 将写入 ${Object.keys(nlsZh).length} 个键`);
  const skipped = [...stats.settingsSkipped, ...stats.commandsSkipped];
  if (skipped.length > 0) {
    console.log(`未翻译 ${skipped.length} 条（保持英文原文）：`);
    for (const item of skipped.slice(0, 10)) console.log(`  - ${item}`);
    if (skipped.length > 10) console.log(`  …… 另有 ${skipped.length - 10} 条`);
  }
}

// ---------------------------------------------------------------- 主流程
function main() {
  const extDir = findExtensionDir();
  const pkgPath = path.join(extDir, 'package.json');
  const zhPath = path.join(extDir, NLS_ZH);
  const enPath = path.join(extDir, NLS_EN);
  const backupDir = path.join(BACKUP_ROOT, path.basename(extDir));

  console.log(`官方扩展目录：${extDir}`);
  console.log(`备份路径：    ${backupDir}`);
  console.log(`备份内容：    package.json${fs.existsSync(enPath) ? '、package.nls.json' : ''}`);
  console.log('');

  if (doRestore) {
    const backupPkg = path.join(backupDir, 'package.json');
    if (!fs.existsSync(backupPkg)) {
      console.error(`没有可用备份（${backupPkg} 不存在），无法还原。`);
      process.exitCode = 1;
      return;
    }
    const manifestPath = path.join(backupDir, 'manifest.json');
    const manifest = fs.existsSync(manifestPath) ? readJson(manifestPath) : { hadNlsEn: false };
    fs.copyFileSync(backupPkg, pkgPath);
    const backupEn = path.join(backupDir, NLS_EN);
    if (manifest.hadNlsEn && fs.existsSync(backupEn)) {
      fs.copyFileSync(backupEn, enPath);
    } else if (fs.existsSync(enPath)) {
      fs.rmSync(enPath);
    }
    if (fs.existsSync(zhPath)) fs.rmSync(zhPath);
    console.log('已从备份还原 package.json，并清除了本脚本写入的 nls 文件。');
    console.log('请重启 VS Code 让官方扩展的清单重新加载。');
    return;
  }

  const pkg = readJson(pkgPath);
  const { nlsZh, nlsEn, stats } = buildPatch(pkg);
  printStats(stats, nlsZh);

  if (dryRun) {
    console.log('');
    console.log('--dry-run：以上为预演结果，未写入任何文件。');
    console.log(`正式执行会写入：${zhPath}`);
    console.log(`并改写：${pkgPath}（文本改为 %key% 引用）与 ${enPath}（保留英文原文）`);
    return;
  }

  fs.mkdirSync(backupDir, { recursive: true });
  const manifestPath = path.join(backupDir, 'manifest.json');
  const hadNlsEn = fs.existsSync(enPath);
  if (!fs.existsSync(path.join(backupDir, 'package.json'))) {
    fs.copyFileSync(pkgPath, path.join(backupDir, 'package.json'));
    writeJson(manifestPath, {
      extDir,
      extVersion: pkg.version,
      hadNlsEn,
      backedUpAt: new Date().toISOString(),
    });
    if (hadNlsEn) fs.copyFileSync(enPath, path.join(backupDir, NLS_EN));
  }

  writeJson(zhPath, nlsZh);
  const mergedEn = hadNlsEn ? { ...readJson(enPath), ...nlsEn } : nlsEn;
  writeJson(enPath, mergedEn);
  writeJson(pkgPath, pkg);

  console.log('');
  console.log(`已写入 ${zhPath}（${Object.keys(nlsZh).length} 个键）`);
  console.log(`已写入 ${enPath}（英文原文，供非中文界面回退）`);
  console.log(`已改写 ${pkgPath}`);
  console.log('请重启 VS Code 让官方扩展的清单重新加载。');
  console.log('注意：官方扩展每次升级都会覆盖这些文件，升级后需要重新运行本脚本。');
}

try {
  main();
} catch (error) {
  console.error(`失败：${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}
