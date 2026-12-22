//! 仓库的检查和打包帮手：
//!
//! - `cargo xtask licenses`：用得到的第三方依赖，许可证都能和 AGPL-3.0-or-later 合在一起发（[`licenses`]），第三方许可证清单
//!   `THIRD-PARTY-LICENSES.txt` 是最新的（[`notices`]）。CI 跑它。
//! - `cargo xtask notices`：重新生成那份清单，升级依赖以后跑。
//! - `cargo xtask fetch-cua <系统> <目标目录>`：下载 `cua.toml` 钉住的 Cua Driver，核对以后取出要随包发的几个文件（[`fetch`]）。

mod fetch;
mod licenses;
mod notices;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str =
    "用法：cargo xtask licenses | cargo xtask notices | cargo xtask fetch-cua <系统> <目标目录>";

fn main() -> ExitCode {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["licenses"] => {
            let mut problems = licenses::check(&root(), &cargo);
            problems.extend(notices::check(&root(), &cargo));
            if problems.is_empty() {
                println!("许可证：都合得到一起，{} 是最新的", notices::PATH);
            }
            report(&problems)
        }
        ["notices"] => match notices::write(&root(), &cargo) {
            Ok(()) => {
                println!("写好了 {}", notices::PATH);
                ExitCode::SUCCESS
            }
            Err(error) => report(&[error]),
        },
        ["fetch-cua", system, to] => match fetch::fetch(&root(), system, Path::new(to)) {
            Ok(files) => {
                for file in files {
                    println!("{}", file.display());
                }
                ExitCode::SUCCESS
            }
            Err(error) => report(&[error]),
        },
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// 把问题一行一条地写出来；一条都没有就算过了。
fn report(problems: &[String]) -> ExitCode {
    for problem in problems {
        eprintln!("{problem}");
    }
    if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// 仓库的根目录。
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}
