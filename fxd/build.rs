use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

/// P2：Rust + Zig 的 ABI 层。
///
/// `abi/fxabi.zig` 是不依赖 libc 的 ioctl syscall 封装，编译成独立对象后链接进
/// aarch64-linux-android（bionic）程序，不产生任何 libc 符号引用。
///
/// 构建顺序（4.0.03 重构）：
///   1. 找 zig：环境变量 `XS_ZIG` → 仓库旁 `.tmp/tools/zig/zig.exe` → PATH
///   2. 找到则现场编译 `abi/fxabi.zig` → `OUT_DIR/fxabi.o`
///   3. 找不到或编译失败时回退仓库内预编译的 `abi/fxabi.o`（与旧行为一致）
///
/// 注意 zig 0.17 的 CLI：`--global-cache-dir` 只接受空格分隔形式
/// （`--global-cache-dir <path>`，不能写 `=`），且 Windows 下
/// `-femit-bin` 需要绝对路径 + 正斜杠。
fn find_zig() -> Option<PathBuf> {
    if let Ok(p) = env::var("XS_ZIG") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(manifest) = env::var("CARGO_MANIFEST_DIR") {
        let cand = Path::new(&manifest)
            .join("..")
            .join(".tmp")
            .join("tools")
            .join("zig")
            .join("zig.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Ok(path) = env::var("PATH") {
        for dir in env::split_paths(&path) {
            for name in ["zig.exe", "zig"] {
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

fn fwd(p: &Path) -> String {
    p.display().to_string().replace('\\', "/")
}

fn main() {
    println!("cargo:rerun-if-changed=abi/fxabi.zig");
    println!("cargo:rerun-if-env-changed=XS_ZIG");
    println!("cargo:rustc-check-cfg=cfg(fx_zig_abi)");

    let target = env::var("TARGET").unwrap_or_default();
    if !target.starts_with("aarch64-linux") {
        return;
    }

    let out = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    let fresh = out.join("fxabi.o");
    let mut linked: Option<PathBuf> = None;

    if let Some(zig) = find_zig() {
        let cache = out.join("zig-cache");
        let _ = std::fs::create_dir_all(&cache);
        let src = Path::new("abi/fxabi.zig");
        let res = Command::new(&zig)
            .arg("build-obj")
            .arg(fwd(src))
            .args(["-target", "aarch64-linux", "-O", "ReleaseSmall"])
            .arg(format!("-femit-bin={}", fwd(&fresh)))
            .arg("--global-cache-dir")
            .arg(fwd(&cache))
            .output();
        match res {
            Ok(o) if o.status.success() && fresh.is_file() => {
                println!("cargo:warning=zig ABI compiled: {}", zig.display());
                linked = Some(fresh.clone());
            }
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr);
                let msg: String = err
                    .trim()
                    .lines()
                    .next()
                    .unwrap_or("unknown")
                    .chars()
                    .take(160)
                    .collect();
                println!("cargo:warning=zig build-obj 失败（{}），回退预编译 fxabi.o", msg);
            }
            Err(e) => {
                println!("cargo:warning=无法启动 zig（{}），回退预编译 fxabi.o", e);
            }
        }
    } else {
        println!("cargo:warning=未找到 zig（XS_ZIG / .tmp/tools/zig / PATH），使用预编译 fxabi.o");
    }

    if linked.is_none() {
        let obj = Path::new("abi/fxabi.o");
        if obj.exists() {
            linked = Some(obj.canonicalize().unwrap_or_else(|_| obj.to_path_buf()));
        }
    }

    match linked {
        Some(obj) => {
            println!("cargo:rustc-link-arg={}", obj.display());
            println!("cargo:rustc-cfg=fx_zig_abi");
        }
        None => println!("cargo:warning=abi/fxabi.o 缺失，回退到 libc ioctl"),
    }
}
