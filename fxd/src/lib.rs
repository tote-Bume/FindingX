//! fxd 的纯逻辑库（配置解析 / 校验 / 策略判定）。
//! 单独成 lib，便于 `cargo test --lib` 在 host 上运行。

pub mod rules;

pub mod engine;
pub mod guard;
pub mod sampler;
pub mod sf_compat;
pub mod eas;
pub mod affinity;
pub mod decide;
pub mod logging;
pub mod frame_loop;
pub mod gfrc;
pub mod params;
pub mod sysfs;
pub mod thermal;
pub mod writer;
