#!/usr/bin/env node
// catalog/coverage.mjs — 以 rust-analyzer 官方语料为基准计算词条覆盖率（零依赖）
// 用法: node catalog/coverage.mjs [语料目录]
//
// 基准语料 = crates/ide-diagnostics/**/*.rs 里 `//^^^ error: <message>` 注释的文案。
// 每条注释是 RA 真实会发出的诊断，因此覆盖率是实测值而不是抽样估计。
//
// 输出: 总数 / 去重 / 命中数(去重+按次) / 覆盖率(去重+按次) / 未命中 Top 20
// 同时断言「误伤护栏」：7 条普通文案经过全部规则后必须逐字不变。
//
// 退出码: 0 = 覆盖率达标(去重与按次均 >= THRESHOLD)且护栏通过；1 = 否则

import { readFileSync, readdirSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = dirname(HERE);
const CATALOG = join(HERE, 'zh-CN.json');
const DEFAULT_CORPUS = join(ROOT, '.scratch', 'ra-src', 'crates', 'ide-diagnostics');
const CORPUS = process.argv[2] || process.env.RA_ZH_CORPUS || DEFAULT_CORPUS;
const THRESHOLD = 0.7;

// 误伤护栏：这些字符串不是诊断文案，任何规则都不许改写它们。
const GUARDS = [
  'Aborted',
  'error',
  'request cancelled',
  'still loading workspace',
  'Failed to load workspace',
  'cancelled',
  'let x = some_user_code(1, 2);',
];

/** 递归收集 *.rs 文件 */
function collectRs(dir, out = []) {
  let entries;
  try {
    entries = readdirSync(dir);
  } catch (e) {
    console.error(`✗ 读不到语料目录 ${dir}: ${e.message}`);
    return out;
  }
  for (const name of entries) {
    const p = join(dir, name);
    let st;
    try {
      st = statSync(p);
    } catch {
      continue;
    }
    if (st.isDirectory()) collectRs(p, out);
    else if (name.endsWith('.rs')) out.push(p);
  }
  return out;
}

/** 从语料里抽出所有 `//^^^ error: msg` 的消息原文（出现顺序保留） */
function extractMessages(files) {
  const msgs = [];
  for (const file of files) {
    const text = readFileSync(file, 'utf8');
    for (const line of text.split(/\r?\n/)) {
      const m = /\/\/[ \^]*error: ?(.*)$/.exec(line);
      if (m) msgs.push(m[1]);
    }
  }
  return msgs;
}

/** 编译词条，并镜像代理的运行时语义：m[0] 必须覆盖整串，否则视为不命中。 */
function compile(catalog, kind = 'diagnostic') {
  const arr = Array.isArray(catalog?.[kind]) ? catalog[kind] : [];
  return arr.map((e) => ({ id: e.id, zh: e.zh, re: new RegExp(e.pattern) }));
}

/** 返回首个命中规则的改写结果；未命中返回 null。 */
function applyRules(rules, message) {
  for (const rule of rules) {
    const m = rule.re.exec(message);
    if (!m || m[0].length !== message.length) continue;
    const groups = m.groups || {};
    return rule.zh.replace(/\$\{([A-Za-z_][A-Za-z0-9_]*)\}/g, (_, name) => groups[name] ?? '');
  }
  return null;
}

function main() {
  let catalog;
  try {
    catalog = JSON.parse(readFileSync(CATALOG, 'utf8'));
  } catch (e) {
    console.error(`✗ 读不到或解析不了 catalog/zh-CN.json: ${e.message}`);
    process.exitCode = 1;
    return;
  }
  const rules = compile(catalog);
  // 护栏对「全部规则」生效：diagnostic 与 codeAction 两个数组都要扫。
  const allRules = [...rules, ...compile(catalog, 'codeAction')];

  const files = collectRs(CORPUS);
  const msgs = extractMessages(files);
  if (msgs.length === 0) {
    console.error(`✗ 语料 ${relative(ROOT, CORPUS) || CORPUS} 里没有抽到任何 error 注释`);
    process.exitCode = 1;
    return;
  }

  const freq = new Map();
  for (const msg of msgs) freq.set(msg, (freq.get(msg) || 0) + 1);

  let hitUnique = 0;
  let hitWeighted = 0;
  const misses = [];
  for (const [msg, n] of freq) {
    if (applyRules(rules, msg) === null) misses.push([msg, n]);
    else {
      hitUnique++;
      hitWeighted += n;
    }
  }
  misses.sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));

  const unique = freq.size;
  const total = msgs.length;
  const pct = (a, b) => (b === 0 ? 0 : (a / b) * 100);

  console.log(`语料: ${relative(ROOT, CORPUS) || CORPUS} (${files.length} 个 .rs 文件)`);
  console.log(`总数: ${total} 条诊断注释 / 去重 ${unique} 条`);
  console.log(`命中: ${hitUnique}/${unique} 去重 (${pct(hitUnique, unique).toFixed(1)}%)，` +
    `${hitWeighted}/${total} 按次 (${pct(hitWeighted, total).toFixed(1)}%)`);
  console.log(`覆盖率: 去重 ${pct(hitUnique, unique).toFixed(1)}% / 按次 ${pct(hitWeighted, total).toFixed(1)}%` +
    ` (阈值 ${(THRESHOLD * 100).toFixed(0)}%)`);
  console.log(`未命中: ${misses.length} 条，共出现 ${total - hitWeighted} 次`);
  console.log('未命中 Top 20:');
  for (const [msg, n] of misses.slice(0, 20)) console.log(`  x${n}  ${msg}`);

  let ok = true;
  const guardFailures = [];
  for (const g of GUARDS) {
    const out = applyRules(allRules, g);
    if (out !== null && out !== g) guardFailures.push(`${JSON.stringify(g)} -> ${JSON.stringify(out)}`);
  }
  if (guardFailures.length > 0) {
    ok = false;
    console.log('✗ 误伤护栏失败（以下字符串被改写）：');
    for (const f of guardFailures) console.log(`  ${f}`);
  } else {
    console.log(`✓ 误伤护栏 ${GUARDS.length}/${GUARDS.length} 条逐字未变`);
  }

  if (hitUnique / unique < THRESHOLD || hitWeighted / total < THRESHOLD) {
    ok = false;
    console.log(`✗ 覆盖率低于 ${(THRESHOLD * 100).toFixed(0)}%`);
  }
  if (!ok) process.exitCode = 1;
}

main();
