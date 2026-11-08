// fxd.zig —— Finding X 守护进程的 Zig 原型
//
// 目的：验证 Zig 能否在 AArch64 Android 上完成 fxd 的核心工作：
//   1) 打开 /proc/perfmgr/perf_ioctl
//   2) 用固定 identifier 投递 CPU 帧事件（0x40286701，startend 必须为 0）
//   3) 读 /proc/stat 做负载采样
//   4) 防双实例、日志、engage/release
//
// 编译（有 NDK，动态链接）：
//   zig build-exe fxd.zig -target aarch64-linux-android -O ReleaseSmall ^
//     -I D:\Android\ndk\29.0.14206865\toolchains\llvm\prebuilt\windows-x86_64\sysroot\usr\include ^
//     -L D:\Android\ndk\29.0.14206865\toolchains\llvm\prebuilt\windows-x86_64\sysroot\usr\lib\aarch64-linux-android\26
//
// 编译（musl 全静态，不需要 NDK）：
//   zig build-exe fxd.zig -target aarch64-linux-musl -O ReleaseSmall -fstrip
//
// 说明：不同 Zig 版本的 std.os.linux / std.posix 签名有差异（0.13 → 0.14 有 break change），
// 本文件按 0.14 风格书写，首次编译若报签名错误按提示微调即可。

const std = @import("std");
const linux = std.os.linux;

const DEV_PATH = "/proc/perfmgr/perf_ioctl";
const CMD_CPU: u32 = 0x40286701;
const CMD_CONNECT: u32 = 0x4028670f;
const IDENT: u64 = 0x5858585858585858;

const LOG_PATH = "/data/adb/findingx/log/fxd-zig.log";
const PID_PATH = "/data/adb/findingx/fxd.pid";

/// 内核 pkg：40 字节，identifier @ +0x20（反汇编验证）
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
    var p = Pkg{
        .tid = tid,
        .startend = startend,
        .pad0 = 0,
        .pad1 = 0,
        .pad2 = 0,
        .identifier = ident,
    };
    const rc = linux.ioctl(fd, cmd, @intFromPtr(&p));
    return @as(isize, @bitCast(rc)) >= 0;
}

var log_buf: [512]u8 = undefined;

fn logf(comptime fmt: []const u8, args: anytype) void {
    const f = std.fs.openFileAbsolute(LOG_PATH, .{ .mode = .write_only }) catch return;
    defer f.close();
    f.seekFromEnd(0) catch {};
    const line = std.fmt.bufPrint(&log_buf, fmt ++ "\n", args) catch return;
    _ = f.write(line) catch {};
}

/// 读 /proc/stat 的非空闲占比（与 PerfDog 同口径）
fn readCpuPct() i32 {
    var buf: [512]u8 = undefined;
    const f = std.fs.openFileAbsolute("/proc/stat", .{}) catch return -1;
    defer f.close();
    const n = f.read(&buf) catch return -1;
    var it = std.mem.tokenizeScalar(u8, buf[0..n], ' ');
    _ = it.next() orelse return -1; // "cpu"
    var total: i64 = 0;
    var idle: i64 = 0;
    var i: usize = 0;
    while (it.next()) |tok| : (i += 1) {
        const v = std.fmt.parseInt(i64, tok, 10) catch continue;
        total += v;
        if (i == 3 or i == 4) idle += v; // idle + iowait
    }
    if (total <= 0) return -1;
    return @intCast(@divTrunc((total - idle) * 100, total));
}

fn pidAlive(pid: i32) bool {
    const rc = linux.kill(pid, 0);
    return @as(isize, @bitCast(rc)) == 0;
}

pub fn main() !void {
    // 防双实例
    if (std.fs.openFileAbsolute(PID_PATH, .{})) |pf| {
        var b: [32]u8 = undefined;
        const n = pf.read(&b) catch 0;
        pf.close();
        if (n > 0) {
            const old = std.fmt.parseInt(i32, std.mem.trim(u8, b[0..n], " \t\r\n"), 10) catch 0;
            if (old > 0 and old != @as(i32, @intCast(linux.getpid())) and pidAlive(old)) {
                return;
            }
        }
    } else |_| {}

    std.fs.makeDirAbsolute("/data/adb/findingx/log") catch {};
    {
        const pf = try std.fs.createFileAbsolute(PID_PATH, .{});
        defer pf.close();
        var pb: [32]u8 = undefined;
        const s = try std.fmt.bufPrint(&pb, "{d}", .{linux.getpid()});
        _ = try pf.write(s);
    }

    logf("fxd-zig 启动 pid={d}", .{linux.getpid()});

    const fd = std.posix.open(DEV_PATH, .{ .ACCMODE = .RDWR }, 0) catch {
        logf("dev_open 失败（{s}），IFAS 空转", .{DEV_PATH});
        return;
    };
    defer std.posix.close(fd);

    // connect(api=1) 登记 buffer；固定 IDENT 避免 25 项防泄漏
    if (ioctlPkg(fd, CMD_CONNECT, 1, 1, IDENT)) {
        logf("connect api=1 成功", .{});
    } else {
        logf("connect api=1 失败（dev 不可用）", .{});
    }

    const frame_ns: u64 = 16_666_666; // 60fps
    var engaged = false;
    var low_cnt: u32 = 0;

    while (true) {
        const busy = readCpuPct();

        if (busy >= 25 and !engaged) {
            engaged = true;
            logf("engage busy={d}%", .{busy});
        } else if (engaged and busy <= 10) {
            low_cnt += 1;
            if (low_cnt >= 8) {
                engaged = false;
                low_cnt = 0;
                _ = ioctlPkg(fd, CMD_CONNECT, 1, 0, IDENT); // 释放
                logf("release busy={d}%", .{busy});
            }
        } else {
            low_cnt = 0;
        }

        if (engaged and busy >= 0) {
            _ = ioctlPkg(fd, CMD_CPU, 1, 0, IDENT); // CPU 通道 startend 必须为 0
            std.time.sleep(frame_ns);
        } else {
            std.time.sleep(200 * std.time.ns_per_ms);
        }
    }
}
