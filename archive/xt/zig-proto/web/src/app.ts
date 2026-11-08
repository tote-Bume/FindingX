/*
 * Finding X — 页面逻辑（TypeScript 7.0 迁移自 index.html 内联脚本）
 *
 * 依赖 ui.ts 暴露的 window.FX；编译为经典脚本后由 index.html 以
 * <script src="app.js"></script> 引入（在 ui.js 之后）。
 */
"use strict";

(function (): void {
  /* ============ 依赖声明 ============ */
  interface FxApi {
    t(key: string): string;
    setLang(l: string): void;
    loadSettings(): Record<string, unknown>;
    saveSettings(s: Record<string, unknown>): boolean;
    DEFAULTS: Record<string, unknown>;
    exportTheme(): string;
    importTheme(json: string): boolean;
    applyAll(s: Record<string, unknown>, opts?: { revealFrom?: Element }): void;
    applyTheme(s: Record<string, unknown>, opts?: { revealFrom?: Element }): void;
    syncNavbarVisibility(): void;
    syncNavbarHeight(): void;
    pickWallpaper(cb: (url: string) => void): void;
    toast(msg: string, ms?: number): void;
    dialog(opts: { title?: string; body?: string; content?: Node; ok?: string; cancel?: string | null }): Promise<boolean>;
    confirmDialog(opts: { title?: string; body?: string }): Promise<boolean>;
    menu(anchor: Element, items: { label: string; checked?: boolean; onSelect?: () => void }[]): { close: () => void };
    accordion(container: HTMLElement, items: { q: string; a: string }[]): void;
    stateView(kind: "loading" | "empty" | "error", opts?: { title?: string; body?: string; onRetry?: () => void; retryLabel?: string }): HTMLElement;
    renderState(container: HTMLElement, kind: "loading" | "empty" | "error", opts?: { title?: string; body?: string; onRetry?: () => void; retryLabel?: string }): void;
    filterRows(input: HTMLInputElement, selector: string, getText?: (row: Element) => string | null): () => void;
    clickable(els: Element | Element[] | NodeListOf<Element> | HTMLCollection): void;
    b64encode(s: string): string;
    b64decode(s: string): string;
    waveRingPath(pct: number, timeMs: number): string;
    configForm(opts: {
      text?: string;
      schema?: unknown[];
      params?: Record<string, number>;
      onChange?: (n: number) => void;
      onParamChange?: (k: string, v: number) => void;
      onOpenApps?: () => void;
    }): {
      el: HTMLElement;
      dirtyKeys: Set<string>;
      paramDirty: Set<string>;
      readonly dirtyCount: number;
      readonly totalDirty: number;
      serialize(): string;
      value(k: string): string | undefined;
      paramChanges(): [string, number | undefined][];
      markClean(): void;
    };
  }
  const FX = (window as unknown as { FX: FxApi }).FX;
  const $ = (id: string): HTMLElement => document.getElementById(id) as HTMLElement;
  const PAGES = ["dash", "conf", "log", "settings", "apps"];

  interface FxState {
    engaged?: boolean;
    tid?: number;
    busy?: number;
    temp?: number;
    overTemp?: boolean;
    ceilingLow?: boolean;
    tempLimit?: number;
    frames?: number;
    events?: number;
    engages?: number;
    releases?: number;
  }

  interface StatusPayload {
    running?: boolean;
    state?: FxState;
    ko?: { dev?: string; ifas_enable?: string; enable_gpu_policy?: string };
    env?: Record<string, number>;
  }

  interface ConfSpec {
    key: string;
    type: string;
    label?: string;
    desc?: string;
    min?: number;
    max?: number;
    step?: number;
    unit?: string;
    source?: "param";
    placeholder?: string;
  }

  interface ConfGroup {
    title: string;
    items: ConfSpec[];
  }

  let S = FX.loadSettings() as Record<string, string | number | boolean>;
  let curPage = "dash";
  let dashTimer: number | null = null;
  let ringRaf: number | null = null;
  let ringPct = 0, ringTarget = 0;
  let running = false;      // 守护是否在跑（决定按钮文案）
  let lastState: FxState | null = null;

  const applyUI = (): void => FX.applyAll(S);

  /* ---- 分段控件 ---- */
  function bindSegGroups(): void {
    document.querySelectorAll("[data-setting]").forEach((group) => {
      const key = group.getAttribute("data-setting") as string;
      group.querySelectorAll(".fx-seg__btn").forEach((btn) => {
        btn.addEventListener("click", () => {
          S[key] = btn.getAttribute("data-val") as string;
          FX.saveSettings(S);
          if (key === "theme") FX.applyTheme(S, { revealFrom: btn });
          else applyUI();
          syncSegState();
        });
      });
    });
  }
  function syncSegState(): void {
    document.querySelectorAll("[data-setting]").forEach((group) => {
      const key = group.getAttribute("data-setting") as string;
      group.querySelectorAll(".fx-seg__btn").forEach((btn) => {
        btn.setAttribute("aria-pressed", String(S[key] === btn.getAttribute("data-val")));
      });
    });
  }

  /* ---- 风扇（/sys/kernel/fan/*） ---- */
  let fanEn = false, fanLv = 0, fanUnsupported = false, fanBusy = false;
  async function initFan(): Promise<void> {
    if (fanBusy) return;
    try {
      const j = await call("fan");
      const tgl = $("fanToggle") as HTMLButtonElement;
      const lv = $("fanLevel") as HTMLInputElement;
      const st = $("fanState");
      if (!tgl || !lv || !st) return;
      if (!j.supported) {
        fanUnsupported = true;
        tgl.disabled = true;
        lv.disabled = true;
        st.textContent = "本机无风扇节点";
        return;
      }
      fanEn = String(j.enable) === "1";
      fanLv = parseInt(String(j.level), 10) || 0;
      tgl.setAttribute("aria-checked", fanEn ? "true" : "false");
      lv.value = String(fanLv);
      st.textContent = (fanEn ? "手动 · 档位 " + fanLv : "系统接管") +
        (j.speed && j.speed !== "?" ? " · 转速 " + j.speed : "");
    } catch (e) { /* 后端不可用时保持静默 */ }
  }
  async function applyFan(): Promise<void> {
    if (fanUnsupported || fanBusy) return;
    fanBusy = true;
    try {
      const r = await call("fan_set", fanEn ? "1" : "0", String(fanLv));
      // 档位节点拒绝写入时后端只返回 warn：开关已生效，不按失败处理
      if (r && r.warn) {
        FX.toast("开关已生效，档位未写入（节点拒绝）", 3000);
      }
      await initFan();
    } catch (e) {
      FX.toast("风扇写入失败：" + (e as Error).message, 3000);
    } finally { fanBusy = false; }
  }
  $("fanToggle").addEventListener("click", () => {
    if (fanUnsupported) return;
    fanEn = !fanEn;
    $("fanToggle").setAttribute("aria-checked", fanEn ? "true" : "false");
    applyFan();
  });
  $("fanLevel").addEventListener("change", () => {
    if (fanUnsupported) return;
    fanLv = parseInt(($("fanLevel") as HTMLInputElement).value, 10) || 0;
    applyFan();
  });

  /* ---- 路由 ---- */
  let keepConfForm = false;   // 从二级页返回时保留表单，避免丢掉未保存的改动
  let confSaveFailUntil = 0;  // 保存失败后的冷却截止时间（毫秒），避免每次切页都重试
  const pageScroll: Record<string, number> = {};

  async function showPage(name: string): Promise<void> {
    if (!PAGES.includes(name)) name = "dash";
    const prev = curPage;
    if (prev && prev !== name) pageScroll[prev] = window.scrollY;
    curPage = name;
    PAGES.forEach((p) => { const el = $("page-" + p); if (el) el.hidden = p !== name; });
    document.querySelectorAll(".fx-navbtn").forEach((b) => {
      if (b.getAttribute("data-page") === name) b.setAttribute("aria-current", "page");
      else b.removeAttribute("aria-current");
    });
    FX.syncNavbarVisibility();

    // 采样定时器只跟页面类型有关，已经在跑就复用，别每次切页都重建
    const needDash = name === "dash";
    if (needDash) {
      if (!dashTimer) startDash();
    } else {
      stopDash();
    }

    // 先让页面切换完成再发请求；exec 是同步调用，放在同一帧里会让底栏点起来发滞
    if (name === "conf" && !keepConfForm) {
      requestAnimationFrame(() => { loadConf().catch(showLoadError); });
    }
    keepConfForm = false;
    if (name === "apps") { loadApps(); }
    if (name === "log") loadLog();
    if (name === "settings") initFan();
    window.scrollTo(0, pageScroll[name] || 0);

    // 离开配置页时在后台保存未提交的改动。
    // 不 await：保存要走 N 次 exec，等它完成再切页会让底栏点起来非常卡。
    // 失败后 30 秒内不再自动重试，避免每次切页都触发一轮必然失败的写盘。
    if (prev === "conf" && name !== "conf" && formMain
        && Date.now() >= confSaveFailUntil
        && (formMain.totalDirty > 0 || (formSf && formSf.dirtyCount > 0))) {
      saveConf(true).catch(() => { /* 失败已在 saveConf 内提示 */ });
    }
  }
  document.querySelectorAll(".fx-navbtn").forEach((b) => {
    b.addEventListener("click", () => showPage(b.getAttribute("data-page") as string));
  });
  $("bTopSettings").addEventListener("click", () => showPage("settings"));
  $("bDashRefresh").addEventListener("click", () => { refreshDash(); });
  $("bSettingsBack").addEventListener("click", () => showPage("dash"));

  /* ---- 设置工具行 ---- */
  const TOOL_ICONS: Record<string, string> = {
    theme: '<svg viewBox="0 0 24 24"><path d="M12 3a9 9 0 1 0 9 9 9 9 0 0 0-9-9Zm0 16V5a7 7 0 0 1 0 14Z"/></svg>',
    wallpaper: '<svg viewBox="0 0 24 24"><path d="M4 4h16v16H4Zm2 2v8l3-3 3 3 3-4 3 4V6Z"/></svg>',
    navbar: '<svg viewBox="0 0 24 24"><path d="M3 15h18v6H3Zm0-12h18v6H3Z"/></svg>',
  };
  function renderTools(): void {
    const host = $("settingsTools");
    host.innerHTML = "";
    [
      ["theme", "settings.theme"], ["wallpaper", "settings.wallpaper"],
      ["navbar", "settings.navbar"],
    ].forEach(([key, labelKey]) => {
      const btn = document.createElement("button");
      btn.className = "fx-tool";
      btn.innerHTML = (TOOL_ICONS[key ?? ""] ?? "") + "<span></span>";
      btn.querySelector("span")!.textContent = FX.t(labelKey ?? "");
      btn.onclick = () => {
        const map: Record<string, number> = { theme: 0, wallpaper: 1, navbar: 2, profile: 3, faq: 4 };
        const heads = document.querySelectorAll("#page-settings .fx-section");
        const idx = map[key ?? ""] ?? 0;
        const h = heads[idx];
        if (h) h.scrollIntoView({ block: "start", behavior: "smooth" });
        host.querySelectorAll(".fx-tool").forEach((t) => t.removeAttribute("aria-pressed"));
        btn.setAttribute("aria-pressed", "true");
      };
      host.appendChild(btn);
    });
  }

  /* ---- 壁纸 ---- */
  $("bWallpaperPick").addEventListener("click", () => {
    FX.pickWallpaper((url) => {
      S.wallpaper = url; FX.saveSettings(S); applyUI(); FX.toast(FX.t("common.saved"));
    });
  });
  $("bWallpaperClear").addEventListener("click", () => {
    S.wallpaper = ""; FX.saveSettings(S); applyUI();
  });

  /* ---- 主题导入导出 ---- */
  $("bThemeExport").addEventListener("click", async () => {
    const json = FX.exportTheme();
    try { await navigator.clipboard.writeText(json); FX.toast(FX.t("settings.exported")); }
    catch (e) { FX.toast(json, 5000); }
  });
  $("bThemeImport").addEventListener("click", async () => {
    const input = document.createElement("textarea");
    input.className = "fx-textarea";
    input.style.minHeight = "110px";
    input.placeholder = FX.t("settings.importPh");
    const ok = await FX.dialog({
      title: FX.t("settings.import"), content: input, ok: FX.t("common.ok"), cancel: null,
    });
    if (!ok) return;
    if (FX.importTheme(input.value)) {
      S = FX.loadSettings() as Record<string, string | number | boolean>;
      applyUI(); syncSegState(); FX.toast(FX.t("common.saved"));
    } else { FX.toast("JSON 无效", 2500); }
  });

  /* ---- 恢复默认 ---- */
  $("bSettingsReset").addEventListener("click", async () => {
    const ok = await FX.confirmDialog({ title: FX.t("settings.reset"), body: FX.t("settings.resetBody") });
    if (!ok) return;
    Object.keys(FX.DEFAULTS).forEach((k) => { S[k] = FX.DEFAULTS[k] as string | number | boolean; });
    FX.saveSettings(S);
    applyUI(); syncSegState();
    FX.toast(FX.t("common.saved"));
  });

  /* ---- ksu 桥 ----
   * 不同模块管理器的 exec 返回结构并不统一：
   *   KernelSU / APatch : {errno:number, stdout, stderr}
   *   WebUI-X / MMRL    : 可能给 {code} 或 {exitCode}，也可能直接给字符串
   * 旧实现只认 errno:number，在 Magisk 系 WebUI 里一律抛「返回异常」，
   * 表现为整页数据都是「—」。这里做宽容解析，并把无法识别时的原始
   * 返回序列化进错误信息，方便一眼看出对方到底给了什么。
   */
  interface Bridge { exec(cmd: string): unknown; }
  function execBridges(): Bridge[] {
    const w = window as unknown as Record<string, unknown>;
    const out: Bridge[] = [];
    for (const c of [w.ksu, w.MMRL, w.mmrl, w.wxc] as (Bridge | undefined)[]) {
      if (c && typeof c.exec === "function" && out.indexOf(c) < 0) out.push(c);
    }
    const ab = w.AndroidBridge as { execAsync?: (cmd: string, id: string) => void } | undefined;
    // 独立 APK：原生桥用 su -c 执行，回调式异步；返回结构与 ksu.exec 一致
    if (ab && typeof ab.execAsync === "function") {
      const g = w as { __fxExecWait?: Record<string, (v: unknown) => void>; __fxExecSeq?: number };
      if (!g.__fxExecWait) {
        g.__fxExecWait = {};
        g.__fxExecSeq = 0;
        (w as Record<string, unknown>).__fxExecCb = (id: string, data: unknown) => {
          const cb = g.__fxExecWait![id];
          if (cb) {
            delete g.__fxExecWait![id];
            cb(data);
          }
        };
      }
      out.push({
        exec: (cmd: string) => new Promise((res) => {
          const id = "e" + (++g.__fxExecSeq!);
          g.__fxExecWait![id] = res;
          ab.execAsync!(cmd, id);
        }),
      });
    }
    return out;
  }

  /** 单次调用，返回 {stdout} 或抛出。bridgeUnusable 标记表示“这个桥给的数据
   *  没法用”，调用方可以换下一个桥重试；普通错误（退出码非 0）不重试。 */
  async function execOnce(bridge: Bridge, cmd: string): Promise<string> {
    let r = bridge.exec(cmd);
    if (r && typeof (r as Promise<unknown>).then === "function") r = await (r as Promise<unknown>);

    if (typeof r === "string") return r;
    if (r == null) {
      const e = new Error("执行接口返回空值（" + cmd + "）") as Error & { bridgeUnusable?: boolean };
      e.bridgeUnusable = true;
      throw e;
    }
    if (typeof r !== "object") {
      const e = new Error("执行接口返回 " + typeof r + "：" + String(r)) as Error & { bridgeUnusable?: boolean };
      e.bridgeUnusable = true;
      throw e;
    }

    const o = r as { errno?: number; code?: number; exitCode?: number; stdout?: unknown; output?: unknown; stderr?: unknown };
    const code =
      typeof o.errno === "number" ? o.errno :
      typeof o.code === "number" ? o.code :
      typeof o.exitCode === "number" ? o.exitCode :
      null;
    const stdout = o.stdout != null ? String(o.stdout)
                 : o.output != null ? String(o.output) : "";
    const stderr = o.stderr != null ? String(o.stderr) : "";

    if (code === null) {
      if (stdout) return stdout;
      let raw: string;
      try { raw = JSON.stringify(r); } catch (e) { raw = String(r); }
      const e = new Error("执行接口返回结构无法识别：" + raw.slice(0, 200)) as Error & { bridgeUnusable?: boolean };
      e.bridgeUnusable = true;
      throw e;
    }
    if (code !== 0) throw new Error(stderr.trim() || ("退出码 " + code));
    return stdout;
  }

  async function execSh(cmd: string): Promise<string> {
    const bridges = execBridges();
    if (!bridges.length) {
      throw new Error("未找到执行接口：请在 KernelSU / APatch / WebUI-X 等支持 webui 的管理器中打开本页");
    }
    let last: unknown = null;
    for (const b of bridges) {
      try {
        return await execOnce(b, cmd);
      } catch (e) {
        last = e;
        // 只有“桥不可用”才换下一个；命令本身失败（退出码非 0）立即上报，
        // 避免把有副作用的命令在其他桥上再执行一遍
        if (!e || !(e as { bridgeUnusable?: boolean }).bridgeUnusable) throw e;
      }
    }
    throw last;
  }
  /** 调用后端。args 原样作为独立参数传给 shell（内部负责加引号，
   *  调用方不要再自己拼引号——曾因此拼出 ''name' '55'' 导致命令错乱、
   *  保存静默失败却把脏标记清掉）。
   *  stdout 可能混入杂音（某些管理器把 stderr 合并进来），逐行从后往前试解析。 */
  async function call(action: string, ...args: string[]): Promise<any> {
    let cmd = "sh /data/adb/modules/findingx/webui.sh " + action;
    args.forEach((a) => { cmd += " '" + String(a) + "'"; });
    const out = await execSh(cmd);
    const lines = String(out || "").trim().split(/\r?\n/).filter((s) => s.trim());
    for (let i = lines.length - 1; i >= 0; i--) {
      let j: any;
      try { j = JSON.parse(lines[i] as string); } catch (e) { continue; }
      if (j && typeof j === "object") {
        if (!j.ok) throw new Error(j.error || "后端返回失败");
        return j;
      }
    }
    throw new Error("后端未返回有效 JSON（" + (lines.length ? (lines[lines.length - 1] as string).slice(0, 160) : "空输出") + "）");
  }

  /* ---- 仪表盘 ---- */
  function stopDash(): void {
    if (dashTimer) { clearInterval(dashTimer); dashTimer = null; }
    if (ringRaf) { cancelAnimationFrame(ringRaf); ringRaf = null; }
  }
  function startDash(): void {
    // 幂等：已经在采样就不要重建定时器，否则每次切页都会多发一次 status
    if (dashTimer) { if (curPage === "dash" && !ringRaf) ringLoop(); return; }
    // 先让页面切过去再发请求（exec 在 WebUI 容器里是一次进程调用，同步排队会卡住首帧）
    setTimeout(refreshDash, 16);
    dashTimer = window.setInterval(refreshDash, 2000);
    if (curPage === "dash") ringLoop();
  }
  function ringLoop(): void {
    ringRaf = requestAnimationFrame(() => {
      const wave = $("ringWave");
      if (wave) {
        ringPct += (ringTarget - ringPct) * 0.08;
        wave.setAttribute("d", FX.waveRingPath(ringPct, performance.now()));
      }
      if (curPage === "dash" && ringRaf) ringLoop();
    });
  }

  function setBadge(id: string, cls: string, text: string): void {
    const el = $(id);
    if (!el) return;
    el.className = "fx-badge fx-badge--" + cls;
    el.textContent = text;
  }

  function renderDash(j: StatusPayload): void {
    const st: FxState = j.state || {};
    lastState = st;
    running = !!j.running;

    setBadge("sRun", running ? "on" : "off", running ? "运行中" : "已停止");
    setBadge("sEng", st.engaged ? "primary" : "off", st.engaged ? FX.t("dash.delivering") : FX.t("dash.idle"));
    setBadge("sGate", st.overTemp ? "err" : "on", st.overTemp ? FX.t("dash.paused") : FX.t("dash.normal"));

    $("mTemp").innerHTML = (st.temp != null && st.temp >= 0 ? st.temp : "—") + "<small>℃</small>";
    // 温度上限来自 fxd 的 tempLimit：仪表盘直接显示，避免用户看不到门控阈值
    const tempKey = $("mTemp").parentElement!.querySelector(".fx-metric__k");
    if (tempKey) {
      tempKey.textContent = FX.t("dash.temp");
    }
    $("mCeil").textContent = st.ceilingLow ? FX.t("dash.ceilingLow") : FX.t("dash.ceilingOrig");
    $("mFrames").textContent = st.frames != null ? String(st.frames) : "—";
    $("mEvents").textContent = st.events != null ? String(st.events) : "—";
    const setRing = (id: string, pct: number): void => {
      const el = $(id);
      if (el) el.style.setProperty("--pct", String(Math.max(0, Math.min(100, pct))));
    };
    setRing("rcTemp", (st.temp ?? 0) >= 0 ? (st.temp as number) : 0);
    setRing("rcFrames", 66);
    setRing("rcEvents", 33);

    $("sTid").textContent = st.tid != null ? String(st.tid) : "—";
    $("sEr").textContent = (st.engages != null ? st.engages : "—") + " / " + (st.releases != null ? st.releases : "—");
    const ko = j.ko || {};
    $("sDev").textContent = ko.dev === "true" ? FX.t("dash.present") : FX.t("dash.absent");
    $("sIe").textContent = ko.ifas_enable ?? "—";
    $("sEgp").textContent = ko.enable_gpu_policy === "1"
      ? "1 · " + FX.t("dash.unlocked") : (ko.enable_gpu_policy ?? "—");
    // 徽章状态点：1 = 正常/启用，0 = 未启用/缺失
    const ks = $("kState");
    const setK = (k: string, ok: boolean): void => {
      if (!ks) return;
      const el = ks.querySelector('[data-k="' + k + '"]');
      if (el) el.setAttribute("data-ok", ok ? "1" : "0");
    };
    setK("dev", ko.dev === "true");
    setK("ie", ko.ifas_enable === "1");
    setK("egp", ko.enable_gpu_policy === "1");
    setK("tid", st.tid != null && st.tid > 0);
    setK("er", !!st.engaged);
    setK("ceil", !st.ceilingLow);

    // 连接状态（noactive 风格）：逐项显示加载是否成功
    const env = j.env || {};
    const connKeys = ["module", "backend", "fxd", "ifas", "root"];
    const allOk = connKeys.every((k) => env[k] === 1);
    const dot = $("connDot");
    if (dot) dot.setAttribute("data-ok", allOk ? "1" : "0");
    const cTitle = $("connTitle");
    if (cTitle) cTitle.textContent = allOk ? "模块加载成功" : "加载不完整";
    let badCount = 0;
    document.querySelectorAll("#connItems .fx-conn__item").forEach((el) => {
      const k = el.getAttribute("data-k") as string;
      const ok = env[k] === 1;
      el.setAttribute("data-ok", ok ? "1" : "0");
      (el as HTMLElement).hidden = ok;
      if (!ok) badCount++;
    });
    const itemsBox = $("connItems");
    if (itemsBox) itemsBox.hidden = badCount === 0;

    const busy = typeof st.busy === "number" ? st.busy : null;
    if (busy !== null) {
      ringTarget = Math.max(0, Math.min(100, busy)) / 100;
      $("ringVal").textContent = String(busy);
      $("ringSub").textContent = FX.t("dash.busy") + " · " +
        (st.engaged ? FX.t("dash.delivering") : FX.t("dash.idle"));
    } else {
      ringTarget = 0;
      $("ringVal").textContent = "—";
      $("ringSub").textContent = FX.t("dash.busy");
    }
  }

  let connFailStreak = 0;
  async function refreshDash(): Promise<void> {
    try {
      const j = await call("status");
      renderDash(j);
      connFailStreak = 0;
      hideConnError();
    } catch (e) {
      // 连续两次失败才亮横幅：单次超时/抖动不弹，避免横幅闪一下又消失
      connFailStreak++;
      if (connFailStreak >= 2) showConnError(e);
    }
  }

  /* ---- 连接错误横幅 ---- */
  function showConnError(e: unknown): void {
    const box = $("connErr");
    if (!box) return;
    box.hidden = false;
    $("connErrMsg").textContent = e && (e as Error).message ? (e as Error).message : String(e);
    $("connErrDiag").textContent = diagnoseBridge();
  }
  function hideConnError(): void {
    const box = $("connErr");
    if (box && !box.hidden) box.hidden = true;
  }
  /** 把当前环境能看到的执行接口列举出来，便于判断是哪个管理器 */
  function diagnoseBridge(): string {
    const w = window as unknown as Record<string, unknown>;
    const found: string[] = [];
    for (const [name, key] of [["ksu", "ksu"], ["MMRL", "MMRL"], ["mmrl", "mmrl"], ["wxc", "wxc"]]) {
      const c = w[key ?? ""] as Bridge | undefined;
      if (c && typeof c.exec === "function") found.push(name + ".exec");
    }
    return found.length ? ("已检测到：" + found.join("、")) : "未检测到任何 exec 接口";
  }

  /* ---- 配置 ----
   * 表单视图为主：按 schema 渲染 24 个配置项，原地改值（保留注释与键顺序）。
   * 源码视图保留，用于查看注释原文或粘贴整份配置。
   */
  const CONF_SCHEMA: ConfGroup[] = [
    {
      title: "引擎", items: [
        { key: "ENABLED", type: "toggle", label: "启用 IFAS 引擎",
          desc: "关闭后只运行 SF 引擎，service.sh 不拉起 fxd" },
        { key: "TARGET_FPS", type: "number", label: "目标帧率", desc: "事件节奏基准", min: 24, max: 240, step: 1, unit: "fps" },
        { key: "SAMPLE_MS", type: "number", label: "采样周期", desc: "越小越及时，也越费电", min: 4, max: 100, step: 1, unit: "ms" },
        { key: "LEVEL", type: "number", label: "性能档位", desc: "1 性能优先 / 2 均衡 / 3 轻度节能 / 4 明显节能；应用页可单独覆盖", min: 1, max: 4, step: 1 },
      ],
    },
    {
      title: "负载判定", items: [
        { key: "BUSY_HIGH", type: "range", label: "升频阈值", desc: "整机 CPU 占用（非空闲占比，与 PerfDog 同口径）达到该值开始投递帧事件", min: 5, max: 100, step: 1, unit: "%" },
        { key: "BUSY_LOW", type: "range", label: "释放阈值", desc: "低到该值并连续确认后停止投递。整机口径下建议 8-15", min: 0, max: 90, step: 1, unit: "%" },
        { key: "RELEASE_CONFIRM", type: "number", label: "释放确认拍数", desc: "连续多少拍低于释放阈值才松手；太小会让频率反复甩", min: 1, max: 30, step: 1 },
        { key: "COOLDOWN_MS", type: "number", label: "冷却期", desc: "一次释放后多久才允许再次升频", min: 0, max: 5000, step: 50, unit: "ms" },
      ],
    },
    {
      title: "内核通道", items: [
        { key: "ENABLE_GPU_POLICY", type: "toggle", label: "解锁 GPU 策略",
          desc: "enable_gpu_policy。反汇编确认它有真实读取点，默认 0 时 GPU 事件全部无效" },
        { key: "ENABLE_GPU_EVENTS", type: "toggle", label: "发送 GPU 帧事件",
          desc: "真机实测会与厂商 HAL 互搏（SOC 107.8℃），默认关闭" },
        { key: "IDENT", type: "hex", label: "identifier", desc: "固定值复用同一 buffer，避免内核 25 项防泄漏瞬断" },
      ],
    },
    {
      title: "温度门控", items: [
        { key: "TEMP_LIMIT", type: "range", label: "上限温度", desc: "达到即停止升频并按下一项压制频率上限；别设成温度曲线中位值，否则门控会反复跨线", min: 40, max: 100, step: 1, unit: "℃" },
        { key: "TEMP_RESUME", type: "range", label: "恢复温度", desc: "降到该值以下才恢复升频（应比上限低 8℃ 左右）", min: 30, max: 95, step: 1, unit: "℃" },
        { key: "TEMP_CEILING", type: "number", label: "超温时频率上限", desc: "原最高频的百分比。压得太狠会直接掉帧，85 是较温和的档位", min: 20, max: 100, step: 5, unit: "%" },
      ],
    },
    {
      title: "目标与其他", items: [
        { key: "TARGET_APPS", type: "apps", label: "目标应用", desc: "点击右侧按钮进入列表勾选；全部取消 = 全局模式（tid=1）" },
        { key: "SCAN_MS", type: "number", label: "目标扫描周期", desc: "查找前台进程的间隔", min: 200, max: 10000, step: 100, unit: "ms" },
      ],
    },

    /* ---- 以下直接读写 /sys/module/ifas/parameters（改完立即生效，重启丢失）----
       ifas_enable 与 enable_gpu_policy 不在此列：由 fxd 启动时接管并负责还原。 */
    {
      title: "内核 · CPU 负载门控", items: [
        { key: "cpu_loading_enable", source: "param", type: "toggle", label: "启用 CPU 负载门控",
          desc: "厂商默认 1。关掉后升降频完全由 jank 计数驱动" },
        { key: "cpu_loading_high", source: "param", type: "range", label: "升频负载阈值",
          desc: "高于该负载才升频。厂商默认 100 = 永远不触发，等于废掉门控", min: 0, max: 100, step: 1, unit: "%" },
        { key: "cpu_loading_low", source: "param", type: "range", label: "降频负载阈值",
          desc: "低于该负载才降频。厂商默认 0 = 永远不降", min: 0, max: 100, step: 1, unit: "%" },
        { key: "scaling_cur_freq_enable", source: "param", type: "toggle", label: "按当前频率缩放",
          desc: "以 scaling_cur_freq 为基准计算步进（而非 max_freq）" },
        { key: "rescue_freq_level_up", source: "param", type: "number", label: "救援升频档数", desc: "jank 时一次性跳几档", min: 0, max: 20, step: 1 },
        { key: "rescue_freq_level_down", source: "param", type: "number", label: "救援降频档数", desc: "连续正常帧后回落几档", min: 0, max: 20, step: 1 },
      ],
    },
    {
      title: "内核 · 帧判定", items: [
        { key: "fixed_target_fps", source: "param", type: "number", label: "固定目标帧率",
          desc: "内核用于换算帧周期的目标值，≤29 会被钳到 60", min: 0, max: 240, step: 1, unit: "fps" },
        { key: "normal_frame_keep_count", source: "param", type: "number", label: "正常帧保留数", desc: "判定为正常帧需要连续多少帧", min: 0, max: 240, step: 1 },
        { key: "jank_frame_keep_count", source: "param", type: "number", label: "jank 帧保留数", desc: "jank 判定的统计窗口帧数", min: 0, max: 240, step: 1 },
        { key: "jank_frame_delta", source: "param", type: "number", label: "jank 判定阈值", desc: "帧时长超出目标多少算一次 jank", min: 0, max: 500, step: 1, unit: "ms" },
        { key: "ifas_detect_cpu_jank", source: "param", type: "toggle", label: "检测 CPU 侧 jank", desc: "开启后 CPU 通道也参与 jank 统计" },
        { key: "delay_num_frame", source: "param", type: "number", label: "自动释放延迟",
          desc: "停止喂事件后多少帧触发降频；<120 会被钳到 120（默认 300 ≈ 5s@60fps）", min: 120, max: 3000, step: 10, unit: "帧" },
        { key: "single_frame_boost", source: "param", type: "number", label: "单帧冲刺频率", desc: "遇到单帧超时时的冲击频率", min: 0, max: 5000, step: 50, unit: "MHz" },
        { key: "single_frame_up", source: "param", type: "toggle", label: "启用单帧冲刺", desc: "允许因单帧超时直接拉高一次" },
      ],
    },
    {
      title: "内核 · 步进系数", items: [
        { key: "scaling_a", source: "param", type: "number", label: "缩放系数 A", desc: "负载→频率映射的乘数项", min: 0, max: 2000, step: 1 },
        { key: "scaling_b", source: "param", type: "number", label: "缩放系数 B", desc: "负载→频率映射的加数项", min: 0, max: 1000, step: 1 },
        { key: "scaling_c", source: "param", type: "number", label: "缩放系数 C", desc: "步长的除数项", min: 0, max: 100, step: 1 },
        { key: "target_scaling", source: "param", type: "number", label: "目标缩放", desc: "目标频率的整体缩放因子", min: 0, max: 100, step: 1 },
        { key: "load_scaling_x", source: "param", type: "number", label: "负载缩放 X", desc: "负载值的横向缩放", min: 0, max: 100, step: 1 },
        { key: "load_scaling_y", source: "param", type: "number", label: "负载缩放 Y", desc: "负载值的纵向缩放", min: 0, max: 100, step: 1 },
        { key: "load_reset", source: "param", type: "toggle", label: "负载重算", desc: "每次评估前是否重置累计负载" },
      ],
    },
    {
      title: "内核 · GPU 策略", items: [
        { key: "gpu_loading_high", source: "param", type: "range", label: "GPU 升频阈值", desc: "默认 100 = 不触发", min: 0, max: 100, step: 1, unit: "%" },
        { key: "gpu_loading_low", source: "param", type: "range", label: "GPU 降频阈值", desc: "默认 0 = 不降", min: 0, max: 100, step: 1, unit: "%" },
        { key: "gpu_stepup_scaling", source: "param", type: "range", label: "GPU 升频步长", desc: "每次升频跨越的档位比例", min: 0, max: 100, step: 1, unit: "%" },
        { key: "gpu_stepdown_scaling", source: "param", type: "range", label: "GPU 降频步长", desc: "每次降频跨越的档位比例", min: 0, max: 100, step: 1, unit: "%" },
        { key: "gpu_frame_match_count", source: "param", type: "number", label: "GPU 帧匹配计数", desc: "参与 GPU 策略的连续帧数", min: 0, max: 240, step: 1 },
        { key: "gpu_frame_match_count_gate", source: "param", type: "number", label: "GPU 帧匹配门限", desc: "达到多少帧才允许调频", min: 0, max: 240, step: 1 },
        { key: "gpu_max_pwrlevel_ceiling", source: "param", type: "number", label: "GPU 最高档位上限", desc: "0 = 不限制，数值越小频率上限越低", min: 0, max: 64, step: 1 },
        { key: "rescue_gpu_level_up", source: "param", type: "number", label: "GPU 救援升档", desc: "jank 时一次跳几档", min: 0, max: 20, step: 1 },
        { key: "rescue_gpu_level_down", source: "param", type: "number", label: "GPU 救援降档", desc: "回落时一次降几档", min: 0, max: 20, step: 1 },
      ],
    },
    {
      title: "内核 · 用户态频率接受", items: [
        { key: "accept_userset_freq_max", source: "param", type: "toggle", label: "接受用户态最高频", desc: "允许外部写入的 max_freq 生效" },
        { key: "accept_userset_freq_min", source: "param", type: "toggle", label: "接受用户态最低频", desc: "允许外部写入的 min_freq 生效" },
        { key: "accept_userset_gpu_freq_max", source: "param", type: "toggle", label: "接受 GPU 最高档", desc: "允许外部写入的 GPU 上限生效" },
        { key: "accept_userset_gpu_freq_min", source: "param", type: "toggle", label: "接受 GPU 最低档", desc: "允许外部写入的 GPU 下限生效" },
        { key: "ifas_log_enable", source: "param", type: "toggle", label: "内核日志", desc: "打开后 dmesg 会有 IFAS 调试输出，刷得很快" },
      ],
    },
  ];

  const SF_SCHEMA: ConfGroup[] = [
    {
      title: "SF 引擎", items: [
        { key: "SF_ENABLED", type: "toggle", label: "启用 SF 引擎", desc: "关闭后开机不写任何 debug.sf.* 属性" },
        { key: "SF_GL_BACKPRESSURE", type: "toggle", label: "合成背压", desc: "把集中丢帧摊平为均匀轻微延迟（低风险）" },
        { key: "SF_PREDICTIVE_BACKPRESSURE", type: "toggle", label: "预测式背压", desc: "提前一帧预判，效果优于普通背压（Android 13+）" },
        { key: "SF_LAYER_CACHING", type: "toggle", label: "图层缓存", desc: "缓存未变化图层，减少每帧重复合成开销" },
        { key: "SF_FRAME_RATE_OVERRIDE", type: "toggle", label: "帧率覆盖", desc: "让 SF 按内容决定帧率（中风险，默认开）" },
        { key: "SF_FRAME_RATE_MULTIPLE_THRESHOLD", type: "number", label: "帧率倍数阈值", desc: "仅在上项开启时生效，0 = 不设", min: 0, max: 100, step: 1 },
        { key: "SF_IDLE_TIMER_MS", type: "number", label: "空闲计时", desc: "0 = 系统默认", min: 0, max: 10000, step: 100, unit: "ms" },
        { key: "SF_LATCH_UNSIGNALED", type: "toggle", label: "不等 vsync 提交", desc: "降低约一帧延迟，可能撕裂（中高风险）" },
      ],
    },
  ];

  let confText = { main: "", sf: "" };
  let koParams: Record<string, number> = {};   // /sys/module/ifas/parameters 的实时值
  let formMain: ReturnType<FxApi["configForm"]> | null = null, formSf: ReturnType<FxApi["configForm"]> | null = null;

  function dirtyTotal(): number {
    return (formMain ? formMain.totalDirty : 0) + (formSf ? formSf.dirtyCount : 0);
  }

  function updateSaveBar(): void {
    const n = dirtyTotal();
    const bar = $("saveBar");
    if (!bar) return;
    bar.classList.toggle("fx-show", n > 0);
    bar.setAttribute("aria-hidden", n > 0 ? "false" : "true");
    $("saveBarText").textContent = n > 0 ? ("有 " + n + " 项改动未保存") : "";
    const st = $("confStatus");
    if (st) st.textContent = n > 0 ? "" : (confText.main ? "已同步" : "");
  }

  function buildForms(): void {
    const host = $("confFormHost");
    host.innerHTML = "";
    formMain = FX.configForm({
      text: confText.main, schema: CONF_SCHEMA, params: koParams,
      onChange: updateSaveBar,
      onOpenApps: () => showPage("apps"),
    });
    formSf = FX.configForm({
      text: confText.sf, schema: SF_SCHEMA,
      onChange: updateSaveBar,
    });
    const wrap = document.createElement("div");
    wrap.appendChild(formMain.el);
    if (Object.keys(koParams).length) {
      const note = document.createElement("p");
      note.className = "fx-micro fx-dim";
      note.style.cssText = "padding-inline:4px;margin:-4px 0 8px";
      note.textContent = "直接读写 /sys/module/ifas/parameters/：改动立即生效，并保存到 /data/adb/findingx/kernel_params.conf，开机由守护重新应用。";
      wrap.appendChild(note);
    }
    wrap.appendChild(formSf.el);
    host.appendChild(wrap);
    updateSaveBar();
  }

  /** 拉取两份配置 + 内核参数。参数读不到时整组自动隐藏（不同 ko 参数集不同）。
   *  加序号防重入：快速切页会并发触发多次加载，旧请求的结果必须丢弃，
   *  否则会把刚渲染好的表单又重建一遍（表现为闪一下、更差的会卡顿）。 */
  let confLoadSeq = 0;
  async function loadConf(): Promise<void> {
    const seq = ++confLoadSeq;
    // 一次拿到配置 + 参数。WebView 的 exec 是同步阻塞的，
    // 原来 read_main/read_sf/params 三次调用会把切到配置页的动作拖慢数百毫秒。
    const j = await call("all");
    const main = FX.b64decode(j.main);
    const sf = FX.b64decode(j.sf);
    const params = j.params || {};
    if (seq !== confLoadSeq) return;   // 已有更新的加载请求，丢弃本次
    confText.main = main;
    confText.sf = sf;
    koParams = params;
    buildForms();
    updateAppsButton();   // 表单重建后同步「已选 N 个应用」
  }
  function showLoadError(e: unknown): void {
    const err = e as Error;
    FX.toast("加载失败：" + err.message, 3000);
    FX.renderState($("confFormHost"), "error", {
      title: FX.t("state.error"), body: err.message, onRetry: () => loadConf().catch(showLoadError),
    });
  }

  /** 保存：配置走文件，内核参数逐个写 sysfs（顺序写，失败单独报告） */
  async function saveConf(silent?: boolean): Promise<void> {
    if (!formMain && !formSf) return;
    const mainKeys = formMain ? Array.from(formMain.dirtyKeys) : [];
    const sfKeys = formSf ? Array.from(formSf.dirtyKeys) : [];
    const paramChanges = formMain ? formMain.paramChanges() : [];
    if (!mainKeys.length && !sfKeys.length && !paramChanges.length) {
      if (!silent) FX.toast("没有改动");
      return;
    }

    let confOk = 0;
    const confFail: string[] = [];
    const paramFail: string[] = [];

    /* 1.11.0：整文件写入（一次 exec）优先。
       逐键写 58 次会把保存/切页拖到几秒，每次还有失败概率。
       整份 base64 约 4-5KB；万一管理器截断，回退逐键保证兼容。 */
    async function writeWhole(
      action: string,
      form: ReturnType<FxApi["configForm"]> | null,
      dirtySet: Set<string>,
      names: string[],
    ): Promise<void> {
      if (!names.length || !form) return;
      try {
        await call(action, FX.b64encode(form.serialize()));
        names.forEach((k) => dirtySet.delete(k));
        confOk += names.length;
      } catch (e) {
        for (const k of names) {
          const want = String(form.value(k) ?? "");
          try {
            const r = await call("set_conf",
              action === "save_main" ? "findingx.conf" : "sf.conf", k, want);
            if (String(r.value).trim() !== want.trim()) {
              throw new Error("回读不一致：" + r.value);
            }
            dirtySet.delete(k);
            confOk++;
          } catch (e2) { confFail.push(k); }
        }
      }
    }

    await writeWhole("save_main", formMain, formMain ? formMain.dirtyKeys : new Set(), mainKeys);
    await writeWhole("save_sf", formSf, formSf ? formSf.dirtyKeys : new Set(), sfKeys);

    /* 内核参数：一次 param_set_many 写完（35 项 ≈ 700 字节） */
    if (paramChanges.length) {
      try {
        const pairs = paramChanges.map(([k, v]) => k + "=" + v).join(",");
        await call("param_set_many", pairs);
        paramChanges.forEach(([k]) => formMain!.paramDirty.delete(k));
      } catch (e) {
        paramChanges.forEach(([k]) => paramFail.push(k));
      }
    }

    document.querySelectorAll(".fx-confrow--dirty").forEach((r) => {
      const k = r.getAttribute("data-key") as string;
      const isParam = r.getAttribute("data-source") === "param";
      if (isParam && paramFail.indexOf(k) >= 0) return;
      if (!isParam && confFail.indexOf(k) >= 0) return;
      r.classList.remove("fx-confrow--dirty");
    });
    updateSaveBar();

    const parts: string[] = [];
    if (confOk) parts.push("配置 " + confOk + " 项");
    if (paramChanges.length - paramFail.length) parts.push("内核参数 " + (paramChanges.length - paramFail.length) + " 项");
    if (parts.length && !silent) FX.toast("已保存：" + parts.join("、"), 2400);
    const fails = confFail.concat(paramFail);
    if (fails.length) {
      confSaveFailUntil = Date.now() + 30000;
      FX.toast("写入失败（已保留标记）：" + fails.join(", "), 4500);
    }
  }

  $("bConfSave").addEventListener("click", () => { void saveConf(); });
  $("bConfDiscard").addEventListener("click", async () => {
    const ok = await FX.confirmDialog({
      title: FX.t("conf.discard"), body: "放弃后重新从设备读取配置与内核参数。",
    });
    if (!ok) return;
    $("saveBar").classList.remove("fx-show");
    loadConf().then(() => FX.toast("已重新加载")).catch(showLoadError);
  });
  $("bConfReload").addEventListener("click", () => {
    loadConf().then(() => FX.toast("已重新加载")).catch(showLoadError);
  });

  /* ---- 目标应用二级页 ----
   * 勾选立即写文件（set_conf），写完回读；与配置页的“保存”按钮解耦，
   * 避免用户以为还要再点一次保存。 */
  let appsAll: string[] = [];
  let appsSel = new Set<string>();

  function appsValue(): string {
    const m = confText.main.match(/^TARGET_APPS=(.*)$/m);
    return m ? (m[1] as string).trim() : "";
  }

  async function loadApps(): Promise<void> {
    const host = $("appsHost");
    host.innerHTML = "";
    if (!confText.main) {
      try {
        const j = await call("read_main");
        confText.main = FX.b64decode(j.b64);
      } catch (e) { /* 下面统一报错 */ }
    }
    appsSel = new Set(appsValue().split(/[\s,]+/).filter(Boolean));
    appLevels = parseAppProfiles();
    $("appsCount").textContent = String(appsSel.size);
    try {
      const j = await call("list_apps");
      appsAll = j.apps || [];
    } catch (e) {
      FX.renderState(host, "error", {
        title: FX.t("state.error"), body: (e as Error).message, onRetry: loadApps,
      });
      return;
    }
    renderApps();
  }

  /* ---- 应用级性能档位（0 = 跟随全局） ---- */
  let appLevels: Record<string, number> = {};   // pkg -> 0..4

  const APP_LEVEL_NAMES: Record<number, string> = { 0: "跟随", 1: "性能", 2: "均衡", 3: "节能", 4: "省电" };

  function parseAppProfiles(): Record<string, number> {
    const m = confText.main.match(/^APP_PROFILES=(.*)$/m);
    const map: Record<string, number> = {};
    if (m && (m[1] as string).trim()) {
      (m[1] as string).split(",").forEach((item) => {
        const parts = item.split(":");
        if (parts[0] && parts[0].trim()) {
          map[parts[0].trim()] = parseInt(parts[1] as string, 10) || 0;
        }
      });
    }
    return map;
  }

  async function cycleAppLevel(pkg: string): Promise<void> {
    const cur = appLevels[pkg] || 0;
    const next = (cur + 1) % 5;   // 跟随 -> 性能 -> 均衡 -> 节能 -> 省电 -> 跟随
    try {
      const r = await call("set_app_level", pkg, String(next));
      const val = String(r.value || "");
      const esc = pkg.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      const m = val.match(new RegExp(esc + ":([0-9])"));
      const got = m ? parseInt(m[1] as string, 10) : 0;
      if (got !== next) throw new Error("回读不一致");
      appLevels[pkg] = next;
      if (/^APP_PROFILES=/m.test(confText.main)) {
        confText.main = confText.main.replace(/^APP_PROFILES=.*$/m, "APP_PROFILES=" + val);
      } else {
        confText.main += "\nAPP_PROFILES=" + val + "\n";
      }
      const row = document.querySelector('.fx-optrow[data-pkg="' + CSS.escape(pkg) + '"]');
      if (row) {
        const btn = row.querySelector("button");
        if (btn) btn.textContent = APP_LEVEL_NAMES[next] || "跟随";
      }
    } catch (e) {
      FX.toast("档位写入失败：" + (e as Error).message, 3000);
    }
  }

  function buildAppRow(pkg: string): HTMLElement {
    const row = document.createElement("label");
    row.className = "fx-optrow";
    row.setAttribute("data-pkg", pkg);
    const txt = document.createElement("div");
    txt.className = "fx-optrow__text";
    const lbl = document.createElement("div");
    lbl.className = "fx-label";
    lbl.textContent = pkg;
    txt.appendChild(lbl);
    const lv = appLevels[pkg] || 0;
    const lvBtn = document.createElement("button");
    lvBtn.type = "button";
    lvBtn.className = "fx-btn fx-btn--tonal fx-btn--sm";
    lvBtn.textContent = APP_LEVEL_NAMES[lv] || "跟随";
    lvBtn.title = "点击切换性能档位";
    lvBtn.onclick = (e) => {
      e.preventDefault();
      e.stopPropagation();
      cycleAppLevel(pkg);
    };
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.checked = appsSel.has(pkg);
    cb.onchange = () => toggleApp(pkg, cb.checked);
    row.appendChild(txt);
    row.appendChild(lvBtn);
    row.appendChild(cb);
    return row;
  }

  function applyAppsFilter(card: Element): void {
    const q = (($("inAppSearch") as HTMLInputElement).value || "").trim().toLowerCase();
    card.querySelectorAll(".fx-optrow").forEach((row) => {
      const pkg = row.getAttribute("data-pkg") || "";
      (row as HTMLElement).style.display = (!q || pkg.toLowerCase().indexOf(q) >= 0) ? "" : "none";
    });
  }

  /** 列表只构建一次；搜索只切换 display，不重建 DOM（应用多时重建会卡） */
  function renderApps(): void {
    const host = $("appsHost");
    let card = host.querySelector(".fx-card");
    if (!card) {
      host.innerHTML = "";
      if (!appsAll.length) {
        FX.renderState(host, "empty", { title: "未读取到已安装应用" });
        return;
      }
      card = document.createElement("div");
      card.className = "fx-card fx-card--tight";
      appsAll.forEach((pkg) => card!.appendChild(buildAppRow(pkg)));
      host.appendChild(card);
    }
    applyAppsFilter(card);
  }

  async function toggleApp(pkg: string, on: boolean): Promise<void> {
    const next = new Set(appsSel);
    if (on) next.add(pkg); else next.delete(pkg);
    const val = Array.from(next).join(",");
    try {
      const r = await call("set_conf", "findingx.conf", "TARGET_APPS", val);
      if (String(r.value).trim() !== val.trim()) {
        throw new Error("回读不一致：" + r.value);
      }
      appsSel = next;
      if (/^TARGET_APPS=/m.test(confText.main)) {
        confText.main = confText.main.replace(/^TARGET_APPS=.*$/m, "TARGET_APPS=" + val);
      } else {
        confText.main += "\nTARGET_APPS=" + val + "\n";
      }
      $("appsCount").textContent = String(appsSel.size);
    } catch (e) {
      FX.toast("写入失败：" + (e as Error).message, 3000);
      const row = document.querySelector('.fx-optrow[data-pkg="' + CSS.escape(pkg) + '"]');
      if (row) {
        const cb = row.querySelector('input[type="checkbox"]') as HTMLInputElement | null;
        if (cb) cb.checked = appsSel.has(pkg);
      }
    }
  }

  function updateAppsButton(): void {
    const row = document.querySelector('.fx-confrow[data-key="TARGET_APPS"]');
    const btn = row && row.querySelector("button");
    if (btn) {
      btn.textContent = appsSel.size ? "已选 " + appsSel.size + " 个应用" : "选择应用";
    }
  }

  $("bAppsBack").addEventListener("click", () => {
    // 只有配置页真的加载过才保留表单；否则从应用页返回会是一片空白
    keepConfForm = !!(formMain || formSf);
    showPage("conf");
    updateAppsButton();
  });
  $("inAppSearch").addEventListener("input", renderApps);

  /* ---- 日志 ---- */
  let curLog = "fxd";
  let logErrOnly = false;
  document.querySelectorAll("[data-log]").forEach((b) => {
    b.addEventListener("click", () => {
      document.querySelectorAll("[data-log]").forEach((x) => {
        x.classList.remove("fx-on"); x.setAttribute("aria-pressed", "false");
      });
      b.classList.add("fx-on"); b.setAttribute("aria-pressed", "true");
      curLog = b.getAttribute("data-log") as string;
      loadLog();
    });
  });
  $("bLogMore").addEventListener("click", () => {
    const pre = document.querySelector("#logHost pre.fx-log");
    FX.menu($("bLogMore"), [
      {
        label: "复制日志",
        onSelect: async () => {
          if (!pre) { FX.toast(FX.t("log.empty"), 2000); return; }
          try { await navigator.clipboard.writeText(pre.textContent || ""); FX.toast(FX.t("settings.exported")); }
          catch (e) { FX.toast("复制失败", 2500); }
        },
      },
      { label: "仅看错误行", checked: logErrOnly, onSelect: () => { logErrOnly = !logErrOnly; loadLog(); } },
      { label: FX.t("log.refresh"), onSelect: () => loadLog() },
    ]);
  });

  let logCache = "";

  async function loadLog(): Promise<void> {
    const host = $("logHost");
    // 已有日志在显示时不重建：只换文本，避免每次切页/刷新闪一下
    const hasPre = !!host.querySelector("pre.fx-log");
    if (!hasPre) {
      host.innerHTML = "";
      host.appendChild(FX.stateView("loading", { title: FX.t("state.loading") }));
    }
    try {
      const j = await call("log", curLog);
      const text = FX.b64decode(j.b64);
      if (!text.trim()) {
        logCache = "";
        if (!hasPre) {
          host.innerHTML = "";
          host.appendChild(FX.stateView("empty", { title: FX.t("log.empty") }));
        }
        return;
      }
      logCache = text;
      renderLogText();
    } catch (e) {
      if (!hasPre) {
        FX.renderState(host, "error", { title: FX.t("state.error"), body: (e as Error).message, onRetry: loadLog });
      }
    }
  }

  /** 按错误过滤 + 关键词过滤渲染缓存内容；输入时不重新请求 */
  function renderLogText(): void {
    const host = $("logHost");
    let pre = host.querySelector("pre.fx-log") as HTMLPreElement | null;
    if (!pre) {
      host.innerHTML = "";
      pre = document.createElement("pre");
      pre.className = "fx-log";
      pre.tabIndex = 0;
      host.appendChild(pre);
    }
    let lines = (logCache || "").split("\n");
    if (logErrOnly) {
      lines = lines.filter((l) => /error|fail|错误|失败|EPERM|denied|超温/i.test(l));
    }
    const kwInput = $("inLogFilter") as HTMLInputElement | null;
    const kw = (kwInput && kwInput.value || "").trim().toLowerCase();
    if (kw) {
      lines = lines.filter((l) => l.toLowerCase().indexOf(kw) >= 0);
    }
    if (!lines.length) {
      pre.textContent = logErrOnly || kw ? "（无匹配行）" : "";
    } else {
      pre.textContent = lines.join("\n");
    }
  }

  const inLogFilter = $("inLogFilter") as HTMLInputElement | null;
  if (inLogFilter) {
    inLogFilter.addEventListener("input", () => {
      if (logCache) renderLogText();
    });
  }

  /* ---- FAQ ---- */
  function renderFaq(): void {
    const zh = [
      { q: "改了 SF 配置为什么没生效？", a: "debug.sf.* 属性只在 SurfaceFlinger 启动时读取一次，保存后需重启设备。" },
      { q: "停止引擎会改内核状态吗？", a: "停止即还原：ifas_enable / enable_gpu_policy / 频率上限都写回备份原值。" },
      { q: "守护崩溃了怎么办？", a: "启动时自动还原上次残留备份；也可手动执行 sh /data/adb/modules/findingx/bin/fx.sh recover。" },
      { q: "为什么默认关闭 GPU 事件？", a: "真机 PerfDog 实测（SOC 107.8℃、FPS STDEV 59.2）显示 GPU 事件流与厂商 HAL 在同一策略上互搏。1.1.2 起默认只用 CPU 通道。" },
    ];
    const en = [
      { q: "Why does my SF config change have no effect?", a: "debug.sf.* properties are read once when SurfaceFlinger starts; reboot after saving." },
      { q: "Does stopping the engine change kernel state?", a: "Stopping restores everything: ifas_enable, enable_gpu_policy and freq ceilings are written back from backup." },
      { q: "What if the daemon crashes?", a: "It restores leftover backups on next start. Manual fallback: sh /data/adb/modules/findingx/bin/fx.sh recover" },
      { q: "Why are GPU events off by default?", a: "PerfDog on-device data (SOC 107.8℃, FPS STDEV 59.2) showed our GPU event stream fighting the vendor HAL on the same policy. Since 1.1.2 only the CPU channel is used." },
    ];
    FX.accordion($("faqHost"), document.documentElement.lang.startsWith("zh") ? zh : en);
  }

  /* ---- 设置搜索 ---- */
  function wireSettingsSearch(): void {
    const input = $("inSettingsSearch") as HTMLInputElement | null;
    if (!input) return;
    FX.filterRows(input, "#page-settings .fx-optrow");
    input.addEventListener("input", () => {
      document.querySelectorAll("#page-settings .fx-card").forEach((card) => {
        const rows = card.querySelectorAll(".fx-optrow");
        const anyVisible = Array.from(rows).some((r) => !(r as HTMLElement).hidden);
        (card as HTMLElement).hidden = rows.length > 0 && !anyVisible;
      });
      document.querySelectorAll("#page-settings .fx-section").forEach((h) => {
        const card = h.nextElementSibling;
        if (card && card.classList.contains("fx-card")) (h as HTMLElement).hidden = (card as HTMLElement).hidden;
      });
      if (!input.value.trim()) {
        document.querySelectorAll("#page-settings .fx-card, #page-settings .fx-section")
          .forEach((el) => { (el as HTMLElement).hidden = false; });
      }
    });
  }

  /* ---- 无障碍 ---- */
  function wireA11y(): void {
    FX.clickable(document.querySelectorAll(".fx-accordion__head"));
  }

  /* ---- 启动 ---- */
  function boot(): void {
    FX.setLang((navigator.language || "zh").toLowerCase().startsWith("zh") ? "zh" : "en");
    bindSegGroups();
    syncSegState();
    applyUI();
    FX.syncNavbarHeight();
    renderTools();
    renderFaq();
    wireA11y();
    wireSettingsSearch();
    showPage("dash");
  }

  /* 旋转屏幕 / 改变窗口尺寸后底栏高度会变，重新测量 */
  window.addEventListener("resize", () => FX.syncNavbarHeight());

  document.addEventListener("visibilitychange", () => {
    if (document.hidden) stopDash();
    else if (curPage === "dash") startDash();
  });

  boot();

  (window as unknown as Record<string, unknown>).__fx = {
    refresh: refreshDash, call, loadConf, saveConf, loadLog,
    showPage,
    get S() { return S; },
    get state() { return lastState; },
  };
})();
