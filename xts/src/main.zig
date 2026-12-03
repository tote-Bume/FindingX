const std = @import("std");
const xts = @import("xts");
const platform = @import("platform.zig");
const daemon = @import("daemon.zig");

pub fn main(init: std.process.Init) !void {
    const arena = init.arena.allocator();
    const io = init.io;
    const args = try init.minimal.args.toSlice(arena);
    const cmd: []const u8 = if (args.len > 1) args[1] else "run";

    if (std.mem.eql(u8, cmd, "run")) {
        return daemon.run(io, arena);
    } else if (std.mem.eql(u8, cmd, "apply")) {
        return daemon.applyOnce(io, arena);
    } else if (std.mem.eql(u8, cmd, "stop")) {
        if (daemon.requestStop(io)) {
            xts.output.print(io, "xtsd stopped\n", .{});
        } else {
            xts.output.print(io, "stop timeout: xtsd still running, stop marker kept\n", .{});
            std.process.exit(1);
        }
        return;
    } else if (std.mem.eql(u8, cmd, "status")) {
        var buf: [4096]u8 = undefined;
        const data = platform.readSmall(io, daemon.state_path, &buf) catch {
            xts.output.print(io, "{{\"running\":false,\"message\":\"no state yet\"}}\n", .{});
            return;
        };
        xts.output.write(io, data);
        return;
    } else if (std.mem.eql(u8, cmd, "classify")) {
        if (args.len < 3) {
            xts.output.print(io, "usage: xtsd classify <thread-name>\n", .{});
            return;
        }
        const name = std.mem.sliceTo(args[2], 0);
        const role = xts.classify.classify(name, false);
        xts.output.print(io, "{s} -> {s}\n", .{ name, xts.classify.roleName(role) });
        return;
    } else if (std.mem.eql(u8, cmd, "selftest")) {
        return selfTest(io);
    } else if (std.mem.eql(u8, cmd, "version") or std.mem.eql(u8, cmd, "-v")) {
        xts.output.print(io, "xtsd {s}\n", .{daemon.version});
        return;
    } else {
        xts.output.print(
            io,
            "xtsd {s}\nusage: xtsd run|apply|stop|status|classify <name>|selftest|version\n",
            .{daemon.version},
        );
        return;
    }
}

fn selfTest(io: std.Io) !void {
    const samples = [_]struct { name: []const u8, main: bool, want: xts.classify.Role }{
        .{ .name = "com.example.game", .main = true, .want = .critical },
        .{ .name = "RenderThread", .main = false, .want = .critical },
        .{ .name = "hwuiTask1", .main = false, .want = .critical },
        .{ .name = "pool-3-thread-1", .main = false, .want = .worker },
        .{ .name = "FinalizerDaemon", .main = false, .want = .worker },
        .{ .name = "Signal Catcher", .main = false, .want = .other },
        .{ .name = "AccountManager", .main = false, .want = .other },
    };
    var ok: u32 = 0;
    for (samples) |s| {
        if (xts.classify.classify(s.name, s.main) == s.want) {
            ok += 1;
        } else {
            std.debug.print("FAIL classify {s}\n", .{s.name});
        }
    }

    const little = [_]u16{ 0, 1, 2, 3 };
    const big = [_]u16{ 4, 5, 6, 7 };
    const clusters = [_]xts.policy.Cluster{
        .{ .cpus = &little, .max_khz = 1_800_000 },
        .{ .cpus = &big, .max_khz = 3_200_000 },
    };
    var out: [64]u16 = undefined;
    const crit = xts.policy.decide(.critical, .balanced, &clusters, &out);
    const crit_ok = std.mem.eql(u16, crit.cpus, &big) and crit.uclamp_min == 768;
    if (!crit_ok) std.debug.print("FAIL policy critical\n", .{}) else ok += 1;

    const work = xts.policy.decide(.worker, .balanced, &clusters, &out);
    const work_ok = std.mem.eql(u16, work.cpus, &little) and work.uclamp_max == 512;
    if (!work_ok) std.debug.print("FAIL policy worker\n", .{}) else ok += 1;

    xts.output.print(io, "selftest: {d}/9 checks passed\n", .{ok});
}
