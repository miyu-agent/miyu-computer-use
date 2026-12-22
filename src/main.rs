//! 程序的入口：
//!
//! - `miyu-computer-use serve`：核心拉起的扩展。
//! - `miyu computer-use`：给人看用的哪个后端、Cua 的版本、程序在不在。

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use miyu_computer_use::backend::Backend;
use miyu_computer_use::driver::{Driver, Timing};
use miyu_computer_use::launch::Launch;
use miyu_computer_use::{computer, status};
use miyu_ext::Extension;

const USAGE: &str = "\
usage: miyu computer-use    show which backend operates this desktop and whether it is ready

The AI operates desktop apps with the `computer` tool, or with `niri msg agent` on shorinniri.";

/// 退出时等 Cua 自己收尾的时间。核心只给扩展 5 秒，要留出强制结束它的余地。
const LEAVE: Duration = Duration::from_secs(3);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["-h" | "--help"] => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        [] | ["serve"] => {
            let Some(app) = std::env::var_os("MIYU_APP_DIR").map(PathBuf::from) else {
                eprintln!(
                    "miyu-computer-use: MIYU_APP_DIR is not set (run it through Miyu: miyu computer-use)"
                );
                return ExitCode::FAILURE;
            };
            let launch = Launch::here(&app);
            if args.is_empty() {
                println!("{}", status::text(&Backend::detect(), &launch));
            } else {
                serve(launch);
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn serve(launch: Launch) {
    let mut ext = Extension::new("miyu-computer-use", env!("CARGO_PKG_VERSION"));
    match Backend::detect() {
        // 不登记工具也要连着核心：自己退出会被当成崩溃反复重启。
        Backend::Shorinniri { .. } => ext.run(),
        Backend::Cua => {
            let driver = Arc::new(Driver::new(launch, Timing::default()));
            computer::register(&mut ext, Arc::clone(&driver));
            ext.run();
            driver.shutdown(LEAVE);
        }
    }
}
