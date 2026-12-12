#!/usr/bin/env node
// catalog/validate.mjs — 零依赖词条表校验器（node >= 18）
// 用法: node catalog/validate.mjs
//
// 逐条校验 catalog/zh-CN.json：
//   1. JSON 可解析，结构 / version 正确
//   2. id 全局唯一（跨两个数组）
//   3. pattern 能被 new RegExp(pattern) 编译
//   4. pattern 整串锚定（^...$）
//   5. 无 lookahead / lookbehind / 反向引用（Rust regex crate 不支持）
//   6. zh 非空且含 CJK
//   7. zh 里每个 ${name} 都在 pattern 里有同名命名捕获组
//   8. pattern 里每个命名捕获组都在 zh 里被引用（不丢信息）
//   9. 反引号包裹的捕获组，在 zh 里仍以反引号包裹出现
//  10. zh 中不残留未替换的英文句子
//  11. pattern 不重复、不以 `.*` 开头、有足够的字面锚定内容（防误伤）
//
// 违规: 逐条打印 `文件:序号 id 原因`，process.exitCode = 1
// 通过: 打印 diagnostic / codeAction / 合计 条数

import { readFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = dirname(HERE);
const CATALOG = join(HERE, 'zh-CN.json');
const REL = relative(ROOT, CATALOG) || 'catalog/zh-CN.json';
const ARRAYS = ['diagnostic', 'codeAction'];
const CJK = /[\u3400-\u4dbf\u4e00-\u9fff]/;
const META = new Set(['.', '[', ']', '(', ')', '{', '}', '|', '*', '+', '?', '^', '$', '\\']);
const MIN_PATTERN_LEN = 9;
const MIN_LITERAL_RUN = 4;

const problems = [];
const fail = (where, id, reason) => problems.push({ where, id, reason });

/** 扫描 pattern 里的命名捕获组，并判定它是否被一对反引号包裹。 */
function scanGroups(pattern) {
  const groups = [];
  let inClass = false;
  for (let i = 0; i < pattern.length; i++) {
    const c = pattern[i];
    if (c === '\\') { i++; continue; }
    if (inClass) { if (c === ']') inClass = false; continue; }
    if (c === '[') { inClass = true; continue; }
    if (c !== '(') continue;
    const m = /^\(\?<([A-Za-z_][A-Za-z0-9_]*)>/.exec(pattern.slice(i));
    if (!m) continue;
    let depth = 0;
    let j = i;
    let cls = false;
    for (; j < pattern.length; j++) {
      const d = pattern[j];
      if (d === '\\') { j++; continue; }
      if (cls) { if (d === ']') cls = false; continue; }
      if (d === '[') { cls = true; continue; }
      if (d === '(') depth++;
      else if (d === ')') { depth--; if (depth === 0) break; }
    }
    groups.push({
      name: m[1],
      wrapped: pattern[i - 1] === '`' && pattern[j + 1] === '`',
    });
  }
  return groups;
}

/** 最长连续字面量长度，用于判断模式是否有足够的锚定内容（防误伤）。 */
function longestLiteralRun(pattern) {
  let run = 0;
  let best = 0;
  for (let i = 0; i < pattern.length; i++) {
    const c = pattern[i];
    if (c === '\\') { run++; i++; best = Math.max(best, run); continue; }
    if (META.has(c)) { run = 0; continue; }
    run++;
    best = Math.max(best, run);
  }
  return best;
}

function checkEntry(kind, idx, entry, seenIds, seenPatterns) {
  const where = `${REL}:${idx}`;
  if (!entry || typeof entry !== 'object' || Array.isArray(entry)) {
    fail(where, '(none)', `${kind} 第 ${idx} 项不是对象`);
    return;
  }
  const id = typeof entry.id === 'string' ? entry.id : '';
  const pattern = typeof entry.pattern === 'string' ? entry.pattern : '';
  const zh = typeof entry.zh === 'string' ? entry.zh : '';
  const label = id || '(no-id)';

  if (!id) fail(where, label, 'id 缺失或不是非空字符串');
  else if (!/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(id)) fail(where, label, 'id 必须是小写 kebab-case');
  else if (seenIds.has(id)) fail(where, label, `id 重复（已在 ${seenIds.get(id)} 出现）`);
  else seenIds.set(id, where);

  if (!pattern) { fail(where, label, 'pattern 缺失或不是非空字符串'); return; }
  if (!zh) fail(where, label, 'zh 缺失或不是非空字符串');

  if (seenPatterns.has(pattern)) fail(where, label, `pattern 重复（已在 ${seenPatterns.get(pattern)} 出现）`);
  else seenPatterns.set(pattern, where);

  if (!pattern.startsWith('^') || !pattern.endsWith('$')) fail(where, label, 'pattern 未整串锚定（必须以 ^ 开头、以 $ 结尾）');
  if (/^\^[.][*+]/.test(pattern)) fail(where, label, 'pattern 以 ^.* / ^.+ 开头，允许匹配任意消息');
  if (pattern.length < MIN_PATTERN_LEN) fail(where, label, `pattern 过短（< ${MIN_PATTERN_LEN} 字符），易误伤`);
  const run = longestLiteralRun(pattern);
  if (run < MIN_LITERAL_RUN) fail(where, label, `pattern 最长字面片段只有 ${run} 字符（< ${MIN_LITERAL_RUN}），锚定内容不足`);

  for (const [needle, why] of [['(?=', 'lookahead (?=...)'], ['(?!', 'lookahead (?!...)'],
    ['(?<=', 'lookbehind (?<=...)'], ['(?<!', 'lookbehind (?<!...)']]) {
    if (pattern.includes(needle)) fail(where, label, `pattern 含 ${why}，Rust regex crate 不支持`);
  }
  if (/\\[1-9]/.test(pattern)) fail(where, label, 'pattern 含反向引用 \\1..\\9，Rust regex crate 不支持');
  if (pattern.includes('\\k<')) fail(where, label, 'pattern 含命名反向引用 \\k<...>，Rust regex crate 不支持');

  try {
    new RegExp(pattern);
  } catch (e) {
    fail(where, label, `pattern 无法编译: ${e.message}`);
    return;
  }

  const groups = scanGroups(pattern);
  const names = new Set(groups.map((g) => g.name));

  if (!CJK.test(zh)) fail(where, label, 'zh 不含 CJK 字符');
  if ((zh.match(/`/g) || []).length % 2 !== 0) fail(where, label, 'zh 里的反引号数量为奇数（未配对）');

  const refs = [...zh.matchAll(/\$\{([A-Za-z_][A-Za-z0-9_]*)\}/g)].map((m) => m[1]);
  for (const r of refs) {
    if (!names.has(r)) fail(where, label, `zh 引用了 ${'${' + r + '}'}，但 pattern 里没有该命名捕获组`);
  }
  for (const g of groups) {
    if (!refs.includes(g.name)) fail(where, label, `pattern 的捕获组 ${'${' + g.name + '}'} 在 zh 中未被引用（会丢信息）`);
    if (g.wrapped && !zh.includes('`${' + g.name + '}`')) {
      fail(where, label, `捕获组 ${'${' + g.name + '}'} 在 pattern 中被反引号包裹，zh 里也必须写成 \`\${${g.name}}\`（代码片段不得翻译）`);
    }
  }

  const stripped = zh
    .replace(/\$\{[A-Za-z_][A-Za-z0-9_]*\}/g, ' ')
    .replace(/`[^`]*`/g, ' ');
  const english = /[A-Za-z][A-Za-z']+\s+[A-Za-z][A-Za-z']+/.exec(stripped);
  if (english) fail(where, label, `zh 中残留未翻译的英文片段 "${english[0]}"`);
}

function main() {
  let raw;
  try {
    raw = readFileSync(CATALOG, 'utf8');
  } catch (e) {
    console.error(`✗ 读不到 ${REL}: ${e.message}`);
    process.exitCode = 1;
    return;
  }

  let data;
  try {
    data = JSON.parse(raw);
  } catch (e) {
    console.error(`✗ ${REL} 不是合法 JSON: ${e.message}`);
    process.exitCode = 1;
    return;
  }

  if (!data || typeof data !== 'object' || Array.isArray(data)) {
    console.error(`✗ ${REL} 根节点必须是对象`);
    process.exitCode = 1;
    return;
  }
  if (data.version !== 1) fail(`${REL}:0`, '(root)', `version 必须为 1，实际为 ${JSON.stringify(data.version)}`);

  const seenIds = new Map();
  const seenPatterns = new Map();
  const counts = {};
  for (const kind of ARRAYS) {
    const arr = data[kind];
    if (!Array.isArray(arr)) { fail(`${REL}:0`, '(root)', `缺少数组字段 ${kind}`); counts[kind] = 0; continue; }
    if (arr.length === 0) fail(`${REL}:0`, '(root)', `数组 ${kind} 为空`);
    counts[kind] = arr.length;
    arr.forEach((entry, i) => checkEntry(kind, i + 1, entry, seenIds, seenPatterns));
  }

  const total = Object.values(counts).reduce((a, b) => a + b, 0);
  if (problems.length > 0) {
    console.error(`✗ ${REL} 校验失败，共 ${problems.length} 条违规：`);
    for (const p of problems) console.error(`  ${p.where} ${p.id} ${p.reason}`);
    process.exitCode = 1;
    return;
  }

  console.log(`✓ ${REL} 校验通过`);
  for (const kind of ARRAYS) console.log(`  ${kind}: ${counts[kind]} 条`);
  console.log(`  合计: ${total} 条`);
}

main();
