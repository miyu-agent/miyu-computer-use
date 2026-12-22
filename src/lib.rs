//! miyu-computer-use：让 AI 操作图形界面应用。登记一件工具 `computer`，背后是 Cua Driver（一个说 MCP 的程序）；在
//! shorinniri（SHORiN-KiWATA 的 niri 分支）上不登记工具，AI 用它自带的 `niri msg agent`。
//!
//! 写成库是为了让 `tests/` 里的测试能用假核心和假 Cua 从外面把整件工具跑一遍；程序的入口在 `main.rs`。
//!
//! - [`backend`]：这台电脑用哪一种后端。
//! - [`launch`]：Cua 的程序在哪、带什么参数和环境变量启动。
//! - [`mcp`]：和一个 Cua 进程说 MCP。
//! - [`driver`]：什么时候启动、关掉、重启 Cua，同一时间只让一个调用用它。
//! - [`computer`]：工具本身。
//! - [`guide`]：给 AI 看的用法说明。
//! - [`status`]：给人看的状态。

pub mod backend;
mod blob;
pub mod computer;
mod content;
pub mod driver;
pub mod guide;
pub mod launch;
pub mod mcp;
pub mod status;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// 上锁；上一个拿着锁的线程恐慌了也接着用（里面的东西每次都是整份换上的，不会只改了一半）。
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
