# 验收基准（真实 rustc 输出，作为词条覆盖率的对照）

`cargo check --message-format short` 在 `fixtures/zh-demo` 上的实测结果（不是猜的）：

| 位置 | 代码 | 英文原文 |
|---|---|---|
| main.rs:5 | E0308 | `mismatched types: expected `u32`, found `&str`` |
| main.rs:10 | warning | `unused variable: `unused_variable`` |
| main.rs:11 | warning | `variable does not need to be mutable` |
| main.rs:16 | E0425 | `cannot find function `does_not_exist` in this scope: not found in this scope` |
| main.rs:17 | E0425 | `cannot find value `NotAType` in module `std::collections`: not found in `std::collections`` |
| main.rs:23 | E0382 | `borrow of moved value: `s`: value borrowed here after move` |
| main.rs:30 | E0502 | `cannot borrow `*v` as mutable because it is also borrowed as immutable` |
| main.rs:35 | E0004 | `non-exhaustive patterns: `None` not covered` |
| main.rs:42 | E0061 | `this function takes 2 arguments but 1 argument was supplied` |
| main.rs:58 | E0616 | `field `hidden` of struct `Inner` is private` |

注意：**rust-analyzer 的文案与 rustc 不完全相同**（RA 会自己生成，含 `this function takes 2 arguments but 1 argument was supplied` 这类一致性较高的，也有明显不同的）。上表用于"至少这些必须有中文"，最终以 RA 实际发出的消息为准（见代理的 `RA_ZH_UNKNOWN_LOG`）。

`src/parse_error.rs.txt` 是故意保留的语法错误样本，不参与编译，手动打开该文件即可验收 `expected `;`` 一类文案。

**不要"修好"这个夹具。**
