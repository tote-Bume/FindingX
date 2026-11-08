// fxd_full.zig —— Finding X 守护进程的完整 Zig 实现（对齐 fxd 2.2.0）
//
// 覆盖：
//   * 配置解析（含 TEMP_STAGES / TEMP_RISE_RATE / LEVEL / APP_PROFILES）
//   * ioctl 三通道（CPU 0x40286701 / GPU 0x4028671e / CONNECT 0x4028670f，40 字节包）
//   * CPU 采样（/proc/<pid>/stat；全局模式读 /proc/stat）
//   * GPU 采样（gpu_busy_percentage，回退 gpubusy 差分）
//   * 温度（sysfs 多 zone、4℃/s 升 12℃/s 降、分级压制、上升速率预判）
//   * engage/release（四档 + 应用级覆盖）
//   * 内核参数持久化应用（kernel_params.conf）
//   * 日志（512KB 轮转）、防双实例、SIGTERM 还原、state.json
//
// 编译（musl 全静态，无需 NDK）：
//   zig build-exe fxd_full.zig -target aarch64-linux-musl -O ReleaseSmall -fstrip
// 编译（NDK 动态）：
//   zig build-exe fxd_full.zig -target aarch64-linux-android -O ReleaseSmall
//
// 注意：本机无 zig 工具链且无网络，本文件未经编译器验证。
// 若报 std.posix / std.os.linux 签名差异，按实际版本微调即可。

const std = @import("std");
const linux = std.os.linux;

const DEV_PATH = "/proc/perfmgr/perf_ioctl";
const PARAM_DIR = "/sys/module/ifas/parameters";
const SYSFS_IFAS = "/sys/kernel/ifas";
const DATA_DIR = "/data/adb/findingx";
const LOG_PATH = DATA_DIR ++ "/log/fxd.log";
const STATE_PATH = DATA_DIR ++ "/state.json";
const PID_PATH = DATA_DIR ++ "/fxd.pid";
const PARAMS_BAK = DATA_DIR ++ "/backup/params.bak";
const CEIL_BAK = DATA_DIR ++ "/backup/ceiling.bak";
const KERNEL_PARAMS = DATA_DIR ++ "/kernel_params.conf";

const CMD_CPU: u32 = 0x40286701;
const CMD_GPU: u32 = 0x4028671e;
const CMD_CONNECT: u32 = 0x4028670f;

const MAX_APPS = 8;
const MAX_PROFILES = 16;
const MAX_STAGES = 8;
const MAX_ZONES = 8;
const LOG_MAX_BYTES = 512 * 1024;

// ================= 内核包 =================
const Pkg = extern struct {
    tid: u32,
    startend: u32,
    pad0: u64,
    pad1: u64,
    pad2: u64,
    identifier: u64,
};
comptime {
    std.debug.assert(@sizeOf(Pkg) == 0x28);
}

fn ioctlPkg(fd: i32, cmd: u32, tid: u32, startend: u32, ident: u64) bool {
    var p = Pkg{ .tid = tid, .startend = startend, .pad0 = 0, .pad1 = 0, .pad2 = 0, .identifier = ident };
    const rc = linux.ioctl(fd, cmd, @intFromPtr(&p));
    return @as(isize, @bitCast(rc)) >= 0;
}

// ================= syscall 封装（Zig 0.17 的 std.fs/std.time 已重组，直接走 linux） =================
const AT_FDCWD: i32 = -100;

fn cstr(buf: []u8, s: []const u8) [*:0]const u8 {
    @memcpy(buf[0..s.len], s);
    buf[s.len] = 0;
    return @ptrCast(buf.ptr);
}

fn sysOk(rc: usize) bool {
    return @as(isize, @bitCast(rc)) >= 0;
}

fn openRead(path: []const u8) ?i32 {
    var b: [256]u8 = undefined;
    const rc = linux.open(cstr(&b, path), .{ .ACCMODE = .RDONLY }, 0);
    if (!sysOk(rc)) return null;
    return @intCast(rc);
}

fn openWrite(path: []const u8, append: bool) ?i32 {
    var b: [256]u8 = undefined;
    var o: linux.O = .{ .ACCMODE = .WRONLY, .CREAT = true };
    if (append) o.APPEND = true else o.TRUNC = true;
    const rc = linux.open(cstr(&b, path), o, 0o644);
    if (!sysOk(rc)) return null;
    return @intCast(rc);
}

fn readAll(path: []const u8, buf: []u8) ?usize {
    const fd = openRead(path) orelse return null;
    defer _ = linux.close(fd);
    const n = linux.read(fd, buf.ptr, buf.len);
    if (!sysOk(n)) return null;
    return n;
}

fn writeAll(path: []const u8, data: []const u8) bool {
    const fd = openWrite(path, false) orelse return false;
    defer _ = linux.close(fd);
    return sysOk(linux.write(fd, data.ptr, data.len));
}

fn appendAll(path: []const u8, data: []const u8) bool {
    const fd = openWrite(path, true) orelse return false;
    defer _ = linux.close(fd);
    return sysOk(linux.write(fd, data.ptr, data.len));
}

fn mkdirP(path: []const u8) void {
    var b: [256]u8 = undefined;
    _ = linux.mkdir(cstr(&b, path), 0o755);
}

fn nowMs() i64 {
    var ts: linux.timespec = undefined;
    const rc = linux.clock_gettime(.MONOTONIC, &ts);
    if (!sysOk(rc)) return 0;
    return @as(i64, ts.sec) * 1000 + @divTrunc(@as(i64, ts.nsec), 1_000_000);
}

fn sleepNs(ns: u64) void {
    var ts = linux.timespec{
        .sec = @intCast(ns / 1_000_000_000),
        .nsec = @intCast(ns % 1_000_000_000),
    };
    _ = linux.nanosleep(&ts, null);
}

/// 目录遍历：对 dirpath 下每个条目调用 cb(name)
fn walkDir(dirpath: []const u8, ctx: anytype, comptime cb: fn (@TypeOf(ctx), []const u8) void) void {
    var pb: [256]u8 = undefined;
    const rc = linux.openat(AT_FDCWD, cstr(&pb, dirpath), .{ .DIRECTORY = true, .ACCMODE = .RDONLY }, 0);
    if (!sysOk(rc)) return;
    const fd: i32 = @intCast(rc);
    defer _ = linux.close(fd);
    var buf: [4096]u8 = undefined;
    while (true) {
        const n = linux.getdents64(fd, &buf, buf.len);
        if (!sysOk(n) or n == 0) break;
        var off: usize = 0;
        while (off + 19 <= n) {
            const d_ino: u64 = @bitCast(std.mem.readInt(u64, buf[off..][0..8], .little));
            _ = d_ino;
            const d_off: i64 = @bitCast(std.mem.readInt(u64, buf[off + 8 ..][0..8], .little));
            _ = d_off;
            const d_reclen: u16 = std.mem.readInt(u16, buf[off + 16 ..][0..2], .little);
            if (d_reclen == 0) break;
            const name_start = off + 19;
            const name_len = std.mem.indexOfScalar(u8, buf[name_start .. off + d_reclen], 0) orelse 0;
            const name = buf[name_start .. name_start + name_len];
            if (name.len > 0 and !(name.len == 1 and name[0] == '.')) {
                if (!(name.len == 2 and name[0] == '.' and name[1] == '.')) {
                    cb(ctx, name);
                }
            }
            off += d_reclen;
        }
    }
}

// ================= 配置 =================
const Stage = struct { temp: i32, pct: i32 };
const AppLevel = struct { buf: [64]u8, len: u8, level: u8 };

const Config = struct {
    enabled: bool = true,
    target_fps: u32 = 60,
    sample_ms: u64 = 16,
    busy_high: i32 = 25,
    busy_low: i32 = 10,
    release_confirm: u32 = 8,
    cooldown_ms: u64 = 600,
    enable_gpu_policy: bool = false,
    enable_gpu_events: bool = false,
    ident: u64 = 0x5858585858585858,
    temp_limit: i32 = 60,
    temp_resume: i32 = 52,
    temp_ceiling: i32 = 85,
    stages: [MAX_STAGES]Stage = undefined,
    stage_n: u8 = 0,
    rise_rate: i32 = 20,
    apps: [MAX_APPS][64]u8 = undefined,
    app_len: [MAX_APPS]u8 = undefined,
    app_n: u8 = 0,
    scan_ms: u64 = 1000,
    level: u8 = 2,
    profiles: [MAX_PROFILES]AppLevel = undefined,
    profile_n: u8 = 0,
};

fn parseBool(v: []const u8) bool {
    return std.mem.eql(u8, v, "1") or std.mem.eql(u8, v, "true") or
        std.mem.eql(u8, v, "yes") or std.mem.eql(u8, v, "on");
}

fn parseU64(v: []const u8) u64 {
    if (std.mem.startsWith(u8, v, "0x") or std.mem.startsWith(u8, v, "0X")) {
        return std.fmt.parseInt(u64, v[2..], 16) catch 0x5858585858585858;
    }
    return std.fmt.parseInt(u64, v, 10) catch 0x5858585858585858;
}

fn loadConfig(path: []const u8) Config {
    var c = Config{};
    var buf: [8192]u8 = undefined;
    const n = readAll(path, &buf) orelse return c;
    var it = std.mem.tokenizeScalar(u8, buf[0..n], '\n');
    while (it.next()) |raw| {
        const line = std.mem.trim(u8, raw, " \t\r");
        if (line.len == 0 or line[0] == '#') continue;
        const eq = std.mem.indexOfScalar(u8, line, '=') orelse continue;
        const k = std.mem.trim(u8, line[0..eq], " \t");
        const v = std.mem.trim(u8, line[eq + 1 ..], " \t");
        if (std.mem.eql(u8, k, "ENABLED")) {
            c.enabled = parseBool(v);
        } else if (std.mem.eql(u8, k, "TARGET_FPS")) {
            // 0 = 自动检测刷新率（启动/热重载时处理）
            c.target_fps = std.fmt.parseInt(u32, v, 10) catch 60;
            if (c.target_fps > 240) c.target_fps = 240;
        } else if (std.mem.eql(u8, k, "SAMPLE_MS")) {
            c.sample_ms = std.fmt.parseInt(u64, v, 10) catch 16;
        } else if (std.mem.eql(u8, k, "BUSY_HIGH")) {
            c.busy_high = std.fmt.parseInt(i32, v, 10) catch 25;
        } else if (std.mem.eql(u8, k, "BUSY_LOW")) {
            c.busy_low = std.fmt.parseInt(i32, v, 10) catch 10;
        } else if (std.mem.eql(u8, k, "RELEASE_CONFIRM")) {
            c.release_confirm = std.fmt.parseInt(u32, v, 10) catch 8;
        } else if (std.mem.eql(u8, k, "COOLDOWN_MS")) {
            c.cooldown_ms = std.fmt.parseInt(u64, v, 10) catch 600;
        } else if (std.mem.eql(u8, k, "ENABLE_GPU_POLICY")) {
            c.enable_gpu_policy = parseBool(v);
        } else if (std.mem.eql(u8, k, "ENABLE_GPU_EVENTS")) {
            c.enable_gpu_events = parseBool(v);
        } else if (std.mem.eql(u8, k, "IDENT")) {
            c.ident = parseU64(v);
        } else if (std.mem.eql(u8, k, "TEMP_LIMIT")) {
            c.temp_limit = std.fmt.parseInt(i32, v, 10) catch 60;
        } else if (std.mem.eql(u8, k, "TEMP_RESUME")) {
            c.temp_resume = std.fmt.parseInt(i32, v, 10) catch 52;
        } else if (std.mem.eql(u8, k, "TEMP_CEILING")) {
            c.temp_ceiling = std.fmt.parseInt(i32, v, 10) catch 85;
        } else if (std.mem.eql(u8, k, "TEMP_STAGES")) {
            c.stage_n = 0;
            var sit = std.mem.tokenizeScalar(u8, v, ',');
            while (sit.next()) |item| {
                if (c.stage_n >= MAX_STAGES) break;
                const ci = std.mem.indexOfScalar(u8, item, ':') orelse continue;
                const t = std.fmt.parseInt(i32, std.mem.trim(u8, item[0..ci], " "), 10) catch continue;
                const p = std.fmt.parseInt(i32, std.mem.trim(u8, item[ci + 1 ..], " "), 10) catch continue;
                c.stages[c.stage_n] = .{ .temp = t, .pct = p };
                c.stage_n += 1;
            }
        } else if (std.mem.eql(u8, k, "TEMP_RISE_RATE")) {
            c.rise_rate = std.fmt.parseInt(i32, v, 10) catch 20;
            if (c.rise_rate < 0) c.rise_rate = 0;
        } else if (std.mem.eql(u8, k, "TARGET_APPS")) {
            c.app_n = 0;
            var ait = std.mem.tokenizeAny(u8, v, " ,");
            while (ait.next()) |item| {
                if (c.app_n >= MAX_APPS) break;
                const trimmed = std.mem.trim(u8, item, " ");
                if (trimmed.len == 0 or trimmed.len > 64) continue;
                @memcpy(c.apps[c.app_n][0..trimmed.len], trimmed);
                c.app_len[c.app_n] = @intCast(trimmed.len);
                c.app_n += 1;
            }
        } else if (std.mem.eql(u8, k, "SCAN_MS")) {
            c.scan_ms = std.fmt.parseInt(u64, v, 10) catch 1000;
            if (c.scan_ms < 100) c.scan_ms = 100;
        } else if (std.mem.eql(u8, k, "LEVEL")) {
            c.level = std.fmt.parseInt(u8, v, 10) catch 2;
            if (c.level < 1) c.level = 1;
            if (c.level > 4) c.level = 4;
        } else if (std.mem.eql(u8, k, "APP_PROFILES")) {
            c.profile_n = 0;
            var pit = std.mem.tokenizeScalar(u8, v, ',');
            while (pit.next()) |item| {
                if (c.profile_n >= MAX_PROFILES) break;
                const ci = std.mem.indexOfScalar(u8, item, ':') orelse continue;
                const pkg = std.mem.trim(u8, item[0..ci], " ");
                if (pkg.len == 0 or pkg.len > 64) continue;
                var lv = std.fmt.parseInt(u8, std.mem.trim(u8, item[ci + 1 ..], " "), 10) catch 2;
                if (lv < 1) lv = 1;
                if (lv > 4) lv = 4;
                c.profiles[c.profile_n] = .{
                    .buf = undefined,
                    .len = @intCast(pkg.len),
                    .level = lv,
                };
                @memcpy(c.profiles[c.profile_n].buf[0..pkg.len], pkg);
                c.profile_n += 1;
            }
        }
    }
    if (c.temp_resume >= c.temp_limit and c.temp_limit > 0) {
        c.temp_resume = if (c.temp_limit - 8 > 30) c.temp_limit - 8 else 30;
    }
    return c;
}

fn appLevel(cfg: *const Config, pkg: []const u8) u8 {
    if (pkg.len > 0) {
        var i: u8 = 0;
        while (i < cfg.profile_n) : (i += 1) {
            const p = cfg.profiles[i];
            if (std.mem.eql(u8, p.buf[0..p.len], pkg)) return p.level;
        }
    }
    return cfg.level;
}

const LEVEL_PARAMS = [4][4]u64{
    .{ 20, 10, 8, 600 },
    .{ 25, 10, 6, 600 },
    .{ 32, 12, 4, 800 },
    .{ 40, 15, 3, 1000 },
};

// ================= 基础 IO =================
var log_buf: [1024]u8 = undefined;

fn logSize(path: []const u8) i64 {
    const fd = openRead(path) orelse return -1;
    defer _ = linux.close(fd);
    const rc = linux.lseek(fd, 0, 2); // SEEK_END
    if (!sysOk(rc)) return -1;
    return @intCast(rc);
}

fn logf(comptime fmt: []const u8, args: anytype) void {
    // 512KB 轮转：超过就截断重写
    if (logSize(LOG_PATH) > LOG_MAX_BYTES) {
        _ = writeAll(LOG_PATH, "");
    }
    const line = std.fmt.bufPrint(&log_buf, fmt ++ "\n", args) catch return;
    _ = appendAll(LOG_PATH, line);
}

fn printOut(text: []const u8) void {
    _ = linux.write(1, text.ptr, text.len);
}

fn readI64(path: []const u8) i64 {
    var buf: [128]u8 = undefined;
    const n = readAll(path, &buf) orelse return -1;
    const t = std.mem.trim(u8, buf[0..n], " \t\r\n");
    return std.fmt.parseInt(i64, t, 10) catch -1;
}

fn writeStr(path: []const u8, val: []const u8) bool {
    return writeAll(path, val);
}

// ================= 采样 =================
var gpu_prev: u64 = 0;
var gpu_prev_ms: i64 = 0;

fn gpuBusy() i32 {
    const direct = readI64("/sys/class/kgsl/kgsl-3d0/gpu_busy_percentage");
    if (direct >= 0) return @intCast(@min(direct, 100));
    var buf: [64]u8 = undefined;
    const n = readAll("/sys/class/kgsl/kgsl-3d0/gpubusy", &buf) orelse return -1;
    var it = std.mem.tokenizeAny(u8, buf[0..n], " \t\r\n");
    const busy = std.fmt.parseInt(u64, it.next() orelse return -1, 10) catch return -1;
    const total = std.fmt.parseInt(u64, it.next() orelse return -1, 10) catch return -1;
    const now = nowMs();
    if (gpu_prev_ms == 0 or now - gpu_prev_ms < 250) {
        gpu_prev = busy;
        gpu_prev_ms = now;
        return -1;
    }
    _ = total;
    const db = busy -% gpu_prev;
    gpu_prev = busy;
    gpu_prev_ms = now;
    return @intCast(@min(db * 100 / 250, 100));
}

fn readProcStat(pid: u32) u64 {
    var path_buf: [64]u8 = undefined;
    const path = std.fmt.bufPrint(&path_buf, "/proc/{d}/stat", .{pid}) catch return 0;
    var buf: [4096]u8 = undefined;
    const n = readAll(path, &buf) orelse return 0;
    const rp = std.mem.lastIndexOfScalar(u8, buf[0..n], ')') orelse return 0;
    var it = std.mem.tokenizeAny(u8, buf[rp + 1 ..], " \t\r\n");
    var i: u32 = 0;
    var total: u64 = 0;
    // utime=14, stime=15（从 state 字段起算，state 是第 1 个 token）
    while (it.next()) |tok| : (i += 1) {
        if (i == 11 or i == 12) { // utime / stime（相对 state 的偏移）
            total += std.fmt.parseInt(u64, tok, 10) catch 0;
        }
        if (i > 12) break;
    }
    return total;
}

fn readSystemCpu() i32 {
    var buf: [512]u8 = undefined;
    const n = readAll("/proc/stat", &buf) orelse return -1;
    var it = std.mem.tokenizeScalar(u8, buf[0..n], ' ');
    _ = it.next() orelse return -1;
    var total: i64 = 0;
    var idle: i64 = 0;
    var i: usize = 0;
    while (it.next()) |tok| : (i += 1) {
        const v = std.fmt.parseInt(i64, tok, 10) catch continue;
        total += v;
        if (i == 3 or i == 4) idle += v;
    }
    if (total <= 0) return -1;
    return @intCast(@divTrunc((total - idle) * 100, total));
}

fn cpuBusy(pid: u32, prev: *u64) i32 {
    if (pid <= 1) return readSystemCpu();
    const cur = readProcStat(pid);
    if (cur == 0) return -1;
    if (prev.* == 0) {
        prev.* = cur;
        return -1;
    }
    const d = cur -% prev.*;
    prev.* = cur;
    return @intCast(@min(d * 100 / 1000, 100)); // 简化：按 1000 tick/s 估算
}

// ================= 温度 =================
const Zone = struct { path: [128]u8, path_len: u8, val: i32, ns: i64, score: i32 };

var zones: [MAX_ZONES]Zone = undefined;
var zone_n: u8 = 0;
// 候选缓冲：先收集全部合格 zone，按分数排序后再取前 MAX_ZONES 个
var zcand: [32]Zone = undefined;
var zcand_n: u8 = 0;
var temp_cached: i32 = -1;
var temp_last_ms: i64 = 0;
// probe 失败退避：zone 全灭时不要每 300ms 重扫目录
var probe_retry_ms: i64 = 0;

fn tempReadOne(path: []const u8) i32 {
    const v = readI64(path);
    if (v < 0) return -1;
    const c: i64 = if (v > 1000) @divTrunc(v, 1000) else v;
    // 跳闸阈值 zone（cpu-hw-trip-*、cpu-1-1-1 等）恒为 105℃，名字不一定含 trip；
    // 真实手机 SoC 温度不会长期高于 100℃，>100 一律丢弃。
    if (c <= 0 or c > 100) return -1;
    return @intCast(c);
}

fn zoneScore(t: []const u8) i32 {
    if (std.mem.indexOf(u8, t, "trip")) |_| return 0;
    if (std.mem.indexOf(u8, t, "llc")) |_| return 0;
    if (std.mem.indexOf(u8, t, "battery")) |_| return 0;
    if (std.mem.indexOf(u8, t, "skin")) |_| return 0;
    if (std.mem.indexOf(u8, t, "usb")) |_| return 0;
    if (std.mem.indexOf(u8, t, "charger")) |_| return 0;
    if (std.mem.indexOf(u8, t, "modem")) |_| return 0;
    if (std.mem.indexOf(u8, t, "display")) |_| return 0;
    if (std.mem.indexOf(u8, t, "vbat")) |_| return 0;
    if (std.mem.indexOf(u8, t, "bcl")) |_| return 0;
    if (std.mem.indexOf(u8, t, "soc")) |_| return 10;
    if (std.mem.indexOf(u8, t, "cpuss")) |_| return 6;
    if (std.mem.indexOf(u8, t, "apc")) |_| return 6;
    if (std.mem.indexOf(u8, t, "cpu")) |_| return 6;
    if (std.mem.indexOf(u8, t, "gpu")) |_| return 3;
    // 未识别：不参与。与 Rust 的 temp_zone_score 对齐，
    // 避免未来新增的未知 zone 被当成 CPU 温度污染最大值。
    return 0;
}

fn probeZones() void {
    zcand_n = 0;
    zone_n = 0;
    walkDir("/sys/class/thermal", &zone_n, zoneProbeCb);
    // 按分数降序排序（插入排序），与 Rust 的 cand.sort_by(score) 对齐：
    // 保证 socd（10 分）不会被前 8 个名额截断，从而避免退到 CPU 组读到 96–105℃。
    var i: u8 = 1;
    while (i < zcand_n) : (i += 1) {
        const cur = zcand[i];
        var j: u8 = i;
        while (j > 0 and zcand[j - 1].score < cur.score) : (j -= 1) {
            zcand[j] = zcand[j - 1];
        }
        zcand[j] = cur;
    }
    var k: u8 = 0;
    while (k < zcand_n and k < MAX_ZONES) : (k += 1) {
        zones[k] = zcand[k];
        zone_n = k + 1;
    }
}

fn zoneProbeCb(n: *u8, name: []const u8) void {
    _ = n;
    if (zcand_n >= 32) return;
    if (!std.mem.startsWith(u8, name, "thermal_zone")) return;
    var tp: [128]u8 = undefined;
    const tpath = std.fmt.bufPrint(&tp, "/sys/class/thermal/{s}/type", .{name}) catch return;
    var buf: [128]u8 = undefined;
    const tn = readAll(tpath, &buf) orelse return;
    const ty = std.mem.trim(u8, buf[0..tn], " \t\r\n");
    const score = zoneScore(ty);
    if (score == 0) return;
    var zp: [128]u8 = undefined;
    const zpath = std.fmt.bufPrint(&zp, "/sys/class/thermal/{s}/temp", .{name}) catch return;
    // 值域过滤：读不到，或 >100℃（跳闸阈值 zone）直接排除
    if (tempReadOne(zpath[0..zpath.len]) <= 0) return;
    var z = Zone{ .path = undefined, .path_len = @intCast(zpath.len), .val = -1, .ns = 0, .score = score };
    @memcpy(z.path[0..zpath.len], zpath);
    zcand[zcand_n] = z;
    zcand_n += 1;
}

fn thermalRead() i32 {
    const now = nowMs();
    if (temp_last_ms != 0 and now - temp_last_ms < 300) return temp_cached;
    temp_last_ms = now;

    if (zone_n == 0 and now >= probe_retry_ms) {
        probeZones();
        if (zone_n == 0) probe_retry_ms = now + 5000;
    }
    var soc: i32 = -1;
    var cpu: i32 = -1;
    var gpu: i32 = -1;
    var alive: u8 = 0;
    var i: u8 = 0;
    while (i < zone_n) : (i += 1) {
        const z = &zones[i];
        const raw = tempReadOne(z.path[0..z.path_len]);
        if (raw < 0) {
            z.val = -1;
            continue;
        }
        alive += 1;
        if (z.val < 0 or z.ns == 0) {
            z.val = raw;
            z.ns = now;
        } else {
            const dt = @as(f64, @floatFromInt(now - z.ns)) / 1000.0;
            const dtc = if (dt <= 0) @as(f64, 0.5) else dt;
            var delta = @as(f64, @floatFromInt(raw - z.val));
            if (delta > 4.0 * dtc) delta = 4.0 * dtc;
            if (delta < -12.0 * dtc) delta = -12.0 * dtc;
            z.val += @intFromFloat(@round(delta));
            z.ns = now;
        }
        if (z.score >= 10) {
            if (z.val > soc) soc = z.val;
        } else if (z.score >= 6) {
            if (z.val > cpu) cpu = z.val;
        } else if (z.val > gpu) {
            gpu = z.val;
        }
    }
    if (alive == 0) {
        zone_n = 0;
    }
    if (soc > 0) {
        temp_cached = soc;
        return soc;
    }
    if (cpu > 0) {
        temp_cached = cpu;
        return cpu;
    }
    if (gpu > 0) {
        temp_cached = gpu;
        return gpu;
    }
    // sysfs 全灭：退到 HAL（每 3s 一次，失败退避）
    if (now >= hal_next_ms) {
        hal_next_ms = now + 3000;
        const ht = readHalSocTemp();
        if (ht > 0) {
                temp_cached = ht;
            return ht;
        }
        hal_next_ms = now + 30_000;
    }
    return temp_cached;
}

// ================= HAL 温度（dumpsys thermalservice） =================
var hal_next_ms: i64 = 0;

fn parseHalTemp(buf: []const u8) i32 {
    var rest = buf;
    while (std.mem.indexOf(u8, rest, "Temperature{")) |i| {
        const block_end = std.mem.indexOfScalarPos(u8, rest, i, '}') orelse break;
        const block = rest[i..block_end];
        // 只认 SoC（TYPE_SOC = 3）与 CPU（TYPE_CPU = 4）
        const is_soc = std.mem.indexOf(u8, block, "mType=3") != null or
            std.mem.indexOf(u8, block, "mType=4") != null;
        if (is_soc) {
            if (std.mem.indexOf(u8, block, "mValue=")) |vi| {
                const vstart = vi + 7;
                var vend = vstart;
                while (vend < block.len and
                    ((block[vend] >= '0' and block[vend] <= '9') or block[vend] == '.'))
                {
                    vend += 1;
                }
                if (vend > vstart) {
                    const f = std.fmt.parseFloat(f64, block[vstart..vend]) catch continue;
                    return @intFromFloat(f + 0.5);
                }
            }
        }
        rest = rest[block_end + 1 ..];

    }
    return -1;
}

fn readHalSocTemp() i32 {
    var fds: [2]linux.fd_t = undefined;
    if (!sysOk(linux.pipe(&fds))) return -1;
    const pid = linux.fork();
    if (!sysOk(pid)) {
        _ = linux.close(fds[0]);
        _ = linux.close(fds[1]);
        return -1;
    }
    if (pid == 0) {
        // 子进程：stdout 接管道，跑 dumpsys
        _ = linux.dup2(fds[1], 1);
        _ = linux.close(fds[0]);
        _ = linux.close(fds[1]);
        var argv = [_]?[*:0]const u8{ "dumpsys", "thermalservice", null };
        var envp = [_]?[*:0]const u8{ "PATH=/system/bin:/sbin:/vendor/bin", null };
        _ = linux.execve("/system/bin/dumpsys", @ptrCast(&argv), @ptrCast(&envp));
        linux.exit(127);
    }
    _ = linux.close(fds[1]);
    var buf: [8192]u8 = undefined;
    var total: usize = 0;
    while (total < buf.len) {
        const n = linux.read(fds[0], buf[total..].ptr, buf.len - total);
        if (!sysOk(n) or n == 0) break;
        total += n;
    }
    _ = linux.close(fds[0]);
    var status: i32 = 0;
    _ = linux.wait4(@intCast(pid), &status, 0, null);
    return parseHalTemp(buf[0..total]);
}

// ================= 参数持久化 =================
fn applySavedParams() void {
    var buf: [4096]u8 = undefined;
    const n = readAll(KERNEL_PARAMS, &buf) orelse return;
    var it = std.mem.tokenizeScalar(u8, buf[0..n], '\n');
    var applied: u32 = 0;
    while (it.next()) |raw| {
        const line = std.mem.trim(u8, raw, " \t\r");
        if (line.len == 0 or line[0] == '#') continue;
        const eq = std.mem.indexOfScalar(u8, line, '=') orelse continue;
        const k = std.mem.trim(u8, line[0..eq], " \t");
        const v = std.mem.trim(u8, line[eq + 1 ..], " \t");
        if (k.len == 0 or v.len == 0) continue;
        if (std.mem.eql(u8, k, "ifas_enable") or std.mem.eql(u8, k, "enable_gpu_policy") or
            std.mem.eql(u8, k, "fixed_target_fps")) continue;
        var pp: [128]u8 = undefined;
        const path = std.fmt.bufPrint(&pp, PARAM_DIR ++ "/{s}", .{k}) catch continue;
        if (writeStr(path, v)) applied += 1;
    }
    if (applied > 0) logf("params: 已重新应用 {d} 项保存的内核参数", .{applied});
}

// ================= 进程扫描 =================
const FindCtx = struct { pkg: []const u8, pid: u32 = 0 };

fn findPidCb(ctx: *FindCtx, name: []const u8) void {
    if (ctx.pid != 0) return;
    if (name.len == 0 or name[0] < '0' or name[0] > '9') return;
    var cp: [64]u8 = undefined;
    const cpath = std.fmt.bufPrint(&cp, "/proc/{s}/cmdline", .{name}) catch return;
    var cb: [512]u8 = undefined;
    const n = readAll(cpath, &cb) orelse return;
    const cmd = std.mem.sliceTo(cb[0..n], 0);
    const base = if (std.mem.lastIndexOfScalar(u8, cmd, '/')) |sl| cmd[sl + 1 ..] else cmd;
    if (std.mem.eql(u8, base, ctx.pkg)) {
        ctx.pid = std.fmt.parseInt(u32, name, 10) catch 0;
    } else if (std.mem.startsWith(u8, base, ctx.pkg) and base.len > ctx.pkg.len and base[ctx.pkg.len] == ':') {
        ctx.pid = std.fmt.parseInt(u32, name, 10) catch 0;
    }
}

fn findPid(pkg: []const u8) u32 {
    var ctx = FindCtx{ .pkg = pkg };
    walkDir("/proc", &ctx, findPidCb);
    return ctx.pid;
}

// ================= 还原（recover 子命令） =================
fn restoreBackup() void {
    var buf: [4096]u8 = undefined;
    const n = readAll(PARAMS_BAK, &buf) orelse {
        printOut("recover: 无备份文件\n");
        return;
    };
    var it = std.mem.tokenizeScalar(u8, buf[0..n], '\n');
    var applied: u32 = 0;
    while (it.next()) |raw| {
        const line = std.mem.trim(u8, raw, " \t\r");
        if (line.len == 0 or line[0] == '#') continue;
        const eq = std.mem.indexOfScalar(u8, line, '=') orelse continue;
        const k = std.mem.trim(u8, line[0..eq], " \t");
        const v = std.mem.trim(u8, line[eq + 1 ..], " \t");
        if (k.len == 0 or v.len == 0) continue;
        var pp: [128]u8 = undefined;
        const path = std.fmt.bufPrint(&pp, PARAM_DIR ++ "/{s}", .{k}) catch continue;
        if (writeStr(path, v)) applied += 1;
    }
    if (applied > 0) printOut("recover: 已还原备份参数\n");
}

// ================= 频率上限压制（TEMP_CEILING） =================
const MAX_CEIL = 3;

const CeilEntry = struct {
    path: [128]u8,
    path_len: u8,
    val: [32]u8,
    val_len: u8,
};

var ceil_entries: [MAX_CEIL]CeilEntry = undefined;
var ceil_n: u8 = 0;
var ceil_applied_pct: i32 = -1;

/// 读取各 cluster 的 cpu_max_freq_ceiling 原值，写入备份文件（崩溃恢复用）
fn ceilingSaveOrig() void {
    ceil_n = 0;
    var i: u8 = 0;
    while (i < MAX_CEIL) : (i += 1) {
        var pb: [128]u8 = undefined;
        const path = std.fmt.bufPrint(&pb, SYSFS_IFAS ++ "/cpu_max_freq_ceiling_cluster{d}", .{i}) catch continue;
        var vb: [32]u8 = undefined;
        const n = readAll(path, &vb) orelse continue;
        const v = std.mem.trim(u8, vb[0..n], " \t\r\n");
        if (v.len == 0 or v.len > 32) continue;
        var e = CeilEntry{ .path = undefined, .path_len = @intCast(path.len), .val = undefined, .val_len = @intCast(v.len) };
        @memcpy(e.path[0..path.len], path);
        @memcpy(e.val[0..v.len], v);
        ceil_entries[ceil_n] = e;
        ceil_n += 1;
    }
    if (ceil_n > 0) {
        var buf: [512]u8 = undefined;
        var off: usize = 0;
        var j: u8 = 0;
        while (j < ceil_n) : (j += 1) {
            const e = &ceil_entries[j];
            const line = std.fmt.bufPrint(buf[off..], "{s} {s}\n", .{ e.path[0..e.path_len], e.val[0..e.val_len] }) catch break;
            off += line.len;
        }
        _ = writeAll(CEIL_BAK, buf[0..off]);
    }
}

/// pct>=100 → 写回原值；否则按 cpuinfo_max_freq 分簇换算 MHz 写入
fn ceilingSetPct(pct: i32) bool {
    if (pct >= 100) {
        if (ceil_applied_pct <= 0) return true;
        var ok: u8 = 0;
        var j: u8 = 0;
        while (j < ceil_n) : (j += 1) {
            const e = &ceil_entries[j];
            if (writeStr(e.path[0..e.path_len], e.val[0..e.val_len])) ok += 1;
        }
        if (ok > 0 or ceil_n == 0) {
            ceil_applied_pct = 0;
            var ub: [128]u8 = undefined;
            _ = linux.unlink(cstr(&ub, CEIL_BAK));
            return true;
        }
        return false;
    }
    if (pct == ceil_applied_pct) return true;
    var freqs: [8]u64 = undefined;
    var fn_: u8 = 0;
    var i: u32 = 0;
    while (i < 32 and fn_ < 8) : (i += 1) {
        var pb: [128]u8 = undefined;
        const p = std.fmt.bufPrint(&pb, "/sys/devices/system/cpu/cpu{d}/cpufreq/cpuinfo_max_freq", .{i}) catch continue;
        const f = readI64(p);
        if (f > 0) {
            const uf: u64 = @intCast(f);
            if (fn_ == 0 or freqs[fn_ - 1] != uf) {
                freqs[fn_] = uf;
                fn_ += 1;
            }
        }
    }
    var wrote: u8 = 0;
    var j: u8 = 0;
    while (j < ceil_n) : (j += 1) {
        if (j >= fn_) break;
        const mhz = freqs[j] / 1000 * @as(u64, @intCast(pct)) / 100;
        var vb: [24]u8 = undefined;
        const vs = std.fmt.bufPrint(&vb, "{d}", .{mhz}) catch continue;
        if (writeStr(ceil_entries[j].path[0..ceil_entries[j].path_len], vs)) wrote += 1;
    }
    if (wrote > 0) {
        ceil_applied_pct = pct;
        return true;
    }
    return false;
}

/// 崩溃恢复：把备份文件里的原值写回并删除备份
fn ceilingRecoverFromBak() bool {
    var buf: [512]u8 = undefined;
    const n = readAll(CEIL_BAK, &buf) orelse return false;
    var it = std.mem.tokenizeScalar(u8, buf[0..n], '\n');
    var ok: u8 = 0;
    while (it.next()) |line| {
        const sp = std.mem.indexOfScalar(u8, line, ' ') orelse continue;
        const p = line[0..sp];
        const v = std.mem.trim(u8, line[sp + 1 ..], " \t\r");
        if (v.len == 0) continue;
        if (writeStr(p, v)) ok += 1;
    }
    var ub: [128]u8 = undefined;
    _ = linux.unlink(cstr(&ub, CEIL_BAK));
    return ok > 0;
}

/// TARGET_FPS=0 时自动检测刷新率：dumpsys SurfaceFlinger 优先，sysfs 兜底
fn detectRefreshRate() u32 {
    var fds: [2]linux.fd_t = undefined;
    if (!sysOk(linux.pipe(&fds))) return 0;
    const pid = linux.fork();
    if (!sysOk(pid)) {
        _ = linux.close(fds[0]);
        _ = linux.close(fds[1]);
        return 0;
    }
    if (pid == 0) {
        _ = linux.dup2(fds[1], 1);
        _ = linux.close(fds[0]);
        _ = linux.close(fds[1]);
        var argv = [_]?[*:0]const u8{ "dumpsys", "SurfaceFlinger", null };
        var envp = [_]?[*:0]const u8{ "PATH=/system/bin:/sbin:/vendor/bin", null };
        _ = linux.execve("/system/bin/dumpsys", @ptrCast(&argv), @ptrCast(&envp));
        linux.exit(127);
    }
    _ = linux.close(fds[1]);
    var buf: [16384]u8 = undefined;
    var total: usize = 0;
    while (total < buf.len) {
        const n = linux.read(fds[0], buf[total..].ptr, buf.len - total);
        if (!sysOk(n) or n == 0) break;
        total += n;
    }
    _ = linux.close(fds[0]);
    var status: i32 = 0;
    _ = linux.wait4(@intCast(pid), &status, 0, null);
    var it = std.mem.tokenizeAny(u8, buf[0..total], " \t\r\n");
    while (it.next()) |tok| {
        if (std.mem.startsWith(u8, tok, "refresh-rate:")) {
            var rest = std.mem.trim(u8, tok["refresh-rate:".len..], " \t\r\n");
            if (rest.len == 0) {
                rest = it.next() orelse continue;
            }
            const f = std.fmt.parseFloat(f64, rest) catch continue;
            if (f >= 30.0 and f <= 240.0) return @intFromFloat(@round(f));
        }
    }
    for ([_][]const u8{ "/sys/class/display/mode", "/sys/class/graphics/fb0/mode" }) |p| {
        var vb: [256]u8 = undefined;
        const vn = readAll(p, &vb) orelse continue;
        const sv = std.mem.trim(u8, vb[0..vn], " \t\r\n");
        if (std.mem.indexOfScalar(u8, sv, '@')) |at| {
            const rest = std.mem.trim(u8, sv[at + 1 ..], " \t\r\n");
            const f = std.fmt.parseFloat(f64, rest) catch continue;
            if (f >= 30.0 and f <= 240.0) return @intFromFloat(@round(f));
        }
    }
    return 0;
}

// ================= 主循环 =================
var stop: bool = false;
var reload_req: bool = false;

fn onSig(_: linux.SIG) callconv(.c) void {
    stop = true;
}

fn onSigUsr1(_: linux.SIG) callconv(.c) void {
    reload_req = true;
}

fn writeState(engaged: bool, tid: u32, busy: i32, temp: i32, over: bool, ceil_low: bool, frames: u64, events: u64, eng: u64, rel: u64, dev: bool) void {
    var buf: [512]u8 = undefined;
    const s = std.fmt.bufPrint(&buf,
        "{{\"engaged\":{},\"tid\":{},\"busy\":{},\"temp\":{},\"overTemp\":{},\"ceilingLow\":{},\"frames\":{},\"events\":{},\"engages\":{},\"releases\":{},\"dev\":{}}}",
        .{ engaged, tid, busy, temp, over, ceil_low, frames, events, eng, rel, dev }) catch return;
    _ = writeAll(STATE_PATH, s);
}

pub fn main(init: std.process.Init) !void {
    const arena = init.arena.allocator();
    const args = init.minimal.args.toSlice(arena) catch &[_][:0]const u8{};
    const cmd = if (args.len > 1) args[1] else "run";

    if (std.mem.eql(u8, cmd, "version")) {
        printOut("Finding X fxd (zig) 2.2.0\n");
        return;
    }
    if (std.mem.eql(u8, cmd, "status")) {
        var sbuf: [2048]u8 = undefined;
        if (readAll(STATE_PATH, &sbuf)) |sn| {
            _ = linux.write(1, sbuf[0..sn].ptr, sn);
            printOut("\n");
        } else {
            printOut("state: (none)\n");
        }
        return;
    }
    if (std.mem.eql(u8, cmd, "recover")) {
        restoreBackup();
        return;
    }

    // run（默认）：主循环
    mkdirP(DATA_DIR);
    mkdirP(DATA_DIR ++ "/log");
    mkdirP(DATA_DIR ++ "/backup");

    // 防双实例
    {
        var b: [32]u8 = undefined;
        const n = readAll(PID_PATH, &b) orelse 0;
        if (n > 0) {
            const old = std.fmt.parseInt(i32, std.mem.trim(u8, b[0..n], " \t\r\n"), 10) catch 0;
            const self_pid: i32 = @intCast(linux.getpid());
            if (old > 0 and old != self_pid) {
                const rc = linux.kill(old, @enumFromInt(0));
                if (@as(isize, @bitCast(rc)) == 0) return;
            }
        }
    }
    {
        var pb: [32]u8 = undefined;
        const ps = std.fmt.bufPrint(&pb, "{d}", .{linux.getpid()}) catch "";
        _ = writeAll(PID_PATH, ps);
    }

    var sa = linux.Sigaction{
        .handler = .{ .handler = onSig },
        .mask = std.mem.zeroes(linux.sigset_t),
        .flags = 0,
    };
    _ = linux.sigaction(.TERM, &sa, null);
    _ = linux.sigaction(.INT, &sa, null);
    var sa1 = linux.Sigaction{
        .handler = .{ .handler = onSigUsr1 },
        .mask = std.mem.zeroes(linux.sigset_t),
        .flags = 0,
    };
    _ = linux.sigaction(.USR1, &sa1, null);

    var cfg = loadConfig(DATA_DIR ++ "/findingx.conf");
    logf("fxd-zig 启动 v2.2.0（fps={d} sample={d}ms）", .{ cfg.target_fps, cfg.sample_ms });
    if (!cfg.enabled) {
        logf("ENABLED=0，退出", .{});
        return;
    }
    applySavedParams();

    var devb: [64]u8 = undefined;
    const devrc = linux.open(cstr(&devb, DEV_PATH), .{ .ACCMODE = .RDWR }, 0);
    if (!sysOk(devrc)) {
        logf("dev_open 失败（{s}）", .{DEV_PATH});
        return;
    }
    const fd: i32 = @intCast(devrc);
    defer _ = linux.close(fd);

    if (ioctlPkg(fd, CMD_CONNECT, 1, 0, cfg.ident)) {
        logf("connect api=1 成功", .{});
    }
    if (cfg.enable_gpu_policy) {
        var pp: [128]u8 = undefined;
        const p = std.fmt.bufPrint(&pp, PARAM_DIR ++ "/enable_gpu_policy", .{}) catch "";
        if (p.len > 0) _ = writeStr(p, "1");
    }
    {
        var pp: [128]u8 = undefined;
        const p = std.fmt.bufPrint(&pp, PARAM_DIR ++ "/ifas_enable", .{}) catch "";
        if (p.len > 0) _ = writeStr(p, "1");
    }
    // TARGET_FPS=0：自动检测刷新率（失败回落 60）
    if (cfg.target_fps == 0) {
        const det = detectRefreshRate();
        cfg.target_fps = if (det >= 30 and det <= 240) det else 60;
        logf("fps: TARGET_FPS=0，自动检测刷新率 {d}", .{cfg.target_fps});
    }
    // fixed_target_fps 跟随 TARGET_FPS（内核换算帧周期用）
    {
        var pp: [128]u8 = undefined;
        const p = std.fmt.bufPrint(&pp, PARAM_DIR ++ "/fixed_target_fps", .{}) catch "";
        if (p.len > 0) {
            var vb: [16]u8 = undefined;
            const vs = std.fmt.bufPrint(&vb, "{d}", .{cfg.target_fps}) catch "";
            if (vs.len > 0) _ = writeStr(p, vs);
        }
    }
    // 崩溃残留的频率上限还原，然后备份当前原值
    if (ceilingRecoverFromBak()) logf("ceiling: 还原上次崩溃残留的频率上限", .{});
    ceilingSaveOrig();

    var tid: u32 = 1;
    var cur_pkg_buf: [64]u8 = undefined;
    var cur_pkg_len: u8 = 0;
    var engaged = false;
    var low_cnt: u32 = 0;
    var last_release_ms: i64 = 0;
    var over_temp = false;
    var ceiling_low_pct: i32 = 0;
    var last_temp: i32 = -1;
    var last_temp_ms: i64 = 0;
    var rise_rate_cps: f64 = 0;
    var prev_proc: u64 = 0;
    var frames: u64 = 0;
    var events: u64 = 0;
    var engages: u64 = 0;
    var releases: u64 = 0;
    var cfg_due: i64 = 0;
    var scan_due: i64 = 0;
    var state_due: i64 = 0;
    // 采样降频与精确帧调度
    var last_sample_ms: i64 = 0;
    var last_busy: i32 = -1;
    var last_temp_val: i32 = -1;
    var last_over: bool = false;
    var next_deadline: i64 = 0;

    while (!stop) {
        const now = nowMs();

        if (reload_req or now >= cfg_due) {
            reload_req = false;
            cfg_due = now + 5000;
            cfg = loadConfig(DATA_DIR ++ "/findingx.conf");
            // ifas_enable 守护
            var pp: [128]u8 = undefined;
            const p = std.fmt.bufPrint(&pp, PARAM_DIR ++ "/ifas_enable", .{}) catch "";
            if (p.len > 0) {
                const cur = readI64(p);
                if (cur != 1) {
                    _ = writeStr(p, "1");
                    logf("params: ifas_enable 被重置，已重新置 1", .{});
                }
            }
            if (cfg.target_fps == 0) {
                const det = detectRefreshRate();
                cfg.target_fps = if (det >= 30 and det <= 240) det else 60;
            }
            {
                var fp: [128]u8 = undefined;
                const fpp = std.fmt.bufPrint(&fp, PARAM_DIR ++ "/fixed_target_fps", .{}) catch "";
                if (fpp.len > 0) {
                    var vb: [16]u8 = undefined;
                    const vs = std.fmt.bufPrint(&vb, "{d}", .{cfg.target_fps}) catch "";
                    if (vs.len > 0) _ = writeStr(fpp, vs);
                }
            }
        }

        // 目标扫描
        if (cfg.app_n > 0 and now >= scan_due) {
            scan_due = now + @as(i64, @intCast(cfg.scan_ms));
            var found: u32 = 0;
            var found_pkg: [64]u8 = undefined;
            var found_len: u8 = 0;
            var i: u8 = 0;
            while (i < cfg.app_n) : (i += 1) {
                const pkg = cfg.apps[i][0..cfg.app_len[i]];
                const pid = findPid(pkg);
                if (pid > 0) {
                    found = pid;
                    @memcpy(found_pkg[0..pkg.len], pkg);
                    found_len = @intCast(pkg.len);
                    break;
                }
            }
            if (found > 0 and found != tid) {
                if (engaged) {
                    _ = ioctlPkg(fd, CMD_CONNECT, tid, 0, cfg.ident);
                    engaged = false;
                    releases += 1;
                }
                tid = found;
                @memcpy(cur_pkg_buf[0..found_len], found_pkg[0..found_len]);
                cur_pkg_len = found_len;
                logf("target: tid={d}（{s}）", .{ tid, cur_pkg_buf[0..cur_pkg_len] });
            } else if (found == 0 and tid != 1) {
                if (engaged) {
                    _ = ioctlPkg(fd, CMD_CONNECT, tid, 0, cfg.ident);
                    engaged = false;
                    releases += 1;
                    logf("release: 目标退出", .{});
                }
                tid = 1;
                cur_pkg_len = 0;
            }
        }

        // ---- 采样（降频）：engage 时每 60ms 一次（≈每 4 帧），
        //      避免采样耗时把投递周期拉长到 20–30ms（内核会按 jank 判定过度升频）----
        var busy: i32 = last_busy;
        var temp: i32 = last_temp_val;
        over_temp = last_over;

        if (!engaged or now - last_sample_ms >= 60) {
            last_sample_ms = now;
            const gb = gpuBusy();
            const cb = cpuBusy(tid, &prev_proc);
            busy = -1;
            if (gb >= 0 and cb >= 0) {
                busy = if (gb > cb) gb else cb;
            } else if (gb >= 0) {
                busy = gb;
            } else if (cb >= 0) {
                busy = cb;
            }
            if (gb < 0 and cb < 0 and !engaged) {
                sleepNs(200 * 1_000_000);
                continue;
            }

            // 温度 + 变化率（预判用）：间隔 ≥0.5s 才更新
            temp = thermalRead();
            if (last_temp_ms != 0 and temp >= 0 and last_temp >= 0) {
                const dt = @as(f64, @floatFromInt(now - last_temp_ms)) / 1000.0;
                if (dt >= 0.5) {
                    rise_rate_cps = @as(f64, @floatFromInt(temp - last_temp)) / dt;
                    last_temp = temp;
                    last_temp_ms = now;
                }
            } else {
                last_temp = temp;
                last_temp_ms = now;
            }

            // 温度分级：找当前温度对应的压制档位（空表 = 单阈值逻辑）
            var stage_pct: i32 = 100;
            if (cfg.temp_limit > 0 and temp >= 0) {
                if (cfg.stage_n == 0) {
                    if (temp >= cfg.temp_limit) stage_pct = cfg.temp_ceiling;
                } else {
                    var si: u8 = 0;
                    while (si < cfg.stage_n) : (si += 1) {
                        const st = cfg.stages[si];
                        if (temp >= st.temp and st.pct < stage_pct) stage_pct = st.pct;
                    }
                    // 预判：上升过快且接近门控线，提前压到起始档
                    if (rise_rate_cps > @as(f64, @floatFromInt(cfg.rise_rate)) / 10.0 and
                        temp >= cfg.temp_limit - 5 and stage_pct > cfg.temp_ceiling)
                    {
                        stage_pct = cfg.temp_ceiling;
                    }
                }
                // 迟滞：不急于恢复已压的档
                if (ceiling_low_pct > 0 and stage_pct > ceiling_low_pct and temp > cfg.temp_resume) {
                    stage_pct = ceiling_low_pct;
                }
            }
            over_temp = cfg.temp_limit > 0 and temp >= 0 and temp >= cfg.temp_limit;

            // 应用压制 / 恢复
            // 只在有目标应用（或正在投递）时压频；桌面/空闲不压，
            // 否则开机热机阶段桌面会被 ceiling 拖慢。
            const active_target = tid != 1 or cur_pkg_len > 0 or engaged;
            if (active_target) {
                if (stage_pct < 100) {
                    if (ceilingSetPct(stage_pct) and ceiling_low_pct != stage_pct) {
                        ceiling_low_pct = stage_pct;
                        logf("thermal: {d}℃ → 最高频压至 {d}%（温度变化 {d:.1}℃/s）", .{ temp, stage_pct, rise_rate_cps });
                    }
                } else if (ceiling_low_pct > 0) {
                    if (ceilingSetPct(100)) {
                        logf("thermal: 温度恢复，最高频上限已还原", .{});
                        ceiling_low_pct = 0;
                    }
                }
            } else if (ceiling_low_pct > 0) {
                if (ceilingSetPct(100)) {
                    logf("thermal: 无目标应用，频率上限已还原", .{});
                    ceiling_low_pct = 0;
                }
            }

            // 档位
            const lv = appLevel(&cfg, cur_pkg_buf[0..cur_pkg_len]);
            const eff = LEVEL_PARAMS[lv - 1];
            const eff_high: i32 = @intCast(eff[0]);
            const eff_low: i32 = @intCast(eff[1]);
            const eff_confirm: u32 = @intCast(eff[2]);
            const eff_cooldown: i64 = @intCast(eff[3]);

            if (busy <= eff_low) {
                low_cnt += 1;
            } else {
                low_cnt = 0;
            }

            if (engaged) {
                const should_release = over_temp or
                    (busy <= eff_low and low_cnt >= eff_confirm) or
                    (cfg.app_n > 0 and tid == 1);
                if (should_release) {
                    _ = ioctlPkg(fd, CMD_CONNECT, tid, 0, cfg.ident);
                    engaged = false;
                    releases += 1;
                    last_release_ms = now;
                    logf("release: busy={d}%", .{busy});
                }
            } else if (!over_temp and busy >= eff_high and
                (last_release_ms == 0 or now - last_release_ms >= eff_cooldown))
            {
                if (ioctlPkg(fd, CMD_CONNECT, tid, 0, cfg.ident)) {
                    engaged = true;
                    engages += 1;
                    logf("engage: tid={d} busy={d}%", .{ tid, busy });
                } else {
                    logf("engage: connect 失败", .{});
                }
            }

            last_busy = busy;
            last_temp_val = temp;
            last_over = over_temp;
        }

        // ---- 投递（每轮一帧，按 deadline 对齐，采样耗时不叠加到周期上）----
        if (engaged) {
            const frame_ms: i64 = @intCast(1000 / @max(cfg.target_fps, 1));
            if (next_deadline == 0) next_deadline = nowMs();
            if (cfg.enable_gpu_events) {
                if (ioctlPkg(fd, CMD_GPU, tid, 1, cfg.ident)) events += 1;
                const w1 = next_deadline - nowMs();
                if (w1 > 0) sleepNs(@as(u64, @intCast(w1)) * 1_000_000);
                if (ioctlPkg(fd, CMD_GPU, tid, 0, cfg.ident)) events += 1;
            }
            if (ioctlPkg(fd, CMD_CPU, tid, 0, cfg.ident)) events += 1;
            frames += 1; // 每轮一帧，与 GPU 开关解耦
            next_deadline += frame_ms;
            const w = next_deadline - nowMs();
            if (w > 0) {
                sleepNs(@as(u64, @intCast(w)) * 1_000_000);
            } else {
                next_deadline = nowMs(); // 追不上就重置，避免积压
            }
        } else {
            sleepNs(200 * 1_000_000);
            next_deadline = 0;
        }

        if (now >= state_due) {
            state_due = now + 1000;
            writeState(engaged, tid, busy, temp, over_temp, ceiling_low_pct > 0, frames, events, engages, releases, fd >= 0);
        }
    }

    // 退出还原
    logf("fxd-zig 退出：还原", .{});
    if (engaged) _ = ioctlPkg(fd, CMD_CONNECT, tid, 0, cfg.ident);
    _ = ioctlPkg(fd, CMD_CONNECT, 1, 0, cfg.ident);
    _ = ceilingSetPct(100);
    writeState(false, 0, -1, -1, false, false, frames, events, engages, releases, false);
}
