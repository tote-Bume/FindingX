const std = @import("std");

const DATA = "/data/adb/findingx";
const XTS = "/data/adb/xts";
const OUT = "/data/adb/findingx/agent.json";
const PIDF = "/data/adb/findingx/agent.pid";
const STOP = "/data/adb/findingx/agent.stop";
const LOCK = "/data/adb/findingx/agent.lock";

pub fn main(init: std.process.Init) !void {
    const arena = init.arena.allocator();
    const io = init.io;
    const args = try init.minimal.args.toSlice(arena);
    const cmd: []const u8 = if (args.len > 1) args[1] else "run";

    if (std.mem.eql(u8, cmd, "run")) return run(io, arena);
    if (std.mem.eql(u8, cmd, "status")) return status(io);
    if (std.mem.eql(u8, cmd, "version")) {
        print(io, "fx-agent 1.0.0\n", .{});
        return;
    }
    print(io, "usage: fx-agent run|status|version\n", .{});
}

fn print(io: std.Io, comptime fmt: []const u8, args: anytype) void {
    var buf: [4096]u8 = undefined;
    var writer: std.Io.File.Writer = .init(.stdout(), io, &buf);
    writer.interface.print(fmt, args) catch {};
    writer.interface.flush() catch {};
}

fn readSmall(io: std.Io, path: []const u8, buf: []u8) ![]u8 {
    var file = try std.Io.Dir.cwd().openFile(io, path, .{});
    defer file.close(io);
    var reader = file.reader(io, &.{});
    var total: usize = 0;
    while (total < buf.len) {
        const n = reader.interface.readSliceShort(buf[total..]) catch |err| switch (err) {
            error.ReadFailed => return reader.err.?,
        };
        if (n == 0) break;
        total += n;
    }
    return buf[0..total];
}

fn writeSmall(io: std.Io, path: []const u8, data: []const u8) !void {
    try std.Io.Dir.cwd().writeFile(io, .{ .sub_path = path, .data = data });
}

fn exists(io: std.Io, path: []const u8) bool {
    var file = std.Io.Dir.cwd().openFile(io, path, .{}) catch return false;
    file.close(io);
    return true;
}

fn remove(io: std.Io, path: []const u8) void {
    std.Io.Dir.cwd().deleteFile(io, path) catch {};
}

fn readNum(io: std.Io, path: []const u8) u64 {
    var buf: [32]u8 = undefined;
    const data = readSmall(io, path, &buf) catch return 0;
    return std.fmt.parseInt(u64, std.mem.trim(u8, data, " \t\r\n"), 10) catch 0;
}

fn validJson(data: []const u8) bool {
    const t = std.mem.trim(u8, data, " \t\r\n");
    return t.len > 1 and t[0] == '{' and t[t.len - 1] == '}';
}

fn extractJsonString(data: []const u8, key: []const u8, buf: []u8) []const u8 {
    var pat_buf: [80]u8 = undefined;
    const pat = std.fmt.bufPrint(&pat_buf, "\"{s}\":\"", .{key}) catch return "";
    var idx: usize = 0;
    while (idx + pat.len <= data.len) : (idx += 1) {
        if (!std.mem.eql(u8, data[idx .. idx + pat.len], pat)) continue;
        const start = idx + pat.len;
        var end = start;
        while (end < data.len and data[end] != '"') : (end += 1) {}
        if (end >= data.len or end - start > buf.len) return "";
        @memcpy(buf[0 .. end - start], data[start..end]);
        return buf[0 .. end - start];
    }
    return "";
}

fn cpuBusy(io: std.Io, prev_total: *u64, prev_idle: *u64) u32 {
    var buf: [512]u8 = undefined;
    const line = readSmall(io, "/proc/stat", &buf) catch return 0;
    var it = std.mem.tokenizeAny(u8, line, " \t\r\n");
    _ = it.next();
    var vals: [8]u64 = .{ 0, 0, 0, 0, 0, 0, 0, 0 };
    var i: usize = 0;
    while (i < vals.len) : (i += 1) {
        const tok = it.next() orelse break;
        vals[i] = std.fmt.parseInt(u64, tok, 10) catch 0;
    }
    var total: u64 = 0;
    for (vals) |v| total += v;
    const idle = vals[3] + vals[4];
    defer {
        prev_total.* = total;
        prev_idle.* = idle;
    }
    if (prev_total.* == 0 or total <= prev_total.*) return 0;
    const dt = total - prev_total.*;
    const di = idle -| prev_idle.*;
    return @intCast((dt - di) * 100 / dt);
}

fn topAppBusy(io: std.Io, alloc: std.mem.Allocator, prev_ticks: *u64, prev_ms: *i64, prev_n: *u32) u32 {
    var list_buf: [16384]u8 = undefined;

    const procs = readSmall(io, "/sys/fs/cgroup/cgroup.procs", &list_buf) catch
        readSmall(io, "/dev/cpuset/top-app/tasks", &list_buf) catch {
        prev_ticks.* = 0;
        return 0;
    };
    _ = alloc;
    var ticks: u64 = 0;
    var n: u32 = 0;
    var it = std.mem.tokenizeAny(u8, procs, " \t\r\n");
    while (it.next()) |tok| {
        const pid = std.fmt.parseInt(u32, tok, 10) catch continue;
        var stat_buf: [2048]u8 = undefined;
        var path_buf: [64]u8 = undefined;
        const path = std.fmt.bufPrint(&path_buf, "/proc/{d}/stat", .{pid}) catch continue;
        const stat = readSmall(io, path, &stat_buf) catch continue;

        const rp = std.mem.lastIndexOfScalar(u8, stat, ')') orelse continue;
        var fit = std.mem.tokenizeAny(u8, stat[rp + 1 ..], " \t\r\n");

        var fi: usize = 0;
        var ut: u64 = 0;
        var st: u64 = 0;
        while (fit.next()) |f| {
            if (fi == 11) ut = std.fmt.parseInt(u64, f, 10) catch 0;
            if (fi == 12) {
                st = std.fmt.parseInt(u64, f, 10) catch 0;
                break;
            }
            fi += 1;
        }
        ticks += ut + st;
        n += 1;
    }
    const now_ms: i64 = @intCast(@divTrunc(std.Io.Timestamp.now(io, .awake).nanoseconds, 1_000_000));
    defer {
        prev_ticks.* = ticks;
        prev_ms.* = now_ms;
        prev_n.* = n;
    }
    if (prev_ms.* == 0 or ticks < prev_ticks.*) return 0;
    const dt_ms = now_ms - prev_ms.*;
    if (dt_ms <= 0) return 0;

    const dticks = ticks - prev_ticks.*;
    const pct = dticks * 100 / (@as(u64, @intCast(dt_ms)) * 100 / 1000);
    return @intCast(@min(pct, 400));
}

fn policies(io: std.Io, alloc: std.mem.Allocator, out: *std.ArrayList(u8)) !void {
    var dir = std.Io.Dir.openDirAbsolute(io, "/sys/devices/system/cpu", .{ .iterate = true }) catch return;
    defer dir.close(io);
    var it = dir.iterate();
    var first = true;
    while (try it.next(io)) |entry| {
        if (!std.mem.startsWith(u8, entry.name, "cpu")) continue;
        const idx = std.fmt.parseInt(u16, entry.name[3..], 10) catch continue;
        var p1: [128]u8 = undefined;
        var p2: [128]u8 = undefined;
        var p3: [128]u8 = undefined;
        const cur_path = try std.fmt.bufPrint(&p1, "/sys/devices/system/cpu/cpu{d}/cpufreq/scaling_cur_freq", .{idx});
        const min_path = try std.fmt.bufPrint(&p2, "/sys/devices/system/cpu/cpu{d}/cpufreq/scaling_min_freq", .{idx});
        const max_path = try std.fmt.bufPrint(&p3, "/sys/devices/system/cpu/cpu{d}/cpufreq/scaling_max_freq", .{idx});
        const cur = readNum(io, cur_path);
        const mn = readNum(io, min_path);
        const mx = readNum(io, max_path);
        if (!first) try out.appendSlice(alloc, ",");
        first = false;
        try out.print(alloc, "{{\"cpu\":{d},\"cur\":{d},\"min\":{d},\"max\":{d}}}", .{ idx, cur, mn, mx });
    }
}

fn run(io: std.Io, alloc: std.mem.Allocator) !void {
    std.Io.Dir.cwd().createDirPath(io, DATA ++ "/log") catch {};
    const lock_file = std.Io.Dir.cwd().createFile(io, LOCK, .{ .read = true, .truncate = false }) catch return;
    if (!(lock_file.tryLock(io, .exclusive) catch false)) {
        lock_file.close(io);
        return;
    }
    defer lock_file.close(io);

    var pidbuf: [16]u8 = undefined;
    const pid = try std.fmt.bufPrint(&pidbuf, "{d}", .{std.os.linux.getpid()});
    writeSmall(io, PIDF, pid) catch {};
    remove(io, STOP);
    std.debug.print("agent: started pid={d}\n", .{std.os.linux.getpid()});

    var prev_total: u64 = 0;
    var prev_idle: u64 = 0;
    var tick: u32 = 0;

    var ta_ticks: u64 = 0;
    var ta_ms: i64 = 0;
    var ta_n: u32 = 0;

    var idle_ticks: u32 = 0;
    const IDLE_ENTER_TICKS: u32 = 15;
    while (true) {
        if (exists(io, STOP)) break;
        const now = std.Io.Timestamp.now(io, .awake).nanoseconds;
        const ts = @divTrunc(now, 1_000_000_000);
        const busy = cpuBusy(io, &prev_total, &prev_idle);
        const ta = topAppBusy(io, alloc, &ta_ticks, &ta_ms, &ta_n);
        var fxd_buf: [16384]u8 = undefined;
        var xts_buf: [4096]u8 = undefined;
        const fxd = readSmall(io, DATA ++ "/state.json", &fxd_buf) catch "";
        const xts = readSmall(io, XTS ++ "/state.json", &xts_buf) catch "";
        var out: std.ArrayList(u8) = .empty;
        defer out.deinit(alloc);
        try out.print(alloc, "{{\"time\":{d},\"cpuBusy\":{d},\"topAppBusy\":{d},\"topAppN\":{d},\"scene\":", .{ ts, busy, ta, ta_n });
        var scene_buf: [64]u8 = undefined;
        const scene_val = extractJsonString(fxd, "scene", &scene_buf);
        if (scene_val.len > 0) {
            try out.appendSlice(alloc, "\"");
            try out.appendSlice(alloc, scene_val);
            try out.appendSlice(alloc, "\"");
        } else {
            try out.appendSlice(alloc, "null");
        }
        try out.appendSlice(alloc, ",\"fxd\":");
        if (fxd.len > 0 and validJson(fxd)) try out.appendSlice(alloc, fxd) else try out.appendSlice(alloc, "null");
        try out.appendSlice(alloc, ",\"xts\":");
        if (xts.len > 0 and validJson(xts)) try out.appendSlice(alloc, xts) else try out.appendSlice(alloc, "null");
        try out.appendSlice(alloc, ",\"policies\":[");
        try policies(io, alloc, &out);
        try out.appendSlice(alloc, "]}\n");
        writeSmall(io, OUT, out.items) catch {};
        tick +%= 1;
        if (tick % 15 == 0) {
            std.debug.print("agent: cpu={d}% fxd={d}B xts={d}B tick={d}ms\n", .{ busy, fxd.len, xts.len, if (idle_ticks >= IDLE_ENTER_TICKS) @as(u32, 5000) else @as(u32, 2000) });
        }

        if (busy > 0 and busy < 15) {
            if (idle_ticks < IDLE_ENTER_TICKS) idle_ticks += 1;
        } else {
            idle_ticks = 0;
        }
        const interval_ms: i64 = if (idle_ticks >= IDLE_ENTER_TICKS) 5000 else 2000;
        std.Io.sleep(io, std.Io.Duration.fromMilliseconds(interval_ms), .awake) catch {};
    }
    remove(io, PIDF);
    remove(io, STOP);
    std.debug.print("agent: stopped\n", .{});
}

fn status(io: std.Io) !void {
    var buf: [32768]u8 = undefined;
    const data = readSmall(io, OUT, &buf) catch {
        print(io, "{{\"running\":false}}\n", .{});
        return;
    };
    print(io, "{s}", .{data});
}
