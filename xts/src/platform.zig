const std = @import("std");
const builtin = @import("builtin");
const xts = @import("xts");

pub const cpu_set_t = std.os.linux.cpu_set_t;

pub const CpuFreq = xts.policy.CpuFreq;

pub fn isLinux() bool {
    return builtin.os.tag == .linux;
}

pub fn readSmall(io: std.Io, path: []const u8, buf: []u8) ![]u8 {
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

pub fn writeSmall(io: std.Io, path: []const u8, data: []const u8) !void {
    try std.Io.Dir.cwd().writeFile(io, .{ .sub_path = path, .data = data });
}

pub fn exists(io: std.Io, path: []const u8) bool {
    var file = std.Io.Dir.cwd().openFile(io, path, .{}) catch return false;
    file.close(io);
    return true;
}

pub fn tidAlive(io: std.Io, tid: i32) bool {
    var path_buf: [32]u8 = undefined;
    const path = std.fmt.bufPrint(&path_buf, "/proc/{d}/comm", .{tid}) catch return false;
    var buf: [32]u8 = undefined;
    _ = readSmall(io, path, &buf) catch return false;
    return true;
}

pub fn remove(io: std.Io, path: []const u8) void {
    std.Io.Dir.cwd().deleteFile(io, path) catch {};
}

pub fn ensureDirs(io: std.Io) !void {
    try std.Io.Dir.cwd().createDirPath(io, "/data/adb/xts");
    try std.Io.Dir.cwd().createDirPath(io, "/data/adb/xts/backup");
    try std.Io.Dir.cwd().createDirPath(io, "/data/adb/xts/log");
}

pub fn collectPids(io: std.Io, allocator: std.mem.Allocator, out: *std.ArrayList(i32)) !void {
    var dir = try std.Io.Dir.openDirAbsolute(io, "/proc", .{ .iterate = true });
    defer dir.close(io);
    var it = dir.iterate();
    while (try it.next(io)) |entry| {
        if (entry.kind != .directory) continue;
        const pid = std.fmt.parseInt(i32, entry.name, 10) catch continue;
        try out.append(allocator, pid);
    }
}

pub fn collectTasks(
    io: std.Io,
    allocator: std.mem.Allocator,
    pid: i32,
    out: *std.ArrayList(i32),
) !void {
    var path_buf: [64]u8 = undefined;
    const path = try std.fmt.bufPrint(&path_buf, "/proc/{d}/task", .{pid});
    var dir = std.Io.Dir.openDirAbsolute(io, path, .{ .iterate = true }) catch return;
    defer dir.close(io);
    var it = dir.iterate();
    while (try it.next(io)) |entry| {
        if (entry.kind != .directory) continue;
        const tid = std.fmt.parseInt(i32, entry.name, 10) catch continue;
        try out.append(allocator, tid);
    }
}

pub fn readCmdline(io: std.Io, pid: i32, buf: []u8) ?[]u8 {
    var path_buf: [64]u8 = undefined;
    const path = std.fmt.bufPrint(&path_buf, "/proc/{d}/cmdline", .{pid}) catch return null;
    const data = readSmall(io, path, buf) catch return null;
    if (data.len == 0) return null;
    const end = std.mem.indexOfScalar(u8, data, 0) orelse data.len;
    if (end == 0) return null;
    return data[0..end];
}

pub fn readComm(io: std.Io, pid: i32, tid: i32, buf: []u8) ?[]const u8 {
    var path_buf: [80]u8 = undefined;
    const path = std.fmt.bufPrint(&path_buf, "/proc/{d}/task/{d}/comm", .{ pid, tid }) catch return null;
    const data = readSmall(io, path, buf) catch return null;
    const trimmed = std.mem.trim(u8, data, " \t\r\n\x00");
    if (trimmed.len == 0) return null;
    return trimmed;
}

pub fn isForegroundApp(io: std.Io, pid: i32, buf: []u8) bool {
    var path_buf: [64]u8 = undefined;
    const path = std.fmt.bufPrint(&path_buf, "/proc/{d}/cgroup", .{pid}) catch return false;
    const data = readSmall(io, path, buf) catch return false;
    return std.mem.indexOf(u8, data, "top-app") != null or
        std.mem.indexOf(u8, data, "foreground") != null;
}

pub fn collectCpuFreqs(
    io: std.Io,
    allocator: std.mem.Allocator,
    out: *std.ArrayList(CpuFreq),
) !void {
    var dir = std.Io.Dir.openDirAbsolute(io, "/sys/devices/system/cpu", .{ .iterate = true }) catch return;
    defer dir.close(io);
    var it = dir.iterate();
    while (try it.next(io)) |entry| {
        if (!std.mem.startsWith(u8, entry.name, "cpu")) continue;
        const idx = std.fmt.parseInt(u16, entry.name[3..], 10) catch continue;
        var path_buf: [128]u8 = undefined;
        const path = std.fmt.bufPrint(
            &path_buf,
            "/sys/devices/system/cpu/cpu{d}/cpufreq/cpuinfo_max_freq",
            .{idx},
        ) catch continue;
        var num_buf: [32]u8 = undefined;
        const data = readSmall(io, path, &num_buf) catch continue;
        const khz = std.fmt.parseInt(u64, std.mem.trim(u8, data, " \t\r\n\x00"), 10) catch continue;
        try out.append(allocator, .{ .cpu = idx, .khz = khz });
    }
}

pub fn getAffinity(tid: i32) !cpu_set_t {
    return std.posix.sched_getaffinity(tid);
}

const bits_per_word = @bitSizeOf(usize);

pub fn setAffinity(tid: i32, cpus: []const u16) !void {
    var set: cpu_set_t = std.mem.zeroes(cpu_set_t);
    for (cpus) |c| {
        if (c >= 1024) continue;
        set[c / bits_per_word] |= @as(usize, 1) << @intCast(c % bits_per_word);
    }
    try std.os.linux.sched_setaffinity(tid, &set);
}

pub fn restoreAffinity(tid: i32, set: cpu_set_t) void {
    std.os.linux.sched_setaffinity(tid, &set) catch {};
}

const UclampAttr = extern struct {
    size: u32 = 56,
    sched_policy: u32 = 0,
    sched_flags: u64 = 0,
    sched_nice: u32 = 0,
    sched_priority: u32 = 0,
    sched_runtime: u64 = 0,
    sched_deadline: u64 = 0,
    sched_period: u64 = 0,
    sched_util_min: u32 = 0,
    sched_util_max: u32 = 1024,
};

const SCHED_FLAG_UTIL_CLAMP_MIN: u64 = 0x20;
const SCHED_FLAG_UTIL_CLAMP_MAX: u64 = 0x40;

pub fn setUclamp(tid: i32, min: ?u16, max: ?u16) !void {
    var attr = UclampAttr{};
    if (min) |v| {
        attr.sched_util_min = v;
        attr.sched_flags |= SCHED_FLAG_UTIL_CLAMP_MIN;
    }
    if (max) |v| {
        attr.sched_util_max = v;
        attr.sched_flags |= SCHED_FLAG_UTIL_CLAMP_MAX;
    }
    const rc = std.os.linux.syscall3(.sched_setattr, @intCast(tid), @intFromPtr(&attr), 0);
    if (std.os.linux.errno(rc) != .SUCCESS) return error.SchedSetattrFailed;
}

pub fn resetUclamp(tid: i32) void {
    setUclamp(tid, 0, 1024) catch {};
}

pub const Uclamp = struct {
    min: u16,
    max: u16,
};

pub fn getUclamp(tid: i32) ?Uclamp {
    var attr = UclampAttr{};
    const rc = std.os.linux.sched_getattr(tid, @ptrCast(&attr), @sizeOf(UclampAttr), 0);
    if (std.os.linux.errno(rc) != .SUCCESS) return null;
    return .{
        .min = @intCast(@min(attr.sched_util_min, 1024)),
        .max = @intCast(@min(attr.sched_util_max, 1024)),
    };
}

pub fn moveToCpuset(io: std.Io, pid: i32, group: []const u8) !void {
    var path_buf: [160]u8 = undefined;
    const path = try std.fmt.bufPrint(&path_buf, "/dev/cpuset/{s}/tasks", .{group});
    var num_buf: [16]u8 = undefined;
    const s = try std.fmt.bufPrint(&num_buf, "{d}", .{pid});
    try writeSmall(io, path, s);
}
