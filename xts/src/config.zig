const std = @import("std");

pub const Profile = enum {
    performance,
    balanced,
    powersave,
};

pub const max_targets_len = 2048;
pub const max_cpuset_len = 96;
pub const max_target_apps = 64;

pub const Config = struct {
    enabled: bool = true,
    profile: Profile = .balanced,
    scan_ms: u32 = 1000,
    affinity_mode: bool = true,
    uclamp_mode: bool = false,
    foreground_only: bool = true,
    log_level: u8 = 1,
    targets: [max_targets_len]u8 = undefined,
    targets_len: usize = 0,
    cpuset: [max_cpuset_len]u8 = undefined,
    cpuset_len: usize = 0,

    pub fn init() Config {
        return .{};
    }

    pub fn targetSlice(self: *const Config) []const u8 {
        return self.targets[0..self.targets_len];
    }

    pub fn cpusetSlice(self: *const Config) ?[]const u8 {
        if (self.cpuset_len == 0) return null;
        return self.cpuset[0..self.cpuset_len];
    }

    pub fn hasTargets(self: *const Config) bool {
        return self.targets_len > 0;
    }
};

pub fn parseProfile(raw: []const u8) ?Profile {
    const s = std.mem.trim(u8, raw, " \t\r\n");
    if (std.ascii.eqlIgnoreCase(s, "performance")) return .performance;
    if (std.ascii.eqlIgnoreCase(s, "balanced")) return .balanced;
    if (std.ascii.eqlIgnoreCase(s, "powersave")) return .powersave;
    return null;
}

pub fn profileName(p: Profile) []const u8 {
    return switch (p) {
        .performance => "performance",
        .balanced => "balanced",
        .powersave => "powersave",
    };
}

fn parseBool(raw: []const u8, default: bool) bool {
    const s = std.mem.trim(u8, raw, " \t\r\n");
    if (s.len == 0) return default;
    if (s[0] == '1' or s[0] == 'y' or s[0] == 'Y' or s[0] == 't' or s[0] == 'T') return true;
    if (s[0] == '0' or s[0] == 'n' or s[0] == 'N' or s[0] == 'f' or s[0] == 'F') return false;
    return default;
}

fn parseU32(raw: []const u8, default: u32, min: u32, max: u32) u32 {
    const s = std.mem.trim(u8, raw, " \t\r\n");
    const v = std.fmt.parseInt(u32, s, 10) catch return default;
    return std.math.clamp(v, min, max);
}

pub fn parse(text: []const u8) Config {
    var cfg = Config.init();
    var lines = std.mem.splitScalar(u8, text, '\n');
    while (lines.next()) |raw_line| {
        const line = std.mem.trim(u8, raw_line, " \t\r");
        if (line.len == 0 or line[0] == '#') continue;
        const eq = std.mem.indexOfScalar(u8, line, '=') orelse continue;
        const key = std.mem.trim(u8, line[0..eq], " \t");
        const val = std.mem.trim(u8, line[eq + 1 ..], " \t");

        if (std.mem.eql(u8, key, "ENABLED")) {
            cfg.enabled = parseBool(val, cfg.enabled);
        } else if (std.mem.eql(u8, key, "PROFILE")) {
            if (parseProfile(val)) |p| cfg.profile = p;
        } else if (std.mem.eql(u8, key, "SCAN_MS")) {
            cfg.scan_ms = parseU32(val, cfg.scan_ms, 100, 60_000);
        } else if (std.mem.eql(u8, key, "TARGET_APPS")) {
            const n = @min(val.len, max_targets_len);
            @memcpy(cfg.targets[0..n], val[0..n]);
            cfg.targets_len = n;
        } else if (std.mem.eql(u8, key, "AFFINITY_MODE")) {
            cfg.affinity_mode = parseBool(val, cfg.affinity_mode);
        } else if (std.mem.eql(u8, key, "UCLAMP_MODE")) {
            cfg.uclamp_mode = parseBool(val, cfg.uclamp_mode);
        } else if (std.mem.eql(u8, key, "FOREGROUND_ONLY")) {
            cfg.foreground_only = parseBool(val, cfg.foreground_only);
        } else if (std.mem.eql(u8, key, "THREAD_CPUSET")) {
            const n = @min(val.len, max_cpuset_len);
            @memcpy(cfg.cpuset[0..n], val[0..n]);
            cfg.cpuset_len = n;
        } else if (std.mem.eql(u8, key, "LOG_LEVEL")) {
            cfg.log_level = @intCast(parseU32(val, cfg.log_level, 0, 3));
        }
    }
    return cfg;
}

const target_seps = " ,\t\r\n";

pub const TargetIter = struct {
    rest: []const u8,

    pub fn next(self: *TargetIter) ?[]const u8 {
        while (self.rest.len > 0) {
            const trimmed = std.mem.trimStart(u8, self.rest, target_seps);
            if (trimmed.len == 0) {
                self.rest = trimmed;
                return null;
            }
            const end = std.mem.indexOfAny(u8, trimmed, target_seps) orelse trimmed.len;
            const item = trimmed[0..end];
            self.rest = trimmed[end..];
            if (item.len > 0) return item;
        }
        return null;
    }
};

pub fn targetIter(cfg: *const Config) TargetIter {
    return .{ .rest = cfg.targetSlice() };
}

pub fn matchesTarget(cfg: *const Config, cmdline: []const u8) bool {
    if (!cfg.hasTargets()) return true;
    var it = targetIter(cfg);
    while (it.next()) |t| {
        if (std.mem.eql(u8, cmdline, t)) return true;
        if (cmdline.len > t.len + 1 and std.mem.startsWith(u8, cmdline, t) and cmdline[t.len] == ':') return true;
    }
    return false;
}

test "parse defaults" {
    const cfg = parse("# comment\n\nENABLED=1\n");
    try std.testing.expect(cfg.enabled);
    try std.testing.expectEqual(Profile.balanced, cfg.profile);
    try std.testing.expectEqual(@as(u32, 1000), cfg.scan_ms);
    try std.testing.expect(cfg.affinity_mode);
    try std.testing.expect(!cfg.uclamp_mode);
    try std.testing.expect(!cfg.hasTargets());
}

test "parse values and clamp" {
    const cfg = parse(
        \\ENABLED=0
        \\PROFILE=performance
        \\SCAN_MS=5
        \\TARGET_APPS=com.a, com.b
        \\AFFINITY_MODE=0
        \\UCLAMP_MODE=1
        \\FOREGROUND_ONLY=0
        \\THREAD_CPUSET=top-app
        \\LOG_LEVEL=3
        \\UNKNOWN=whatever
    );
    try std.testing.expect(!cfg.enabled);
    try std.testing.expectEqual(Profile.performance, cfg.profile);
    try std.testing.expectEqual(@as(u32, 100), cfg.scan_ms);
    try std.testing.expectEqualStrings("com.a, com.b", cfg.targetSlice());
    try std.testing.expect(!cfg.affinity_mode);
    try std.testing.expect(cfg.uclamp_mode);
    try std.testing.expect(!cfg.foreground_only);
    try std.testing.expectEqualStrings("top-app", cfg.cpusetSlice().?);
    try std.testing.expectEqual(@as(u8, 3), cfg.log_level);
}

test "foreground gate defaults on" {
    const cfg = parse("");
    try std.testing.expect(cfg.foreground_only);
}

test "target matching supports package and process suffix" {
    const cfg = parse("TARGET_APPS=com.kurogame.wutheringwaves, com.miHoYo.Yuanshen\n");
    try std.testing.expect(matchesTarget(&cfg, "com.kurogame.wutheringwaves"));
    try std.testing.expect(matchesTarget(&cfg, "com.kurogame.wutheringwaves:push"));
    try std.testing.expect(!matchesTarget(&cfg, "com.kurogame.wutheringwaves.extra"));
    try std.testing.expect(!matchesTarget(&cfg, "com.kurogame.wutheringwaves:"));
    try std.testing.expect(matchesTarget(&cfg, "com.miHoYo.Yuanshen"));
    try std.testing.expect(!matchesTarget(&cfg, "com.miHoYo.Yuanshen.beta"));
    try std.testing.expect(!matchesTarget(&cfg, "com.android.systemui"));
    const global = parse("TARGET_APPS=\n");
    try std.testing.expect(matchesTarget(&global, "anything"));
}

test "unknown profile keeps default" {
    const cfg = parse("PROFILE=turbo\n");
    try std.testing.expectEqual(Profile.balanced, cfg.profile);
}
