#!/usr/bin/env node
// catalog/stitch.mjs — 从 rust-analyzer-lingo 的 out/dist/catalog.json 归一化生成
// catalog/error-codes-zh.json（零依赖，node >= 18）
// 用法: node catalog/stitch.mjs
//
// 只做三件事，绝不改写文案：
//   1. 键：只取 `E` + 4 位数字，按数字升序排序
//   2. 字段改名：chinese -> title（逐字保留），explanation -> explanation（逐字保留）
//   3. 输出 UTF-8 / 2 空格缩进 / 末尾换行，无时间戳等易变内容 => 幂等（重复运行字节一致）
//
// 跳过规则：无 `chinese`（或为空白）的条目跳过并计数；来源文件缺失/不可读 => 中文提示 + 退出码 1。
// 环境变量: RA_ZH_LINGO_CATALOG 覆盖来源路径（默认为已安装的 lingo 0.3.1，仅用于本地测试）。

import { readFileSync, writeFileSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const OUT = join(HERE, 'error-codes-zh.json');
const DEFAULT_SOURCE =
  '/home/Neko/.vscode/extensions/rust-analyzer-lingo.rust-analyzer-lingo-0.3.1-linux-x64/out/dist/catalog.json';
const SOURCE = process.env.RA_ZH_LINGO_CATALOG
  ? resolve(process.env.RA_ZH_LINGO_CATALOG)
  : DEFAULT_SOURCE;

const KEY_RE = /^E\d{4}$/;
const EXPLANATION_FIELD = 'explanation';

function die(message) {
  console.error(`✗ stitch: ${message}`);
  process.exitCode = 1;
}

function readSource() {
  try {
    return readFileSync(SOURCE, 'utf8');
  } catch (e) {
    die(
      `读不到来源文件 ${SOURCE}（${e.code || e.message}）。\n` +
        '  请先安装 rust-analyzer-lingo 0.3.1（VS Code 扩展），或用 RA_ZH_LINGO_CATALOG 指定其 out/dist/catalog.json 路径。',
    );
    return null;
  }
}

function parseSource(text) {
  try {
    return JSON.parse(text);
  } catch (e) {
    die(`来源文件不是合法 JSON：${SOURCE} — ${e.message}`);
    return null;
  }
}

function main() {
  const text = readSource();
  if (text === null) return;
  const source = parseSource(text);
  if (source === null) return;
  if (typeof source !== 'object' || Array.isArray(source)) {
    die(`来源文件根节点必须是对象：${SOURCE}`);
    return;
  }

  const allKeys = Object.keys(source);
  const codeKeys = allKeys.filter((k) => KEY_RE.test(k));
  const ignoredKeys = allKeys.filter((k) => !KEY_RE.test(k));

  // 数字升序（不是字典序：E0806 必须排在 E1000 之前）
  codeKeys.sort((a, b) => Number(a.slice(1)) - Number(b.slice(1)));

  const codes = {};
  const skipped = [];
  for (const key of codeKeys) {
    const entry = source[key];
    const chinese = entry && typeof entry === 'object' ? entry.chinese : undefined;
    if (typeof chinese !== 'string' || chinese.trim() === '') {
      skipped.push(key);
      continue;
    }
    const out = { title: chinese };
    const explanation = entry[EXPLANATION_FIELD];
    if (typeof explanation === 'string' && explanation.trim() !== '') {
      out.explanation = explanation;
    }
    codes[key] = out;
  }

  const payload = JSON.stringify({ version: 1, codes }, null, 2) + '\n';
  try {
    writeFileSync(OUT, payload, 'utf8');
  } catch (e) {
    die(`写不进 ${OUT}：${e.code || e.message}`);
    return;
  }

  const withExplanation = Object.values(codes).filter((v) => v.explanation !== undefined).length;
  console.log(`✓ stitch: ${SOURCE}`);
  console.log(`  来源键 ${allKeys.length} / 合规码键 ${codeKeys.length}`);
  console.log(`  写入 ${Object.keys(codes).length} 条（其中有解释 ${withExplanation} 条）→ ${OUT}`);
  console.log(`  跳过（缺 title/chinese）${skipped.length} 条`);
  if (skipped.length > 0) console.log(`    跳过清单：${skipped.slice(0, 20).join(', ')}${skipped.length > 20 ? ' …' : ''}`);
  if (ignoredKeys.length > 0) {
    console.log(`  忽略非「E+4位数字」键 ${ignoredKeys.length} 个：${ignoredKeys.slice(0, 20).join(', ')}`);
  }
  console.log(`  产物 ${statSync(OUT).size} 字节`);
}

main();
