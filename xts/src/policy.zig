const std = @import("std");
const classify = @import("classify.zig");
const config = @import("config.zig");

pub const Cluster = struct {
    cpus: []const u16,
    max_khz: u64,
};

pub const Decision = struct {
    cpus: []const u16 = &.{},
    uclamp_min: i16 = -1,
    uclamp_max: i16 = -1,

    pub fn touchesAffinity(self: Decision) bool {
        return self.cpus.len > 0;
    }

    pub fn touchesUclamp(self: Decision) bool {
        return self.uclamp_min >= 0 or self.uclamp_max >= 0;
    }
};

fn highestCluster(clusters: []const Cluster) ?usize {
    if (clusters.len == 0) return null;
    var best: usize = 0;
    for (clusters, 0..) |c, i| {
        if (c.max_khz > clusters[best].max_khz) best = i;
    }
    return best;
}

fn lowestCluster(clusters: []const Cluster) ?usize {
    if (clusters.len == 0) return null;
    var best: usize = 0;
    for (clusters, 0..) |c, i| {
        if (c.max_khz < clusters[best].max_khz) best = i;
    }
    return best;
}

pub fn decide(
    role: classify.Role,
    profile: config.Profile,
    clusters: []const Cluster,
    out: *[64]u16,
) Decision {
    var d = Decision{};
    if (role == .other) return d;

    const top = highestCluster(clusters);
    const low = lowestCluster(clusters);
    const single_cluster = clusters.len <= 1;

    switch (role) {
        .critical => {
            if (top) |ti| {
                if (!single_cluster) {
                    const src = clusters[ti].cpus;
                    const n = @min(src.len, out.len);
                    @memcpy(out[0..n], src[0..n]);
                    d.cpus = out[0..n];
                }
            }
            d.uclamp_min = switch (profile) {
                .performance => 1024,
                .balanced => 768,
                .powersave => 512,
            };
        },
        .worker => {

            if (!single_cluster) {
                if (low) |li| {
                    const src = clusters[li].cpus;
                    const n = @min(src.len, out.len);
                    @memcpy(out[0..n], src[0..n]);
                    d.cpus = out[0..n];
                }
            }
            d.uclamp_max = switch (profile) {
                .performance => 768,
                .balanced => 512,
                .powersave => 384,
            };
        },
        .other => unreachable,
    }
    return d;
}

fn cluster(cpus: []const u16, khz: u64) Cluster {
    return .{ .cpus = cpus, .max_khz = khz };
}

test "critical goes to top cluster, worker to little" {
    const little = [_]u16{ 0, 1, 2, 3 };
    const big = [_]u16{ 4, 5, 6, 7 };
    const clusters = [_]Cluster{ cluster(&little, 1_800_000), cluster(&big, 3_200_000) };
    var out: [64]u16 = undefined;

    const crit = decide(.critical, .balanced, &clusters, &out);
    try std.testing.expectEqualSlices(u16, &big, crit.cpus);
    try std.testing.expectEqual(@as(i16, 768), crit.uclamp_min);
    try std.testing.expectEqual(@as(i16, -1), crit.uclamp_max);

    const work = decide(.worker, .balanced, &clusters, &out);
    try std.testing.expectEqualSlices(u16, &little, work.cpus);
    try std.testing.expectEqual(@as(i16, -1), work.uclamp_min);
    try std.testing.expectEqual(@as(i16, 512), work.uclamp_max);
}

test "profiles change uclamp but not placement" {
    const little = [_]u16{ 0, 1 };
    const big = [_]u16{ 2, 3 };
    const clusters = [_]Cluster{ cluster(&little, 1_000_000), cluster(&big, 2_000_000) };
    var out: [64]u16 = undefined;

    const perf = decide(.critical, .performance, &clusters, &out);
    try std.testing.expectEqualSlices(u16, &big, perf.cpus);
    try std.testing.expectEqual(@as(i16, 1024), perf.uclamp_min);

    const save = decide(.critical, .powersave, &clusters, &out);
    try std.testing.expectEqual(@as(i16, 512), save.uclamp_min);

    const wperf = decide(.worker, .performance, &clusters, &out);
    try std.testing.expectEqual(@as(i16, 768), wperf.uclamp_max);
}

test "single cluster device does not pin" {
    const all = [_]u16{ 0, 1, 2, 3, 4, 5, 6, 7 };
    const clusters = [_]Cluster{cluster(&all, 2_800_000)};
    var out: [64]u16 = undefined;

    const crit = decide(.critical, .balanced, &clusters, &out);
    try std.testing.expectEqual(@as(usize, 0), crit.cpus.len);
    try std.testing.expect(crit.touchesUclamp());

    const work = decide(.worker, .balanced, &clusters, &out);
    try std.testing.expectEqual(@as(usize, 0), work.cpus.len);
    try std.testing.expectEqual(@as(i16, 512), work.uclamp_max);
}

test "no topology means uclamp only" {
    var out: [64]u16 = undefined;
    const d = decide(.critical, .balanced, &.{}, &out);
    try std.testing.expectEqual(@as(usize, 0), d.cpus.len);
    try std.testing.expectEqual(@as(i16, 768), d.uclamp_min);
}

test "other role is untouched" {
    var out: [64]u16 = undefined;
    const d = decide(.other, .performance, &.{}, &out);
    try std.testing.expect(!d.touchesAffinity());
    try std.testing.expect(!d.touchesUclamp());
}

test "truncates to output capacity" {
    var many: [80]u16 = undefined;
    for (&many, 0..) |*c, i| c.* = @intCast(i);
    const clusters = [_]Cluster{cluster(&many, 3_000_000)};
    var out: [64]u16 = undefined;
    const d = decide(.critical, .balanced, &clusters, &out);
    try std.testing.expectEqual(@as(usize, 0), d.cpus.len);
}

pub const CpuFreq = struct {
    cpu: u16,
    khz: u64,
};

pub const ClusterBuf = struct {
    khz: u64 = 0,
    cpus: [64]u16 = undefined,
    len: usize = 0,
};

pub fn buildClusters(
    freqs: []const CpuFreq,
    bufs: *[8]ClusterBuf,
    views: *[8]Cluster,
) []Cluster {
    var n: usize = 0;
    for (freqs) |f| {
        var found = false;
        for (bufs[0..n]) |*b| {
            if (b.khz == f.khz) {
                if (b.len < b.cpus.len) {
                    b.cpus[b.len] = f.cpu;
                    b.len += 1;
                }
                found = true;
                break;
            }
        }
        if (!found and n < bufs.len) {
            bufs[n] = .{ .khz = f.khz };
            bufs[n].cpus[0] = f.cpu;
            bufs[n].len = 1;
            n += 1;
        }
    }
    for (bufs[0..n], 0..) |*b, i| {
        views[i] = .{ .cpus = b.cpus[0..b.len], .max_khz = b.khz };
    }
    return views[0..n];
}

test "groups cpus by max frequency regardless of order" {
    const freqs = [_]CpuFreq{
        .{ .cpu = 4, .khz = 3_200_000 },
        .{ .cpu = 0, .khz = 1_800_000 },
        .{ .cpu = 5, .khz = 3_200_000 },
        .{ .cpu = 1, .khz = 1_800_000 },
        .{ .cpu = 2, .khz = 1_800_000 },
        .{ .cpu = 6, .khz = 3_200_000 },
    };
    var bufs: [8]ClusterBuf = undefined;
    var views: [8]Cluster = undefined;
    const clusters = buildClusters(&freqs, &bufs, &views);
    try std.testing.expectEqual(@as(usize, 2), clusters.len);
    try std.testing.expectEqual(@as(u64, 3_200_000), clusters[0].max_khz);
    try std.testing.expectEqualSlices(u16, &[_]u16{ 4, 5, 6 }, clusters[0].cpus);
    try std.testing.expectEqualSlices(u16, &[_]u16{ 0, 1, 2 }, clusters[1].cpus);
}

test "empty topology yields no clusters" {
    var bufs: [8]ClusterBuf = undefined;
    var views: [8]Cluster = undefined;
    const clusters = buildClusters(&.{}, &bufs, &views);
    try std.testing.expectEqual(@as(usize, 0), clusters.len);
}
