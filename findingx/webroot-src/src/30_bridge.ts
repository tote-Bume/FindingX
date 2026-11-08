/*
 * Finding XS - 后端桥（TypeScript 源：30_bridge.ts）
 *
 * 统一 KernelSU / APatch / WebUI-X / MMRL / 独立 APK 的 exec 差异，
 * 对外只暴露 call(action, ...args) 与 execSh(cmd)。
 */
const FXBridge = (function (): { call: (action: string, ...args: unknown[]) => Promise<any>; execSh: (cmd: string) => Promise<string> } {
  /* ---- ksu 桥 ----
   * 不同模块管理器的 exec 返回结构并不统一：
   *   KernelSU / APatch : {errno:number, stdout, stderr}
   *   WebUI-X / MMRL    : 可能给 {code} 或 {exitCode}，也可能直接给字符串
   * 旧实现只认 errno:number，在 Magisk 系 WebUI 里一律抛「返回异常」，
   * 表现为整页数据都是「—」。这里做宽容解析，并把无法识别时的原始
   * 返回序列化进错误信息，方便一眼看出对方到底给了什么。
   */
  function execBridges() {
    const out: Array<{ exec(cmd: string): unknown }> = [];
    for (const c of [window.ksu, window.MMRL, window.mmrl, window.wxc]) {
      if (c && typeof c.exec === "function" && out.indexOf(c) < 0) out.push(c);
    }
    // 独立 APK：原生桥用 su -c 执行，回调式异步；返回结构与 ksu.exec 一致
    if (window.AndroidBridge && typeof window.AndroidBridge.execAsync === "function") {
      if (!window.__fxExecWait) {
        window.__fxExecWait = {};
        window.__fxExecSeq = 0;
        window.__fxExecCb = (id, data) => {
          const cb = window.__fxExecWait![id];
          if (cb) {
            delete window.__fxExecWait![id];
            cb(data);
          }
        };
      }
      out.push({
        exec: (cmd) => new Promise((res) => {
          const id = "e" + (++window.__fxExecSeq!);
          window.__fxExecWait![id] = res;
          window.AndroidBridge!.execAsync(cmd, id);
        }),
      });
    }
    return out;
  }

  /** 单次调用，返回 {stdout} 或抛出。bridgeUnusable 标记表示“这个桥给的数据
   *  没法用”，调用方可以换下一个桥重试；普通错误（退出码非 0）不重试。 */
  async function execOnce(bridge, cmd) {
    let r = bridge.exec(cmd);
    if (r && typeof r.then === "function") r = await r;

    if (typeof r === "string") return r;
    if (r == null) {
      const e = new Error("执行接口返回空值（" + cmd + "）");
      (e as any).bridgeUnusable = true;
      throw e;
    }
    if (typeof r !== "object") {
      const e = new Error("执行接口返回 " + typeof r + "：" + String(r));
      (e as any).bridgeUnusable = true;
      throw e;
    }

    const code =
      typeof r.errno === "number" ? r.errno :
      typeof r.code === "number" ? r.code :
      typeof r.exitCode === "number" ? r.exitCode :
      null;
    const stdout = r.stdout != null ? String(r.stdout)
                 : r.output != null ? String(r.output) : "";
    const stderr = r.stderr != null ? String(r.stderr) : "";

    if (code === null) {
      if (stdout) return stdout;
      let raw;
      try { raw = JSON.stringify(r); } catch (e) { raw = String(r); }
      const e = new Error("执行接口返回结构无法识别：" + raw.slice(0, 200));
      (e as any).bridgeUnusable = true;
      throw e;
    }
    if (code !== 0) throw new Error(stderr.trim() || ("退出码 " + code));
    return stdout;
  }

  async function execSh(cmd) {
    const bridges = execBridges();
    if (!bridges.length) {
      throw new Error("未找到执行接口：请在 KernelSU / APatch / WebUI-X 等支持 webui 的管理器中打开本页");
    }
    let last: any = null;
    for (const b of bridges) {
      try {
        return await execOnce(b, cmd);
      } catch (e) {
        last = e;
        // 只有“桥不可用”才换下一个；命令本身失败（退出码非 0）立即上报，
        // 避免把有副作用的命令在其他桥上再执行一遍
        if (!e || !(e as any).bridgeUnusable) throw e;
      }
    }
    throw last;
  }
  /** 调用后端。args 原样作为独立参数传给 shell（内部负责加引号，
   *  调用方不要再自己拼引号——曾因此拼出 ''name' '55'' 导致命令错乱、
   *  保存静默失败却把脏标记清掉）。
   *  stdout 可能混入杂音（某些管理器把 stderr 合并进来），逐行从后往前试解析。 */
  async function call(action, ...args) {
    let cmd = "sh /data/adb/modules/findingx/webui.sh " + action;
    args.forEach((a) => { cmd += " '" + String(a) + "'"; });
    const out = await execSh(cmd);
    const lines = String(out || "").trim().split(/\r?\n/).filter((s) => s.trim());
    for (let i = lines.length - 1; i >= 0; i--) {
      let j;
      try { j = JSON.parse(lines[i]); } catch (e) { continue; }
      if (j && typeof j === "object") {
        if (!j.ok) throw new Error(j.error || "后端返回失败");
        return j;
      }
    }
    throw new Error("后端未返回有效 JSON（" + (lines.length ? lines[lines.length - 1].slice(0, 160) : "空输出") + "）");
  }

  return { call, execSh };
})();
