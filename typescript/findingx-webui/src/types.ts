// 共享类型：对齐 webroot/ui.js 与 state.json 的实际字段。

export type ThemeMode = "auto" | "light" | "dark";
export type MotionMode = "standard" | "experimental";
export type ContrastMode = "high" | "medium" | "low";
export type NavbarStyle = "flat" | "compact" | "rail" | "drawer" | "liquid" | "glass";
export type NavIconSet = "rounded" | "classic";

export interface FxState {
  engaged: boolean;
  tid: number;
  busy: number;
  temp: number;
  tempSrc: string;
  overTemp: boolean;
  ceilingLow: boolean;
  tempLimit: number;
  frames: number;
  events: number;
  engages: number;
  releases: number;
  gpuEvents: boolean;
  targetFps: number;
  dev: boolean;
}

export interface KoInfo {
  ifas_enable: string;
  enable_gpu_policy: string;
  dev: string;
}

export interface StatusPayload {
  ok: boolean;
  running: boolean;
  version: string;
  versionCode: string;
  state: FxState | null;
  ko: KoInfo;
  env?: Record<string, unknown>;
}

export interface ConfEntry {
  raw: string;
  key: string;
  eqPad: string;
  valPad: string;
  value: string;
}

export interface ParamEntry {
  name: string;
  value: string;
}

export interface ConfGroup {
  title: string;
  items: ConfItem[];
}

export interface ConfItem {
  key: string;
  label: string;
  desc: string;
  source: "conf" | "param" | "sf";
  file?: "findingx.conf" | "sf.conf";
  type: "bool" | "num" | "slider" | "text" | "apps" | "enum";
  min?: number;
  max?: number;
  step?: number;
  options?: string[];
}

export interface ProgressSnapshot {
  t: number;
  busy: number;
  temp: number;
  frames: number;
  events: number;
}

export interface AppEntry {
  name: string;
  pkg: string;
  label: string;
}
