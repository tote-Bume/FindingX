const std = @import("std");

pub fn write(io: std.Io, text: []const u8) void {
    var buf: [4096]u8 = undefined;
    var file_writer: std.Io.File.Writer = .init(.stdout(), io, &buf);
    file_writer.interface.writeAll(text) catch {};
    file_writer.interface.flush() catch {};
}

pub fn print(io: std.Io, comptime fmt: []const u8, args: anytype) void {
    var buf: [4096]u8 = undefined;
    var file_writer: std.Io.File.Writer = .init(.stdout(), io, &buf);
    file_writer.interface.print(fmt, args) catch {};
    file_writer.interface.flush() catch {};
}
