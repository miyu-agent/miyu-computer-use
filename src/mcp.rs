//! 和一个 Cua 进程说 MCP：标准输入输出上一行一条 JSON-RPC。只做用得到的几样：握手、列工具、调工具、取消。
//!
//! 每个进程有三个线程：写标准输入、读标准输出、读标准错误。写单独占一个线程，是因为对方不读的时候写会停住，不能让等着被打断的
//! 调用停在那里；读的两个线程一直读到底，管道不会写满，把 Cua 卡死。
//!
//! 回应按编号交给等它的那个调用。编号不重复用，所以打断以后才到的回应没有别人认领，不会交给下一个调用。

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::launch::{Launch, wait_until};
use crate::lock;

/// 握手时报的协议版本。
const PROTOCOL: &str = "2025-06-18";
/// 等回应时隔多久看一眼有没有被打断、进程还在不在。
const TICK: Duration = Duration::from_millis(50);
/// 进程已经退出时，再等多久读完它最后写的东西。
const LAST_WORDS: Duration = Duration::from_millis(500);
/// 出错时交代标准错误的最后几行、每行多少个字符。
const TAIL_LINES: usize = 5;
const TAIL_WIDTH: usize = 300;

/// 一次请求没有成。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// 人打断了，或者核心等得超时了。
    Cancelled,
    /// Cua 收到了，回的是错误。
    Refused(String),
    /// Cua 没启动起来，或者中途没了。
    Stopped(String),
}

type Answer = Result<Value, String>;

/// 发出去、还在等回应的一条请求。
pub struct Asked {
    id: u64,
    answer: Receiver<Answer>,
}

/// 等着回应的请求；进程的输出到头以后是空的，这时再等也等不到。
type Waiting = Arc<Mutex<Option<HashMap<u64, Sender<Answer>>>>>;
/// 往标准输入写的入口；关掉以后是空的。
type Outgoing = Arc<Mutex<Option<Sender<String>>>>;
/// 标准错误的最后几行。
type Tail = Arc<Mutex<VecDeque<String>>>;

/// 一个在跑的 Cua。
pub struct Client {
    child: Mutex<Child>,
    outgoing: Outgoing,
    waiting: Waiting,
    tail: Tail,
    /// 读标准错误的线程：它结束了，`tail` 才是全的。
    complaining: Option<JoinHandle<()>>,
    next: AtomicU64,
}

impl Client {
    /// 启动进程，还没有握手。
    ///
    /// # Errors
    ///
    /// 程序启动不了。
    pub fn spawn(launch: &Launch) -> Result<Client, Failure> {
        let mut child = launch
            .serve()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                Failure::Stopped(format!(
                    "Cua Driver could not start ({}): {error}",
                    launch.program.display()
                ))
            })?;
        let (outgoing, lines) = mpsc::channel();
        let outgoing: Outgoing = Arc::new(Mutex::new(Some(outgoing)));
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let tail = Tail::default();
        if let Some(stdin) = child.stdin.take() {
            std::thread::spawn(move || write_lines(stdin, &lines));
        }
        if let Some(stdout) = child.stdout.take() {
            let (outgoing, waiting) = (Arc::clone(&outgoing), Arc::clone(&waiting));
            std::thread::spawn(move || read_answers(stdout, &outgoing, &waiting));
        }
        let complaining = child.stderr.take().map(|stderr| {
            let tail = Arc::clone(&tail);
            std::thread::spawn(move || pass_on(stderr, &tail))
        });
        Ok(Client {
            child: Mutex::new(child),
            outgoing,
            waiting,
            tail,
            complaining,
            next: AtomicU64::new(1),
        })
    }

    /// 握手，最多等 `limit`。
    ///
    /// # Errors
    ///
    /// 被打断、对方拒绝、进程退出了、到时没有回应。
    pub fn initialize(&self, limit: Duration, cancelled: &dyn Fn() -> bool) -> Result<(), Failure> {
        let hello = json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION")},
        });
        let deadline = Instant::now() + limit;
        let late = || Instant::now() >= deadline;
        match self.request("initialize", &hello, &|| cancelled() || late()) {
            Ok(_) => {}
            Err(Failure::Cancelled) if !cancelled() => {
                return Err(Failure::Stopped(format!(
                    "Cua Driver did not answer within {} seconds of starting{}",
                    limit.as_secs(),
                    self.last_words()
                )));
            }
            Err(failure) => return Err(failure),
        }
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        Ok(())
    }

    /// 发一条请求，等它的回应。`cancelled` 变成真时告诉对方取消，不等它回话就交回 [`Failure::Cancelled`]。
    ///
    /// # Errors
    ///
    /// 被打断、对方回了错误、进程没了。
    pub fn request(
        &self,
        method: &str,
        params: &Value,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        let asked = self.ask(method, params)?;
        self.wait(&asked, cancelled)
    }

    /// 只发出去，回应由 [`Client::wait`] 等。
    ///
    /// # Errors
    ///
    /// 进程没了。
    pub fn ask(&self, method: &str, params: &Value) -> Result<Asked, Failure> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tell, answer) = mpsc::channel();
        match lock(&self.waiting).as_mut() {
            Some(waiting) => waiting.insert(id, tell),
            None => return Err(self.stopped()),
        };
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        Ok(Asked { id, answer })
    }

    /// 等一条请求的回应。`cancelled` 变成真时告诉对方取消，马上交回 [`Failure::Cancelled`]；对方有没有真的停下来，用
    /// [`Client::settled`] 看。
    ///
    /// # Errors
    ///
    /// 被打断、对方回了错误、进程没了。
    pub fn wait(&self, asked: &Asked, cancelled: &dyn Fn() -> bool) -> Result<Value, Failure> {
        loop {
            match asked.answer.recv_timeout(TICK) {
                Ok(answer) => return answer.map_err(Failure::Refused),
                Err(RecvTimeoutError::Disconnected) => return Err(self.stopped()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if cancelled() {
                self.send(&json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/cancelled",
                    "params": {"requestId": asked.id, "reason": "interrupted"},
                }));
                return Err(Failure::Cancelled);
            }
            // 平时进程一退出，输出就到头，上面会断开。它打开的应用要是还拿着管道，输出就一直不到头，所以另外看一眼进程。
            if self.exited() {
                return match asked.answer.recv_timeout(LAST_WORDS) {
                    Ok(answer) => answer.map_err(Failure::Refused),
                    Err(_) => Err(self.stopped()),
                };
            }
        }
    }

    /// 打断以后，对方在 `limit` 之内回了话没有：回了就是停下了，或者本来就做完了。回的是什么不要紧，丢掉。
    #[must_use]
    pub fn settled(&self, asked: &Asked, limit: Duration) -> bool {
        asked.answer.recv_timeout(limit).is_ok()
    }

    fn send(&self, message: &Value) {
        send(&self.outgoing, message);
    }

    /// 还能不能用：进程退出了、输出到头了，都不能再用。
    #[must_use]
    pub fn alive(&self) -> bool {
        lock(&self.waiting).is_some() && !self.exited()
    }

    fn exited(&self) -> bool {
        !matches!(lock(&self.child).try_wait(), Ok(None))
    }

    /// 关掉：先关它的标准输入，让它自己收尾退出；过了 `grace` 还没退出的强制结束。已经关了的再关一次没有关系。
    pub fn close(&self, grace: Duration) {
        lock(&self.outgoing).take();
        if self.exit_status(Instant::now() + grace).is_some() {
            return;
        }
        let mut child = lock(&self.child);
        if let Err(error) = child.kill().and_then(|()| child.wait()) {
            eprintln!("miyu-computer-use: Cua Driver could not be stopped: {error}");
        }
    }

    /// 等它退出，最多等到 `deadline`。每看一眼只上一下锁：关它的时候，正在等回应的调用也要看得到它没了。
    fn exit_status(&self, deadline: Instant) -> Option<ExitStatus> {
        wait_until(deadline, || lock(&self.child).try_wait()).unwrap_or_default()
    }

    /// 进程没了：说清退出状态和它最后说的话。
    fn stopped(&self) -> Failure {
        let deadline = Instant::now() + LAST_WORDS;
        let how = match self.exit_status(deadline) {
            Some(status) => format!("Cua Driver stopped ({status})"),
            None => "Cua Driver closed its output".to_string(),
        };
        // 标准输出先到头、标准错误还没读完的时候，等它一下，不然说不出原因。
        while self
            .complaining
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        Failure::Stopped(format!("{how}{}", self.last_words()))
    }

    /// 标准错误的最后几行，前面带冒号；没有的是空的。
    fn last_words(&self) -> String {
        let tail = lock(&self.tail);
        if tail.is_empty() {
            return String::new();
        }
        let lines: Vec<&str> = tail.iter().map(String::as_str).collect();
        format!(": {}", lines.join("\n"))
    }
}

fn send(outgoing: &Outgoing, message: &Value) {
    if let Some(outgoing) = lock(outgoing).as_ref() {
        // 写的线程已经走了，说明进程没了：等回应的那一头会知道。
        outgoing.send(message.to_string()).unwrap_or_default();
    }
}

/// 把排好的行写进标准输入。入口关掉以后写完剩下的就结束，标准输入跟着关上：这就是请 Cua 退出。
fn write_lines(mut stdin: ChildStdin, lines: &Receiver<String>) {
    for line in lines {
        if writeln!(stdin, "{line}")
            .and_then(|()| stdin.flush())
            .is_err()
        {
            return;
        }
    }
}

/// 读标准输出到头：回应按编号交出去，对方的请求答一句，通知和看不懂的行跳过。
fn read_answers(stdout: ChildStdout, outgoing: &Outgoing, waiting: &Waiting) {
    let mut stdout = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        // 按字节读：一行里有不是 UTF-8 的字节时只丢这一行，不能停下来不读了。
        match stdout.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let Ok(message) = serde_json::from_slice::<Value>(&line) else {
            let start: String = String::from_utf8_lossy(&line).chars().take(200).collect();
            if !start.trim().is_empty() {
                eprintln!("miyu-computer-use: unreadable line from Cua Driver: {start}");
            }
            continue;
        };
        if let Some(method) = message["method"].as_str() {
            if let Some(id) = message.get("id") {
                send(outgoing, &reply_to(method, id));
            }
            continue;
        }
        let tell = message["id"]
            .as_u64()
            .and_then(|id| lock(waiting).as_mut().and_then(|all| all.remove(&id)));
        if let Some(tell) = tell {
            // 等的人刚好走了：和没有人认领一样，丢掉。
            tell.send(answer_in(message)).unwrap_or_default();
        }
    }
    // 不会再有回应：放掉所有等着的，让它们马上知道。
    lock(waiting).take();
}

/// 一条回应里的结果，或者错误的原话。
fn answer_in(mut message: Value) -> Answer {
    match message.get("error") {
        Some(error) => Err(error["message"].as_str().map_or_else(
            || format!("Cua Driver answered with an error: {error}"),
            str::to_string,
        )),
        None => Ok(message["result"].take()),
    }
}

/// 答对方发来的请求：`ping` 照规矩答一个空对象，别的都没有声明过，说没有。不答的话对方可能一直等着。
fn reply_to(method: &str, id: &Value) -> Value {
    if method == "ping" {
        json!({"jsonrpc": "2.0", "id": id, "result": {}})
    } else {
        json!({"jsonrpc": "2.0", "id": id,
               "error": {"code": -32601, "message": format!("{method} is not supported")}})
    }
}

/// 把 Cua 的标准错误转到自己的标准错误（核心会记进这个包的日志），留下最后几行，出错时交代。
fn pass_on(stderr: impl Read, tail: &Tail) {
    let mut stderr = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        line.clear();
        match stderr.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let said = plain(&String::from_utf8_lossy(&line));
        if said.is_empty() {
            continue;
        }
        eprintln!("cua-driver: {said}");
        let mut tail = lock(tail);
        if tail.len() == TAIL_LINES {
            tail.pop_front();
        }
        tail.push_back(said.chars().take(TAIL_WIDTH).collect());
    }
}

/// 去掉终端的颜色控制码和两头的空白：Cua 的日志不管写到哪里都带颜色。
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // `ESC [ … 字母`：丢到结尾的那个字母为止。
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn colours_are_taken_out_and_the_words_stay() {
        assert_eq!(
            plain("\u{1b}[2m10:00\u{1b}[0m \u{1b}[33m WARN\u{1b}[0m 没有显示\n"),
            "10:00  WARN 没有显示"
        );
        assert_eq!(plain("plain\r\n"), "plain");
        assert_eq!(plain("cut \u{1b}["), "cut");
    }
}
