#!/usr/bin/env node
// catalog/validate-errors.mjs — 零依赖校验器：catalog/error-codes-zh.json（node >= 18）
// 用法: node catalog/validate-errors.mjs
//
// 按 ARCHITECTURE.md §8.1 逐条校验：
//   1. 文件可读、JSON 可解析
//   2. 根结构 { version: 1, codes: object }
//   3. 键为大写 `E` + 4 位数字
//   4. 条目为对象，title 非空字符串且含 CJK
//   5. explanation 若出现必须是非空字符串（§8.1：可选字段）
//   6. 无重复键（对原始文本做字符串感知扫描，JSON.parse 会把重复键吃掉）
//   7. 条数 >= 500
//
// 违规: 逐条打印 `文件 位置 原因`，process.exitCode = 1
// 通过: 打印 条数 / 有解释的条数 / 无 title 跳过数

import { readFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const TARGET = join(HERE, 'error-codes-zh.json');
const REL = relative(process.cwd(), TARGET).replace(/\\/g, '/');
const MIN_CODES = 500;
const CJK = /[\u3400-\u4dbf\u4e00-\u9fff]/;
const KEY_RE = /^E\d{4}$/;

// 来源路径只用于统计「无 title 跳过数」：跳过项按定义不在产物里，只能回来源数。
const SOURCE =
  process.env.RA_ZH_LINGO_CATALOG ||
  '/home/Neko/.vscode/extensions/rust-analyzer-lingo.rust-analyzer-lingo-0.3.1-linux-x64/out/dist/catalog.json';

// 字符串感知的键扫描：返回 [{ key, depth }]，depth 为该键所属容器的嵌套层数
// 根对象=1，codes 对象=2 => 码键的 depth 为 2。字符串 token 后面紧跟 ':' 即为键。
function scanKeys(text) {
  const keys = [];
  const n = text.length;
  let depth = 0;
  let i = 0;
  while (i < n) {
    const ch = text[i];
    if (ch === '"') {
      let j = i + 1;
      let raw = '';
      while (j < n) {
        if (text[j] === '\\') {
          raw += text[j] + (text[j + 1] ?? '');
          j += 2;
          continue;
        }
        if (text[j] === '"') break;
        raw += text[j];
        j += 1;
      }
      let k = j + 1;
      while (k < n && /\s/.test(text[k])) k += 1;
      if (text[k] === ':') keys.push({ key: JSON.parse('"' + raw + '"'), depth });
      i = j + 1;
      continue;
    }
    if (ch === '{' || ch === '[') depth += 1;
    else if (ch === '}' || ch === ']') depth -= 1;
    i += 1;
  }
  return keys;
}

function countSkippedInSource() {
  try {
    const src = JSON.parse(readFileSync(SOURCE, 'utf8'));
    if (!src || typeof src !== 'object') return null;
    return Object.keys(src).filter((k) => {
      if (!KEY_RE.test(k)) return false;
      const e = src[k];
      const chinese = e && typeof e === 'object' ? e.chinese : undefined;
      return typeof chinese !== 'string' || chinese.trim() === '';
    }).length;
  } catch {
    return null;
  }
}

function main() {
  let text;
  try {
    text = readFileSync(TARGET, 'utf8');
  } catch (e) {
    console.error(`✗ 读不到 ${REL}: ${e.code || e.message}`);
    console.error('  先运行: node catalog/stitch.mjs');
    process.exitCode = 1;
    return;
  }

  let doc;
  try {
    doc = JSON.parse(text);
  } catch (e) {
    console.error(`✗ ${REL} 不是合法 JSON: ${e.message}`);
    process.exitCode = 1;
    return;
  }

  const problems = [];
  const bad = (where, reason) => problems.push(`${where} ${reason}`);

  if (!doc || typeof doc !== 'object' || Array.isArray(doc)) {
    bad('根节点', '必须是对象');
  } else {
    if (doc.version !== 1) bad('version', `必须是 1，实际 ${JSON.stringify(doc.version)}`);
    const codes = doc.codes;
    if (!codes || typeof codes !== 'object' || Array.isArray(codes)) {
      bad('codes', '必须是对象');
    } else {
      // 重复键：原始文本 vs 解析结果
      const scanned = scanKeys(text)
        .filter((k) => k.depth === 2 && KEY_RE.test(k.key))
        .map((k) => k.key);
      const seen = new Set();
      const dups = new Set();
      for (const k of scanned) {
        if (seen.has(k)) dups.add(k);
        seen.add(k);
      }
      for (const k of [...dups].sort()) bad(k, `重复键（原始文本中出现 ${scanned.filter((x) => x === k).length} 次）`);

      // 键序（生成物应为数字升序；顺序错不影响可读性，但会破坏 stitch 的幂等承诺）
      const keys = Object.keys(codes);
      for (let i = 1; i < keys.length; i += 1) {
        if (Number(keys[i - 1].slice(1)) > Number(keys[i].slice(1))) {
          bad(`${keys[i - 1]} > ${keys[i]}`, '键未按数字升序排列');
          break;
        }
      }

      for (const key of keys) {
        if (!KEY_RE.test(key)) {
          bad(key, '键必须是 `E` + 4 位数字');
          continue;
        }
        const entry = codes[key];
        if (!entry || typeof entry !== 'object' || Array.isArray(entry)) {
          bad(key, '条目必须是对象');
          continue;
        }
        const title = entry.title;
        if (typeof title !== 'string' || title.trim() === '') {
          bad(key, 'title 缺失或为空');
        } else if (!CJK.test(title)) {
          bad(key, `title 不含 CJK 字符: ${JSON.stringify(title.slice(0, 40))}`);
        }
        if ('explanation' in entry) {
          const exp = entry.explanation;
          if (typeof exp !== 'string' || exp.trim() === '') bad(key, 'explanation 存在时必须是非空字符串');
        }
      }

      if (keys.length < MIN_CODES) bad('条数', `${keys.length} < ${MIN_CODES}`);
    }
  }

  if (problems.length > 0) {
    console.error(`✗ ${REL} 校验失败，共 ${problems.length} 条违规：`);
    for (const p of problems) console.error(`  ${p}`);
    process.exitCode = 1;
    return;
  }

  const codes = doc.codes;
  const total = Object.keys(codes).length;
  const withExplanation = Object.values(codes).filter((v) => v.explanation !== undefined).length;
  const skipped = countSkippedInSource();
  console.log(`✓ ${REL} 通过`);
  console.log(`  条数 / 有解释的条数 / 无 title 跳过数: ${total} / ${withExplanation} / ${skipped === null ? '（来源不可读，未统计）' : skipped}`);
}

main();
