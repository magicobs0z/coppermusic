//! 铜傀儡播放器 v4 原生模块入口。
//!
//! 只做三件事：读取数据目录、初始化日志与运行时、跑宿主协议循环。
//! 退出码：0 正常关闭；1 运行期错误；2 启动参数/环境缺失。

mod app;
mod host;
mod inject;
mod logging;

use copper_native_module_protocol::DATA_DIR_ENV;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let data_dir = match std::env::var_os(DATA_DIR_ENV) {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => {
            eprintln!("copper-player-backend: 缺少环境变量 {DATA_DIR_ENV}");
            return ExitCode::from(2);
        }
    };
    if let Err(error) = std::fs::create_dir_all(&data_dir) {
        eprintln!(
            "copper-player-backend: 无法创建数据目录 {}: {error}",
            data_dir.display()
        );
        return ExitCode::from(2);
    }
    logging::init(&data_dir);
    logging::info("backend", &format!("version {}", env!("CARGO_PKG_VERSION")));

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .thread_name("copper-player")
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            logging::error("backend", &format!("无法创建异步运行时: {error}"));
            return ExitCode::from(1);
        }
    };

    match runtime.block_on(host::run(data_dir)) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            logging::error("backend", &error);
            logging::flush();
            ExitCode::from(1)
        }
    }
}
