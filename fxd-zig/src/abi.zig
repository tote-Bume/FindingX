const std = @import("std");

pub const cmd_cpu: u32 = 0x40286701;
pub const cmd_gpu: u32 = 0x4028671e;
pub const cmd_connect: u32 = 0x4028670f;
pub const cmd_sf: u32 = 0x4040672d;
pub const identifier_default: u64 = 0x5858585858585858;

pub const Pkg = extern struct {
    tid: u32,
    startend: u32,
    pad0: u64,
    pad1: u64,
    pad2: u64,
    identifier: u64,
};

pub const PkgSf = extern struct {
    pid: u32,
    ttd: u32,
    reserved: [0x18]u8,
    f0: u64,
    f1: u64,
    f2: u64,
    f3: u64,
};

comptime {
    std.debug.assert(@sizeOf(Pkg) == 0x28);
    std.debug.assert(@offsetOf(Pkg, "identifier") == 0x20);
    std.debug.assert(@sizeOf(PkgSf) == 0x40);
    std.debug.assert(@offsetOf(PkgSf, "f0") == 0x20);
}

test "IFAS package ABI layout" {
    try std.testing.expectEqual(@as(usize, 0x28), @sizeOf(Pkg));
    try std.testing.expectEqual(@as(usize, 0x20), @offsetOf(Pkg, "identifier"));
    try std.testing.expectEqual(@as(usize, 0x40), @sizeOf(PkgSf));
}
