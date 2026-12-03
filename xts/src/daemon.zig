const std = @import("std");
const xts = @import("xts");
const platform = @import("platform.zig");

pub const version = "1.0.3";
pub const conf_path = "/data/adb/xts/xts.conf";
pub const state_path = "/data/adb/xts/state.json";
pub const pid_path = "/data/adb/xts/xtsd.pid";
pub const lock_path = "/data/adb/xts/xtsd.lock";
pub const stop_path = "/data/adb/xts/stop";

const max_managed = 2048;
const ns_per_s = 1_000_000_000;

var stop_flag = std.atomic.Value(bool).init(false);

fn handleSignal(_: std.posix.SIG) callconv(.c) void {
    stop_flag.store(true, .release);
}

fn installSignalHandlers() void {
    const act = std.posix.Sigaction{
        .handler = .{ .handler = handleSignal },
        .mask = std.mem.zeroes(std.posix.sigset_t),
        .flags = 0,
    };
    std.posix.sigaction(.TERM, &act, null);
    std.posix.sigaction(.INT, &act, null);
}

fn stopRequested(io: std.Io) bool {
    return stop_flag.load(.acquire) or platform.exists(io, stop_path);
}

const Managed = struct {
    tid: i32,
    orig: platform.cpu_set_t,
    uclamp_min: u16 = 0,
    uclamp_max: u16 = 1024,
    has_uclamp: bool = false,
    affinity_active: bool = false,
    uclamp_active: bool = false,
    seen_tick: u64 = 0,
};

const RoleEntry = struct {
    tid: i32,
    role: xts.classify.Role,
};

fn acquireLock(io: std.Io) ?std.Io.File {
    const file = std.Io.Dir.cwd().createFile(io, lock_path, .{ .read = true, .truncate = false }) catch return null;
    const locked = file.tryLock(io, .exclusive) catch false;
    if (!locked) {
        file.close(io);
        return null;
    }
    return file;
}

pub const Stats = struct {
    managed: u32 = 0,
    critical: u32 = 0,
    worker: u32 = 0,
    other: u32 = 0,
    apps: u32 = 0,
    app_buf: [160]u8 = undefined,
    app_len: usize = 0,

    pub fn app(self: *const Stats) []const u8 {
        return self.app_buf[0..self.app_len];
    }
};

const Daemon = struct {
    io: std.Io,
    allocator: std.mem.Allocator,
    started_ns: i96,
    managed: [max_managed]Managed = undefined,
    managed_len: usize = 0,
    roles: [max_managed]RoleEntry = undefined,
    roles_len: usize = 0,
    tick_count: u32 = 0,

    fn isManaged(self: *const Daemon, tid: i32) bool {
        for (self.managed[0..self.managed_len]) |m| {
            if (m.tid == tid) return true;
        }
        return false;
    }

    fn record(self: *Daemon, tid: i32) bool {
        if (self.isManaged(tid)) return true;
        if (self.managed_len >= max_managed) return false;
        const orig = platform.getAffinity(tid) catch return false;
        self.managed[self.managed_len] = .{
            .tid = tid,
            .orig = orig,
        };
        self.managed_len += 1;
        return true;
    }

    fn captureUclamp(self: *Daemon, tid: i32) bool {
        for (self.managed[0..self.managed_len]) |*m| {
            if (m.tid != tid) continue;
            if (m.has_uclamp) return true;
            const original = platform.getUclamp(tid) orelse return false;
            m.uclamp_min = original.min;
            m.uclamp_max = original.max;
            m.has_uclamp = true;
            return true;
        }
        return false;
    }

    fn markSeen(self: *Daemon, tid: i32) void {
        for (self.managed[0..self.managed_len]) |*m| {
            if (m.tid == tid) {
                m.seen_tick = self.tick_count;
                return;
            }
        }
    }

    fn updateManaged(self: *Daemon, tid: i32, field: enum { affinity, uclamp }, active: bool) void {
        for (self.managed[0..self.managed_len]) |*m| {
            if (m.tid != tid) continue;
            switch (field) {
                .affinity => m.affinity_active = active,
                .uclamp => m.uclamp_active = active,
            }
            return;
        }
    }

    fn restoreManagedField(self: *Daemon, tid: i32, field: enum { affinity, uclamp }) bool {
        for (self.managed[0..self.managed_len]) |*m| {
            if (m.tid != tid) continue;
            switch (field) {
                .affinity => {
                    if (m.affinity_active) platform.restoreAffinity(tid, m.orig) catch return false;
                    m.affinity_active = false;
                },
                .uclamp => {
                    if (m.uclamp_active and m.has_uclamp) {
                        platform.setUclamp(tid, m.uclamp_min, m.uclamp_max) catch return false;
                    }
                    m.uclamp_active = false;
                },
            }
            return true;
        }
        return true;
    }

    fn restoreUnseen(self: *Daemon) void {
        var w: usize = 0;
        var i: usize = 0;
        while (i < self.managed_len) : (i += 1) {
            const m = self.managed[i];
            if (m.seen_tick == self.tick_count) {
                self.managed[w] = m;
                w += 1;
            } else {
                _ = self.restoreManagedField(m.tid, .affinity);
                _ = self.restoreManagedField(m.tid, .uclamp);
                const remaining = self.managed[i];
                if (!remaining.affinity_active and !remaining.uclamp_active) continue;
                self.managed[w] = remaining;
                w += 1;
            }
        }
        self.managed_len = w;
    }

    fn pruneManaged(self: *Daemon) void {
        var w: usize = 0;
        for (self.managed[0..self.managed_len]) |*m| {
            if (platform.tidAlive(self.io, m.tid)) {
                self.managed[w] = m.*;
                w += 1;
            } else {
                m.affinity_active = false;
                m.uclamp_active = false;
            }
        }
        self.managed_len = w;
    }

    fn cachedRole(self: *Daemon, pid: i32, tid: i32) xts.classify.Role {
        for (self.roles[0..self.roles_len]) |e| {
            if (e.tid == tid) return e.role;
        }
        var comm_buf: [32]u8 = undefined;
        const comm = platform.readComm(self.io, pid, tid, &comm_buf) orelse "";
        const role = xts.classify.classify(comm, tid == pid);
        if (self.roles_len < self.roles.len) {
            self.roles[self.roles_len] = .{ .tid = tid, .role = role };
            self.roles_len += 1;
        }
        return role;
    }

    fn pruneRoles(self: *Daemon) void {
        var w: usize = 0;
        for (self.roles[0..self.roles_len]) |e| {
            if (platform.tidAlive(self.io, e.tid)) {
                self.roles[w] = e;
                w += 1;
            }
        }
        self.roles_len = w;
    }

    fn restoreAll(self: *Daemon) usize {
        var restored: usize = 0;
        var w: usize = 0;
        for (self.managed[0..self.managed_len]) |m| {
            if (!platform.tidAlive(self.io, m.tid)) {
                restored += 1;
                continue;
            }
            self.managed[w] = m;
            _ = self.restoreManagedField(m.tid, .affinity);
            _ = self.restoreManagedField(m.tid, .uclamp);
            const remaining = self.managed[w];
            if (remaining.affinity_active or remaining.uclamp_active) {
                self.managed[w] = remaining;
                w += 1;
            } else {
                restored += 1;
            }
        }
        self.managed_len = w;
        return restored;
    }

    fn tick(self: *Daemon, cfg: *const xts.config.Config) !Stats {
        var stats = Stats{};

        self.tick_count +%= 1;
        if (self.tick_count == 0) {
            for (self.managed[0..self.managed_len]) |*m| m.seen_tick = 0;
            self.tick_count = 1;
        }
        if (self.tick_count % 5 == 0) {
            self.pruneManaged();
            self.pruneRoles();
        }

        var freqs: std.ArrayList(platform.CpuFreq) = .empty;
        defer freqs.deinit(self.allocator);
        platform.collectCpuFreqs(self.io, self.allocator, &freqs) catch {};

        var cluster_bufs: [8]xts.policy.ClusterBuf = undefined;
        var views: [8]xts.policy.Cluster = undefined;
        const clusters = xts.policy.buildClusters(freqs.items, &cluster_bufs, &views);

        var pids: std.ArrayList(i32) = .empty;
        defer pids.deinit(self.allocator);
        platform.collectPids(self.io, self.allocator, &pids) catch return stats;

        var tasks: std.ArrayList(i32) = .empty;
        defer tasks.deinit(self.allocator);

        var decide_buf: [64]u16 = undefined;

        for (pids.items, 0..) |pid, idx| {

            if (idx % 64 == 0 and stopRequested(self.io)) return stats;
            if (pid <= 1) continue;

            var cmd_buf: [256]u8 = undefined;
            const cmd = platform.readCmdline(self.io, pid, &cmd_buf) orelse continue;
            if (!xts.config.matchesTarget(cfg, cmd)) continue;

            if (cfg.foreground_only or !cfg.hasTargets()) {
                var cg_buf: [1024]u8 = undefined;
                if (!platform.isForegroundApp(self.io, pid, &cg_buf)) continue;
            }

            if (stats.app_len == 0) {
                const n = @min(cmd.len, stats.app_buf.len);
                @memcpy(stats.app_buf[0..n], cmd[0..n]);
                stats.app_len = n;
            }
            stats.apps += 1;

            if (cfg.cpusetSlice()) |group| {
                platform.moveToCpuset(self.io, pid, group) catch {};
            }

            tasks.clearRetainingCapacity();
            platform.collectTasks(self.io, self.allocator, pid, &tasks) catch continue;

            for (tasks.items) |tid| {
                const role = self.cachedRole(pid, tid);
                switch (role) {
                    .critical => stats.critical += 1,
                    .worker => stats.worker += 1,
                    .other => stats.other += 1,
                }

                const d = xts.policy.decide(role, cfg.profile, clusters, &decide_buf);
                const need_affinity = cfg.affinity_mode and d.touchesAffinity();
                const need_uclamp = cfg.uclamp_mode and d.touchesUclamp();
                if (!need_affinity and !need_uclamp) {
                    if (self.isManaged(tid)) {
                        self.markSeen(tid);
                        _ = self.restoreManagedField(tid, .affinity);
                        _ = self.restoreManagedField(tid, .uclamp);
                    }
                    continue;
                }
                if (!self.record(tid)) continue;
                if (need_uclamp and !self.captureUclamp(tid)) continue;
                self.markSeen(tid);
                if (need_affinity) {
                    platform.setAffinity(tid, d.cpus) catch continue;
                    self.updateManaged(tid, .affinity, true);
                } else {
                    _ = self.restoreManagedField(tid, .affinity);
                }
                if (need_uclamp) {
                    const mn: ?u16 = if (d.uclamp_min >= 0) @intCast(d.uclamp_min) else null;
                    const mx: ?u16 = if (d.uclamp_max >= 0) @intCast(d.uclamp_max) else null;
                    platform.setUclamp(tid, mn, mx) catch continue;
                    self.updateManaged(tid, .uclamp, true);
                } else {
                    _ = self.restoreManagedField(tid, .uclamp);
                }
            }
        }

        self.restoreUnseen();
        stats.managed = @intCast(self.managed_len);

        if (cfg.log_level >= 2 and self.tick_count % 10 == 0) {
            std.debug.print(
                "[xts] apps={d} active={d} crit={d} worker={d} other={d} app={s}\n",
                .{ stats.apps, stats.managed, stats.critical, stats.worker, stats.other, stats.app() },
            );
        }
        if (clusters.len == 0 and cfg.log_level >= 1 and self.tick_count % 60 == 0) {
            std.debug.print("[xts] warn: no cpufreq topology, affinity pinning skipped\n", .{});
        }
        if (stats.apps == 0 and cfg.foreground_only and !cfg.hasTargets() and
            cfg.log_level >= 1 and self.tick_count % 60 == 0)
        {
            std.debug.print("[xts] warn: no foreground app matched (top-app/foreground)\n", .{});
        }

        return stats;
    }

    fn writePid(self: *Daemon) void {
        var buf: [16]u8 = undefined;
        const s = std.fmt.bufPrint(&buf, "{d}", .{std.os.linux.getpid()}) catch return;
        platform.writeSmall(self.io, pid_path, s) catch {};
    }

    fn writeState(
        self: *Daemon,
        running: bool,
        cfg: ?*const xts.config.Config,
        stats: Stats,
    ) void {
        const now = std.Io.Timestamp.now(self.io, .awake).nanoseconds;
        var up: u64 = 0;
        if (now > self.started_ns) {
            const delta = @divTrunc(now - self.started_ns, ns_per_s);
            if (delta > 0) up = @intCast(delta);
        }
        const st = xts.json.State{
            .running = running,
            .pid = std.os.linux.getpid(),
            .profile = if (cfg) |c| xts.config.profileName(c.profile) else "balanced",
            .app = stats.app(),
            .targets = if (cfg) |c| c.targetSlice() else "",
            .managed = stats.managed,
            .critical = stats.critical,
            .worker = stats.worker,
            .other = stats.other,
            .uptime_s = up,
            .version = version,
            .message = if (cfg) |c| if (c.enabled) "" else "disabled" else "",
        };
        const text = xts.json.render(self.allocator, st) catch return;
        defer self.allocator.free(text);
        platform.writeSmall(self.io, state_path, text) catch {};
    }
};

fn shutdown(d: *Daemon, io: std.Io) bool {
    const restored = d.restoreAll();
    if (d.managed_len != 0) {
        std.debug.print("[xts] restored {d} threads, {d} pending; retrying\n", .{ restored, d.managed_len });
        std.Io.sleep(io, std.Io.Duration.fromMilliseconds(100), .awake) catch {};
        return false;
    }
    platform.remove(io, stop_path);
    d.writeState(false, null, .{});
    std.debug.print("[xts] restored {d} threads, exit\n", .{restored});
    return true;
}

pub fn run(io: std.Io, allocator: std.mem.Allocator) !void {
    platform.ensureDirs(io) catch {
        std.debug.print("[xts] fatal: cannot create /data/adb/xts (need root?)\n", .{});
        std.process.exit(1);
    };
    const lock_file = acquireLock(io) orelse {
        std.debug.print("[xts] another xtsd instance is running, exit\n", .{});
        std.process.exit(1);
    };
    defer lock_file.close(io);
    platform.remove(io, stop_path);
    installSignalHandlers();

    var d = Daemon{
        .io = io,
        .allocator = allocator,
        .started_ns = std.Io.Timestamp.now(io, .awake).nanoseconds,
    };
    d.writePid();
    defer platform.remove(io, pid_path);
    std.debug.print("[xts] xtsd {s} started pid={d}\n", .{ version, std.os.linux.getpid() });

    var warned_truncated = false;

    while (true) {
        if (stopRequested(io)) {
            if (shutdown(&d, io)) return;
            continue;
        }

        var conf_buf: [8192]u8 = undefined;
        const conf_text = platform.readSmall(io, conf_path, &conf_buf) catch "";
        const cfg = xts.config.parse(conf_text);
        if (!warned_truncated and conf_text.len == conf_buf.len and cfg.log_level >= 1) {
            std.debug.print("[xts] warn: xts.conf may be truncated at {d} bytes\n", .{conf_buf.len});
            warned_truncated = true;
        }

        if (!cfg.enabled) {
            _ = d.restoreAll();
            d.writeState(false, &cfg, .{});
            std.Io.sleep(io, std.Io.Duration.fromMilliseconds(if (d.managed_len == 0) 1000 else 100), .awake) catch {};
            continue;
        }

        const stats = d.tick(&cfg) catch Stats{};
        if (stopRequested(io)) {
            if (shutdown(&d, io)) return;
            continue;
        }
        d.writeState(true, &cfg, stats);
        std.Io.sleep(io, std.Io.Duration.fromMilliseconds(@intCast(cfg.scan_ms)), .awake) catch {};
    }
}

pub fn applyOnce(io: std.Io, allocator: std.mem.Allocator) !void {
    platform.ensureDirs(io) catch {
        std.debug.print("[xts] fatal: cannot create /data/adb/xts (need root?)\n", .{});
        std.process.exit(1);
    };
    var d = Daemon{
        .io = io,
        .allocator = allocator,
        .started_ns = std.Io.Timestamp.now(io, .awake).nanoseconds,
    };
    var conf_buf: [8192]u8 = undefined;
    const conf_text = platform.readSmall(io, conf_path, &conf_buf) catch "";
    const cfg = xts.config.parse(conf_text);
    const stats = try d.tick(&cfg);
    xts.output.print(
        io,
        "applied: apps={d} managed={d} critical={d} worker={d} other={d} app={s}\n",
        .{ stats.apps, stats.managed, stats.critical, stats.worker, stats.other, stats.app() },
    );
    d.writeState(true, &cfg, stats);
}

pub fn requestStop(io: std.Io) bool {
    platform.writeSmall(io, stop_path, "1") catch {};
    var i: usize = 0;
    while (i < 100) : (i += 1) {
        var buf: [16]u8 = undefined;
        const data = platform.readSmall(io, pid_path, &buf) catch {
            platform.remove(io, stop_path);
            return true;
        };
        const pid = std.fmt.parseInt(i32, std.mem.trim(u8, data, " \t\r\n"), 10) catch {
            platform.remove(io, stop_path);
            return true;
        };
        if (!pidAlive(io, pid)) {
            platform.remove(io, stop_path);
            platform.remove(io, pid_path);
            return true;
        }
        std.Io.sleep(io, std.Io.Duration.fromMilliseconds(100), .awake) catch {};
    }
    return false;
}

fn pidAlive(io: std.Io, pid: i32) bool {
    var path_buf: [64]u8 = undefined;
    const path = std.fmt.bufPrint(&path_buf, "/proc/{d}/cmdline", .{pid}) catch return false;
    var data_buf: [256]u8 = undefined;
    const data = platform.readSmall(io, path, &data_buf) catch return false;
    return std.mem.indexOf(u8, data, "xtsd") != null;
}
