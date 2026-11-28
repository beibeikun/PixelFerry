use pixelferry_agent_status::*;
fn message(source: Source, sequence: u64, sessions: Vec<Session>) -> Message {
    Message {
        version: 1,
        source,
        instance: "test".into(),
        pid: 42,
        started: 1000,
        sequence,
        timestamp: 1000,
        sessions,
    }
}
fn session(id: &str, parent: Option<&str>, state: Activity) -> Session {
    Session {
        id: id.into(),
        parent: parent.map(str::to_string),
        state,
    }
}
fn provider(collector: &mut Collector, source: Source, time: i64, live: bool) -> Provider {
    collector
        .snapshot(time, [true; 2], [true; 2], |_, _| live)
        .providers
        .into_iter()
        .find(|p| p.source == source)
        .unwrap()
}
#[test]
fn counts_parallel_sessions_and_folds_subagents_without_double_counting() {
    let mut collector = Collector::default();
    assert!(collector.apply(
        message(
            Source::Dsh,
            1,
            vec![
                session("a", None, Activity::Running),
                session("child", Some("a"), Activity::Running),
                session("b", None, Activity::Waiting),
                session("c", None, Activity::Idle)
            ]
        ),
        1000
    ));
    let p = provider(&mut collector, Source::Dsh, 1000, true);
    assert_eq!(
        (p.running, p.waiting, p.status.as_str()),
        (Some(1), Some(1), "waiting")
    );
    let mut next = message(
        Source::Dsh,
        2,
        vec![
            session("a", None, Activity::Idle),
            session("b", None, Activity::Running),
        ],
    );
    next.timestamp = 2000;
    collector.apply(next, 2000);
    let p = provider(&mut collector, Source::Dsh, 2000, true);
    assert_eq!((p.running, p.waiting), (Some(1), Some(0)));
}
#[test]
fn rejects_duplicates_out_of_order_invalid_and_overlarge_snapshots() {
    let mut c = Collector::default();
    let first = message(Source::Dsh, 5, vec![session("a", None, Activity::Running)]);
    assert!(c.apply(first.clone(), 1000));
    assert!(!c.apply(first, 1000));
    assert!(!c.apply(message(Source::Dsh, 4, vec![]), 1000));
    let mut invalid = message(Source::Dsh, 6, vec![]);
    invalid.version = 2;
    assert!(!c.apply(invalid, 1000));
    let invalid = message(
        Source::Dsh,
        6,
        vec![session("same", None, Activity::Idle); 513],
    );
    assert!(!c.apply(invalid, 1000));
    assert_eq!(provider(&mut c, Source::Dsh, 1000, true).running, Some(1));
}
#[test]
fn heartbeat_expiry_process_exit_and_recovery_do_not_report_idle() {
    let mut c = Collector::default();
    c.apply(
        message(Source::Dsh, 1, vec![session("a", None, Activity::Running)]),
        1000,
    );
    let p = provider(&mut c, Source::Dsh, 11001, true);
    assert_eq!(p.status, "disconnected");
    assert_eq!(p.running, None);
    assert_eq!(
        c.snapshot(11001, [true; 2], [false; 2], |_, _| true)
            .providers[0]
            .status,
        "disconnected"
    );
    let mut next = message(Source::Dsh, 2, vec![session("a", None, Activity::Waiting)]);
    next.timestamp = 12000;
    c.apply(next, 12000);
    assert_eq!(provider(&mut c, Source::Dsh, 12000, true).waiting, Some(1));
    assert_eq!(
        provider(&mut c, Source::Dsh, 13000, false).status,
        "disconnected"
    );
    let p = c.snapshot(13000, [true; 2], [false; 2], |_, _| false);
    assert_eq!(p.providers[0].status, "notRunning");
    assert_eq!(p.providers[0].running, None);
}
#[test]
fn silent_codex_thinking_stays_active_while_its_exact_owner_lives() {
    let mut c = Collector::default();
    c.apply(
        message(
            Source::Codex,
            1,
            vec![session("a", None, Activity::Running)],
        ),
        1000,
    );
    assert_eq!(
        provider(&mut c, Source::Codex, 3_600_000, true).running,
        Some(1)
    );
    assert_eq!(
        provider(&mut c, Source::Codex, 3_600_010, false).running,
        None
    );
}
#[test]
fn unknown_source_and_unknown_sessions_do_not_fabricate_zero() {
    let mut c = Collector::default();
    assert_eq!(
        provider(&mut c, Source::Codex, 1000, true).status,
        "awaiting"
    );
    c.apply(
        message(
            Source::Codex,
            1,
            vec![session("a", None, Activity::Unknown)],
        ),
        1000,
    );
    let p = provider(&mut c, Source::Codex, 1000, true);
    assert_eq!(p.status, "unknown");
    assert_eq!(p.running, None);
}
#[test]
fn display_respects_source_counts_and_stale_data() {
    let data = Snapshot {
        providers: vec![Provider {
            source: Source::Dsh,
            status: "waiting".into(),
            running: Some(2),
            waiting: Some(1),
            updated_at: Some(1000),
        }],
    };
    assert_eq!(
        data.text("dsh", true, 1000),
        "DeepSeekHarness　工作中 2 · 等待操作 1"
    );
    assert_eq!(data.text("dsh", false, 1000), "DeepSeekHarness　等待操作");
    assert_eq!(
        data.text("dsh", true, 12000),
        "DeepSeekHarness　连接中断 · --"
    );
    assert!(data
        .text("both", true, 1000)
        .contains("Codex　等待接入 · --"));
}
#[test]
fn plugin_reload_replaces_the_previous_instance_from_the_same_host() {
    let mut c = Collector::default();
    c.apply(
        message(
            Source::Dsh,
            20,
            vec![session("old", None, Activity::Running)],
        ),
        1000,
    );
    let mut reload = message(Source::Dsh, 1, vec![]);
    reload.instance = "reloaded".into();
    reload.timestamp = 2000;
    c.apply(reload, 2000);
    assert_eq!(provider(&mut c, Source::Dsh, 2000, true).running, Some(0));
    assert!(!c.apply(
        message(
            Source::Dsh,
            21,
            vec![session("old", None, Activity::Running)]
        ),
        2000
    ));
}
