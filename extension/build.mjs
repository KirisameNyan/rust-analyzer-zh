#!/usr/bin/env node
// 编译（esbuild 单文件）与打包（复制上游产物 + vsce）流水线。
// 用法：node build.mjs            -> 只编译到 dist/extension.js
//       node build.mjs package    -> 编译 + 复制回退分支 + vsce package --target linux-x64
import { spawnSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const root = dirname(fileURLToPath(import.meta.url));
const mode = process.argv.includes('package') ? 'package' : 'compile';

// 上游并行产物（子代理 A / C 提供）。缺失不是错误，只警告。
const UPSTREAM = [
  {
    label: '中文代理二进制 ra-zh-proxy',
    from: resolve(root, '..', 'proxy', 'target', 'release', 'ra-zh-proxy'),
    to: join(root, 'bin', 'ra-zh-proxy'),
    rel: 'bin/ra-zh-proxy',
    executable: true,
  },
  {
    label: '中文词典 zh-CN.json',
    from: resolve(root, '..', 'catalog', 'zh-CN.json'),
    to: join(root, 'catalog', 'zh-CN.json'),
    rel: 'catalog/zh-CN.json',
    executable: false,
  },
  {
    label: '错误码中文说明表 error-codes-zh.json',
    from: resolve(root, '..', 'catalog', 'error-codes-zh.json'),
    to: join(root, 'catalog', 'error-codes-zh.json'),
    rel: 'catalog/error-codes-zh.json',
    executable: false,
  },
];

function stage(asset) {
  if (!existsSync(asset.from)) {
    console.warn(
      `[警告] 未找到 ${asset.label}（${asset.from}）。\n` +
        `       已跳过 ${asset.rel}，打包继续进行 —— 该产物由并行开发的另一子任务提供，` +
        `本轮 VSIX 少了这一份，相关功能按降级方式继续工作（稍后重跑打包即可补上）。`,
    );
    return false;
  }
  mkdirSync(dirname(asset.to), { recursive: true });
  copyFileSync(asset.from, asset.to);
  if (asset.executable) chmodSync(asset.to, 0o755);
  console.log(`[ok] ${asset.label} -> ${asset.rel}`);
  return true;
}

await build({
  entryPoints: [join(root, 'src', 'extension.ts')],
  outfile: join(root, 'dist', 'extension.js'),
  bundle: true,
  platform: 'node',
  format: 'cjs',
  target: 'node18',
  external: ['vscode'],
  sourcemap: false,
  minify: false,
  legalComments: 'none',
  logLevel: 'info',
});
console.log('[ok] 编译完成 -> dist/extension.js');

if (mode === 'package') {
  const staged = UPSTREAM.map(stage);
  const missing = UPSTREAM.filter((_, i) => !staged[i]).map((a) => a.rel);
  console.log(
    missing.length === 0
      ? '[ok] 上游产物齐备：bin/ra-zh-proxy + catalog/zh-CN.json + catalog/error-codes-zh.json 都会进 VSIX。'
      : `[警告] 本次 VSIX 缺少：${missing.join('、')}（降级打包，不中断）。`,
  );

  const vsce = spawnSync(
    'npx',
    ['--yes', '@vscode/vsce', 'package', '--target', 'linux-x64', '--allow-missing-repository'],
    { cwd: root, stdio: 'inherit' },
  );
  if (vsce.error) throw vsce.error;
  process.exit(vsce.status ?? 1);
}
