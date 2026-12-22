//! 管着 Cua 这个进程：第一次用到时启动，闲着就关掉，崩溃以后下一次调用重新启动。桌面只有一个，所以同一时间只让一个调用用它。
//!
//! 轮到谁是用 `busy` 记的，不是一直拿着锁：排队的、正在等 Cua 回应的调用随时都能被打断。

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::launch::Launch;
use crate::lock;
use crate::mcp::{Client, Failure};

/// 排队时隔多久看一眼有没有被打断。
const TICK: Duration = Duration::from_millis(50);

/// 几个时长，测试里换成短的。
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// 多久没有调用就关掉 Cua。
    pub idle: Duration,
    /// 启动以后最多等多久握手。
    pub start: Duration,
    /// 闲置关闭时，等它自己退出多久才强制结束。
    pub leave: Duration,
    /// 打断以后，等 Cua 停手多久才强制结束。
    pub settle: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            idle: Duration::from_mins(5),
            start: Duration::from_secs(30),
            leave: Duration::from_secs(5),
            // 够一次点击、一次输入做完；一长串步骤、脚本做不完。
            settle: Duration::from_millis(500),
        }
    }
}

/// Cua 的一件工具。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// 名字。
    pub name: String,
    /// 完整的说明。
    pub description: String,
    /// 参数格式的原文，不含 `session`：那一格由扩展填，AI 写了也不算数。
    pub schema: String,
    /// 参数里有没有 `session`。
    pub takes_session: bool,
}

impl Spec {
    /// 从 `tools/list` 的一项里读；没有名字的交回空的。
    fn read(tool: &Value) -> Option<Spec> {
        let mut schema = tool["inputSchema"].clone();
        let takes_session = schema["properties"]
            .as_object_mut()
            .is_some_and(|properties| properties.remove("session").is_some());
        if let Some(required) = schema["required"].as_array_mut() {
            required.retain(|name| name != "session");
        }
        Some(Spec {
            name: tool["name"].as_str()?.to_string(),
            description: tool["description"].as_str().unwrap_or_default().to_string(),
            schema: schema.to_string(),
            takes_session,
        })
    }
}

/// 管着 Cua 的那一头。
pub struct Driver {
    shared: Arc<Shared>,
}

struct Shared {
    launch: Launch,
    timing: Timing,
    state: Mutex<State>,
    /// `state` 变了：有人用完了，或者整个要退出了。
    changed: Condvar,
    /// 工具表。版本是钉死的，重启以后还是同一份，所以只要一次。
    specs: Mutex<Option<Arc<Vec<Spec>>>>,
}

struct State {
    /// 有调用（或者关闭闲置的那一步）正在用 Cua。
    busy: bool,
    client: Option<Arc<Client>>,
    /// 上一次用完的时刻。
    last: Instant,
    /// 扩展要退出了，不再启动新的。
    closed: bool,
}

impl Driver {
    /// 还没有启动 Cua，第一次调用时才启动。
    #[must_use]
    pub fn new(launch: Launch, timing: Timing) -> Driver {
        Driver {
            shared: Arc::new(Shared {
                launch,
                timing,
                state: Mutex::new(State {
                    busy: false,
                    client: None,
                    last: Instant::now(),
                    closed: false,
                }),
                changed: Condvar::new(),
                specs: Mutex::new(None),
            }),
        }
    }

    /// Cua 的程序不在时，交回该怎么办的话。
    #[must_use]
    pub fn missing(&self) -> Option<String> {
        self.shared.launch.missing()
    }

    /// Cua 的全部工具。
    ///
    /// # Errors
    ///
    /// 被打断、Cua 启动不了或者没了。
    pub fn specs(&self, cancelled: &dyn Fn() -> bool) -> Result<Arc<Vec<Spec>>, Failure> {
        if let Some(specs) = lock(&self.shared.specs).as_ref() {
            return Ok(Arc::clone(specs));
        }
        let turn = Turn::wait(&self.shared, cancelled)?;
        let listed = turn
            .client(cancelled)?
            .request("tools/list", &json!({}), cancelled)?;
        let specs: Vec<Spec> = listed["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Spec::read)
            .collect();
        let specs = Arc::new(specs);
        *lock(&self.shared.specs) = Some(Arc::clone(&specs));
        Ok(specs)
    }

    /// 调用一件工具，交回 MCP 的结果原样。
    ///
    /// 被打断的马上交回，Cua 那一头在后台收尾：它不理会取消，一串步骤、一段脚本会照样做到底（关掉标准输入也一样，实测），所以过了
    /// `settle` 还没回话就强制结束它。人打断了，桌面就不能再被动下去。收完尾才轮到下一个调用。
    ///
    /// # Errors
    ///
    /// 被打断、Cua 回了协议上的错误、Cua 启动不了或者没了。中途没了的不自动重做：那个操作可能已经做了一半。
    pub fn call(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        let turn = Turn::wait(&self.shared, cancelled)?;
        let client = turn.client(cancelled)?;
        let asked = client.ask("tools/call", &json!({"name": name, "arguments": arguments}))?;
        let answer = client.wait(&asked, cancelled);
        if answer == Err(Failure::Cancelled) {
            std::thread::spawn(move || {
                if !client.settled(&asked, turn.shared.timing.settle) {
                    client.close(Duration::ZERO);
                }
                drop(turn);
            });
        }
        answer
    }

    /// 扩展要退出了：关掉 Cua，最多等它 `grace`，以后的调用都不再启动它。正在等回应的调用会马上得到「没了」。
    pub fn shutdown(&self, grace: Duration) {
        let (client, busy) = {
            let mut state = lock(&self.shared.state);
            state.closed = true;
            (state.client.take(), state.busy)
        };
        self.shared.changed.notify_all();
        if let Some(client) = client {
            // 手上还有活的，不等它把一串步骤做完。
            client.close(if busy {
                grace.min(self.shared.timing.settle)
            } else {
                grace
            });
        }
    }
}

/// 轮到自己用 Cua 了；放手时把下一个叫醒。
struct Turn {
    shared: Arc<Shared>,
}

impl Turn {
    /// 排队，等前一个用完。
    fn wait(shared: &Arc<Shared>, cancelled: &dyn Fn() -> bool) -> Result<Turn, Failure> {
        let mut state = lock(&shared.state);
        loop {
            if cancelled() {
                return Err(Failure::Cancelled);
            }
            if !state.busy {
                state.busy = true;
                return Ok(Turn {
                    shared: Arc::clone(shared),
                });
            }
            state = shared
                .changed
                .wait_timeout(state, TICK)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// 在跑的 Cua；没有、或者已经没了的，启动一个并握好手。
    fn client(&self, cancelled: &dyn Fn() -> bool) -> Result<Arc<Client>, Failure> {
        let client = {
            let mut state = lock(&self.shared.state);
            if let Some(client) = &state.client {
                if client.alive() {
                    return Ok(Arc::clone(client));
                }
                // 收掉崩溃的那一个，不留僵尸进程。
                client.close(Duration::ZERO);
                state.client = None;
            }
            if state.closed {
                return Err(Failure::Stopped("Miyu is shutting down".to_string()));
            }
            // 握手之前就记下来：这时候退出扩展，也关得到它。
            let client = Arc::new(Client::spawn(&self.shared.launch)?);
            state.client = Some(Arc::clone(&client));
            client
        };
        if let Err(failure) = client.initialize(self.shared.timing.start, cancelled) {
            lock(&self.shared.state).client = None;
            client.close(Duration::ZERO);
            return Err(failure);
        }
        let (shared, watched) = (Arc::clone(&self.shared), Arc::clone(&client));
        std::thread::spawn(move || close_when_idle(&shared, &watched));
        Ok(client)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut state = lock(&self.shared.state);
        state.busy = false;
        state.last = Instant::now();
        drop(state);
        self.shared.changed.notify_all();
    }
}

/// 看着一个 Cua：闲够了就关掉它。它不在了（崩溃以后换了新的、扩展要退出）就结束。
fn close_when_idle(shared: &Arc<Shared>, client: &Arc<Client>) {
    let mut state = lock(&shared.state);
    loop {
        if !state
            .client
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, client))
        {
            return;
        }
        let left = shared.timing.idle.saturating_sub(state.last.elapsed());
        if !state.busy && left.is_zero() {
            break;
        }
        // 有人在用的时候，等用完了会被叫醒，从那一刻重新数；多醒几次没有关系，回到上面再看。
        let nap = if state.busy { shared.timing.idle } else { left };
        state = shared
            .changed
            .wait_timeout(state, nap)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    // 关的时候占着位置：这时来的调用等它退干净再启动新的，不会有两个 Cua 同时在。关完才从 `state` 里拿掉：这中间扩展要退出的话，
    // `shutdown` 还找得到它。
    state.busy = true;
    drop(state);
    let turn = Turn {
        shared: Arc::clone(shared),
    };
    client.close(shared.timing.leave);
    lock(&shared.state).client = None;
    drop(turn);
}
