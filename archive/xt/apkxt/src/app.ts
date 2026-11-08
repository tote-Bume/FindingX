// Finding XT — 前端逻辑（TypeScript，tsc 编译为 assets/app.js）
// 依赖 window.AndroidBridge.execAsync（MainActivity 注入，su -c 执行）

(() => {
  "use strict";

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
  }
  interface KoInfo {
    ifas_enable?: string;
    enable_gpu_policy?: string;
    dev?: string;
  }
  interface Status {
    ok?: boolean;
    running?: boolean;
    version?: string;
    state?: FxState;
    ko?: KoInfo;
    env?: Record<string, number>;
  }
  interface BridgeData {
    errno?: number;
    stdout?: string;
    stderr?: string;
  }

  const $ = (id: string): HTMLElement => document.getElementById(id) as HTMLElement;
  const DATA = "/data/adb/modules/findingx";
  const WEBUI = "sh " + DATA + "/webui.sh ";

  let cur = "dash";
  let timer: number | null = null;
  let seq = 0;
  const wait: Record<string, (d: BridgeData | string) => void> = {};
  const conf: { main: string; sf: string } = { main: "", sf: "" };
  let confFile: "main" | "sf" = "main";
  let logCache = "";
  const fan = { en: false, lv: 0, busy: false };
  const last = { busy: -1, temp: -1, frames: -1, events: -1 };

  (window as unknown as { __fxExecCb: (id: string, data: BridgeData | string) => void }).__fxExecCb =
    (id: string, data: BridgeData | string): void => {
      const cb = wait[id];
      if (cb) {
        delete wait[id];
        cb(data);
      }
    };
  function b64(s: string): string {
    const bytes = new TextEncoder().encode(s);
    let bin = "";
    const CH = 0x8000;
    for (let i = 0; i < bytes.length; i += CH) {
      bin += String.fromCharCode.apply(null, Array.prototype.slice.call(bytes.subarray(i, i + CH)) as number[]);
    }
    return btoa(bin);
  }
  function b64d(s: string): string {
    if (!s) return "";
    const bin = atob(s);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    return new TextDecoder().decode(bytes);
  }

  function execSh(cmd: string): Promise<string> {
    const w = window as unknown as { AndroidBridge?: { execAsync?: (c: string, id: string) => void }; ksu?: { exec?: (c: string) => unknown } };
    if (w.AndroidBridge && typeof w.AndroidBridge.execAsync === "function") {
      return new Promise<string>((res, rej) => {
        const id = "e" + ++seq;
        wait[id] = (d) => {
          if (d && typeof d === "object") {
            if (d.errno === 0) res(String(d.stdout || ""));
            else rej(new Error(d.stderr || "退出码 " + d.errno));
          } else {
            res(String(d || ""));
          }
        };
        try {
          w.AndroidBridge!.execAsync!(cmd, id);
        } catch (e) {
          delete wait[id];
          rej(e);
        }
      });
    }
    if (w.ksu && typeof w.ksu.exec === "function") {
      const r = w.ksu.exec(cmd);
      return Promise.resolve(r).then((v) => {
        const o = v as BridgeData;
        if (v && typeof v === "object" && typeof o.errno === "number") {
          if (o.errno === 0) return String(o.stdout || "");
          throw new Error(o.stderr || "退出码 " + o.errno);
        }
        return String(v || "");
      });
    }
    return Promise.reject(new Error("未找到执行接口（需已安装 XT 模块）"));
  }

  function call(action: string, ...args: string[]): Promise<any> {
    let cmd = WEBUI + action;
    args.forEach((a) => {
      cmd += " '" + a + "'";
    });
    return execSh(cmd).then((out) => {
      const lines = String(out || "").trim().split(/\r?\n/).filter((s) => s.trim());
      for (let i = lines.length - 1; i >= 0; i--) {
        let j: any;
        try {
          j = JSON.parse(lines[i] as string);
        } catch (e) {
          continue;
        }
        if (j && typeof j === "object") {
          if (!j.ok) throw new Error(j.error || "后端返回失败");
          return j;
        }
      }
      throw new Error("后端未返回有效 JSON");
    });
  }

  function toast(msg: string, ms?: number): void {
    const t = $("toast");
    t.textContent = msg;
    t.classList.add("show");
    clearTimeout((t as any)._h);
    (t as any)._h = setTimeout(() => t.classList.remove("show"), ms || 2000);
  }

  /* ---------- 动画 ---------- */
  function pageEnter(el: HTMLElement): void {
    el.classList.remove("enter");
    void el.offsetWidth;
    el.classList.add("enter");
  }
  function pulse(el: HTMLElement, cls: string, ms: number): void {
    el.classList.remove(cls);
    void el.offsetWidth;
    el.classList.add(cls);
    clearTimeout((el as any)._h);
    (el as any)._h = setTimeout(() => el.classList.remove(cls), ms);
  }
  const GAUGE_R = 78;
  const GAUGE_C = 0.75 * 2 * Math.PI * GAUGE_R;
  function initTicks(): void {
    const g = document.getElementById("ticks");
    if (!g || g.children.length) return;
    const ns = "http://www.w3.org/2000/svg";
    for (let i = 0; i <= 36; i++) {
      const a = ((135 + (270 * i) / 36) * Math.PI) / 180;
      const line = document.createElementNS(ns, "line");
      line.setAttribute("x1", String(100 + 86 * Math.cos(a)));
      line.setAttribute("y1", String(100 + 86 * Math.sin(a)));
      line.setAttribute("x2", String(100 + 80 * Math.cos(a)));
      line.setAttribute("y2", String(100 + 80 * Math.sin(a)));
      if (i % 6 === 0) line.setAttribute("class", "major");
      g.appendChild(line);
    }
  }
  function setGauge(pct: number, hot: boolean): void {
    const p = Math.max(0, Math.min(100, pct));
    const arc = document.getElementById("gaugeArc") as SVGPathElement | null;
    if (!arc) return;
    arc.style.strokeDasharray = String(GAUGE_C);
    arc.style.strokeDashoffset = String(GAUGE_C * (1 - p / 100));
    const a = ((135 + (270 * p) / 100) * Math.PI) / 180;
    const x = 100 + GAUGE_R * Math.cos(a);
    const y = 100 + GAUGE_R * Math.sin(a);
    const knob = document.getElementById("gaugeKnob");
    const halo = document.getElementById("gaugeHalo");
    if (knob) {
      knob.setAttribute("cx", String(x));
      knob.setAttribute("cy", String(y));
    }
    if (halo) {
      halo.setAttribute("cx", String(x));
      halo.setAttribute("cy", String(y));
    }
    arc.classList.toggle("hot", hot);
  }

  function setText(el: HTMLElement, v: number | string, changed: boolean): void {
    const s = String(v);
    if (el.textContent !== s) {
      el.textContent = s;
      if (changed) pulse(el, "flash", 240);
    }
  }

  /* ---------- 页面切换 ---------- */
  function show(p: string): void {
    cur = p;
    ["dash", "conf", "log", "set", "manual"].forEach((k) => {
      const el = $("p-" + k);
      const on = k === p;
      if (on) {
        el.hidden = false;
        pageEnter(el);
      } else {
        el.hidden = true;
      }
    });
    document.querySelectorAll(".dock__btn").forEach((b) => {
      b.classList.toggle("is-on", b.getAttribute("data-p") === p);
    });
    const dockIdx = p === "manual" ? 3 : ["dash", "conf", "log", "set"].indexOf(p);
    const pill = $("pill");
    if (pill && dockIdx >= 0) pill.style.transform = "translateX(" + dockIdx * 100 + "%)";
    if (p === "dash") refreshDash();
    if (p === "conf") loadConf().catch((e) => toast("加载失败：" + (e as Error).message));
    if (p === "log") loadLog();
    if (p === "set") loadFan();
  }
  document.querySelectorAll(".dock__btn").forEach((b) => {
    b.addEventListener("click", () => show(b.getAttribute("data-p") as string));
  });

  /* ---------- 仪表盘 ---------- */
  function renderDash(j: Status): void {
    const st: FxState = j.state || {};
    const ko: KoInfo = j.ko || {};
    const env = j.env || {};
    const allOk = ["module", "backend", "fxd", "ifas", "root"].every((k) => env[k] === 1);
    $("dot").setAttribute("data-ok", allOk ? "1" : "0");
    const chip = $("chipState");
    chip.classList.toggle("is-ok", allOk);
    chip.classList.toggle("is-bad", !allOk);
    const verEl = document.getElementById("ver");
    if (j.version && verEl) verEl.textContent = "v" + j.version;
    $("sub").textContent = "已连接";
    $("hero-state").textContent = st.engaged
      ? "投递中 · tid " + (st.tid != null ? st.tid : "—")
      : j.running
        ? "引擎运行 · 待机"
        : "引擎已停止";

    setText($("v-busy"), st.busy != null ? st.busy : "—", st.busy !== last.busy);
    setText($("v-temp"), st.temp != null && st.temp >= 0 ? st.temp : "—", st.temp !== last.temp);
    setText($("v-frames"), st.frames != null ? st.frames : "—", st.frames !== last.frames);
    setText($("v-events"), st.events != null ? st.events : "—", st.events !== last.events);
    setText($("v-tid"), st.tid != null ? st.tid : "—", false);
    $("busHint").textContent =
      (st.engages != null ? st.engages : 0) + " / " + (st.releases != null ? st.releases : 0);
    const busy = st.busy != null ? st.busy : 0;
    setGauge(busy, !!st.overTemp);
    $("v-busy-label").textContent = st.engaged ? "负载 · 投递中" : "负载";
    last.busy = st.busy != null ? st.busy : -1;
    last.temp = st.temp != null ? st.temp : -1;
    last.frames = st.frames != null ? st.frames : -1;
    last.events = st.events != null ? st.events : -1;

    const kvs: [string, string, string, boolean][] = [
      ["dev", "perf_ioctl", ko.dev === "true" ? "存在" : "缺失", ko.dev === "true"],
      ["ie", "ifas_enable", ko.ifas_enable != null ? ko.ifas_enable : "—", ko.ifas_enable === "1"],
      ["egp", "GPU 策略", ko.enable_gpu_policy === "1" ? "已解锁" : ko.enable_gpu_policy || "—", ko.enable_gpu_policy === "1"],
      ["tid", "目标 tid", st.tid != null ? String(st.tid) : "—", st.tid != null && st.tid > 0],
      ["er", "engage / release", (st.engages != null ? st.engages : "—") + " / " + (st.releases != null ? st.releases : "—"), !!st.engaged],
      ["ceil", "频率上限", st.ceilingLow ? "已压制" : "原始", !st.ceilingLow],
    ];
    const grid = $("kvg");
    kvs.forEach((kv) => {
      const el = grid.querySelector('[data-k="' + kv[0] + '"]') as HTMLElement | null;
      if (!el) return;
      el.setAttribute("data-ok", kv[3] ? "1" : "0");
      (el.querySelector("em") as HTMLElement).textContent = kv[2];
    });

    const btn = $("b-engine");
    btn.textContent = j.running ? "停止引擎" : "启动引擎";
    btn.classList.toggle("primary", !j.running);
    $("note").textContent = st.overTemp ? "温度已达门控线，引擎暂停升频。" : "连接模块后开始投递帧事件。";
  }

  function refreshDash(): Promise<void> {
    return call("status")
      .then(renderDash)
      .catch((e) => {
        $("dot").setAttribute("data-ok", "0");
        $("sub").textContent = "未连接";
        $("note").textContent = (e as Error).message || String(e);
      });
  }

  function startDash(): void {
    if (timer) return;
    refreshDash();
    timer = window.setInterval(() => {
      if (cur === "dash" && !document.hidden) refreshDash();
    }, 2000);
  }

  $("b-refresh").addEventListener("click", () => {
    refreshDash();
  });
  $("b-engine").addEventListener("click", () => {
    const running = $("b-engine").textContent === "停止引擎";
    execSh("sh " + DATA + "/bin/fx.sh " + (running ? "stop" : "start"))
      .then(() => {
        toast(running ? "已停止" : "已启动");
        setTimeout(refreshDash, 600);
      })
      .catch((e) => toast("操作失败：" + (e as Error).message));
  });

  /* ---------- 配置 ---------- */
  interface ConfLine {
    raw: string;
    key?: string;
    padL?: string;
    eq?: string;
    padR?: string;
    val?: string;
  }
  function parseLines(text: string): ConfLine[] {
    return String(text)
      .replace(/\r\n/g, "\n")
      .split("\n")
      .map((raw) => {
        const m = raw.match(/^(\s*)([A-Z][A-Z0-9_]*)(\s*)=(\s*)(.*)$/);
        if (!m) return { raw };
        return { raw, key: m[2], padL: m[1], eq: m[3], padR: m[4], val: m[5] };
      });
  }
  function joinLines(lines: ConfLine[]): string {
    return lines
      .map((l) => (l.key ? (l.padL || "") + l.key + (l.eq || "") + "=" + (l.padR || "") + (l.val || "") : l.raw))
      .join("\n");
  }

  function loadConf(): Promise<void> {
    return call("all").then((j) => {
      conf.main = b64d(j.main);
      conf.sf = b64d(j.sf);
      renderConf();
    });
  }

  function renderConf(): void {
    const host = $("conf-list");
    const lines = parseLines(conf[confFile] || "");
    const rows = lines.filter((l) => !!l.key);
    host.innerHTML = "";
    if (!rows.length) {
      host.innerHTML = '<div class="empty">没有可编辑的配置项</div>';
      return;
    }
    const list = document.createElement("div");
    list.className = "list";
    rows.forEach((l) => {
      const row = document.createElement("div");
      row.className = "row";
      row.setAttribute("data-key", l.key as string);
      const t = document.createElement("div");
      t.className = "t";
      const b = document.createElement("b");
      b.textContent = l.key as string;
      t.appendChild(b);
      const v = document.createElement("span");
      v.className = "v";
      v.textContent = l.val || "";
      row.appendChild(t);
      row.appendChild(v);
      row.addEventListener("click", () => {
        if (row.querySelector("input")) return;
        const inp = document.createElement("input");
        inp.type = "text";
        inp.value = l.val || "";
        v.style.display = "none";
        row.appendChild(inp);
        inp.focus();
        inp.select();
        const commit = (): void => {
          inp.remove();
          v.style.display = "";
          const nv = inp.value.trim();
          if (nv === (l.val || "")) return;
          const file = confFile === "main" ? "findingx.conf" : "sf.conf";
          call("set_conf", file, l.key as string, b64(nv))
            .then(() => {
              l.val = nv;
              v.textContent = nv;
              row.classList.add("dirty");
              toast("已写入 " + (l.key as string), 1200);
              setTimeout(() => row.classList.remove("dirty"), 900);
            })
            .catch((e) => toast("写入失败：" + (e as Error).message));
        };
        inp.addEventListener("keydown", (e) => {
          if (e.key === "Enter") commit();
          if (e.key === "Escape") {
            inp.remove();
            v.style.display = "";
          }
        });
        inp.addEventListener("blur", commit);
      });
      list.appendChild(row);
    });
    host.appendChild(list);
  }

  document.querySelectorAll("#conf-tabs button").forEach((b) => {
    b.addEventListener("click", () => {
      confFile = b.getAttribute("data-f") === "sf" ? "sf" : "main";
      document.querySelectorAll("#conf-tabs button").forEach((x) => {
        x.classList.toggle("is-on", x === b);
      });
      renderConf();
    });
  });

  /* ---------- 日志 ---------- */
  function loadLog(): Promise<void> {
    return call("log", "all")
      .then((j) => {
        logCache = b64d(j.b64);
        renderLog();
      })
      .catch((e) => {
        logCache = "";
        $("logview").textContent = "加载失败：" + (e as Error).message;
      });
  }
  function renderLog(): void {
    const kw = (($("logfilter") as HTMLInputElement).value || "").trim().toLowerCase();
    let lines = logCache ? logCache.split("\n") : [];
    if (kw) lines = lines.filter((l) => l.toLowerCase().indexOf(kw) >= 0);
    $("logview").textContent = lines.length ? lines.join("\n") : logCache ? "（无匹配行）" : "暂无日志";
  }
  $("logfilter").addEventListener("input", renderLog);
  /* ---------- 设置 / 风扇 ---------- */
  function loadFan(): void {
    if (fan.busy) return;
    call("fan")
      .then((j) => {
        if (!j.supported) {
          ($("fan-t") as HTMLButtonElement).disabled = true;
          ($("fan-lv") as HTMLInputElement).disabled = true;
          $("fan-v").textContent = "无节点";
          return;
        }
        fan.en = String(j.enable) === "1";
        fan.lv = parseInt(j.level, 10) || 0;
        ($("fan-t") as HTMLInputElement).checked = fan.en;
        ($("fan-lv") as HTMLInputElement).value = String(fan.lv);
        $("fan-v").textContent = fan.en ? String(fan.lv) : "系统";
      })
      .catch(() => {
        /* 静默 */
      });
  }
  function applyFan(): void {
    if (fan.busy) return;
    fan.busy = true;
    call("fan_set", fan.en ? "1" : "0", String(fan.lv))
      .then((r) => {
        if (r && r.warn) toast("开关已生效，档位未写入");
        loadFan();
      })
      .catch((e) => toast("风扇写入失败：" + (e as Error).message))
      .then(() => {
        fan.busy = false;
      });
  }
  $("b-manual").addEventListener("click", () => show("manual"));
  $("b-manual-back").addEventListener("click", () => show("set"));

  $("fan-t").addEventListener("change", () => {
    fan.en = ($("fan-t") as HTMLInputElement).checked;
    applyFan();
  });
  $("fan-lv").addEventListener("change", () => {
    fan.lv = parseInt(($("fan-lv") as HTMLInputElement).value, 10) || 0;
    $("fan-v").textContent = fan.en ? String(fan.lv) : "系统";
    applyFan();
  });

  /* ---------- 启动 ---------- */
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && cur === "dash") refreshDash();
  });
  /* ---------- 界面风格（十套设计语言） ---------- */
  (() => {
    const sel = document.getElementById("uiStyle") as HTMLSelectElement | null;
    if (!sel) return;
    sel.value = localStorage.getItem("fx.ui") || "";
    const apply = (): void => {
      const id = sel.value;
      if (id) document.documentElement.dataset.ui = id;
      else delete document.documentElement.dataset.ui;
    };
    apply();
    sel.addEventListener("change", () => {
      localStorage.setItem("fx.ui", sel.value);
      apply();
      toast("已应用");
    });
  })();

  show("dash");
  startDash();
})();
