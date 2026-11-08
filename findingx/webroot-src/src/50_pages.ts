/*
 * Finding XS - 页面逻辑（TypeScript 源：50_pages.ts）
 *
 * 仪表盘轮询、配置读写、日志、设置、应用页与启动流程。
 * 依赖 20_core.ts 的 FX 与 30_bridge.ts 的 FXBridge。
 */
"use strict";
/* ================= 页面逻辑 ================= */
(function (FX: FxApi, FXBridge: { call: (action: string, ...args: unknown[]) => Promise<any>; execSh: (cmd: string) => Promise<string> }): void {
  const $ = (id: string): any => document.getElementById(id);
  const call = FXBridge.call;
  const CONF_SCHEMA = FXSchema.CONF_SCHEMA;
  const SF_SCHEMA = FXSchema.SF_SCHEMA;
  const PAGES = ["dash", "conf", "log", "settings", "apps"];

  let S = FX.loadSettings();
  let curPage = "dash";
  let dashTimer: ReturnType<typeof setInterval> | null = null;
  let ringRaf: number | null = null;
  let ringPct = 0, ringTarget = 0;
  let running = false;      // 守护是否在跑（决定按钮文案）
  let lastState: FxState | null = null;

  const applyUI = () => FX.applyAll(S);

  /* ---- 分段控件 ---- */
  function bindSegGroups() {
    document.querySelectorAll<HTMLElement>("[data-setting]").forEach((group) => {
      const key = group.getAttribute("data-setting") as string;
      group.querySelectorAll<HTMLElement>(".fx-seg__btn").forEach((btn) => {
        btn.addEventListener("click", () => {
          S[key] = btn.getAttribute("data-val");
          FX.saveSettings(S);
          if (key === "theme") FX.applyTheme(S, { revealFrom: btn });
          else applyUI();
          syncSegState();
        });
      });
    });
  }
  function syncSegState() {
    document.querySelectorAll<HTMLElement>("[data-setting]").forEach((group) => {
      const key = group.getAttribute("data-setting") as string;
      group.querySelectorAll<HTMLElement>(".fx-seg__btn").forEach((btn) => {
        btn.setAttribute("aria-pressed", String(S[key] === btn.getAttribute("data-val")));
      });
    });
  }

  /* ---- 风扇（/sys/kernel/fan/*） ---- */
  let fanEn = false, fanLv = 0, fanUnsupported = false, fanBusy = false;
  async function initFan() {
    if (fanBusy) return;
    try {
      const j = await call("fan");
      const tgl = $("fanToggle"), lv = $("fanLevel"), st = $("fanState");
      if (!tgl || !lv || !st) return;
      if (!j.supported) {
        fanUnsupported = true;
        tgl.disabled = true;
        lv.disabled = true;
        st.textContent = "本机无风扇节点";
        return;
      }
      fanEn = String(j.enable) === "1";
      fanLv = parseInt(j.level, 10) || 0;
      tgl.setAttribute("aria-checked", fanEn ? "true" : "false");
      lv.value = String(fanLv);
      st.textContent = (fanEn ? "手动 · 档位 " + fanLv : "系统接管") +
        (j.speed && j.speed !== "?" ? " · 转速 " + j.speed : "");
    } catch (e) { /* 后端不可用时保持静默 */ }
  }
  async function applyFan() {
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
      FX.toast("风扇写入失败：" + e.message, 3000);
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
    fanLv = parseInt($("fanLevel").value, 10) || 0;
    applyFan();
  });

  /* ---- 路由 ---- */
  let keepConfForm = false;   // 从二级页返回时保留表单，避免丢掉未保存的改动
  let confSaveFailUntil = 0;  // 保存失败后的冷却截止时间（毫秒），避免每次切页都重试
  const pageScroll = {};

  async function showPage(name) {
    if (!PAGES.includes(name)) name = "dash";
    const prev = curPage;
    if (prev && prev !== name) pageScroll[prev] = window.scrollY;
    curPage = name;
    PAGES.forEach((p) => { const el = $("page-" + p); if (el) el.hidden = p !== name; });
    document.querySelectorAll<HTMLElement>(".fx-navbtn").forEach((b) => {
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
  document.querySelectorAll<HTMLElement>(".fx-navbtn").forEach((b) => {
    b.addEventListener("click", () => showPage(b.getAttribute("data-page")));
  });
  $("bTopSettings").addEventListener("click", () => showPage("settings"));
  $("bDashRefresh").addEventListener("click", () => { refreshDash(); });

  // 内核通道折叠：默认只显示 3 行，其余收起
  // 环境入口：展开时才拉取并显示五项状态（模块 / 后端 / 引擎 / 内核 / 权限）
  const bEnv = document.getElementById("bEnv");
  const envBox = document.getElementById("envBox");
  if (bEnv && envBox) {
    bEnv.addEventListener("click", () => {
      const open = envBox.hidden;
      envBox.hidden = !open;
      bEnv.setAttribute("aria-expanded", open ? "true" : "false");
      if (open) refreshDash();
    });
  }
  function updateEnv(j) {
    const host = document.getElementById("envState");
    if (!host || !envBox || envBox.hidden) return;
    const env = j.env || {};
    host.querySelectorAll(".fx-kstate__item").forEach((el) => {
      const k = el.getAttribute("data-k") as string;
      const ok = env[k] === 1;
      el.setAttribute("data-ok", ok ? "1" : "0");
      const v = el.querySelector(".fx-kstate__v");
      if (v) v.textContent = ok ? "正常" : "缺失";
    });
  }

  const bKMore = document.getElementById("bKMore");
  if (bKMore) {
    bKMore.addEventListener("click", () => {
      const more = document.querySelectorAll<HTMLElement>('#kState .fx-kstate__item[data-more="1"]');
      if (!more.length) return;
      const open = more[0].hidden;
      more.forEach((el) => {
        el.hidden = !open;
        if (open) el.classList.add("fx-kstate__item--in");
      });
      bKMore.setAttribute("aria-expanded", open ? "true" : "false");
      const label = document.getElementById("bKMoreLabel");
      if (label) label.textContent = open ? "收起" : "展开更多";
    });
  }
  $("bSettingsBack").addEventListener("click", () => showPage("dash"));

  /* ---- 设置工具行 ---- */
  const TOOL_ICONS = {
    theme: '<svg viewBox="0 0 24 24"><path d="M12 3a9 9 0 1 0 9 9 9 9 0 0 0-9-9Zm0 16V5a7 7 0 0 1 0 14Z"/></svg>',
    wallpaper: '<svg viewBox="0 0 24 24"><path d="M4 4h16v16H4Zm2 2v8l3-3 3 3 3-4 3 4V6Z"/></svg>',
    navbar: '<svg viewBox="0 0 24 24"><path d="M3 15h18v6H3Zm0-12h18v6H3Z"/></svg>',
  };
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
      S = FX.loadSettings(); applyUI(); syncSegState(); FX.toast(FX.t("common.saved"));
    } else { FX.toast("JSON 无效", 2500); }
  });

  /* ---- 恢复默认 ---- */
  $("bSettingsReset").addEventListener("click", async () => {
    const ok = await FX.confirmDialog({ title: FX.t("settings.reset"), body: FX.t("settings.resetBody") });
    if (!ok) return;
    Object.keys(FX.DEFAULTS).forEach((k) => { S[k] = FX.DEFAULTS[k]; });
    FX.saveSettings(S);
    applyUI(); syncSegState();
    FX.toast(FX.t("common.saved"));
  });

  /* ---- 仪表盘 ---- */
  function stopDash() {
    if (dashTimer) { clearInterval(dashTimer); dashTimer = null; }
    if (ringRaf) { cancelAnimationFrame(ringRaf); ringRaf = null; }
  }
  function startDash() {
    // 幂等：已经在采样就不要重建定时器，否则每次切页都会多发一次 status
    if (dashTimer) { if (curPage === "dash" && !ringRaf) ringLoop(); return; }
    // 先让页面切过去再发请求（exec 在 WebUI 容器里是一次进程调用，同步排队会卡住首帧）
    setTimeout(refreshDash, 16);
    dashTimer = setInterval(refreshDash, 2000);
    if (curPage === "dash") ringLoop();
  }
  function ringLoop() {
    ringRaf = requestAnimationFrame(() => {
      const wave = $("ringWave");
      if (wave) {
        ringPct += (ringTarget - ringPct) * 0.08;
        wave.setAttribute("d", FX.waveRingPath(ringPct, performance.now()));
      }
      if (curPage === "dash" && ringRaf) ringLoop();
    });
  }

  const B = (cls, text) => { const s = document.createElement("span"); s.className = "fx-badge fx-badge--" + cls; s.textContent = text; return s; };
  function setBadge(id, cls, text) {
    const el = $(id);
    if (!el) return;
    el.className = "fx-badge fx-badge--" + cls;
    el.textContent = text;
  }

  function renderDash(j) {
    const st = j.state || {};
    lastState = st;
    running = !!j.running;
    const appVer = $("appVer");
    if (appVer) appVer.textContent = j.version ? "v" + j.version : "";

    setBadge("sRun", running ? "on" : "off", running ? "运行中" : "已停止");
    setBadge("sEng", st.engaged ? "primary" : "off", st.engaged ? FX.t("dash.delivering") : FX.t("dash.idle"));
    setBadge("sGate", st.overTemp ? "err" : "on", st.overTemp ? FX.t("dash.paused") : FX.t("dash.normal"));

    $("mTemp").innerHTML = (st.temp != null && st.temp >= 0 ? st.temp : "—") + '<small>℃</small>';
    // 温度上限来自 fxd 的 tempLimit：仪表盘直接显示，避免用户看不到门控阈值
    const tempKey = $("mTemp").parentElement!.querySelector(".fx-metric__k");
    if (tempKey) {
      tempKey.textContent = FX.t("dash.temp");
    }
    $("mCeil").textContent = st.ceilingLow ? FX.t("dash.ceilingLow") : FX.t("dash.ceilingOrig");
    $("mFrames").textContent = st.frames != null ? st.frames : "—";
    $("mEvents").textContent = st.events != null ? st.events : "—";
    const setRing = (id, pct) => {
      const el = $(id);
      if (el) el.style.setProperty("--pct", String(Math.max(0, Math.min(100, pct))));
    };
    setRing("rcTemp", st.temp >= 0 ? st.temp : 0);
    setRing("rcFrames", 66);
    setRing("rcEvents", 33);

    $("sTid").textContent = st.tid != null ? st.tid : "—";
    $("sEr").textContent = (st.engages != null ? st.engages : "—") + " / " + (st.releases != null ? st.releases : "—");
    $("sDev").textContent = j.ko.dev === "true" ? FX.t("dash.present") : FX.t("dash.absent");
    $("sIe").textContent = j.ko.ifas_enable;
    $("sEgp").textContent = j.ko.enable_gpu_policy === "1"
      ? "1 · " + FX.t("dash.unlocked") : j.ko.enable_gpu_policy;
    // 内核版本与刷入时识别的策略（customize.sh 写入）
    const sKern = $("sKern");
    if (sKern) sKern.textContent = (j.kernel || "?") + " · " + (j.kernelProfile || "?");
    // 徽章状态点：1 = 正常/启用，0 = 未启用/缺失
    const ks = $("kState");
    const setK = (k, ok) => {
      if (!ks) return;
      const el = ks.querySelector('[data-k="' + k + '"]');
      if (el) el.setAttribute("data-ok", ok ? "1" : "0");
    };
    setK("dev", j.ko.dev === "true");
    setK("ie", j.ko.ifas_enable === "1");
    setK("egp", j.ko.enable_gpu_policy === "1");
    setK("tid", st.tid != null && st.tid > 0);
    setK("er", !!st.engaged);
    setK("ceil", !st.ceilingLow);


    updateEnv(j);

    const busy = typeof st.busy === "number" ? st.busy : null;
    if (busy !== null) {
      ringTarget = Math.max(0, Math.min(100, busy)) / 100;
      $("ringVal").textContent = busy;
      $("ringSub").textContent = FX.t("dash.busy") + " · " +
        (st.engaged ? FX.t("dash.delivering") : FX.t("dash.idle"));
    } else {
      ringTarget = 0;
      $("ringVal").textContent = "—";
      $("ringSub").textContent = FX.t("dash.busy");
    }
  }

  let connFailStreak = 0;
  async function refreshDash() {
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
  function showConnError(e) {
    const box = $("connErr");
    if (!box) return;
    box.hidden = false;
    $("connErrMsg").textContent = e && e.message ? e.message : String(e);
    $("connErrDiag").textContent = diagnoseBridge();
  }
  function hideConnError() {
    const box = $("connErr");
    if (box && !box.hidden) box.hidden = true;
  }
  /** 把当前环境能看到的执行接口列举出来，便于判断是哪个管理器 */
  function diagnoseBridge() {
    const found: string[] = [];
    if (window.ksu && typeof window.ksu.exec === "function") found.push("ksu.exec");
    if (window.MMRL && typeof window.MMRL.exec === "function") found.push("MMRL.exec");
    if (window.mmrl && typeof window.mmrl.exec === "function") found.push("mmrl.exec");
    if (window.wxc && typeof window.wxc.exec === "function") found.push("wxc.exec");
    return found.length ? ("已检测到：" + found.join("、")) : "未检测到任何 exec 接口";
  }

  /* ---- 配置 ----
   * 表单视图为主：按 schema 渲染 24 个配置项，原地改值（保留注释与键顺序）。
   * 源码视图保留，用于查看注释原文或粘贴整份配置。
   */
  let confText = { main: "", sf: "" };
  let koParams = {};          // /sys/module/ifas/parameters 的实时值
  let formMain: FxConfForm | null = null, formSf: FxConfForm | null = null;

  function dirtyTotal() {
    return (formMain ? formMain.totalDirty : 0) + (formSf ? formSf.dirtyCount : 0);
  }

  function updateSaveBar() {
    const n = dirtyTotal();
    const bar = $("saveBar");
    if (!bar) return;
    bar.classList.toggle("fx-show", n > 0);
    bar.setAttribute("aria-hidden", n > 0 ? "false" : "true");
    $("saveBarText").textContent = n > 0 ? ("有 " + n + " 项改动未保存") : "";
    const st = $("confStatus");
    if (st) st.textContent = n > 0 ? "" : (confText.main ? "已同步" : "");
  }

  function buildForms() {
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

  function sectionLabel(text) {
    const h = document.createElement("h2");
    h.className = "fx-section";
    h.textContent = text;
    return h;
  }

  /** 拉取两份配置 + 内核参数。参数读不到时整组自动隐藏（不同 ko 参数集不同）。
   *  加序号防重入：快速切页会并发触发多次加载，旧请求的结果必须丢弃，
   *  否则会把刚渲染好的表单又重建一遍（表现为闪一下、更差的会卡顿）。 */
  let confLoadSeq = 0;
  async function loadConf() {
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
  function showLoadError(e) {
    FX.toast("加载失败：" + e.message, 3000);
    FX.renderState($("confFormHost"), "error", {
      title: FX.t("state.error"), body: e.message, onRetry: () => loadConf().catch(showLoadError),
    });
  }

  /** 保存：配置走文件，内核参数逐个写 sysfs（顺序写，失败单独报告） */
  async function saveConf(silent) {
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
    async function writeWhole(action, form, dirtySet, names) {
      if (!names.length) return;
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

    await writeWhole("save_main", formMain!, formMain!.dirtyKeys, mainKeys);
    await writeWhole("save_sf", formSf!, formSf!.dirtyKeys, sfKeys);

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

    document.querySelectorAll<HTMLElement>(".fx-confrow--dirty").forEach((r) => {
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

  $("bConfSave").addEventListener("click", saveConf);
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
  let appsAll = [];
  let appsSel = new Set();

  function appsValue() {
    const m = confText.main.match(/^TARGET_APPS=(.*)$/m);
    return m ? m[1].trim() : "";
  }

  async function loadApps() {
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
        title: FX.t("state.error"), body: e.message, onRetry: loadApps,
      });
      return;
    }
    renderApps();
  }

  /* ---- 应用级性能档位（0 = 跟随全局） ---- */
  let appLevels = {};   // pkg -> 0..4

  const APP_LEVEL_NAMES = { 0: "跟随", 1: "性能", 2: "均衡", 3: "节能", 4: "省电" };

  function parseAppProfiles() {
    const m = confText.main.match(/^APP_PROFILES=(.*)$/m);
    const map = {};
    if (m && m[1].trim()) {
      m[1].split(",").forEach((item) => {
        const parts = item.split(":");
        if (parts[0] && parts[0].trim()) {
          map[parts[0].trim()] = parseInt(parts[1], 10) || 0;
        }
      });
    }
    return map;
  }

  async function cycleAppLevel(pkg) {
    const cur = appLevels[pkg] || 0;
    const next = (cur + 1) % 5;   // 跟随 -> 性能 -> 均衡 -> 节能 -> 省电 -> 跟随
    try {
      const r = await call("set_app_level", pkg, String(next));
      const val = String(r.value || "");
      const esc = pkg.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      const m = val.match(new RegExp(esc + ":([0-9])"));
      const got = m ? parseInt(m[1], 10) : 0;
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
      FX.toast("档位写入失败：" + e.message, 3000);
    }
  }

  function buildAppRow(pkg) {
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

  function applyAppsFilter(card) {
    const q = ($("inAppSearch").value || "").trim().toLowerCase();
    card.querySelectorAll(".fx-optrow").forEach((row) => {
      const pkg = row.getAttribute("data-pkg") || "";
      row.style.display = (!q || pkg.toLowerCase().indexOf(q) >= 0) ? "" : "none";
    });
  }

  /** 列表只构建一次；搜索只切换 display，不重建 DOM（应用多时重建会卡） */
  function renderApps() {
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
      appsAll.forEach((pkg) => card.appendChild(buildAppRow(pkg)));
      host.appendChild(card);
    }
    applyAppsFilter(card);
  }

  async function toggleApp(pkg, on) {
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
      FX.toast("写入失败：" + e.message, 3000);
      const row = document.querySelector('.fx-optrow[data-pkg="' + CSS.escape(pkg) + '"]');
      if (row) {
        const cb = row.querySelector('input[type="checkbox"]');
        if (cb) (cb as HTMLInputElement).checked = appsSel.has(pkg);
      }
    }
  }

  function updateAppsButton() {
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
  document.querySelectorAll<HTMLElement>("[data-log]").forEach((b) => {
    b.addEventListener("click", () => {
      document.querySelectorAll<HTMLElement>("[data-log]").forEach((x) => {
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
          try { await navigator.clipboard.writeText(pre.textContent); FX.toast(FX.t("settings.exported")); }
          catch (e) { FX.toast("复制失败", 2500); }
        },
      },
      { label: "仅看错误行", checked: logErrOnly, onSelect: () => { logErrOnly = !logErrOnly; loadLog(); } },
      { label: FX.t("log.refresh"), onSelect: () => loadLog() },
    ]);
  });

  let logCache = "";

  async function loadLog() {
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
        FX.renderState(host, "error", { title: FX.t("state.error"), body: e.message, onRetry: loadLog });
      }
    }
  }

  /** 按错误过滤 + 关键词过滤渲染缓存内容；输入时不重新请求 */
  function renderLogText() {
    const host = $("logHost");
    let pre = host.querySelector("pre.fx-log");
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
    const kwInput = $("inLogFilter");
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

  const inLogFilter = $("inLogFilter");
  if (inLogFilter) {
    inLogFilter.addEventListener("input", () => {
      if (logCache) renderLogText();
    });
  }

  /* ---- FAQ ---- */
  function renderFaq() {
    const zh = [
      { q: "界面风格为什么每次都不一样？", a: "每次进入 WebUI 会从 60 套设计语言中随机挑一套（含默认），不再提供手动选择。" },
      { q: "改了 SF 配置为什么没生效？", a: "debug.sf.* 属性只在 SurfaceFlinger 启动时读取一次，保存后需重启设备。" },
      { q: "停止引擎会改内核状态吗？", a: "停止即还原：ifas_enable / enable_gpu_policy / 频率上限都写回备份原值。" },
      { q: "温度到多少会压频？", a: "默认不压（TEMP_LIMIT=0），温度交给系统热节流；需要保护时在配置里填回 TEMP_LIMIT 与 TEMP_STAGES。" },
      { q: "SF 通道要不要开？", a: "只有 6.18 内核的 ifas 模块带 0x4040672d，默认关闭；旧内核上该调用会直接失败。" },
      { q: "守护崩溃了怎么办？", a: "启动时自动还原上次残留备份；也可手动执行 sh /data/adb/modules/findingx/bin/fx.sh recover。" },
    ];
    const en = [
      { q: "Why does the UI style change every time?", a: "Each WebUI launch picks one of 60 design languages at random (default included). Manual selection was removed." },
      { q: "Why does my SF config change have no effect?", a: "debug.sf.* properties are read once when SurfaceFlinger starts; reboot after saving." },
      { q: "Does stopping the engine change kernel state?", a: "Stopping restores everything: ifas_enable, enable_gpu_policy and freq ceilings are written back from backup." },
      { q: "At what temperature does it throttle?", a: "None by default (TEMP_LIMIT=0) — the system thermal governor handles it. Fill in TEMP_LIMIT / TEMP_STAGES to re-enable." },
      { q: "Should I enable the SF channel?", a: "Only 6.18 kernels ship ifas with 0x4040672d. It stays off by default; older kernels fail the call." },
      { q: "What if the daemon crashes?", a: "It restores leftover backups on next start. Manual fallback: sh /data/adb/modules/findingx/bin/fx.sh recover" },
    ];
    FX.accordion($("faqHost"), document.documentElement.lang.startsWith("zh") ? zh : en);
  }

  /* ---- 配置页搜索：命中高级组时自动展开 ---- */
  function wireConfSearch() {
    const input = $("inConfSearch");
    const host = $("confFormHost");
    if (!input || !host) return;
    const apply = () => {
      const q = input.value.trim().toLowerCase();
      host.querySelectorAll(".fx-confrow").forEach((row) => {
        row.hidden = q !== "" && !row.textContent.toLowerCase().includes(q);
      });
      host.querySelectorAll("details.fx-adv").forEach((det) => {
        const any = Array.from(det.querySelectorAll(".fx-confrow")).some((r) => !(r as HTMLElement).hidden);
        det.open = q !== "" && any;
      });
      // 普通分组标题：整组没有可见行时一起隐藏
      host.querySelectorAll("h2.fx-section").forEach((h) => {
        let node = h.nextElementSibling;
        let any = false;
        while (node && !node.classList.contains("fx-section")) {
          if (node.matches && node.matches(".fx-card")) {
            if (node.querySelector(".fx-confrow:not([hidden])")) {
              any = true;
              break;
            }
          }
          node = node.nextElementSibling;
        }
        h.hidden = q !== "" && !any;
      });
    };
    input.addEventListener("input", apply);
    input.addEventListener("search", apply);
  }

  /* ---- 设置搜索 ---- */
  function wireSettingsSearch() {
    const input = $("inSettingsSearch");
    if (!input) return;
    FX.filterRows(input, "#page-settings .fx-optrow");
    input.addEventListener("input", () => {
      document.querySelectorAll<HTMLElement>("#page-settings .fx-card").forEach((card) => {
        const rows = card.querySelectorAll(".fx-optrow");
        const anyVisible = Array.from(rows).some((r) => !(r as HTMLElement).hidden);
        card.hidden = rows.length > 0 && !anyVisible;
      });
      document.querySelectorAll<HTMLElement>("#page-settings .fx-section").forEach((h) => {
        const card = h.nextElementSibling;
        if (card && card.classList.contains("fx-card")) h.hidden = (card as HTMLElement).hidden;
      });
      if (!input.value.trim()) {
        document.querySelectorAll<HTMLElement>("#page-settings .fx-card, #page-settings .fx-section")
          .forEach((el) => { el.hidden = false; });
      }
    });
  }

  /* ---- 无障碍 ---- */
  function wireA11y() {
    FX.clickable(document.querySelectorAll<HTMLElement>(".fx-accordion__head"));
  }

  /* ---- 启动 ---- */
  function boot() {
    FX.setLang((navigator.language || "zh").toLowerCase().startsWith("zh") ? "zh" : "en");
    // 每次进入随机一套界面风格（含默认，共 61 套）
    const UI_POOL = ["", "liquid-glass", "neumorphism", "neo-brutalism", "swiss-grid",
      "terminal", "editorial", "aurora-dark", "paper-sketch", "claymorphism",
      "cyberpunk-hud", "academic", "acid-yellow", "amber-crt", "amber-glass",
      "arctic-glass", "art-deco", "bauhaus", "blue-grid", "blueprint", "blush-soft",
      "botanical", "bubblegum", "chalkboard", "cloud-white", "cobalt-block",
      "concrete", "cosmic-aurora", "deep-sea", "editorial-grid", "glitch-rose",
      "hot-pink", "ice-blue", "kraft", "lavender", "lime-slab", "magenta-alert",
      "mint-cream", "mint-glass", "mono-brutal", "mono-grid", "nebula", "neon-grid",
      "newspaper", "obsidian-glass", "peach-fuzz", "phosphor-green", "pixel-8bit",
      "poetry", "red-alert", "red-grid", "retro-tv", "soft-slate", "solar-flare",
      "solarized", "sticky-notes", "stone-clay", "sunset-70s", "terminal-hud",
      "vaporwave", "vogue-serif"];
    document.documentElement.dataset.ui = UI_POOL[(Math.random() * UI_POOL.length) | 0];
    bindSegGroups();
    syncSegState();
    applyUI();
    FX.syncNavbarHeight();
    renderFaq();
    wireA11y();
    wireSettingsSearch();
    wireConfSearch();
    showPage("dash");
  }

  /* 旋转屏幕 / 改变窗口尺寸后底栏高度会变，重新测量 */
  window.addEventListener("resize", () => FX.syncNavbarHeight());

  document.addEventListener("visibilitychange", () => {
    if (document.hidden) stopDash();
    else if (curPage === "dash") startDash();
  });

  boot();

  window.__fx = {
    refresh: refreshDash, call, loadConf, saveConf, loadLog,
    showPage,
    get S() { return S; },
    get state() { return lastState; },
  };
})(FX, FXBridge);
