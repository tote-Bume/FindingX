/*
 * Finding X — :core:ui（TypeScript 7.0 迁移自 webroot/ui.js）
 *
 * 职责边界不变：
 *   - 设置持久化与主题应用（主题 / 动效 / 对比度 / 壁纸 / 底栏 / 头像）
 *   - 通用组件的行为部分（菜单、对话框、折叠面板、状态视图、Toast）
 *   - 无障碍辅助（aria 批量设置、键盘激活）
 *   - i18n（zh / en）与 b64 传输工具
 * 页面逻辑（仪表盘轮询、配置读写）在 app.ts。
 *
 * 编译目标：经典脚本（IIFE），产物直接替换 webroot/ui.js。
 */
"use strict";
(function (global) {
    /* ============ i18n ============ */
    const STRINGS = {
        zh: {
            "app.title": "Finding X",
            "nav.dash": "仪表盘", "nav.conf": "配置", "nav.log": "日志",
            "nav.chart": "数据", "nav.help": "说明",
            "dash.kernel": "内核通道", "dash.stats": "统计", "dash.state": "状态",
            "dash.frames": "已投递帧", "dash.events": "ioctl 事件",
            "dash.tid": "目标 tid", "dash.temp": "CPU 温度",
            "dash.engaged": "工作状态", "dash.gate": "温度门控", "dash.ceil": "频率上限",
            "dash.busy": "负载", "dash.delivering": "投递中", "dash.idle": "空闲",
            "dash.paused": "超温暂停", "dash.normal": "正常",
            "dash.ceilingLow": "已压制", "dash.ceilingOrig": "原始",
            "dash.present": "存在", "dash.absent": "缺失", "dash.unlocked": "已解锁",
            "chart.title": "实时数据", "chart.hint": "点“刷新”拉取最近采样",
            "chart.busy": "负载", "chart.temp": "温度",
            "chart.events": "事件速率", "chart.max": "最大", "chart.min": "最小",
            "chart.avg": "平均", "chart.std": "标准差", "chart.refresh": "刷新",
            "chart.stale": "本页数据来自 state.json，仅保留当前值；趋势需守护侧累积",
            "conf.main": "IFAS 引擎", "conf.sf": "SF 引擎",
            "conf.form": "表单", "conf.raw": "源码", "conf.discard": "放弃",
            "conf.reload": "重新加载", "conf.sfHint": "保存后需重启设备生效",
            "conf.mainHint": "守护 5s 内热加载",
            "log.type": "日志类型", "log.refresh": "刷新", "log.empty": "暂无日志",
            "settings.title": "设置", "settings.appearance": "外观",
            "settings.fan": "风扇", "settings.fan.enable": "风扇控制",
            "settings.fan.enable.desc": "关闭后交给系统温度曲线", "settings.fan.level": "转速档位",
            "settings.theme": "主题", "settings.theme.light": "浅色", "settings.fontSize": "字体大小", "settings.fontSize.desc": "只缩放文字", "settings.uiScale": "显示大小", "settings.uiScale.desc": "整体缩放界面", "settings.size.s": "小", "settings.size.m": "标准", "settings.size.l": "大", "settings.size.xl": "超大",
            "settings.theme.dark": "深色", "settings.theme.auto": "跟随系统",
            "settings.motion": "动效", "settings.motion.standard": "标准",
            "settings.motion.spring": "实验性",
            "settings.motion.desc": "更有阻尼、更有弹性的弹簧曲线",
            "settings.contrast": "对比度", "settings.contrast.high": "高",
            "settings.contrast.standard": "中", "settings.contrast.low": "低",
            "settings.wallpaper": "壁纸", "settings.wallpaper.pick": "选择图片",
            "settings.wallpaper.clear": "清除",
            "settings.wallpaper.desc": "文字色跟随壁纸明暗（4.5:1 保护）",
            "settings.navbar": "底栏", "settings.navbar.style": "风格",
            "settings.navbar.liquid": "液态玻璃", "settings.navbar.flat": "平铺", "settings.navbar.compact": "紧凑",
            "settings.navbar.rail": "侧栏", "settings.navbar.drawer": "抽屉",
            "settings.reset": "恢复默认设置", "settings.resetBody": "主题 / 动效 / 壁纸 / 头像将恢复默认。",
            "settings.export": "导出主题", "settings.import": "导入主题",
            "settings.exported": "已复制到剪贴板", "settings.importPh": "粘贴主题 JSON",
            "settings.back": "返回",
            "a11y.nav": "主导航", "a11y.settings": "打开设置", "a11y.back": "返回",
            "a11y.chart": "图表", "a11y.ring": "状态环",
            "a11y.loading": "加载中", "a11y.error": "加载失败",
            "common.cancel": "取消", "common.ok": "确定", "common.save": "保存",
            "common.saved": "已保存", "common.empty": "暂无内容",
            "common.refresh": "刷新", "common.close": "关闭", "common.dismiss": "知道了",
            "faq.title": "常见问题",
            "state.loading": "加载中…", "state.empty": "暂无数据",
            "state.error": "加载失败", "state.retry": "重试",
        },
        en: {
            "app.title": "Finding X",
            "nav.dash": "Dashboard", "nav.conf": "Config", "nav.log": "Logs",
            "nav.chart": "Metrics", "nav.help": "About",
            "dash.kernel": "Kernel channels", "dash.stats": "Statistics", "dash.state": "State",
            "dash.frames": "Frames delivered", "dash.events": "ioctl events",
            "dash.tid": "Target tid", "dash.temp": "CPU temp",
            "dash.engaged": "Work state", "dash.gate": "Thermal gate", "dash.ceil": "Freq ceiling",
            "dash.busy": "Load", "dash.delivering": "Delivering", "dash.idle": "Idle",
            "dash.paused": "Paused (hot)", "dash.normal": "Normal",
            "dash.ceilingLow": "Capped", "dash.ceilingOrig": "Original",
            "dash.present": "present", "dash.absent": "missing", "dash.unlocked": "unlocked",
            "chart.title": "Live metrics", "chart.hint": "Tap refresh to pull the latest sample",
            "chart.busy": "Load", "chart.temp": "Temp",
            "chart.events": "Event rate", "chart.max": "Max", "chart.min": "Min",
            "chart.avg": "Avg", "chart.std": "Std dev", "chart.refresh": "Refresh",
            "chart.stale": "Data comes from state.json (current values only); trends need daemon-side history",
            "conf.main": "IFAS engine", "conf.sf": "SF engine",
            "conf.form": "Form", "conf.raw": "Source", "conf.discard": "Discard",
            "conf.reload": "Reload", "conf.sfHint": "Requires a reboot to take effect",
            "conf.mainHint": "Hot-reloaded within 5s",
            "log.type": "Log source", "log.refresh": "Refresh", "log.empty": "No logs yet",
            "settings.title": "Settings", "settings.appearance": "Appearance",
            "settings.fan": "Fan", "settings.fan.enable": "Fan control",
            "settings.fan.enable.desc": "Off lets the system thermal curve take over",
            "settings.fan.level": "Speed level",
            "settings.theme": "Theme", "settings.theme.light": "Light", "settings.fontSize": "Font size", "settings.fontSize.desc": "Text only", "settings.uiScale": "Display size", "settings.uiScale.desc": "Scale the whole UI", "settings.size.s": "S", "settings.size.m": "M", "settings.size.l": "L", "settings.size.xl": "XL",
            "settings.theme.dark": "Dark", "settings.theme.auto": "System",
            "settings.motion": "Motion", "settings.motion.standard": "Standard",
            "settings.motion.spring": "Experimental",
            "settings.motion.desc": "Damped, bouncy spring curves",
            "settings.contrast": "Contrast", "settings.contrast.high": "High",
            "settings.contrast.standard": "Medium", "settings.contrast.low": "Low",
            "settings.wallpaper": "Wallpaper", "settings.wallpaper.pick": "Choose image",
            "settings.wallpaper.clear": "Clear",
            "settings.wallpaper.desc": "Ink follows wallpaper luminance (4.5:1)",
            "settings.navbar": "Navbar", "settings.navbar.style": "Style",
            "settings.navbar.liquid": "Liquid Glass", "settings.navbar.flat": "Flat", "settings.navbar.compact": "Compact",
            "settings.navbar.rail": "Rail", "settings.navbar.drawer": "Drawer",
            "settings.reset": "Reset to defaults", "settings.resetBody": "Theme, motion, wallpaper and avatar return to defaults.",
            "settings.export": "Export theme", "settings.import": "Import theme",
            "settings.exported": "Copied to clipboard", "settings.importPh": "Paste theme JSON",
            "settings.back": "Back",
            "a11y.nav": "Main navigation", "a11y.settings": "Open settings", "a11y.back": "Back",
            "a11y.chart": "Chart", "a11y.ring": "Status ring",
            "a11y.loading": "Loading", "a11y.error": "Failed to load",
            "common.cancel": "Cancel", "common.ok": "OK", "common.save": "Save",
            "common.saved": "Saved", "common.empty": "Nothing here yet",
            "common.refresh": "Refresh", "common.close": "Close", "common.dismiss": "Got it",
            "faq.title": "FAQ",
            "state.loading": "Loading…", "state.empty": "No data",
            "state.error": "Failed to load", "state.retry": "Retry",
        },
    };
    let lang = "zh";
    function t(key) {
        return STRINGS[lang]?.[key] ?? STRINGS.zh[key] ?? key;
    }
    function setLang(l) {
        lang = STRINGS[l] ? l : "zh";
        document.documentElement.lang = lang === "zh" ? "zh-CN" : "en";
        document.querySelectorAll("[data-i18n]").forEach((el) => {
            el.textContent = t(el.getAttribute("data-i18n"));
        });
        document.querySelectorAll("[data-i18n-ph]").forEach((el) => {
            el.placeholder = t(el.getAttribute("data-i18n-ph"));
        });
        document.querySelectorAll("[data-i18n-aria]").forEach((el) => {
            el.setAttribute("aria-label", t(el.getAttribute("data-i18n-aria")));
        });
    }
    /* ============ 设置 ============ */
    const SET_KEY = "fx.settings.v1";
    const DEFAULTS = {
        theme: "auto", motion: "standard", contrast: "standard",
        navbarStyle: "liquid", navIcons: "rounded",
        wallpaper: "", wallpaperAuto: true,
        fontScale: "1", uiScale: "0.9",
    };
    function loadSettings() {
        try {
            const raw = localStorage.getItem(SET_KEY);
            if (raw)
                return Object.assign({}, DEFAULTS, JSON.parse(raw));
        }
        catch (e) { /* 隐私模式 / 配额满 */ }
        return Object.assign({}, DEFAULTS);
    }
    function saveSettings(s) {
        try {
            localStorage.setItem(SET_KEY, JSON.stringify(s));
            return true;
        }
        catch (e) {
            return false;
        }
    }
    function exportTheme() {
        const s = loadSettings();
        return JSON.stringify({
            theme: s.theme, contrast: s.contrast, motion: s.motion,
            navbarStyle: s.navbarStyle, navIcons: s.navIcons,
        });
    }
    function importTheme(json) {
        try {
            const o = JSON.parse(json);
            const s = loadSettings();
            if (o.theme && ["light", "dark", "auto"].includes(o.theme))
                s.theme = o.theme;
            if (o.contrast && ["high", "standard", "low"].includes(o.contrast))
                s.contrast = o.contrast;
            if (o.motion && ["standard", "spring"].includes(o.motion))
                s.motion = o.motion;
            s.navbarStyle = "liquid";
            if (o.navIcons)
                s.navIcons = o.navIcons;
            saveSettings(s);
            return true;
        }
        catch (e) {
            return false;
        }
    }
    /* ============ 主题 ============ */
    function prefersDark() {
        return !!(window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches);
    }
    function resolvedTheme(s) {
        return s.theme === "auto" ? (prefersDark() ? "dark" : "light") : s.theme;
    }
    /** 圆形揭示：以触发元素为圆心，旧底色盖住 → 切主题 → 扩散消失 */
    function revealSwap(applyFn, originEl) {
        const reduced = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
        if (reduced || !originEl) {
            applyFn();
            return;
        }
        const rect = originEl.getBoundingClientRect();
        const cx = rect.left + rect.width / 2;
        const cy = rect.top + rect.height / 2;
        const r = Math.hypot(Math.max(cx, innerWidth - cx), Math.max(cy, innerHeight - cy));
        const layer = document.createElement("div");
        layer.className = "fx-reveal";
        const oldBg = getComputedStyle(document.documentElement).getPropertyValue("--m3-surface").trim();
        layer.style.cssText = `left:${cx}px;top:${cy}px;width:${r * 2}px;height:${r * 2}px;background:${oldBg}`;
        document.body.appendChild(layer);
        requestAnimationFrame(() => {
            layer.classList.add("fx-run");
            setTimeout(applyFn, 90);
            setTimeout(() => layer.remove(), 720);
        });
    }
    function applyTheme(s, opts) {
        const root = document.documentElement;
        const apply = () => {
            root.setAttribute("data-theme", resolvedTheme(s));
            root.setAttribute("data-contrast", s.contrast);
            root.setAttribute("data-motion", s.motion);
            applyWallpaper(s);
        };
        if (opts && opts.revealFrom)
            revealSwap(apply, opts.revealFrom);
        else
            apply();
    }
    /* ============ 壁纸：亮度自适应 + 4.5:1 ============ */
    function imageLuminance(img) {
        const c = document.createElement("canvas");
        c.width = 32;
        c.height = 32;
        const ctx = c.getContext("2d");
        ctx.drawImage(img, 0, 0, 32, 32);
        const d = ctx.getImageData(0, 0, 32, 32).data;
        let sum = 0;
        for (let i = 0; i < d.length; i += 4) {
            sum += 0.2126 * (d[i] ?? 0) + 0.7152 * (d[i + 1] ?? 0) + 0.0722 * (d[i + 2] ?? 0);
        }
        return sum / (d.length / 4);
    }
    const LIGHT_INK = 0.93;
    function relLum(v255) {
        const v = v255 / 255;
        return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
    }
    function contrastRatio(a, b) {
        const [hi, lo] = a > b ? [a, b] : [b, a];
        return (hi + 0.05) / (lo + 0.05);
    }
    /** 亮壁纸用深字、暗壁纸用浅字；浅字时自动加深遮罩直到 ≥4.5:1 */
    function wallpaperAdapt(img, auto) {
        const root = document.documentElement;
        const wall = relLum(imageLuminance(img));
        if (!auto) {
            root.removeAttribute("data-wallpaper");
            root.style.removeProperty("--m3-wallpaper-scrim");
            return { wall, scrimAlpha: null };
        }
        let scrimAlpha;
        if (wall > 0.5) {
            root.setAttribute("data-wallpaper", "light");
            scrimAlpha = 0.08;
        }
        else {
            root.setAttribute("data-wallpaper", "dark");
            const need = (LIGHT_INK + 0.05) / 4.5 - 0.05;
            scrimAlpha = wall > need ? 1 - need / Math.max(wall, 0.001) : 0;
            scrimAlpha = Math.min(0.75, Math.max(0.12, scrimAlpha));
        }
        root.style.setProperty("--m3-wallpaper-scrim", scrimAlpha.toFixed(3));
        return { wall, scrimAlpha, ratio: contrastRatio(LIGHT_INK, wall * (1 - scrimAlpha)) };
    }
    function applyWallpaper(s) {
        const wp = document.querySelector(".fx-wallpaper");
        const root = document.documentElement;
        if (!s.wallpaper) {
            if (wp)
                wp.style.backgroundImage = "";
            root.removeAttribute("data-wallpaper");
            root.style.removeProperty("--m3-wallpaper-scrim");
            return;
        }
        if (wp)
            wp.style.backgroundImage = `url("${s.wallpaper}")`;
        const img = new Image();
        img.onload = () => wallpaperAdapt(img, s.wallpaperAuto);
        img.onerror = () => root.removeAttribute("data-wallpaper");
        img.src = s.wallpaper;
    }
    function pickWallpaper(cb) {
        const input = document.createElement("input");
        input.type = "file";
        input.accept = "image/*";
        input.onchange = () => {
            const f = input.files && input.files[0];
            if (!f)
                return;
            const r = new FileReader();
            r.onload = () => {
                const img = new Image();
                img.onload = () => {
                    const scale = Math.min(1, 1080 / img.width);
                    const c = document.createElement("canvas");
                    c.width = Math.round(img.width * scale);
                    c.height = Math.round(img.height * scale);
                    c.getContext("2d").drawImage(img, 0, 0, c.width, c.height);
                    let url;
                    try {
                        url = c.toDataURL("image/jpeg", 0.82);
                    }
                    catch (e) {
                        url = r.result;
                    }
                    cb(url);
                };
                img.src = r.result;
            };
            r.readAsDataURL(f);
        };
        input.click();
    }
    /* ============ 底栏 ============ */
    const NAV_ICONS = {
        rounded: {
            dash: "M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2Zm0 18a8 8 0 1 1 8-8 8 8 0 0 1-8 8Zm0-13a5 5 0 1 0 5 5 5 5 0 0 0-5-5Zm0 8a3 3 0 1 1 3-3 3 3 0 0 1-3 3Z",
            conf: "M19.4 13a7.6 7.6 0 0 0 0-2l2-1.5a.5.5 0 0 0 .1-.7l-2-3.4a.5.5 0 0 0-.6-.2l-2.3 1a7.4 7.4 0 0 0-1.7-1L14.5 2.4A.5.5 0 0 0 14 2h-4a.5.5 0 0 0-.5.4L9 5.2a7.4 7.4 0 0 0-1.7 1l-2.3-1a.5.5 0 0 0-.6.2l-2 3.4a.5.5 0 0 0 .1.7L4.6 11a7.6 7.6 0 0 0 0 2l-2 1.5a.5.5 0 0 0-.1.7l2 3.4a.5.5 0 0 0 .6.2l2.3-1a7.4 7.4 0 0 0 1.7 1l.5 2.8a.5.5 0 0 0 .5.4h4a.5.5 0 0 0 .5-.4l.5-2.8a7.4 7.4 0 0 0 1.7-1l2.3 1a.5.5 0 0 0 .6-.2l2-3.4a.5.5 0 0 0-.1-.7ZM12 15a3 3 0 1 1 3-3 3 3 0 0 1-3 3Z",
            log: "M5 3a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2Zm0 4h14v12H5Zm2 2h10v2H7Zm0 4h7v2H7Z",
            chart: "M3 21V9h4v12H3Zm7 0V3h4v18h-4Zm7 0v-8h4v8h-4Z",
            settings: "M12 4a4 4 0 1 1-4 4 4 4 0 0 1 4-4Zm0 12c3.3 0 8 1.7 8 4v2H4v-2c0-2.3 4.7-4 8-4Z",
        },
        cute: {
            dash: "M12 3a9 9 0 0 1 9 9 9 9 0 0 1-9 9 9 9 0 0 1-9-9 9 9 0 0 1 9-9Zm0 3a6 6 0 0 0-6 6 6 6 0 0 0 6 6 6 6 0 0 0 6-6 6 6 0 0 0-6-6Zm-2 3.5A1.8 1.8 0 1 1 10 14a1.8 1.8 0 0 1 0-3.5Zm4 0A1.8 1.8 0 1 1 14 14a1.8 1.8 0 0 1 0-3.5Zm-2 4.5a3.2 3.2 0 0 0 3.2 2.6H8.8A3.2 3.2 0 0 0 12 14Z",
            conf: "M12 3l1.2 2.6 2.6-1.2.4 2.8 2.8-.4-.3 2.9 2.3 1.6-1.9 2.1 1.2 2.6-2.8.7v2.9l-2.9.1L14 21l-2-1.5L10 21l-1.6-2.3-2.9-.1v-2.9l-2.8-.7 1.2-2.6L2 10.6l2.3-1.6-.3-2.9 2.8.4.4-2.8L10 5.8 12 3Zm0 5.5a3.5 3.5 0 1 0 3.5 3.5A3.5 3.5 0 0 0 12 8.5Z",
            log: "M6 4h10a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3Zm0 4v10h10V8Zm2 2h6v2H8Zm0 4h4v2H8Z",
            chart: "M4 20V10h3v10H4Zm5 0V4h3v16H9Zm5 0v-7h3v7h-3Zm5 0V8h3v12h-3Z",
            settings: "M12 5a3.5 3.5 0 1 1-3.5 3.5A3.5 3.5 0 0 1 12 5Zm0 8c3.6 0 7.5 1.9 7.5 4.2V20h-15v-2.8C4.5 14.9 8.4 13 12 13Z",
        },
        classic: {
            dash: "M3 13h4v-2H3v2Zm3-6v6h2V7H6Zm4 10h2V3h-2v14Zm4-12v8h2V5h-2Zm4 6v4h2v-4h-2Z",
            conf: "M3 17h18v2H3v-2Zm3-4h12v2H6v-2Zm3-4h6v2H9V7Zm3-4v2h0V3Z",
            log: "M3 5h18v2H3V5Zm0 6h18v2H3v-2Zm0 6h12v2H3v-2Z",
            chart: "M3 19h2V9H3v10Zm5 0h2V5H8v14Zm5 0h2v-6h-2v6Zm5 0h2v-9h-2v9Z",
            settings: "M12 3h2v4h-2V3Zm0 14h2v4h-2v-4ZM3 11h4v2H3v-2Zm14 0h4v2h-4v-2Zm-2-8h4v4h-4V3Z",
        },
    };
    function applyNavbar(s) {
        s.navbarStyle = "liquid";
        const nav = document.querySelector(".fx-navbar");
        if (nav) {
            nav.setAttribute("data-style", s.navbarStyle);
            nav.setAttribute("data-icons", s.navIcons);
            const set = NAV_ICONS[s.navIcons] ?? NAV_ICONS.rounded ?? {};
            nav.querySelectorAll(".fx-navbtn").forEach((btn) => {
                const page = btn.getAttribute("data-page");
                const path = btn.querySelector("svg path");
                const d = page ? set[page] : undefined;
                if (page && path && d)
                    path.setAttribute("d", d);
            });
        }
        document.querySelectorAll("[data-navicons]").forEach((el) => {
            el.setAttribute("aria-pressed", String(el.getAttribute("data-navicons") === s.navIcons));
        });
        // 侧栏风格需要给内容让出横向空间，用 body 属性驱动 CSS
        document.body.setAttribute("data-navbar-style", s.navbarStyle);
        // 切换风格后布局会变，等一帧再量高度
        requestAnimationFrame(syncNavbarHeight);
    }
    /** 实测底栏高度写入 CSS 变量，供 body 底部留白使用。
     *  不同风格（pill / drawer / rail 等）高度差别很大，写死数值必然遮住内容。 */
    function syncNavbarHeight() {
        const nav = document.querySelector(".fx-navbar");
        if (!nav)
            return;
        const h = Math.ceil(nav.getBoundingClientRect().height);
        if (h > 0)
            document.documentElement.style.setProperty("--fx-navbar-h", h + "px");
    }
    function syncNavbarVisibility() {
        const nav = document.querySelector(".fx-navbar");
        if (!nav)
            return;
        // 只按「可见的」沉浸页判断：hidden 的 section 仍在 DOM 里
        const immersive = !!document.querySelector("[data-immersive='true']:not([hidden])");
        nav.classList.toggle("fx-hidden", immersive);
    }
    /* ============ Toast ============ */
    let toastEl = null;
    let toastTimer = undefined;
    function toast(msg, ms) {
        if (!toastEl) {
            toastEl = document.createElement("div");
            toastEl.className = "fx-toast";
            toastEl.setAttribute("role", "status");
            toastEl.setAttribute("aria-live", "polite");
            document.body.appendChild(toastEl);
        }
        toastEl.textContent = msg;
        toastEl.classList.add("fx-show");
        clearTimeout(toastTimer);
        toastTimer = window.setTimeout(() => toastEl?.classList.remove("fx-show"), ms || 1800);
    }
    /* ============ 对话框 ============ */
    function dialog(opts) {
        return new Promise((resolve) => {
            const scrim = document.createElement("div");
            scrim.className = "fx-dialog-scrim";
            const dlg = document.createElement("div");
            dlg.className = "fx-dialog";
            dlg.setAttribute("role", "alertdialog");
            dlg.setAttribute("aria-modal", "true");
            const title = document.createElement("h2");
            title.className = "fx-dialog__title";
            title.textContent = opts.title || "";
            const body = document.createElement("p");
            body.className = "fx-body fx-dialog__body";
            body.textContent = opts.body || "";
            const actions = document.createElement("div");
            actions.className = "fx-dialog__actions";
            const close = (val) => {
                scrim.classList.remove("fx-open");
                setTimeout(() => scrim.remove(), 320);
                resolve(val);
            };
            if (opts.cancel !== null) {
                const no = document.createElement("button");
                no.className = "fx-btn fx-btn--ghost fx-btn--sm";
                no.textContent = opts.cancel || t("common.cancel");
                no.onclick = () => close(false);
                actions.appendChild(no);
            }
            const yes = document.createElement("button");
            yes.className = "fx-btn fx-btn--filled fx-btn--sm";
            yes.textContent = opts.ok || t("common.ok");
            yes.onclick = () => close(true);
            actions.appendChild(yes);
            dlg.append(title);
            if (opts.body)
                dlg.append(body);
            if (opts.content)
                dlg.append(opts.content);
            dlg.append(actions);
            scrim.appendChild(dlg);
            document.body.appendChild(scrim);
            requestAnimationFrame(() => scrim.classList.add("fx-open"));
            scrim.addEventListener("click", (e) => { if (e.target === scrim)
                close(false); });
            dlg.addEventListener("keydown", (e) => { if (e.key === "Escape")
                close(false); });
            yes.focus();
        });
    }
    const confirmDialog = (o) => dialog(Object.assign({ cancel: null }, o));
    /* ============ 菜单 ============ */
    /** 在 anchorEl 旁弹出菜单；items: [{label, checked, onSelect}] */
    function menu(anchorEl, items) {
        /*
         * 定位策略：fixed + 锚点实测坐标。
         * 旧实现把 .fx-menu-wrap 插进锚点的父节点——而父节点是 flex 容器
         * （日志页的 .fx-inline），插入一个 inline-block 会参与 flex 布局并挤动
         * 兄弟元素，菜单（absolute 相对它定位）于是跟着漂移。
         * 现在 pop 直接挂在 body 下，只按锚点的 getBoundingClientRect 定位，
         * 不改变文档流，滚动/布局变化时跟随重算。
         */
        const pop = document.createElement("div");
        pop.className = "fx-menu";
        pop.setAttribute("role", "menu");
        let closed = false;
        const close = () => {
            if (closed)
                return;
            closed = true;
            pop.classList.remove("fx-open");
            document.removeEventListener("click", onDocClick, true);
            window.removeEventListener("scroll", place, true);
            window.removeEventListener("resize", place);
            setTimeout(() => pop.remove(), 300);
        };
        const onDocClick = (e) => {
            if (!pop.contains(e.target) && !anchorEl.contains(e.target))
                close();
        };
        items.forEach((it) => {
            const btn = document.createElement("button");
            btn.className = "fx-menu__item";
            btn.setAttribute("role", "menuitem");
            if (it.checked !== undefined)
                btn.setAttribute("aria-checked", String(!!it.checked));
            btn.textContent = it.label;
            btn.onclick = () => { close(); if (it.onSelect)
                it.onSelect(); };
            pop.appendChild(btn);
        });
        /** 按锚点实时位置摆放；超出视口时向内侧收 */
        function place() {
            const r = anchorEl.getBoundingClientRect();
            pop.style.visibility = "hidden";
            document.body.appendChild(pop);
            const pw = pop.offsetWidth || 168;
            const ph = pop.offsetHeight || 160;
            const gap = 6;
            let left = r.right - pw; // 右对齐锚点
            if (left < 8)
                left = 8; // 左边越界
            if (left + pw > innerWidth - 8)
                left = innerWidth - 8 - pw;
            let top = r.bottom + gap; // 默认向下展开
            if (top + ph > innerHeight - 8) { // 下方空间不够则向上
                top = r.top - gap - ph;
                if (top < 8)
                    top = 8;
            }
            pop.style.left = Math.round(left) + "px";
            pop.style.top = Math.round(top) + "px";
            pop.style.visibility = "";
        }
        place();
        window.addEventListener("scroll", place, true);
        window.addEventListener("resize", place);
        requestAnimationFrame(() => {
            pop.classList.add("fx-open");
            document.addEventListener("click", onDocClick, true);
        });
        return { close };
    }
    /* ============ 折叠面板 ============ */
    /** 渲染 FAQ 式折叠列表到 container；items: [{q, a}] */
    function accordion(container, items) {
        container.innerHTML = "";
        const list = document.createElement("div");
        list.className = "fx-accordion";
        items.forEach((it) => {
            const row = document.createElement("div");
            row.className = "fx-accordion__item";
            row.setAttribute("aria-expanded", "false");
            const head = document.createElement("button");
            head.className = "fx-accordion__head";
            head.type = "button";
            const q = document.createElement("span");
            q.textContent = it.q;
            const icon = document.createElement("span");
            icon.className = "fx-accordion__icon";
            icon.setAttribute("aria-hidden", "true");
            icon.textContent = "▾";
            head.append(q, icon);
            const panel = document.createElement("div");
            panel.className = "fx-accordion__panel";
            const inner = document.createElement("div");
            const body = document.createElement("div");
            body.className = "fx-accordion__body";
            body.textContent = it.a;
            inner.appendChild(body);
            panel.appendChild(inner);
            head.onclick = () => {
                const open = row.getAttribute("aria-expanded") === "true";
                row.setAttribute("aria-expanded", String(!open));
                head.setAttribute("aria-expanded", String(!open));
            };
            head.setAttribute("aria-expanded", "false");
            row.append(head, panel);
            list.appendChild(row);
        });
        container.appendChild(list);
    }
    /* ============ 状态视图 ============ */
    /** kind: "loading" | "empty" | "error" */
    function stateView(kind, opts) {
        const o = opts || {};
        const box = document.createElement("div");
        box.className = "fx-state";
        box.setAttribute("role", kind === "error" ? "alert" : "status");
        if (kind === "loading") {
            const sp = document.createElement("div");
            sp.className = "fx-spinner";
            sp.setAttribute("aria-hidden", "true");
            box.appendChild(sp);
        }
        const title = document.createElement("div");
        title.className = "fx-state__title";
        title.textContent = o.title || t("state." + kind) || "";
        box.appendChild(title);
        if (o.body) {
            const b = document.createElement("div");
            b.className = "fx-state__body";
            b.textContent = o.body;
            box.appendChild(b);
        }
        if (kind === "error" && o.onRetry) {
            const btn = document.createElement("button");
            btn.className = "fx-btn fx-btn--tonal fx-btn--sm fx-mt2";
            btn.textContent = o.retryLabel || t("state.retry");
            btn.onclick = o.onRetry;
            box.appendChild(btn);
        }
        return box;
    }
    function renderState(container, kind, opts) {
        container.innerHTML = "";
        container.appendChild(stateView(kind, opts));
    }
    /* ============ 搜索过滤 ============ */
    /** 订阅搜索框输入，对 rows 做包含匹配过滤 */
    function filterRows(input, selector, getText) {
        const apply = () => {
            const q = input.value.trim().toLowerCase();
            document.querySelectorAll(selector).forEach((row) => {
                const txt = getText ? getText(row) : row.textContent;
                row.hidden = q !== "" && !String(txt).toLowerCase().includes(q);
            });
        };
        input.addEventListener("input", apply);
        input.addEventListener("search", apply);
        return apply;
    }
    /* ============ 无障碍 ============ */
    /** 给一组元素统一添加键盘激活（Enter / Space）
     *  接受 Array / NodeList / HTMLCollection / 单个元素——
     *  注意不能用 Array.isArray 判断，NodeList 会返回 false 而被整体包成单元素数组。 */
    function clickable(els) {
        let list;
        if (!els)
            return;
        if (els.nodeType === 1)
            list = [els];
        else if (typeof els.forEach === "function")
            list = Array.from(els);
        else if (Array.isArray(els))
            list = els;
        else
            return;
        list.forEach((el) => {
            if (!el || el.nodeType !== 1 || el.dataset.fxClickable)
                return;
            el.dataset.fxClickable = "1";
            if (!el.hasAttribute("role"))
                el.setAttribute("role", "button");
            if (!el.hasAttribute("tabindex"))
                el.tabIndex = 0;
            el.addEventListener("keydown", (e) => {
                const ev = e;
                if (ev.key === "Enter" || ev.key === " ") {
                    ev.preventDefault();
                    el.click();
                }
            });
        });
    }
    /* ============ b64 ============ */
    function b64encode(str) {
        const bytes = new TextEncoder().encode(str);
        let bin = "";
        const CH = 0x8000;
        for (let i = 0; i < bytes.length; i += CH) {
            bin += String.fromCharCode.apply(null, Array.from(bytes.subarray(i, i + CH)));
        }
        return btoa(bin);
    }
    function b64decode(b64) {
        if (!b64)
            return "";
        const bin = atob(b64);
        const bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++)
            bytes[i] = bin.charCodeAt(i);
        return new TextDecoder().decode(bytes);
    }
    /* ============ 波浪状态环 ============ */
    function waveRingPath(pct, timeMs) {
        const R = 100, CX = 112, CY = 112;
        const p = Math.max(0, Math.min(1, pct));
        const startA = -Math.PI / 2;
        const sweep = Math.PI * 2 * p;
        const SEGS = 96;
        let d = "";
        for (let i = 0; i <= SEGS; i++) {
            const a = startA + sweep * (i / SEGS);
            const w1 = Math.sin(a * 6 + timeMs / 1600) * 2.2;
            const w2 = Math.sin(a * 11 - timeMs / 900) * 1.1;
            const r = R + (w1 + w2) * (1 - 0.55 * p);
            d += (i === 0 ? "M" : " L") + (CX + Math.cos(a) * r).toFixed(1) + " " + (CY + Math.sin(a) * r).toFixed(1);
        }
        return d;
    }
    /* ============ 统一应用 ============ */
    function applyAll(s, opts) {
        applyTheme(s, opts);
        applyNavbar(s);
        syncNavbarVisibility();
        // 字体大小 / 显示大小（设置页可调）
        document.documentElement.style.setProperty("--fx-font-scale", String(s.fontScale || 1));
        document.documentElement.style.zoom = String(s.uiScale || 1);
    }
    /* ============ 配置表单 ============ */
    /*
     * 设计约束：必须原地改值，不能重新生成整份文件。
     * 配置文件里有大量解释性注释（每项背后的决策依据），重新生成会把它们全部
     * 抹掉——那是用户理解模块行为的主要线索。所以按行解析成 token，只替换
     * KEY=value 里的 value 部分，注释行与顺序原样保留。
     */
    /** 把配置文件切成行；有 key 的行记录 value 位置，其余原样保留 */
    function parseConf(text) {
        return String(text).replace(/\r\n/g, "\n").split("\n").map((raw) => {
            const m = raw.match(/^(\s*)([A-Z][A-Z0-9_]*)(\s*)=(\s*)(.*)$/);
            if (!m)
                return { raw, key: null };
            return {
                raw,
                key: m[2],
                eqPad: m[3],
                valPad: m[4],
                value: m[5],
            };
        });
    }
    function serializeConf(lines) {
        return lines
            .map((ln) => (ln.key ? ln.eqPad !== undefined
            ? ln.key + ln.eqPad + "=" + ln.valPad + ln.value
            : ln.key + "=" + ln.value : ln.raw))
            .join("\n");
    }
    function confGet(lines, key) {
        for (const ln of lines)
            if (ln.key === key)
                return ln.value;
        return undefined;
    }
    function confSet(lines, key, value) {
        let hit = false;
        for (const ln of lines) {
            if (ln.key === key) {
                ln.value = String(value);
                hit = true;
            }
        }
        return hit;
    }
    /* 控件工厂 ---------------------------------------------------------- */
    function el(tag, cls, text) {
        const n = document.createElement(tag);
        if (cls)
            n.className = cls;
        if (text !== undefined)
            n.textContent = text;
        return n;
    }
    function makeToggle(on, onInput) {
        const wrap = el("button", "fx-toggle");
        wrap.type = "button";
        wrap.setAttribute("role", "switch");
        wrap.setAttribute("aria-checked", on ? "true" : "false");
        wrap.appendChild(el("span", "fx-toggle__knob"));
        wrap.addEventListener("click", () => {
            const next = wrap.getAttribute("aria-checked") !== "true";
            wrap.setAttribute("aria-checked", next ? "true" : "false");
            onInput(next ? 1 : 0);
        });
        return wrap;
    }
    function makeNumber(value, spec, onInput) {
        const wrap = el("div", "fx-numbox");
        const dec = el("button", "fx-numbox__btn", "−");
        dec.type = "button";
        const input = el("input", "fx-numbox__in");
        input.type = "text";
        input.inputMode = "numeric";
        input.value = String(value);
        const inc = el("button", "fx-numbox__btn", "+");
        inc.type = "button";
        const clamp = (v) => {
            let n = Number(v);
            if (!isFinite(n))
                n = spec.min !== undefined ? spec.min : 0;
            if (spec.min !== undefined && n < spec.min)
                n = spec.min;
            if (spec.max !== undefined && n > spec.max)
                n = spec.max;
            return Math.round(n);
        };
        const commit = (v) => {
            const n = clamp(v);
            input.value = String(n);
            onInput(n);
        };
        dec.addEventListener("click", () => commit(Number(input.value) - (spec.step || 1)));
        inc.addEventListener("click", () => commit(Number(input.value) + (spec.step || 1)));
        input.addEventListener("change", () => commit(input.value));
        input.addEventListener("blur", () => commit(input.value));
        wrap.append(dec, input, inc);
        return wrap;
    }
    function makeRange(value, spec, onInput) {
        const wrap = el("div", "fx-rangebox");
        const input = el("input", "fx-rangebox__in");
        input.type = "range";
        input.min = String(spec.min);
        input.max = String(spec.max);
        input.step = String(spec.step || 1);
        input.value = String(value);
        const out = el("span", "fx-rangebox__v", String(value) + (spec.unit || ""));
        input.addEventListener("input", () => {
            out.textContent = input.value + (spec.unit || "");
            onInput(Number(input.value));
        });
        wrap.append(input, out);
        return wrap;
    }
    function makeSelect(value, spec, onInput) {
        const wrap = el("div", "fx-selectbox");
        const sel = el("select", "fx-selectbox__in");
        sel.setAttribute("aria-label", spec.label || "");
        (spec.options || []).forEach((o) => {
            const opt = el("option", null, o.label);
            opt.value = String(o.value);
            if (String(o.value) === String(value))
                opt.selected = true;
            sel.appendChild(opt);
        });
        sel.addEventListener("change", () => onInput(sel.value));
        wrap.appendChild(sel);
        return wrap;
    }
    function makeText(value, spec, onInput) {
        const wrap = el("div", "fx-field");
        const input = el("input");
        input.type = "text";
        input.value = value === undefined ? "" : String(value);
        input.placeholder = spec.placeholder || "";
        input.addEventListener("change", () => onInput(input.value));
        input.addEventListener("blur", () => onInput(input.value));
        wrap.appendChild(input);
        return wrap;
    }
    function makeHex(value, spec, onInput) {
        const wrap = el("div", "fx-field fx-hexbox");
        const input = el("input");
        input.type = "text";
        input.inputMode = "text";
        input.value = value === undefined ? "" : String(value);
        input.spellcheck = false;
        const commit = () => {
            const v = input.value.trim();
            const okVal = /^0x[0-9a-fA-F]{1,16}$/.test(v) || /^\d{1,20}$/.test(v);
            input.classList.toggle("fx-invalid", !okVal);
            if (okVal)
                onInput(v);
        };
        input.addEventListener("change", commit);
        input.addEventListener("blur", commit);
        wrap.appendChild(input);
        return wrap;
    }
    /** 空格/逗号分隔的进程名列表（可增删的 chip） */
    function makeChips(value, spec, onInput) {
        const wrap = el("div", "fx-chips");
        const items = String(value || "").split(/[ ,]+/).filter(Boolean);
        const emit = () => onInput(items.join(" "));
        const render = () => {
            wrap.innerHTML = "";
            items.forEach((it, idx) => {
                const chip = el("span", "fx-chip");
                chip.appendChild(el("span", null, it));
                const x = el("button", "fx-chip__x", "×");
                x.type = "button";
                x.setAttribute("aria-label", "移除 " + it);
                x.onclick = () => { items.splice(idx, 1); render(); emit(); };
                chip.appendChild(x);
                wrap.appendChild(chip);
            });
            // 输入框：回车添加
            const input = el("input", "fx-chips__in");
            input.type = "text";
            input.placeholder = spec.placeholder || "添加…";
            input.setAttribute("aria-label", spec.placeholder || "添加");
            input.addEventListener("keydown", (e) => {
                const ev = e;
                if (ev.key !== "Enter")
                    return;
                ev.preventDefault();
                const v = input.value.trim();
                if (v && !items.includes(v)) {
                    items.push(v);
                    render();
                    emit();
                }
            });
            wrap.appendChild(input);
        };
        render();
        return wrap;
    }
    /* 渲染 -------------------------------------------------------------- */
    /**
     * 渲染结构化配置表单。
     * schema: [{group, items:[{key, type, label, desc, min, max, step, unit, options, placeholder, source}]}]
     *   source: "conf"（默认，读写配置文件行）| "param"（读写 /sys/module/ifas/parameters）
     * opts: { text, schema, params, onChange, onParamChange }
     * 返回 { el, serialize, dirtyKeys, changed, paramDirty }
     */
    function configForm(opts) {
        const lines = parseConf(opts.text || "");
        const params = Object.assign({}, opts.params || {});
        const dirty = new Set(); // conf 键
        const paramDirty = new Set(); // 内核参数
        const root = el("div", "fx-confform");
        const api = {
            el: root,
            dirtyKeys: dirty,
            paramDirty,
            get dirtyCount() { return dirty.size; },
            get paramCount() { return paramDirty.size; },
            get totalDirty() { return dirty.size + paramDirty.size; },
            serialize: () => serializeConf(lines),
            value: (k) => confGet(lines, k),
            paramValue: (k) => params[k],
            paramChanges: () => Array.from(paramDirty).map((k) => [k, params[k]]),
            markClean: () => { dirty.clear(); paramDirty.clear(); },
        };
        // 节流：拖滑块时 input 事件很密，只在一帧内通知一次底部栏
        let notifyScheduled = false;
        const notify = () => {
            if (notifyScheduled || !opts.onChange)
                return;
            notifyScheduled = true;
            requestAnimationFrame(() => {
                notifyScheduled = false;
                opts.onChange(dirty.size + paramDirty.size);
            });
        };
        // 先建分组标题与卡片，收集行任务；行本身分帧渲染。
        // 真机上配置页有 300+ 节点，一次性创建会明显卡顿。
        const rowTasks = [];
        (opts.schema || []).forEach((group) => {
            // 过滤掉真实不存在的键：conf 键看文件里有没有，param 键看内核是否导出
            const present = (group.items || []).filter((it) => {
                if (it.source === "param")
                    return Object.prototype.hasOwnProperty.call(params, it.key);
                return confGet(lines, it.key) !== undefined;
            });
            if (!present.length)
                return;
            // 分组标题（2.1.5 之前丢了这一行，配置页只剩卡片、没有分节标题）
            root.appendChild(el("h2", "fx-section", group.title));
            const card = el("div", "fx-card fx-card--tight");
            root.appendChild(card);
            present.forEach((it) => rowTasks.push({ card, it }));
        });
        const buildRow = (it) => {
            const isParam = it.source === "param";
            const raw = isParam ? params[it.key] : confGet(lines, it.key);
            const row = el("div", "fx-confrow");
            row.setAttribute("data-key", it.key);
            if (isParam)
                row.setAttribute("data-source", "param");
            const text = el("div", "fx-confrow__text");
            text.appendChild(el("div", "fx-confrow__label", it.label || it.key));
            if (it.desc)
                text.appendChild(el("div", "fx-confrow__desc", it.desc));
            row.appendChild(text);
            const ctl = el("div", "fx-confrow__ctl");
            const set = (v) => {
                const oldVal = isParam ? String(params[it.key]) : (confGet(lines, it.key) || "");
                if (isParam) {
                    params[it.key] = Number(v);
                    paramDirty.add(it.key);
                    if (opts.onParamChange)
                        opts.onParamChange(it.key, Number(v));
                }
                else {
                    confSet(lines, it.key, String(v));
                    dirty.add(it.key);
                }
                row.classList.add("fx-confrow--dirty");
                // 行内预览：旧值 → 新值（保存前就能看出改了什么）
                let delta = row.querySelector(".fx-confrow__delta");
                if (!delta) {
                    delta = el("div", "fx-confrow__delta");
                    row.querySelector(".fx-confrow__text").appendChild(delta);
                }
                const nv = String(v);
                delta.textContent = oldVal !== nv && oldVal !== "" ? oldVal + " → " + nv : "";
                delta.hidden = !delta.textContent;
                notify();
            };
            const rawStr = raw == null ? undefined : String(raw);
            if (it.type === "toggle") {
                ctl.appendChild(makeToggle(Number(raw) === 1, set));
            }
            else if (it.type === "select") {
                ctl.appendChild(makeSelect(rawStr, it, set));
            }
            else if (it.type === "range") {
                ctl.appendChild(makeRange(Number(raw) || 0, it, set));
            }
            else if (it.type === "number") {
                ctl.appendChild(makeNumber(raw === "" ? 0 : Number(raw), it, set));
            }
            else if (it.type === "hex") {
                ctl.appendChild(makeHex(rawStr, it, set));
            }
            else if (it.type === "chips") {
                ctl.appendChild(makeChips(rawStr, it, set));
                row.classList.add("fx-confrow--stack");
            }
            else if (it.type === "apps") {
                // 目标应用：不在这里直接编辑，跳到独立二级页勾选（应用多，chips 不适合）
                const cnt = String(raw == null ? "" : raw).split(/[\s,]+/).filter(Boolean).length;
                const btn = el("button", "fx-btn fx-btn--tonal fx-btn--sm");
                btn.type = "button";
                btn.textContent = cnt ? "已选 " + cnt + " 个应用" : "选择应用";
                btn.onclick = () => { if (opts.onOpenApps)
                    opts.onOpenApps(); };
                ctl.appendChild(btn);
                row.classList.add("fx-confrow--stack");
            }
            else {
                ctl.appendChild(makeText(rawStr, it, set));
            }
            row.appendChild(ctl);
            return row;
        };
        // 每帧渲染 10 行：首屏立刻出现，剩余行后续帧补齐
        let taskIdx = 0;
        const renderChunk = () => {
            const end = Math.min(taskIdx + 10, rowTasks.length);
            for (; taskIdx < end; taskIdx++) {
                const task = rowTasks[taskIdx];
                task.card.appendChild(buildRow(task.it));
            }
            if (taskIdx < rowTasks.length)
                requestAnimationFrame(renderChunk);
        };
        if (rowTasks.length)
            renderChunk();
        if (!root.children.length) {
            root.appendChild(stateView("empty", { title: t("state.empty") }));
        }
        return api;
    }
    /* ============ 导出 ============ */
    global.FX = {
        t, setLang, STRINGS,
        loadSettings, saveSettings, DEFAULTS, exportTheme, importTheme,
        applyAll, applyTheme, applyNavbar, syncNavbarVisibility, syncNavbarHeight,
        revealSwap, wallpaperAdapt, pickWallpaper,
        toast, dialog, confirmDialog, menu, accordion, stateView, renderState,
        filterRows, clickable, b64encode, b64decode, waveRingPath, configForm,
        parseConf, serializeConf, confGet, confSet, el,
        makeToggle, makeNumber, makeRange, makeSelect, makeText, makeHex, makeChips,
    };
})(window);
