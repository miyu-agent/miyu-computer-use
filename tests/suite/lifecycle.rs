//! Cua 什么时候启动、关掉、重启；打断和排队。

use std::time::{Duration, Instant};

use miyu_computer_use::driver::Timing;
use miyu_computer_use::launch::{Launch, Source, pinned_version};
use serde_json::{Value, json};

use crate::harness::{Bench, FAKE, Log, failed, fine, scratch, unhurried};

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn cua_starts_with_the_first_use_and_shakes_hands_in_order() {
    let bench = Bench::new("first_use", "", unhurried());
    assert_eq!(bench.log.count("start"), 0, "没用到就不启动");
    fine(&bench.call("echo", &json!({})));
    fine(&bench.call("echo", &json!({})));
    assert_eq!(bench.log.count("start"), 1, "两次调用用同一个");
    let methods: Vec<String> = bench
        .log
        .events()
        .iter()
        .filter_map(|one| one["message"]["method"].as_str().map(str::to_string))
        .collect();
    assert_eq!(
        methods,
        [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call",
            "tools/call"
        ]
    );
}

#[test]
fn a_crash_is_reported_and_the_next_call_starts_a_new_one() {
    let bench = Bench::new("crash", "", unhurried());
    let why = failed(&bench.call("crash", &json!({})));
    assert!(why.contains("Cua Driver stopped"), "{why}");
    assert!(why.contains('3'), "退出码：{why}");
    assert!(why.contains("the display went away"), "它最后说的话：{why}");
    assert_eq!(bench.log.count("start"), 1, "不自动重做");
    fine(&bench.call("echo", &json!({})));
    assert_eq!(bench.log.count("start"), 2);
    assert_eq!(bench.log.received("tools/list").len(), 1, "工具表不用再要");
}

#[test]
fn a_crash_is_noticed_while_an_app_still_holds_the_pipe() {
    let bench = Bench::new("held_pipe", "", unhurried());
    let start = Instant::now();
    let why = failed(&bench.call("crash", &json!({"leave_child": true})));
    assert!(why.contains("Cua Driver stopped"), "{why}");
    assert!(
        start.elapsed() < ms(5000),
        "不等那个应用退出：{:?}",
        start.elapsed()
    );
    fine(&bench.call("echo", &json!({})));
}

#[test]
fn an_idle_cua_is_closed_and_comes_back() {
    let timing = Timing {
        idle: ms(400),
        ..unhurried()
    };
    let bench = Bench::new("idle", "", timing);
    // 一个比闲置时长还长的调用：用着的时候不能关。
    assert_eq!(
        fine(&bench.call("slow", &json!({"ms": 1000, "say": "done"}))),
        "done"
    );
    assert_eq!(bench.log.count("eof"), 0, "刚用完，还没有闲够");
    bench.log.wait("闲够以后关掉标准输入", |log| {
        log.count("eof") == 1
    });
    fine(&bench.call("echo", &json!({})));
    assert_eq!(bench.log.count("start"), 2);
}

#[test]
fn a_cua_that_will_not_leave_is_forced_out() {
    let timing = Timing {
        idle: ms(200),
        leave: ms(300),
        ..unhurried()
    };
    let bench = Bench::new("stubborn", "stubborn", timing);
    fine(&bench.call("echo", &json!({})));
    bench
        .log
        .wait("赖着不走", |log| log.count("still here") > 2);
    bench.log.wait_gone();
    fine(&bench.call("echo", &json!({})));
}

/// 开始一个慢的调用，做到一半打断它，看它是不是马上放下；交回它在 Cua 那边的请求编号。
fn interrupt(bench: &Bench, takes: u64) -> Value {
    std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            let start = Instant::now();
            let args = json!({"ms": takes, "say": "late"});
            let reply = bench.call_from("s1", "first", "slow", &args);
            (reply, start.elapsed())
        });
        bench.log.wait("开始做了", |log| log.count("begin") == 1);
        bench.cancel("s1", "first");
        let (reply, took) = running.join().expect("没有恐慌过");
        assert!(failed(&reply).starts_with("Interrupted."), "{reply}");
        assert!(took < ms(takes) * 2 / 3, "不等 Cua 做完：{took:?}");
    });
    let asked = bench.log.received("tools/call")[0]["id"].clone();
    bench.log.wait("告诉了 Cua 取消哪一条", |log| {
        let told = log.received("notifications/cancelled");
        told.len() == 1 && told[0]["params"]["requestId"] == asked
    });
    asked
}

#[test]
fn an_interrupted_call_that_ends_soon_leaves_cua_running() {
    let timing = Timing {
        settle: ms(8000),
        ..unhurried()
    };
    let bench = Bench::new("interrupt_short", "", timing);
    interrupt(&bench, 1500);
    // 迟到的回应丢掉，不会当成这一个的。
    let next = fine(&bench.call("echo", &json!({"text": "next"})));
    assert!(next.starts_with("{\"text\":\"next\"}"), "{next}");
    assert_eq!(bench.log.count("end"), 1, "前一个做完了才轮到后一个");
    assert_eq!(bench.log.count("start"), 1, "停得下来的不用重启");
}

#[test]
fn an_interrupted_call_that_goes_on_is_stopped() {
    let timing = Timing {
        settle: ms(300),
        ..unhurried()
    };
    let bench = Bench::new("interrupt_long", "", timing);
    interrupt(&bench, 5000);
    let start = Instant::now();
    fine(&bench.call("echo", &json!({})));
    assert!(start.elapsed() < ms(3000), "{:?}", start.elapsed());
    assert_eq!(bench.log.count("start"), 2, "强制结束以后启动了新的");
    std::thread::sleep(ms(5000).saturating_sub(start.elapsed()));
    assert_eq!(bench.log.count("end"), 0, "没有做到底");
}

#[test]
fn calls_take_turns() {
    let bench = Bench::new("turns", "", unhurried());
    let bench = &bench;
    std::thread::scope(|scope| {
        for n in 0..4 {
            scope.spawn(move || {
                let say = format!("call {n}");
                let reply = bench.call_from(
                    &format!("s{n}"),
                    "c1",
                    "slow",
                    &json!({"ms": 150, "say": say}),
                );
                assert_eq!(fine(&reply), say, "回应交给了问它的那一个");
            });
        }
    });
    assert_eq!(bench.log.count("start"), 1, "同时来的也只启动一个");
    let order: Vec<Value> = bench
        .log
        .events()
        .into_iter()
        .filter(|one| one["event"] == "begin" || one["event"] == "end")
        .collect();
    assert_eq!(order.len(), 8);
    for pair in order.chunks(2) {
        assert_eq!(pair[0]["event"], "begin");
        assert_eq!(pair[1]["event"], "end");
        assert_eq!(pair[0]["say"], pair[1]["say"], "前一个做完，后一个才开始");
    }
}

#[test]
fn a_waiting_call_can_be_interrupted_too() {
    let bench = Bench::new("queued", "", unhurried());
    let bench = &bench;
    std::thread::scope(|scope| {
        let running =
            scope.spawn(|| bench.call_from("s1", "c1", "slow", &json!({"ms": 2000, "say": "ran"})));
        bench
            .log
            .wait("前一个开始了", |log| log.count("begin") == 1);
        // 两个会话的调用同号：打断后面那个，不能碰到前面那个。
        let waiting = scope.spawn(|| {
            let start = Instant::now();
            (
                bench.call_from("s2", "c1", "echo", &json!({})),
                start.elapsed(),
            )
        });
        std::thread::sleep(ms(200));
        bench.cancel("s2", "c1");
        let (reply, took) = waiting.join().unwrap();
        assert!(failed(&reply).starts_with("Interrupted."), "{reply}");
        assert!(took < ms(1200), "不等前一个做完：{took:?}");
        assert_eq!(fine(&running.join().unwrap()), "ran");
    });
    assert_eq!(bench.log.received("tools/call").len(), 1, "没轮到的不发");
}

#[test]
fn a_cua_that_never_answers_the_handshake_is_given_up() {
    let timing = Timing {
        start: ms(300),
        leave: ms(300),
        ..unhurried()
    };
    let bench = Bench::new("mute", "mute", timing);
    for times in 1..=2 {
        let why = failed(&bench.call("echo", &json!({})));
        assert!(why.contains("did not answer"), "{why}");
        assert_eq!(bench.log.count("start"), times, "每一次都重新试");
    }
}

#[test]
fn why_cua_cannot_start_is_told() {
    let bench = Bench::new("broken", "broken", unhurried());
    let why = failed(&bench.call("echo", &json!({})));
    assert!(why.contains("127"), "{why}");
    assert!(
        why.contains("error while loading shared libraries: libXtst.so.6"),
        "{why}"
    );

    // 文件在，但不是能运行的程序。
    let dir = scratch("not_a_program");
    let program = dir.join(format!("cua-driver{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&program, "not a program").expect("写得进");
    let launch = Launch {
        program,
        source: Source::Package,
        envs: Vec::new(),
    };
    let bench = Bench::with(launch, Log(dir.join("log")), unhurried());
    let why = failed(&bench.call("echo", &json!({})));
    assert!(why.contains("could not start"), "{why}");
}

#[test]
fn without_cua_everything_but_the_guide_says_how_to_get_it() {
    // macOS 用人自己装的应用；这条路不分系统，在哪都测得到。
    let dir = scratch("not_installed");
    let program = dir.join(format!("cua-driver{}", std::env::consts::EXE_SUFFIX));
    let log = dir.join("log");
    let launch = Launch {
        program: program.clone(),
        source: Source::Installed,
        envs: vec![(
            "FAKE_CUA_LOG".to_string(),
            log.to_string_lossy().into_owned(),
        )],
    };
    let bench = Bench::with(launch, Log(log), unhurried());
    fine(&bench.call("guide", &json!({})));
    let version = pinned_version();
    let commands = [
        format!(
            "\ncurl -fsSL https://cua.ai/driver/install.sh | CUA_DRIVER_RS_TELEMETRY_ENABLED=false CUA_DRIVER_RS_VERSION={version} bash\n"
        ),
        format!("\n{} telemetry disable\n", program.display()),
    ];
    for tool in ["list", "describe", "echo", "set_config"] {
        let why = failed(&bench.call(tool, &json!({"name": "echo"})));
        for command in &commands {
            assert!(why.contains(command), "{tool}：{why}");
        }
        assert!(why.contains("do not do it yourself"), "{why}");
    }
    // 装好以后马上能用，不用重启扩展。
    std::fs::hard_link(FAKE, &program).expect("链得上");
    fine(&bench.call("echo", &json!({})));

    // 随包附带的不在了，是包坏了，不该叫人去装别的。
    let launch = Launch {
        program: dir.join("gone"),
        source: Source::Package,
        envs: Vec::new(),
    };
    let bench = Bench::with(launch, Log(dir.join("other")), unhurried());
    let why = failed(&bench.call("list", &json!({})));
    assert!(
        why.contains("computer-use package") && !why.contains("curl"),
        "{why}"
    );
}

#[test]
fn shutting_down_lets_a_running_call_go_and_starts_nothing_new() {
    let bench = Bench::new("shutdown", "", unhurried());
    let bench = &bench;
    std::thread::scope(|scope| {
        let running = scope.spawn(|| bench.call("slow", &json!({"ms": 6000, "say": "never"})));
        bench.log.wait("开始了", |log| log.count("begin") == 1);
        let start = Instant::now();
        bench.driver.shutdown(ms(2000));
        assert!(failed(&running.join().unwrap()).contains("Cua Driver"));
        assert!(start.elapsed() < ms(4000), "{:?}", start.elapsed());
    });
    let why = failed(&bench.call("echo", &json!({})));
    assert!(why.contains("shutting down"), "{why}");
    assert_eq!(bench.log.count("start"), 1);
}
