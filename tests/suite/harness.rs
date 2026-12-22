//! 测试共用的：一个假核心、一个假 Cua、它的记录。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use miyu_computer_use::computer;
use miyu_computer_use::driver::{Driver, Timing};
use miyu_computer_use::launch::{Launch, Source, environment};
use miyu_ext::{Extension, FakeCore};
use serde_json::{Map, Value, json};

/// 假 Cua 的程序。
pub const FAKE: &str = env!("CARGO_BIN_EXE_fake-cua");

/// 等一件事发生最多等多久：只有出错时才会等到头。
const PATIENCE: Duration = Duration::from_secs(10);

/// 一个空的文件夹，名字用测试的名字。和编出来的程序在同一个盘上，能做硬链接。
pub fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("清得掉上次留下的");
    }
    std::fs::create_dir_all(&dir).expect("建得了");
    dir
}

/// 假 Cua 的记录。
pub struct Log(pub PathBuf);

impl Log {
    /// 等赖着不走的假 Cua 没了：它活着的时候每 20 毫秒记一条，半秒没有新的，就是没了。
    pub fn wait_gone(&self) {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let before = self.count("still here");
            std::thread::sleep(Duration::from_millis(500));
            if self.count("still here") == before {
                return;
            }
            assert!(Instant::now() < deadline, "没有被强制结束");
        }
    }

    /// 到现在为止的全部记录；还没有启动过的是空的。
    pub fn events(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.0)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// 某一种记录有几条。
    pub fn count(&self, event: &str) -> usize {
        self.events()
            .iter()
            .filter(|one| one["event"] == event)
            .count()
    }

    /// 它收到的消息，`method` 是这个的。
    pub fn received(&self, method: &str) -> Vec<Value> {
        self.events()
            .into_iter()
            .filter(|one| one["message"]["method"] == method)
            .map(|mut one| one["message"].take())
            .collect()
    }

    /// 某件工具最后一次收到的参数。
    pub fn arguments(&self, tool: &str) -> Value {
        self.received("tools/call")
            .into_iter()
            .rfind(|call| call["params"]["name"] == tool)
            .map(|mut call| call["params"]["arguments"].take())
            .expect("调到了这件工具")
    }

    /// 等到 `done` 成立。
    pub fn wait(&self, what: &str, done: impl Fn(&Log) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "没等到：{what}；记录：{:#?}",
                self.events()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// 假核心连着扩展，扩展背后是假 Cua。
pub struct Bench {
    pub core: FakeCore,
    pub driver: Arc<Driver>,
    pub log: Log,
}

/// 平常的时长：测试跑得完，不会被闲置关掉。
pub fn unhurried() -> Timing {
    Timing {
        leave: Duration::from_secs(2),
        settle: Duration::from_secs(2),
        ..Timing::default()
    }
}

impl Bench {
    /// `mode` 是假 Cua 的 `FAKE_CUA_MODE`，空的是正常的。
    pub fn new(name: &str, mode: &str, timing: Timing) -> Bench {
        let log = Log(scratch(name).join("log"));
        let mut envs = environment(false);
        envs.push((
            "FAKE_CUA_LOG".to_string(),
            log.0.to_string_lossy().into_owned(),
        ));
        envs.push(("FAKE_CUA_MODE".to_string(), mode.to_string()));
        let launch = Launch {
            program: FAKE.into(),
            source: Source::Package,
            envs,
        };
        Bench::with(launch, log, timing)
    }

    pub fn with(launch: Launch, log: Log, timing: Timing) -> Bench {
        let driver = Arc::new(Driver::new(launch, timing));
        let mut ext = Extension::new("miyu-computer-use", "0.0.0");
        computer::register(&mut ext, Arc::clone(&driver));
        Bench {
            core: FakeCore::start(ext, Map::new()),
            driver,
            log,
        }
    }

    /// 调用 `computer`，会话是 `s1`。
    pub fn call(&self, tool: &str, args: &Value) -> Value {
        self.core
            .call_tool("computer", json!({"tool": tool, "args": args}))
    }

    /// 用别的会话调用。
    pub fn call_from(&self, session: &str, call_id: &str, tool: &str, args: &Value) -> Value {
        self.core.request(
            "tool.call",
            json!({"session": session, "call_id": call_id, "tool": "computer", "cwd": "/",
                   "owner": true, "args": {"tool": tool, "args": args}}),
        )
    }

    /// 打断一个调用。
    pub fn cancel(&self, session: &str, call_id: &str) {
        self.core.notify(
            "tool.cancel",
            json!({"session": session, "call_id": call_id}),
        );
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.driver.shutdown(Duration::from_secs(1));
    }
}

/// 回答里的文字，几段接在一起。
pub fn said(reply: &Value) -> String {
    reply["blocks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// 成功的回答里的文字；失败的当场停下。
pub fn fine(reply: &Value) -> String {
    assert_ne!(reply["error"], true, "{reply}");
    assert!(reply["blocks"].is_array(), "{reply}");
    said(reply)
}

/// 失败的回答里的文字；成功的当场停下。
pub fn failed(reply: &Value) -> String {
    assert_eq!(reply["error"], true, "{reply}");
    said(reply)
}
