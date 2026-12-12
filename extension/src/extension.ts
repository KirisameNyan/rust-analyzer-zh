import * as fs from 'node:fs';
import * as path from 'node:path';
import * as vscode from 'vscode';

const OFFICIAL_EXT_ID = 'rust-lang.rust-analyzer';
const PROXY_REL = 'bin/ra-zh-proxy';
const CATALOG_REL = 'catalog/zh-CN.json';
const ERRCODES_REL = 'catalog/error-codes-zh.json';
const BACKUP_KEY = 'rustAnalyzerZh.backup';
const ERROR_NOTES_KEY = 'rustAnalyzerZh.errorNotes';

const K_SERVER_PATH = 'rust-analyzer.server.path';
const K_EXTRA_ENV = 'rust-analyzer.server.extraEnv';
const ENV_SERVER = 'RA_ZH_SERVER';
const ENV_CATALOG = 'RA_ZH_CATALOG';
const ENV_UNKNOWN = 'RA_ZH_UNKNOWN_LOG';
const ENV_ERRCODES = 'RA_ZH_ERRCODES';
const ENV_ERRCODE_NOTES = 'RA_ZH_ERRCODE_NOTES';

const CMD = {
  enable: 'rustAnalyzerZh.enable',
  restore: 'rustAnalyzerZh.restore',
  showUnknown: 'rustAnalyzerZh.showUnknown',
  openCatalog: 'rustAnalyzerZh.openCatalog',
  toggleErrorNotes: 'rustAnalyzerZh.toggleErrorNotes',
  menu: 'rustAnalyzerZh.showMenu',
} as const;

/** 单个设置键在 **workspace 作用域**的原始状态，用于精确还原。 */
interface ScopeSnapshot {
  existed: boolean;
  value: unknown;
}

interface Backup {
  serverPath: ScopeSnapshot;
  extraEnv: ScopeSnapshot;
  /** 启用时写入的代理绝对路径（升级扩展后会变，再次 enable 时刷新）。 */
  proxyPath: string;
  realServer: string;
  unknownLog: string;
  officialVersion: string | undefined;
  createdAt: string;
}

type Env = Record<string, string>;

function statusBarText(enabled: boolean): string {
  return enabled ? '$(check) Rust 中文' : 'Rust 中文';
}

function proxyPath(context: vscode.ExtensionContext): string {
  return context.asAbsolutePath(PROXY_REL);
}

function bundledCatalogPath(context: vscode.ExtensionContext): string {
  return context.asAbsolutePath(CATALOG_REL);
}

function catalogPath(context: vscode.ExtensionContext): string {
  const custom = vscode.workspace.getConfiguration('rustAnalyzerZh').get<string>('catalogPath', '').trim();
  return custom.length > 0 ? custom : bundledCatalogPath(context);
}

function bundledErrCodesPath(context: vscode.ExtensionContext): string {
  return context.asAbsolutePath(ERRCODES_REL);
}

/** 错误码中文说明开关（默认开启），存 globalState；关闭时注入 RA_ZH_ERRCODE_NOTES=0。 */
function errorNotesEnabled(context: vscode.ExtensionContext): boolean {
  return context.globalState.get<boolean>(ERROR_NOTES_KEY, true);
}

/** 按开关状态设置/移除 RA_ZH_ERRCODE_NOTES（默认开启表示「不设置该变量」）。 */
function applyErrorNotes(env: Env, notesOn: boolean): void {
  if (notesOn) delete env[ENV_ERRCODE_NOTES];
  else env[ENV_ERRCODE_NOTES] = '0';
}

function unknownLogPath(context: vscode.ExtensionContext): string {
  const dir = context.globalStorageUri.fsPath;
  try {
    fs.mkdirSync(dir, { recursive: true });
  } catch {
    // 目录创建失败时退化为扩展目录，仍有可写路径可用
    return path.join(context.extensionPath, 'unknown.jsonl');
  }
  return path.join(dir, 'unknown.jsonl');
}

function isFile(candidate: string): boolean {
  try {
    return fs.statSync(candidate).isFile();
  } catch {
    return false;
  }
}

function samePath(a: string, b: string): boolean {
  return path.resolve(a) === path.resolve(b);
}

function readScope(key: string): ScopeSnapshot {
  const info = vscode.workspace.getConfiguration('rust-analyzer').inspect<unknown>(key);
  return { existed: info?.workspaceValue !== undefined, value: info?.workspaceValue };
}

/** 当前生效的 extraEnv（按 global -> workspace -> folder 叠加），用于保留用户已有的其它变量。 */
function effectiveExtraEnv(): Env {
  const info = vscode.workspace.getConfiguration('rust-analyzer').inspect<Env>(K_EXTRA_ENV);
  const merged: Env = {};
  for (const layer of [info?.globalValue, info?.workspaceValue, info?.workspaceFolderValue]) {
    if (layer && typeof layer === 'object' && !Array.isArray(layer)) Object.assign(merged, layer);
  }
  return merged;
}

function readBackup(context: vscode.ExtensionContext): Backup | undefined {
  return context.globalState.get<Backup>(BACKUP_KEY);
}

/** 按契约顺序定位真实 rust-analyzer：扩展设置 -> 现有 server.path（若非自己）-> 官方扩展自带二进制。 */
function resolveRealServer(proxy: string): string {
  const override = vscode.workspace.getConfiguration('rustAnalyzerZh').get<string>('serverPath', '').trim();
  if (override.length > 0) {
    if (!isFile(override)) {
      throw new Error(`设置 rust-analyzerZh.serverPath 指向的文件不存在：${override}`);
    }
    return override;
  }

  const existing = vscode.workspace.getConfiguration('rust-analyzer').get<string>(K_SERVER_PATH, '').trim();
  if (existing.length > 0 && !samePath(existing, proxy) && isFile(existing)) {
    return existing;
  }

  const official = vscode.extensions.getExtension(OFFICIAL_EXT_ID);
  if (official) {
    const candidate = path.join(official.extensionPath, 'server', 'rust-analyzer');
    if (isFile(candidate)) return candidate;
  }

  throw new Error(
    '无法定位真实的 rust-analyzer 可执行文件。\n' +
      '请任选其一：\n' +
      `1. 安装官方扩展 rust-lang.rust-analyzer（应存在 <扩展目录>/server/rust-analyzer）；\n` +
      '2. 在设置里显式填写 rustAnalyzerZh.serverPath（真实 rust-analyzer 的绝对路径）。',
  );
}

function officialVersion(): string | undefined {
  const pkg = vscode.extensions.getExtension(OFFICIAL_EXT_ID)?.packageJSON as { version?: string } | undefined;
  return pkg?.version;
}

function proxyIsInstalled(proxy: string): boolean {
  const info = vscode.workspace.getConfiguration('rust-analyzer').inspect<unknown>(K_SERVER_PATH);
  const effective = info?.workspaceValue ?? info?.workspaceFolderValue ?? info?.globalValue;
  return typeof effective === 'string' && samePath(effective, proxy);
}

async function enable(context: vscode.ExtensionContext): Promise<void> {
  const proxy = proxyPath(context);
  if (!isFile(proxy)) {
    const choice = await vscode.window.showErrorMessage(
      `找不到中文代理程序：${proxy}\n` +
        '本扩展的 VSIX 里应包含 bin/ra-zh-proxy。请重新安装完整 VSIX；' +
        '若你从源码调试，请先构建 proxy/ 再运行 npm run package。',
      '打开扩展目录',
    );
    if (choice === '打开扩展目录') {
      await vscode.commands.executeCommand('revealFileInOS', vscode.Uri.file(context.extensionPath));
    }
    return;
  }

  try {
    fs.chmodSync(proxy, 0o755);
  } catch {
    // 只读安装目录时忽略：文件通常已带执行位
  }

  let realServer: string;
  try {
    realServer = resolveRealServer(proxy);
  } catch (error) {
    await vscode.window.showErrorMessage(`启用失败：${(error as Error).message}`);
    return;
  }

  const unknownLog = unknownLogPath(context);
  const catalog = catalogPath(context);
  if (!isFile(catalog)) {
    console.warn(`[rust-analyzer-zh] 词典文件不存在，代理将原样透传：${catalog}`);
  }
  const errCodes = bundledErrCodesPath(context);
  if (!isFile(errCodes)) {
    console.warn(`[rust-analyzer-zh] 错误码中文说明表不存在，代理将跳过说明注入：${errCodes}`);
  }

  // 已经启用过：保留最初的备份，只把代理路径刷新到当前安装位置（扩展升级后目录会变）。
  let backup = readBackup(context);
  if (!backup) {
    backup = {
      serverPath: readScope(K_SERVER_PATH),
      extraEnv: readScope(K_EXTRA_ENV),
      proxyPath: proxy,
      realServer,
      unknownLog,
      officialVersion: officialVersion(),
      createdAt: new Date().toISOString(),
    };
  } else {
    backup = { ...backup, proxyPath: proxy, realServer, unknownLog };
  }

  const ra = vscode.workspace.getConfiguration('rust-analyzer');
  const extraEnv: Env = {
    ...effectiveExtraEnv(),
    [ENV_SERVER]: realServer,
    [ENV_CATALOG]: catalog,
    [ENV_ERRCODES]: errCodes,
    [ENV_UNKNOWN]: unknownLog,
  };
  applyErrorNotes(extraEnv, errorNotesEnabled(context));

  // 先写 extraEnv 再写 path：避免出现 path 已指向代理但环境变量还没就绪的瞬间。
  await ra.update(K_EXTRA_ENV, extraEnv, vscode.ConfigurationTarget.Workspace);
  await ra.update(K_SERVER_PATH, proxy, vscode.ConfigurationTarget.Workspace);
  await context.globalState.update(BACKUP_KEY, backup);
  refreshStatusBar(context);

  const written = vscode.workspace.getConfiguration('rust-analyzer').inspect<unknown>(K_SERVER_PATH)?.workspaceValue;
  if (typeof written !== 'string' || !samePath(written, proxy)) {
    await vscode.window.showWarningMessage(
      '已写入设置，但 workspace 作用域里没读到代理路径。多根工作区里若「文件夹级」也设了 ' +
        'rust-analyzer.server.path，它会覆盖本次写入——请检查该文件夹的 .vscode/settings.json。',
    );
  }

  const restart = await vscode.window.showInformationMessage(
    `已启用中文诊断：诊断与 assist 将经 ra-zh-proxy 改写。\n真实 server：${realServer}`,
    '重启 rust-analyzer',
  );
  if (restart === '重启 rust-analyzer') {
    try {
      await vscode.commands.executeCommand('rust-analyzer.restartServer');
    } catch {
      await vscode.window.showWarningMessage('未能调用 rust-analyzer.restartServer，请手动重启窗口或执行该命令。');
    }
  }
}

async function restore(context: vscode.ExtensionContext): Promise<void> {
  const backup = readBackup(context);
  if (!backup) {
    await vscode.window.showInformationMessage('没有找到备份，当前不处于「已启用」状态，无需还原。');
    return;
  }

  const ra = vscode.workspace.getConfiguration('rust-analyzer');
  // existed=false 时传 undefined 即删除该键，精确回到「原本没有这个设置」的状态。
  await ra.update(K_EXTRA_ENV, backup.extraEnv.existed ? backup.extraEnv.value : undefined, vscode.ConfigurationTarget.Workspace);
  await ra.update(K_SERVER_PATH, backup.serverPath.existed ? backup.serverPath.value : undefined, vscode.ConfigurationTarget.Workspace);
  await context.globalState.update(BACKUP_KEY, undefined);
  // 注入的 RA_ZH_ERRCODES / RA_ZH_ERRCODE_NOTES 随 extraEnv 一起被还原；开关状态一并复位为默认（开启）。
  await context.globalState.update(ERROR_NOTES_KEY, undefined);
  refreshStatusBar(context);

  await vscode.window.showInformationMessage(
    '已还原 rust-analyzer.server.path 与 rust-analyzer.server.extraEnv（workspace 作用域，原本不存在的键已删除），' +
      '并已清除注入的 RA_ZH_ERRCODES / RA_ZH_ERRCODE_NOTES 与错误码说明开关状态。',
  );
}

async function toggleErrorNotes(context: vscode.ExtensionContext): Promise<void> {
  const next = !errorNotesEnabled(context);
  await context.globalState.update(ERROR_NOTES_KEY, next);

  const enabled = proxyIsInstalled(proxyPath(context));
  if (enabled) {
    const extraEnv: Env = { ...effectiveExtraEnv() };
    applyErrorNotes(extraEnv, next);
    await vscode.workspace.getConfiguration('rust-analyzer').update(K_EXTRA_ENV, extraEnv, vscode.ConfigurationTarget.Workspace);
  }
  refreshStatusBar(context);

  const restart = await vscode.window.showInformationMessage(
    `错误码中文说明已${next ? '开启' : '关闭'}（RA_ZH_ERRCODE_NOTES ${next ? '不再设置，即默认开启' : '= 0'}）。` +
      (enabled ? '需要重启 rust-analyzer 才会生效。' : '请先「启用中文诊断」，注入项才会写进 workspace 设置。'),
    '重启 rust-analyzer',
  );
  if (restart === '重启 rust-analyzer') {
    try {
      await vscode.commands.executeCommand('rust-analyzer.restartServer');
    } catch {
      await vscode.window.showWarningMessage('未能调用 rust-analyzer.restartServer，请手动重启窗口或执行该命令。');
    }
  }
}

async function showUnknown(context: vscode.ExtensionContext): Promise<void> {
  const log = readBackup(context)?.unknownLog ?? unknownLogPath(context);
  if (!isFile(log)) {
    await vscode.window.showInformationMessage(
      `还没有未命中的记录：${log}\n只有出现词典未覆盖的诊断 / 通知时才会写入该文件。`,
    );
    return;
  }
  await vscode.window.showTextDocument(vscode.Uri.file(log), { preview: false });
}

async function openCatalog(context: vscode.ExtensionContext): Promise<void> {
  const file = catalogPath(context);
  if (!isFile(file)) {
    const choice = await vscode.window.showErrorMessage(
      `找不到中文词典：${file}\n词典由 catalog/ 子任务提供；若你手动放置，可用设置 rustAnalyzerZh.catalogPath 指定路径。`,
      '打开扩展目录',
    );
    if (choice === '打开扩展目录') {
      await vscode.commands.executeCommand('revealFileInOS', vscode.Uri.file(context.extensionPath));
    }
    return;
  }
  await vscode.window.showTextDocument(vscode.Uri.file(file), { preview: true });
}

let statusItem: vscode.StatusBarItem | undefined;

function refreshStatusBar(context: vscode.ExtensionContext): void {
  if (!statusItem) return;
  const proxy = proxyPath(context);
  const enabled = proxyIsInstalled(proxy);
  const backup = readBackup(context);
  statusItem.text = statusBarText(enabled);
  statusItem.tooltip = new vscode.MarkdownString(
    enabled
      ? `**Rust 中文诊断：已启用**\n\n代理：\`${proxy}\`\n\n真实 server：\`${backup?.realServer ?? '未知'}\`\n\n` +
          `错误码说明：${errorNotesEnabled(context) ? '已开启' : '已关闭'}\n\n点击打开菜单`
      : '**Rust 中文诊断：未启用**\n\n点击打开菜单',
  );
  statusItem.command = CMD.menu;
  statusItem.show();
}

async function showMenu(context: vscode.ExtensionContext): Promise<void> {
  const enabled = proxyIsInstalled(proxyPath(context));
  const notesOn = errorNotesEnabled(context);
  const picked = await vscode.window.showQuickPick(
    [
      { label: enabled ? '$(circle-slash) 还原为官方设置' : '$(check) 启用中文诊断', action: enabled ? CMD.restore : CMD.enable },
      {
        label: `$(note) 错误码中文说明：${notesOn ? '已开启（点击关闭）' : '已关闭（点击开启）'}`,
        action: CMD.toggleErrorNotes,
      },
      { label: '$(output) 查看未命中的消息日志', action: CMD.showUnknown },
      { label: '$(book) 打开中文词典', action: CMD.openCatalog },
    ],
    { title: 'Rust 中文' },
  );
  if (picked) await vscode.commands.executeCommand(picked.action);
}

export function activate(context: vscode.ExtensionContext): void {
  statusItem = vscode.window.createStatusBarItem('rust-analyzer-zh', vscode.StatusBarAlignment.Left, 10);
  context.subscriptions.push(statusItem);

  context.subscriptions.push(
    vscode.commands.registerCommand(CMD.enable, () => enable(context)),
    vscode.commands.registerCommand(CMD.restore, () => restore(context)),
    vscode.commands.registerCommand(CMD.showUnknown, () => showUnknown(context)),
    vscode.commands.registerCommand(CMD.openCatalog, () => openCatalog(context)),
    vscode.commands.registerCommand(CMD.toggleErrorNotes, () => toggleErrorNotes(context)),
    vscode.commands.registerCommand(CMD.menu, () => showMenu(context)),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration('rust-analyzer.server') || event.affectsConfiguration('rustAnalyzerZh')) {
        refreshStatusBar(context);
      }
    }),
  );

  refreshStatusBar(context);
}

export function deactivate(): void {
  statusItem?.dispose();
  statusItem = undefined;
}
