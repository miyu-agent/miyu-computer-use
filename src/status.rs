//! 给人看的状态：`miyu computer-use`。

use std::time::Duration;

use crate::backend::Backend;
use crate::launch::{Launch, pinned_version, run_within};

/// 问 Cua 的版本最多等多久。
const ASK: Duration = Duration::from_secs(5);

/// 几行话：用的哪个后端、Cua 的版本、程序在不在、能不能运行。
#[must_use]
pub fn text(backend: &Backend, launch: &Launch) -> String {
    let desktop = match backend {
        Backend::Shorinniri { compositor } => format!(
            "backend: shorinniri {compositor}\n         the AI runs `niri msg agent`; the `computer` tool stays off on this desktop"
        ),
        Backend::Cua => {
            "backend: Cua Driver\n         the AI uses the `computer` tool; Cua Driver starts with its first call".to_string()
        }
    };
    format!(
        "{desktop}\nversion: Cua Driver {} is what this package is made for\nprogram: {}\nstate:   {}",
        pinned_version(),
        launch.program.display(),
        state(launch)
    )
}

/// 程序在不在，在的真的跑一下：文件在、但是缺系统库的，跑了才知道。
fn state(launch: &Launch) -> String {
    if let Some(why) = launch.missing() {
        return why;
    }
    match run_within(launch.command().arg("--version"), ASK) {
        Ok((status, said)) if status.success() => format!("ready ({})", said.trim()),
        Ok((status, _)) => format!("does not run ({status})"),
        Err(error) => format!("does not run ({error})"),
    }
}
