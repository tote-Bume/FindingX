use std::env;
use std::path::Path;

/// P2：Rust + Zig 的 ABI 层。
///
/// `abi/fxabi.o` 是 `abi/fxabi.zig` 预编译出的 aarch64-linux 对象文件，
/// 只包含一个不依赖 libc 的 ioctl syscall 封装（不产生任何 libc 符号引用），
/// 因此可以安全链接进 aarch64-linux-android 程序。
///
/// 这里只做链接：不在构建期调用 zig（避免依赖 zig 的缓存目录与版本）。
/// 重新生成对象：
///   zig build-obj abi/fxabi.zig -target aarch64-linux -O ReleaseSmall \
///       -femit-bin=abi/fxabi.o --global-cache-dir <可写目录>
fn main() {
    println!("cargo:rerun-if-changed=abi/fxabi.o");
    println!("cargo:rustc-check-cfg=cfg(fx_zig_abi)");

    let target = env::var("TARGET").unwrap_or_default();
    if !target.starts_with("aarch64-linux") {
        return;
    }

    let obj = Path::new("abi/fxabi.o");
    if obj.exists() {
        let abs = obj.canonicalize().unwrap();
        println!("cargo:rustc-link-arg={}", abs.display());
        println!("cargo:rustc-cfg=fx_zig_abi");
        println!("cargo:warning=zig ABI linked: {}", abs.display());
    } else {
        println!("cargo:warning=abi/fxabi.o 缺失，回退到 libc ioctl");
    }
}
