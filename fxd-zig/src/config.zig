const std = @import("std");

pub const max_apps = 8;
pub const max_profiles = 16;
pub const max_stages = 8;
pub const max_ident_len = 64;
pub const max_list_items = 16;
pub const max_fps_tiers = 8;
pub const max_profile_len = 16;
pub const default_ident: u64 = 0x5858585858585858;

pub const Stage = struct { temp: i32, pct: i32 };
pub const Scene = enum { game, browse, idle };
pub const AppLevel = struct { buf: [max_ident_len]u8, len: u8, level: u8 };
pub const AppProfile = struct { buf: [max_ident_len]u8, len: u8, profile: [max_profile_len]u8, profile_len: u8 };
pub const StringList = struct {
    items: [max_list_items][max_ident_len]u8 = undefined,
    lens: [max_list_items]u8 = undefined,
    len: u8 = 0,
};
pub const AppFps = struct {
    pkg: [max_ident_len]u8 = undefined,
    pkg_len: u8 = 0,
    tiers: [max_fps_tiers]u16 = undefined,
    tier_len: u8 = 0,
};

pub const Config = struct {
    enabled: bool = true,
    target_fps: u32 = 60,
    sample_ms: u64 = 16,
    busy_high: i32 = 25,
    busy_low: i32 = 10,
    release_confirm: u32 = 8,
    cooldown_ms: u64 = 600,
    enable_gpu_policy: bool = false,
    enable_gpu_events: bool = false,
    ident: u64 = default_ident,
    temp_limit: i32 = 60,
    temp_resume: i32 = 52,
    temp_ceiling: i32 = 85,
    stages: [max_stages]Stage = undefined,
    stage_n: u8 = 0,
    rise_rate: i32 = 20,
    apps: [max_apps][max_ident_len]u8 = undefined,
    app_len: [max_apps]u8 = undefined,
    app_n: u8 = 0,
    scan_ms: u64 = 1000,
    level: u8 = 2,
    profile: [max_profile_len]u8 = .{ 'b', 'a', 'l', 'a', 'n', 'c', 'e', 0, 0, 0, 0, 0, 0, 0, 0, 0 },
    profile_len: u8 = 7,
    profiles: [max_profiles]AppLevel = undefined,
    profile_n: u8 = 0,
    sideload: bool = false,
    fps_tiers: [max_fps_tiers]u16 = .{ 60, 90, 120, 144, 165, 185, 240, 0 },
    fps_tier_n: u8 = 7,
    sf_compat: u8 = 2,
    sf_jank_l0: u8 = 10,
    sf_jank_l1: u8 = 20,
    sf_jank_l2: u8 = 30,
    sf_match_count: u8 = 8,
    gpu_guard: bool = true,
    gpu_cv_threshold: u16 = 35,
    gpu_busy_high: u8 = 70,
    gpu_boost_min_pct: u8 = 60,
    gpu_damp_max_pct: u8 = 85,
    gpu_hold_ms: u64 = 30_000,
    gpu_confirm: u8 = 8,
    kernel_profile: [16]u8 = .{ 'a', 'u', 't', 'o', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0 },
    kernel_profile_len: u8 = 4,
    scene_auto: bool = true,
    scene_game_pkgs: StringList = .{},
    scene_browse_pkgs: StringList = .{},
    touch_boost: bool = true,
    tb_window_ms: u16 = 200,
    tb_min_events: u16 = 10,
    tb_hold_ms: u32 = 1000,
    tb_boost_pct: u8 = 85,
    fps_margin: u8 = 3,
    heavy_frame_threshold_ms: u16 = 150,
    loading_guard_frames: u8 = 5,
    fast_decay_frame_threshold: u16 = 75,
    fast_decay_perf_threshold: u8 = 70,
    app_profiles: [max_profiles]AppLevel = undefined,
    app_profile_n: u8 = 0,
    named_profiles: [max_profiles]AppProfile = undefined,
    named_profile_n: u8 = 0,
    app_fps: [max_apps]AppFps = undefined,
    app_fps_n: u8 = 0,
};

fn parseBool(v: []const u8) bool {
    return std.ascii.eqlIgnoreCase(v, "1") or std.ascii.eqlIgnoreCase(v, "true") or
        std.ascii.eqlIgnoreCase(v, "yes") or std.ascii.eqlIgnoreCase(v, "on");
}

fn parseU64(v: []const u8) u64 {
    if (std.mem.startsWith(u8, v, "0x") or std.mem.startsWith(u8, v, "0X"))
        return std.fmt.parseInt(u64, v[2..], 16) catch default_ident;
    return std.fmt.parseInt(u64, v, 10) catch default_ident;
}

pub fn parse(text: []const u8) Config {
    var c = Config{};
    var it = std.mem.tokenizeScalar(u8, text, '\n');
    while (it.next()) |raw| {
        const line = std.mem.trim(u8, raw, " \t\r");
        if (line.len == 0 or line[0] == '#') continue;
        const eq = std.mem.indexOfScalar(u8, line, '=') orelse continue;
        const k = std.mem.trim(u8, line[0..eq], " \t");
        const v = std.mem.trim(u8, line[eq + 1 ..], " \t");
        if (std.mem.eql(u8, k, "ENABLED")) c.enabled = parseBool(v) else if (std.mem.eql(u8, k, "SIDELOAD")) c.sideload = parseBool(v) else if (std.mem.eql(u8, k, "TARGET_FPS")) {
            c.target_fps = std.fmt.parseInt(u32, v, 10) catch 60;
            if (c.target_fps > 240) c.target_fps = 240;
        } else if (std.mem.eql(u8, k, "FPS_TIERS")) parseFpsTiers(&c, v) else if (std.mem.eql(u8, k, "SAMPLE_MS")) c.sample_ms = std.fmt.parseInt(u64, v, 10) catch 16 else if (std.mem.eql(u8, k, "BUSY_HIGH")) c.busy_high = std.fmt.parseInt(i32, v, 10) catch 25 else if (std.mem.eql(u8, k, "BUSY_LOW")) c.busy_low = std.fmt.parseInt(i32, v, 10) catch 10 else if (std.mem.eql(u8, k, "RELEASE_CONFIRM")) c.release_confirm = std.fmt.parseInt(u32, v, 10) catch 8 else if (std.mem.eql(u8, k, "COOLDOWN_MS")) c.cooldown_ms = std.fmt.parseInt(u64, v, 10) catch 600 else if (std.mem.eql(u8, k, "ENABLE_GPU_POLICY")) c.enable_gpu_policy = parseBool(v) else if (std.mem.eql(u8, k, "ENABLE_GPU_EVENTS")) c.enable_gpu_events = parseBool(v) else if (std.mem.eql(u8, k, "IDENT")) c.ident = parseU64(v) else if (std.mem.eql(u8, k, "TEMP_LIMIT")) c.temp_limit = std.fmt.parseInt(i32, v, 10) catch 60 else if (std.mem.eql(u8, k, "TEMP_RESUME")) c.temp_resume = std.fmt.parseInt(i32, v, 10) catch 52 else if (std.mem.eql(u8, k, "TEMP_CEILING")) c.temp_ceiling = std.fmt.parseInt(i32, v, 10) catch 85 else if (std.mem.eql(u8, k, "TEMP_RISE_RATE")) {
            c.rise_rate = std.fmt.parseInt(i32, v, 10) catch 20;
            if (c.rise_rate < 0) c.rise_rate = 0;
        } else if (std.mem.eql(u8, k, "SCAN_MS")) {
            c.scan_ms = std.fmt.parseInt(u64, v, 10) catch 1000;
            if (c.scan_ms < 100) c.scan_ms = 100;
        } else if (std.mem.eql(u8, k, "LEVEL")) {
            c.level = std.fmt.parseInt(u8, v, 10) catch 2;
            c.level = @min(@max(c.level, 1), 4);
        } else if (std.mem.eql(u8, k, "PROFILE")) setProfile(&c, v) else if (std.mem.eql(u8, k, "FPS_MARGIN")) c.fps_margin = clampInt(u8, v, 3, 0, 20) else if (std.mem.eql(u8, k, "HEAVY_FRAME_THRESHOLD_MS")) c.heavy_frame_threshold_ms = clampInt(u16, v, 150, 50, 1000) else if (std.mem.eql(u8, k, "LOADING_GUARD_FRAMES")) c.loading_guard_frames = clampInt(u8, v, 5, 1, 120) else if (std.mem.eql(u8, k, "FAST_DECAY_FRAME_THRESHOLD")) c.fast_decay_frame_threshold = clampInt(u16, v, 75, 10, 1000) else if (std.mem.eql(u8, k, "FAST_DECAY_PERF_THRESHOLD")) c.fast_decay_perf_threshold = clampInt(u8, v, 70, 1, 100) else if (std.mem.eql(u8, k, "SF_COMPAT")) c.sf_compat = parseSfCompat(v) else if (std.mem.eql(u8, k, "SF_JANK_RATIO_L0")) c.sf_jank_l0 = clampInt(u8, v, 10, 0, 100) else if (std.mem.eql(u8, k, "SF_JANK_RATIO_L1")) c.sf_jank_l1 = clampInt(u8, v, 20, 0, 100) else if (std.mem.eql(u8, k, "SF_JANK_RATIO_L2")) c.sf_jank_l2 = clampInt(u8, v, 30, 0, 100) else if (std.mem.eql(u8, k, "SF_MATCH_COUNT")) c.sf_match_count = clampInt(u8, v, 8, 2, 60) else if (std.mem.eql(u8, k, "GPU_GUARD")) c.gpu_guard = parseBool(v) else if (std.mem.eql(u8, k, "GPU_CV_THRESHOLD")) c.gpu_cv_threshold = clampInt(u16, v, 35, 5, 200) else if (std.mem.eql(u8, k, "GPU_BUSY_HIGH")) c.gpu_busy_high = clampInt(u8, v, 70, 20, 100) else if (std.mem.eql(u8, k, "GPU_BOOST_MIN_PCT")) c.gpu_boost_min_pct = clampInt(u8, v, 60, 10, 100) else if (std.mem.eql(u8, k, "GPU_DAMP_MAX_PCT")) c.gpu_damp_max_pct = clampInt(u8, v, 85, 20, 100) else if (std.mem.eql(u8, k, "GPU_HOLD_MS")) c.gpu_hold_ms = clampInt(u64, v, 30_000, 1000, 300_000) else if (std.mem.eql(u8, k, "GPU_CONFIRM")) c.gpu_confirm = clampInt(u8, v, 8, 1, 64) else if (std.mem.eql(u8, k, "KERNEL_PROFILE")) setKernelProfile(&c, v) else if (std.mem.eql(u8, k, "SCENE_AUTO")) c.scene_auto = parseBool(v) else if (std.mem.eql(u8, k, "SCENE_GAME_PKGS")) parseStringList(&c.scene_game_pkgs, v) else if (std.mem.eql(u8, k, "SCENE_BROWSE_PKGS")) parseStringList(&c.scene_browse_pkgs, v) else if (std.mem.eql(u8, k, "TOUCH_BOOST")) c.touch_boost = parseBool(v) else if (std.mem.eql(u8, k, "TB_WINDOW_MS")) c.tb_window_ms = clampInt(u16, v, 200, 50, 2000) else if (std.mem.eql(u8, k, "TB_MIN_EVENTS")) c.tb_min_events = clampInt(u16, v, 10, 1, 10_000) else if (std.mem.eql(u8, k, "TB_HOLD_MS")) c.tb_hold_ms = clampInt(u32, v, 1000, 100, 30_000) else if (std.mem.eql(u8, k, "TB_BOOST_PCT")) c.tb_boost_pct = clampInt(u8, v, 85, 30, 100) else if (std.mem.eql(u8, k, "APP_PROFILE")) parseNamedProfiles(&c, v) else if (std.mem.eql(u8, k, "APP_TARGET_FPS")) parseAppFps(&c, v) else if (std.mem.eql(u8, k, "TEMP_STAGES")) parseStages(&c, v) else if (std.mem.eql(u8, k, "TARGET_APPS")) parseApps(&c, v) else if (std.mem.eql(u8, k, "APP_PROFILES")) parseProfiles(&c, v);
    }
    if (c.temp_resume >= c.temp_limit and c.temp_limit > 0)
        c.temp_resume = if (c.temp_limit - 8 > 30) c.temp_limit - 8 else 30;
    return c;
}

pub fn applyOverride(base: Config, text: []const u8) Config {
    var merged = base;
    var it = std.mem.tokenizeScalar(u8, text, '\n');
    while (it.next()) |raw| {
        const line = std.mem.trim(u8, raw, " \t\r");
        if (line.len == 0 or line[0] == '#') continue;
        const eq = std.mem.indexOfScalar(u8, line, '=') orelse continue;
        const key = std.mem.trim(u8, line[0..eq], " \t");
        const value = std.mem.trim(u8, line[eq + 1 ..], " \t");
        var one_buf: [128]u8 = undefined;
        const one = std.fmt.bufPrint(&one_buf, "{s}={s}\n", .{ key, value }) catch continue;
        const parsed = parse(one);
        if (std.mem.eql(u8, key, "PROFILE")) setProfile(&merged, value) else if (std.mem.eql(u8, key, "LEVEL")) merged.level = parsed.level else if (std.mem.eql(u8, key, "TARGET_FPS")) merged.target_fps = parsed.target_fps else if (std.mem.eql(u8, key, "ENABLE_GPU_POLICY")) merged.enable_gpu_policy = parsed.enable_gpu_policy else if (std.mem.eql(u8, key, "ENABLE_GPU_EVENTS")) merged.enable_gpu_events = parsed.enable_gpu_events else if (std.mem.eql(u8, key, "GPU_GUARD")) merged.gpu_guard = parsed.gpu_guard else if (std.mem.eql(u8, key, "SCENE_AUTO")) merged.scene_auto = parsed.scene_auto else if (std.mem.eql(u8, key, "TOUCH_BOOST")) merged.touch_boost = parsed.touch_boost else if (std.mem.eql(u8, key, "SF_COMPAT")) merged.sf_compat = parsed.sf_compat;
    }
    return merged;
}

fn clampInt(comptime T: type, raw: []const u8, default: T, min: T, max: T) T {
    const parsed = std.fmt.parseInt(T, raw, 10) catch return default;
    return @min(@max(parsed, min), max);
}

fn parseFpsTiers(c: *Config, raw: []const u8) void {
    c.fps_tier_n = 0;
    var it = std.mem.tokenizeScalar(u8, raw, ',');
    while (it.next()) |part| {
        if (c.fps_tier_n == max_fps_tiers) break;
        const tier = std.fmt.parseInt(u16, std.mem.trim(u8, part, " \t"), 10) catch continue;
        if (tier < 24 or tier > 240) continue;
        c.fps_tiers[c.fps_tier_n] = tier;
        c.fps_tier_n += 1;
    }
}

fn parseSfCompat(raw: []const u8) u8 {
    if (std.ascii.eqlIgnoreCase(raw, "auto")) return 2;
    if (std.ascii.eqlIgnoreCase(raw, "true") or std.mem.eql(u8, raw, "1")) return 1;
    return 0;
}

fn setKernelProfile(c: *Config, raw: []const u8) void {
    const n = @min(raw.len, c.kernel_profile.len);
    @memcpy(c.kernel_profile[0..n], raw[0..n]);
    c.kernel_profile_len = @intCast(n);
}

fn parseStringList(list: *StringList, raw: []const u8) void {
    list.len = 0;
    var it = std.mem.tokenizeAny(u8, raw, " ,");
    while (it.next()) |part| {
        if (list.len == max_list_items or part.len > max_ident_len) break;
        @memcpy(list.items[list.len][0..part.len], part);
        list.lens[list.len] = @intCast(part.len);
        list.len += 1;
    }
}

fn parseNamedProfiles(c: *Config, raw: []const u8) void {
    c.named_profile_n = 0;
    var it = std.mem.tokenizeAny(u8, raw, ", ");
    while (it.next()) |part| {
        if (c.named_profile_n == max_profiles) break;
        const sep = std.mem.indexOfScalar(u8, part, ':') orelse continue;
        const pkg = part[0..sep];
        if (pkg.len == 0 or pkg.len > max_ident_len) continue;
        const raw_profile = part[sep + 1 ..];
        if (!(std.ascii.eqlIgnoreCase(raw_profile, "powersave") or
            std.ascii.eqlIgnoreCase(raw_profile, "balance") or
            std.ascii.eqlIgnoreCase(raw_profile, "performance") or
            std.ascii.eqlIgnoreCase(raw_profile, "gaming") or
            std.ascii.eqlIgnoreCase(raw_profile, "fast"))) continue;
        var entry = AppProfile{ .buf = undefined, .len = @intCast(pkg.len), .profile = undefined, .profile_len = @intCast(raw_profile.len) };
        @memcpy(entry.buf[0..pkg.len], pkg);
        for (raw_profile, 0..) |ch, i| entry.profile[i] = std.ascii.toLower(ch);
        c.named_profiles[c.named_profile_n] = entry;
        c.named_profile_n += 1;
    }
}

fn parseAppFps(c: *Config, raw: []const u8) void {
    c.app_fps_n = 0;
    var it = std.mem.tokenizeAny(u8, raw, ", ");
    while (it.next()) |part| {
        if (c.app_fps_n == max_apps) break;
        const sep = std.mem.indexOfScalar(u8, part, ':') orelse continue;
        const pkg = part[0..sep];
        if (pkg.len == 0 or pkg.len > max_ident_len) continue;
        var entry = AppFps{ .pkg_len = @intCast(pkg.len) };
        @memcpy(entry.pkg[0..pkg.len], pkg);
        var tiers = std.mem.tokenizeAny(u8, part[sep + 1 ..], "|/+");
        while (tiers.next()) |tier_raw| {
            if (entry.tier_len == max_fps_tiers) break;
            const tier = std.fmt.parseInt(u16, tier_raw, 10) catch continue;
            if (tier < 24 or tier > 240) continue;
            entry.tiers[entry.tier_len] = tier;
            entry.tier_len += 1;
        }
        c.app_fps[c.app_fps_n] = entry;
        c.app_fps_n += 1;
    }
}

fn setProfile(c: *Config, raw: []const u8) void {
    const p = std.mem.trim(u8, raw, " \t");
    if (!(std.ascii.eqlIgnoreCase(p, "powersave") or
        std.ascii.eqlIgnoreCase(p, "balance") or
        std.ascii.eqlIgnoreCase(p, "performance") or
        std.ascii.eqlIgnoreCase(p, "gaming") or
        std.ascii.eqlIgnoreCase(p, "fast"))) return;
    const n = @min(p.len, max_profile_len);
    for (p[0..n], 0..) |ch, i| c.profile[i] = std.ascii.toLower(ch);
    c.profile_len = @intCast(n);
}

fn parseStages(c: *Config, v: []const u8) void {
    c.stage_n = 0;
    var it = std.mem.tokenizeScalar(u8, v, ',');
    while (it.next()) |item| {
        if (c.stage_n >= max_stages) break;
        const sep = std.mem.indexOfScalar(u8, item, ':') orelse continue;
        const t = std.fmt.parseInt(i32, std.mem.trim(u8, item[0..sep], " "), 10) catch continue;
        const p = std.fmt.parseInt(i32, std.mem.trim(u8, item[sep + 1 ..], " "), 10) catch continue;
        c.stages[c.stage_n] = .{ .temp = t, .pct = p };
        c.stage_n += 1;
    }
}

fn parseApps(c: *Config, v: []const u8) void {
    c.app_n = 0;
    var it = std.mem.tokenizeAny(u8, v, " ,");
    while (it.next()) |item| {
        if (c.app_n >= max_apps or item.len == 0 or item.len > max_ident_len) break;
        @memcpy(c.apps[c.app_n][0..item.len], item);
        c.app_len[c.app_n] = @intCast(item.len);
        c.app_n += 1;
    }
}

fn parseProfiles(c: *Config, v: []const u8) void {
    c.profile_n = 0;
    var it = std.mem.tokenizeScalar(u8, v, ',');
    while (it.next()) |item| {
        if (c.profile_n >= max_profiles) break;
        const sep = std.mem.indexOfScalar(u8, item, ':') orelse continue;
        const pkg = std.mem.trim(u8, item[0..sep], " ");
        if (pkg.len == 0 or pkg.len > max_ident_len) continue;
        var level = std.fmt.parseInt(u8, std.mem.trim(u8, item[sep + 1 ..], " "), 10) catch 2;
        level = @min(@max(level, 1), 4);
        c.profiles[c.profile_n] = .{ .buf = undefined, .len = @intCast(pkg.len), .level = level };
        @memcpy(c.profiles[c.profile_n].buf[0..pkg.len], pkg);
        c.profile_n += 1;
    }
}

pub fn appLevel(c: *const Config, pkg: []const u8) u8 {
    return effectiveLevel(c, pkg);
}

pub fn sceneForPackage(c: *const Config, pkg: []const u8) Scene {
    if (!c.scene_auto or pkg.len == 0) return .idle;
    for (c.scene_game_pkgs.items[0..c.scene_game_pkgs.len], 0..) |item, i| {
        if (std.mem.eql(u8, item[0..c.scene_game_pkgs.lens[i]], pkg)) return .game;
    }
    for (c.scene_browse_pkgs.items[0..c.scene_browse_pkgs.len], 0..) |item, i| {
        if (std.mem.eql(u8, item[0..c.scene_browse_pkgs.lens[i]], pkg)) return .browse;
    }
    return .idle;
}

pub fn effectiveLevel(c: *const Config, pkg: []const u8) u8 {
    if (pkg.len > 0) {
        for (c.named_profiles[0..c.named_profile_n]) |p| {
            if (std.mem.eql(u8, p.buf[0..p.len], pkg)) return profileLevel(p.profile[0..p.profile_len]);
        }
        for (c.profiles[0..c.profile_n]) |p| {
            if (std.mem.eql(u8, p.buf[0..p.len], pkg)) return p.level;
        }
    }
    return switch (sceneForPackage(c, pkg)) {
        .game => 4,
        .browse => 2,
        .idle => c.level,
    };
}

fn profileLevel(profile: []const u8) u8 {
    if (std.mem.eql(u8, profile, "powersave")) return 3;
    if (std.mem.eql(u8, profile, "performance")) return 1;
    if (std.mem.eql(u8, profile, "fast")) return 4;
    if (std.mem.eql(u8, profile, "gaming")) return 4;
    return 2;
}

test "config parsing and bounds" {
    const c = parse("ENABLED=0\nTARGET_FPS=999\nLEVEL=9\nSCAN_MS=1\nTARGET_APPS=com.a,com.b\nAPP_PROFILES=com.a:4\n");
    try std.testing.expect(!c.enabled);
    try std.testing.expectEqual(@as(u32, 240), c.target_fps);
    try std.testing.expectEqual(@as(u8, 4), c.level);
    try std.testing.expectEqual(@as(u64, 100), c.scan_ms);
    try std.testing.expectEqual(@as(u8, 2), c.app_n);
    try std.testing.expectEqual(@as(u8, 4), appLevel(&c, "com.a"));
}

test "temperature resume remains below limit" {
    const c = parse("TEMP_LIMIT=60\nTEMP_RESUME=70\n");
    try std.testing.expectEqual(@as(i32, 52), c.temp_resume);
}

test "production config keys are parsed and bounded" {
    const c = parse(
        \\SIDELOAD=1
        \\FPS_TIERS=60,90,120,300
        \\SF_COMPAT=auto
        \\SF_MATCH_COUNT=99
        \\GPU_GUARD=0
        \\GPU_HOLD_MS=5
        \\SCENE_AUTO=0
        \\SCENE_GAME_PKGS=com.game.one,com.game.two
        \\TOUCH_BOOST=0
        \\TB_BOOST_PCT=101
        \\FPS_MARGIN=30
        \\APP_PROFILE=com.game.one:gaming
        \\PROFILE=gaming
        \\APP_TARGET_FPS=com.game.one:60/90+120
    );
    try std.testing.expect(c.sideload);
    try std.testing.expectEqual(@as(u8, 3), c.fps_tier_n);
    try std.testing.expectEqual(@as(u8, 2), c.sf_compat);
    try std.testing.expectEqual(@as(u8, 60), c.sf_match_count);
    try std.testing.expect(!c.gpu_guard);
    try std.testing.expectEqual(@as(u64, 1000), c.gpu_hold_ms);
    try std.testing.expect(!c.scene_auto);
    try std.testing.expectEqual(@as(u8, 2), c.scene_game_pkgs.len);
    try std.testing.expect(!c.touch_boost);
    try std.testing.expectEqual(@as(u8, 100), c.tb_boost_pct);
    try std.testing.expectEqual(@as(u8, 20), c.fps_margin);
    try std.testing.expectEqual(@as(u8, 1), c.named_profile_n);
    try std.testing.expectEqual(@as(u8, 1), c.app_fps_n);
    try std.testing.expectEqual(@as(u8, 3), c.app_fps[0].tier_len);
    try std.testing.expectEqualStrings("gaming", c.profile[0..c.profile_len]);
}

test "scene package lists select effective levels" {
    const c = parse("SCENE_AUTO=1\nSCENE_GAME_PKGS=com.game\nSCENE_BROWSE_PKGS=com.browser\n");
    try std.testing.expectEqual(Scene.game, sceneForPackage(&c, "com.game"));
    try std.testing.expectEqual(Scene.browse, sceneForPackage(&c, "com.browser"));
    try std.testing.expectEqual(@as(u8, 4), effectiveLevel(&c, "com.game"));
    try std.testing.expectEqual(@as(u8, 2), effectiveLevel(&c, "com.browser"));
    try std.testing.expectEqual(Scene.idle, sceneForPackage(&c, "com.other"));
    const disabled = parse("SCENE_AUTO=0\nSCENE_GAME_PKGS=com.game\n");
    try std.testing.expectEqual(Scene.idle, sceneForPackage(&disabled, "com.game"));
}
