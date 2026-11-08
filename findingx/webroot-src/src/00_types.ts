/* Finding XS WebUI - 共享类型（由 build/webui.py 编译进 ui.js）
 *
 * 所有源文件都是全局脚本（无 import/export），依赖顺序由文件名前缀保证：
 *   00_types.ts 10_i18n.ts 20_core.ts 30_bridge.ts 40_schema.ts 50_pages.ts 90_main.ts
 */

interface FxSettings {
  theme: string;
  contrast: string;
  motion: string;
  [key: string]: any;
}

interface FxSchemaItem {
  key: string;
  type?: string;
  label?: string;
  desc?: string;
  source?: string;
  min?: number;
  max?: number;
  step?: number;
  unit?: string;
  options?: Array<{ label: string; value: string }>;
  placeholder?: string;
}

interface FxSchemaGroup {
  title: string;
  advanced?: boolean;
  items: FxSchemaItem[];
}

interface FxConfLine {
  key: string | null;
  raw: string;
  eqPad?: string;
  valPad?: string;
  value?: string;
}

interface FxConfForm {
  el: HTMLElement;
  dirtyKeys: Set<string>;
  paramDirty: Set<string>;
  readonly dirtyCount: number;
  readonly paramCount: number;
  readonly totalDirty: number;
  serialize(): string;
  value(key: string): string | undefined;
  paramValue(key: string): number | undefined;
  paramChanges(): Array<[string, number]>;
  markClean(): void;
}

interface FxState {
  engaged?: boolean;
  tid?: number;
  busy?: number;
  temp?: number;
  overTemp?: boolean;
  ceilingLow?: boolean;
  frames?: number;
  events?: number;
  engages?: number;
  releases?: number;
  dev?: boolean;
  kernel?: string;
  kernelProfile?: string;
  fasLevel?: number;
  fasFt?: number;
  fasTarget?: number;
  exited?: boolean;
}

interface FxStatus {
  ok: boolean;
  running: boolean;
  version: string;
  versionCode: string;
  state: FxState;
  ko: { ifas_enable: string; enable_gpu_policy: string; dev: string };
  kernel: string;
  kernelProfile: string;
  env: { module: boolean; backend: boolean; fxd: boolean; ifas: boolean; root: boolean };
}

interface FxFanStatus {
  ok: boolean;
  supported: boolean;
  enable?: string;
  level?: string;
  speed?: string;
}

/** 20_core.ts 导出的 FX 命名空间 */
interface FxApi {
  t(key: string): string;
  setLang(l: string): void;
  STRINGS: Record<string, Record<string, string>>;
  loadSettings(): FxSettings;
  saveSettings(s: FxSettings): boolean;
  DEFAULTS: FxSettings;
  exportTheme(): string;
  importTheme(json: string): boolean;
  applyAll(s: FxSettings, opts?: { revealFrom?: Element }): void;
  applyUI(s?: FxSettings): void;
  applyTheme(s: FxSettings, opts?: { revealFrom?: Element }): void;
  applyNavbar(s: FxSettings): void;
  syncNavbarVisibility(): void;
  syncNavbarHeight(): void;
  revealSwap(fn: () => void, originEl?: Element | null): void;
  wallpaperAdapt(img: HTMLImageElement, auto: boolean): unknown;
  pickWallpaper(cb: (url: string) => void): void;
  toast(msg: string, ms?: number): void;
  dialog(opts: {
    title?: string;
    body?: string;
    content?: Element;
    ok?: string;
    cancel?: string | null;
  }): Promise<boolean>;
  confirmDialog(o: {
    title?: string;
    body?: string;
    content?: Element;
    ok?: string;
  }): Promise<boolean>;
  menu(anchor: Element, items: Array<{ label: string; checked?: boolean; onSelect?: () => void }>): { close(): void };
  accordion(container: Element, items: Array<{ q: string; a: string }>): void;
  stateView(kind: string, opts?: { title?: string; body?: string; onRetry?: () => void; retryLabel?: string }): HTMLElement;
  renderState(container: Element, kind: string, opts?: { title?: string; body?: string; onRetry?: () => void }): void;
  filterRows(input: HTMLInputElement, selector: string, getText?: (el: Element) => string): () => void;
  clickable(els: Element | Element[] | NodeListOf<Element> | HTMLCollection | null): void;
  b64encode(s: string): string;
  b64decode(s: string): string;
  waveRingPath(pct: number, timeMs: number): string;
  NAV_ICONS: Record<string, Record<string, string>>;
  configForm(opts: {
    text?: string;
    schema?: FxSchemaGroup[];
    params?: Record<string, number>;
    onChange?: (n: number) => void;
    onParamChange?: (k: string, v: number) => void;
    onOpenApps?: () => void;
  }): FxConfForm;
  conf: {
    parse(text: string): FxConfLine[];
    serialize(lines: FxConfLine[]): string;
    get(lines: FxConfLine[], key: string): string | undefined;
    set(lines: FxConfLine[], key: string, value: unknown): boolean;
  };
}

declare const FX: FxApi;

/** 模块系统管理器注入的全局对象 */
interface Window {
  ksu?: { exec(cmd: string): unknown };
  MMRL?: { exec(cmd: string): unknown };
  mmrl?: { exec(cmd: string): unknown };
  wxc?: { exec(cmd: string): unknown };
  AndroidBridge?: { execAsync(cmd: string, id: string): void };
  __fxExecWait?: Record<string, (v: unknown) => void>;
  __fxExecSeq?: number;
  __fxExecCb?: (id: string, data: unknown) => void;
  __fx?: unknown;
  FX?: FxApi;
}
