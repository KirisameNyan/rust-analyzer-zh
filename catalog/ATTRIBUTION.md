# 第三方来源与归属 · `catalog/error-codes-zh.json`

本文件履行 MIT 许可证的「保留版权声明与许可声明」义务，并记录本项目对来源数据做的全部改动。

## 1. 来源

| 项 | 值 |
| --- | --- |
| 项目 | rust-analyzer-lingo |
| 版本 | 0.3.1 |
| 发布形态 | VS Code 扩展 `rust-analyzer-lingo.rust-analyzer-lingo-0.3.1-linux-x64` |
| 上游仓库 | <https://github.com/AreChen/rust-analyzer-lingo> |
| 许可证 | MIT |
| 版权 | Copyright (c) 2026 rust-analyzer-lingo contributors |
| 被读取的文件（只读） | `<扩展目录>/out/dist/catalog.json`（518 条错误码中文标题/解释） |
| 许可证原件 | `<扩展目录>/LICENSE.txt`（1089 字节，MIT，全文见下） |

`catalog/error-codes-zh.json` 的每一条 `title` / `explanation` 都由该来源文件**机械转换**而来——
本项目未撰写、未润色、未拼接任何错误码文案。

## 2. 许可证原文（MIT，逐字复制）

```text
MIT License

Copyright (c) 2026 rust-analyzer-lingo contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## 3. 本项目做了哪些修改

全部改动都在 `catalog/stitch.mjs` 里，可重复复现；不涉及任何文案改写。

1. **结构包装**：来源是 `{ "<码>": { chinese, explanation } }` 平表；产物包装为
   `{ "version": 1, "codes": { ... } }`（见 ARCHITECTURE.md §8.1）。
2. **字段改名**：`chinese` → `title`，`explanation` → `explanation`。
   字符串内容逐字保留（含空格、标点、反引号与换行），**未 trim、未改写、未重排**。
3. **可选字段省略**：`explanation` 缺失或为空白时，不写出该字段（57 条有解释，461 条无）。
4. **跳过缺 title 的条目**：`chinese` 缺失或为空白则整条跳过并计数（本次来源 518 条全部具备，
   跳过 0 条）；跳过项不会以空 `title` 出现在产物里。
5. **键过滤与排序**：只保留大写 `E` + 4 位数字的键，按数字升序排列（`E0806` 之类的键不会被
   字典序错排）；非该形式的键忽略并计数（本次 0 个）。
6. **输出格式**：UTF-8 无 BOM、2 空格缩进、末尾单个换行；不含时间戳、版本号以外的易变量，
   因此**连跑两次字节一致**（`sha256sum` 稳定）。
7. **工具链**：零依赖 node 脚本；来源文件只读访问，未改动其任何字节，也未改 rust-analyzer 本体。

## 4. 重新生成与校验

```sh
node catalog/stitch.mjs           # 生成/刷新 error-codes-zh.json（幂等）
node catalog/validate-errors.mjs  # 校验：JSON 可解析 / 键格式 / title 非空含中文 / 无重复键 / 条数 ≥ 500
```

默认来源路径：
`/home/Neko/.vscode/extensions/rust-analyzer-lingo.rust-analyzer-lingo-0.3.1-linux-x64/out/dist/catalog.json`，
可用环境变量 `RA_ZH_LINGO_CATALOG` 指向另一份 `out/dist/catalog.json`；来源缺失时脚本打印中文提示并以退出码 1 结束。

## 5. 未使用的第三方来源

本项目**未使用** `rust-lang-cn/std-cn`（Apache-2.0）。原因：rust-analyzer 只读本地 `rust-src`，
标准库悬停文档直接从本地源码生成，无法消费这类网页版中文译文，因此不引入、不改写、不打包。
