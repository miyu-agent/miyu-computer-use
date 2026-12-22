//! 从外面把整件工具跑一遍：开发包的假核心在一头，假 Cua（`tests/fake_cua`）在另一头。
//!
//! - `tool`：`computer` 怎么回答、参数怎么改、结果怎么交。
//! - `lifecycle`：Cua 什么时候启动、关掉、重启，打断和排队。
//! - `program`：真的启动 `miyu-computer-use` 这个程序。
//! - `real`：接真的 Cua，平时不跑。

mod harness;
mod lifecycle;
mod program;
mod real;
mod tool;
