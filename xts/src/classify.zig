const std = @import("std");

pub const Role = enum {
    critical,
    worker,
    other,
};

const critical_names = [_][]const u8{
    "RenderThread",
    "UnityMain",
    "UnityGfx",
    "hwuiTask0",
    "hwuiTask1",
    "GPU completion",
    "GpuCompletion",
    "Vulkan",
    "EGL",
    "GrGLThread",
    "SurfaceFlinger",
};

const worker_fragments = [_][]const u8{
    "alloc",
    "cleaner",
    "pool",
    "worker",
    "task",
    "daemon",
    "thread",
    "async",
    "finalizer",
    "jit",
    "background",
    "decode",
    "encode",
    "preload",
    "download",
    "upload",
    "compress",
    "parser",
    "logger",
    "timer",
    "sensor",
    "audio",
};

fn lowerBuf(buf: []u8, s: []const u8) []const u8 {
    const n = @min(buf.len, s.len);
    for (s[0..n], 0..) |c, i| buf[i] = std.ascii.toLower(c);
    return buf[0..n];
}

fn containsToken(hay: []const u8, needle: []const u8) bool {
    if (needle.len == 0 or needle.len > hay.len) return false;
    var i: usize = 0;
    while (i + needle.len <= hay.len) : (i += 1) {
        if (!std.mem.eql(u8, hay[i .. i + needle.len], needle)) continue;
        const before_ok = i == 0 or !std.ascii.isAlphanumeric(hay[i - 1]);
        const end = i + needle.len;
        const after_ok = end == hay.len or !std.ascii.isAlphanumeric(hay[end]);
        if (before_ok or after_ok) return true;
    }
    return false;
}

pub fn classify(comm: []const u8, is_main: bool) Role {
    if (is_main) return .critical;

    var buf: [64]u8 = undefined;
    const lower = lowerBuf(&buf, comm);

    for (critical_names) |name| {
        var name_buf: [64]u8 = undefined;
        if (std.mem.eql(u8, lower, lowerBuf(&name_buf, name))) return .critical;
    }

    for (worker_fragments) |frag| {
        if (containsToken(lower, frag)) return .worker;
    }

    return .other;
}

pub fn roleName(role: Role) []const u8 {
    return switch (role) {
        .critical => "critical",
        .worker => "worker",
        .other => "other",
    };
}

test "main thread is critical" {
    try std.testing.expectEqual(Role.critical, classify("com.example.game", true));
    try std.testing.expectEqual(Role.critical, classify("main", true));
}

test "render threads are critical" {
    try std.testing.expectEqual(Role.critical, classify("RenderThread", false));
    try std.testing.expectEqual(Role.critical, classify("renderthread", false));
    try std.testing.expectEqual(Role.critical, classify("UnityMain", false));
    try std.testing.expectEqual(Role.critical, classify("hwuiTask1", false));
    try std.testing.expectEqual(Role.critical, classify("GPU completion", false));
}

test "auxiliary threads are workers" {
    try std.testing.expectEqual(Role.worker, classify("pool-3-thread-1", false));
    try std.testing.expectEqual(Role.worker, classify("FinalizerDaemon", false));
    try std.testing.expectEqual(Role.worker, classify("AsyncTask #2", false));
    try std.testing.expectEqual(Role.worker, classify("DefaultExecutorWorker", false));
    try std.testing.expectEqual(Role.worker, classify("AudioTrack", false));
    try std.testing.expectEqual(Role.worker, classify("Jit thread pool", false));
}

test "token matching does not over-match account-like names" {
    try std.testing.expectEqual(Role.other, classify("AccountManager", false));
    try std.testing.expectEqual(Role.other, classify("Counter", false));
    try std.testing.expectEqual(Role.other, classify("DiscountCalculator", false));
}

test "unknown threads stay untouched" {
    try std.testing.expectEqual(Role.other, classify("DefaultDispatch", false));
    try std.testing.expectEqual(Role.other, classify("Signal Catcher", false));
    try std.testing.expectEqual(Role.other, classify("binder:1234_5", false));
}
