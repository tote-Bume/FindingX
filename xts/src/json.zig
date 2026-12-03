const std = @import("std");

pub const State = struct {
    running: bool = false,
    pid: i32 = 0,
    profile: []const u8 = "balanced",
    app: []const u8 = "",
    targets: []const u8 = "",
    managed: u32 = 0,
    critical: u32 = 0,
    worker: u32 = 0,
    other: u32 = 0,
    uptime_s: u64 = 0,
    version: []const u8 = "1.0.0",
    message: []const u8 = "",
};

fn appendEscaped(out: *std.ArrayList(u8), allocator: std.mem.Allocator, s: []const u8) !void {
    try out.append(allocator, '"');
    for (s) |c| {
        switch (c) {
            '"' => try out.appendSlice(allocator, "\\\""),
            '\\' => try out.appendSlice(allocator, "\\\\"),
            '\n' => try out.appendSlice(allocator, "\\n"),
            '\r' => try out.appendSlice(allocator, "\\r"),
            '\t' => try out.appendSlice(allocator, "\\t"),
            0...0x08, 0x0b, 0x0c, 0x0e...0x1f => {
                var buf: [8]u8 = undefined;
                const hex = try std.fmt.bufPrint(&buf, "\\u{x:0>4}", .{c});
                try out.appendSlice(allocator, hex);
            },
            else => try out.append(allocator, c),
        }
    }
    try out.append(allocator, '"');
}

fn appendU64(out: *std.ArrayList(u8), allocator: std.mem.Allocator, v: u64) !void {
    var buf: [24]u8 = undefined;
    const s = try std.fmt.bufPrint(&buf, "{d}", .{v});
    try out.appendSlice(allocator, s);
}

pub fn render(allocator: std.mem.Allocator, st: State) ![]u8 {
    var out: std.ArrayList(u8) = .empty;
    errdefer out.deinit(allocator);

    try out.appendSlice(allocator, "{\"running\":");
    try out.appendSlice(allocator, if (st.running) "true" else "false");

    try out.appendSlice(allocator, ",\"pid\":");
    try appendU64(&out, allocator, @intCast(@max(st.pid, 0)));

    try out.appendSlice(allocator, ",\"profile\":");
    try appendEscaped(&out, allocator, st.profile);

    try out.appendSlice(allocator, ",\"app\":");
    try appendEscaped(&out, allocator, st.app);

    try out.appendSlice(allocator, ",\"targets\":");
    try appendEscaped(&out, allocator, st.targets);

    try out.appendSlice(allocator, ",\"managed\":");
    try appendU64(&out, allocator, st.managed);

    try out.appendSlice(allocator, ",\"critical\":");
    try appendU64(&out, allocator, st.critical);

    try out.appendSlice(allocator, ",\"worker\":");
    try appendU64(&out, allocator, st.worker);

    try out.appendSlice(allocator, ",\"other\":");
    try appendU64(&out, allocator, st.other);

    try out.appendSlice(allocator, ",\"uptime\":");
    try appendU64(&out, allocator, st.uptime_s);

    try out.appendSlice(allocator, ",\"version\":");
    try appendEscaped(&out, allocator, st.version);

    try out.appendSlice(allocator, ",\"message\":");
    try appendEscaped(&out, allocator, st.message);

    try out.appendSlice(allocator, "}\n");
    return out.toOwnedSlice(allocator);
}

test "renders valid json with escaping" {
    const s = try render(std.testing.allocator, .{
        .running = true,
        .pid = 4242,
        .profile = "performance",
        .app = "com.example\"game\"",
        .targets = "com.a\ncom.b",
        .managed = 12,
        .critical = 3,
        .worker = 8,
        .other = 1,
        .uptime_s = 90,
        .message = "ok",
    });
    defer std.testing.allocator.free(s);
    try std.testing.expect(std.mem.indexOf(u8, s, "\"pid\":4242") != null);
    try std.testing.expect(std.mem.indexOf(u8, s, "\"running\":true") != null);
    try std.testing.expect(std.mem.indexOf(u8, s, "\\\"game\\\"") != null);
    try std.testing.expect(std.mem.indexOf(u8, s, "com.a\\ncom.b") != null);
    try std.testing.expect(s[s.len - 1] == '\n');
}

test "renders false for stopped" {
    const s = try render(std.testing.allocator, .{});
    defer std.testing.allocator.free(s);
    try std.testing.expect(std.mem.indexOf(u8, s, "\"running\":false") != null);
    try std.testing.expect(std.mem.indexOf(u8, s, "\"managed\":0") != null);
}
