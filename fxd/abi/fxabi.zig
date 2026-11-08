//! fxd 的 ABI 层（Zig 实现）。
//!
//! 只导出 ioctl 的 syscall 封装：不依赖 libc，编译成独立对象后由 Rust 链接，
//! 因此可以安全地放进 aarch64-linux-android（bionic）程序里。
//!
//! 目的：把「与内核模块打交道的 ABI 层」集中在一处（P2 重构）。
//! 命令字与包结构见 fxd/src/main.rs 里的 CMD_* 与 Pkg*/PkgSf。

const linux = @import("std").os.linux;

/// 等价于 ioctl(fd, request, arg)，返回内核原值（负数即 -errno）。
export fn fx_ioctl(fd: i32, request: u64, arg: usize) i32 {
    const rc = linux.ioctl(fd, @intCast(request), arg);
    return @intCast(@as(isize, @bitCast(rc)));
}
