use pixelferry_agent_status::{
    config::{Manager, HOOKS},
    hook::{emit, Connection},
    transport, Activity, Message, Source,
};
use serde_json::{json, Value};
use std::fs;
fn manager(root: &std::path::Path) -> Manager {
    let m = Manager {
        root: root.join("app"),
        codex: root.join("codex"),
        dsh: root.join("dsh"),
    };
    fs::create_dir_all(m.dsh.join("profiles/desktop")).unwrap();
    fs::create_dir_all(&m.codex).unwrap();
    m
}
#[test]
fn hooks_merge_idempotently_preserve_user_hooks_and_remove_only_ours() {
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path());
    let target = m.codex.join("hooks.json");
    let user = json!({"description":"mine","hooks":{"Stop":[{"matcher":"x","hooks":[{"type":"command","command":"echo mine"}]}]}});
    fs::write(&target, user.to_string()).unwrap();
    let helper = dir.path().join("helper.exe");
    fs::write(&helper, b"fixture").unwrap();
    m.configure(Source::Codex, &helper).unwrap();
    m.configure(Source::Codex, &helper).unwrap();
    assert!(m.configured(Source::Codex));
    let current: Value = serde_json::from_slice(&fs::read(&target).unwrap()).unwrap();
    for event in HOOKS {
        assert_eq!(
            current["hooks"][event].as_array().unwrap().len(),
            if event == "Stop" { 2 } else { 1 }
        );
    }
    assert_eq!(current["description"], "mine");
    m.remove(Source::Codex).unwrap();
    assert!(!m.configured(Source::Codex));
    let current: Value = serde_json::from_slice(&fs::read(&target).unwrap()).unwrap();
    assert_eq!(current["hooks"]["Stop"], user["hooks"]["Stop"]);
    assert!(fs::read_dir(&m.codex).unwrap().flatten().any(|e| e
        .file_name()
        .to_string_lossy()
        .contains("pixelferry-backup")));
}
#[test]
fn dsh_patch_preserves_existing_plugins_and_has_one_owned_insertion() {
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path());
    let target = m.dsh.join("profiles/desktop/cordis.patch.yml");
    let before = "# My plugins\n- id: my-plugin\n  config:\n    enabled: true\n";
    fs::write(&target, before).unwrap();
    let helper = dir.path().join("helper.exe");
    fs::write(&helper, b"fixture").unwrap();
    m.configure(Source::Dsh, &helper).unwrap();
    m.configure(Source::Dsh, &helper).unwrap();
    let text = fs::read_to_string(&target).unwrap();
    assert!(text.starts_with(before));
    assert_eq!(text.matches("- insert:").count(), 1);
    assert!(m.configured(Source::Dsh));
    m.remove(Source::Dsh).unwrap();
    assert_eq!(
        fs::read_to_string(target).unwrap().trim_end(),
        before.trim_end()
    );
    assert!(!m.configured(Source::Dsh));
}
#[test]
fn empty_dsh_profile_stays_valid_after_install_and_removal() {
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path());
    let target = m.dsh.join("profiles/desktop/cordis.patch.yml");
    fs::write(&target, "# My empty profile\n[]\n").unwrap();
    let helper = dir.path().join("helper.exe");
    fs::write(&helper, b"fixture").unwrap();
    m.configure(Source::Dsh, &helper).unwrap();
    let text = fs::read_to_string(&target).unwrap();
    assert!(text.starts_with("# My empty profile"));
    assert!(!text.contains("[]"));
    m.remove(Source::Dsh).unwrap();
    assert_eq!(
        fs::read_to_string(target).unwrap().trim(),
        "# My empty profile\n[]"
    );
}
#[test]
fn malformed_or_unowned_configuration_is_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path());
    let target = m.codex.join("hooks.json");
    fs::write(&target, "not-json").unwrap();
    let helper = dir.path().join("helper.exe");
    fs::write(&helper, b"fixture").unwrap();
    assert!(m.configure(Source::Codex, &helper).is_err());
    assert_eq!(fs::read_to_string(target).unwrap(), "not-json");
    let target = m.dsh.join("profiles/desktop/cordis.patch.yml");
    fs::write(&target, "# BEGIN PixelFerry agent status\n").unwrap();
    assert!(m.configure(Source::Dsh, &helper).is_err());
    assert!(fs::read_to_string(target).unwrap().starts_with("# BEGIN"));
}
#[test]
fn disabled_hooks_and_other_pixel_ferry_profiles_are_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path());
    fs::write(m.codex.join("config.toml"), "[features]\nhooks=false\n").unwrap();
    assert!(!m.enabled(Source::Codex));
    let helper = dir.path().join("helper.exe");
    fs::write(&helper, b"fixture").unwrap();
    m.configure(Source::Codex, &helper).unwrap();
    assert!(!m.enabled(Source::Codex));
    m.configure(Source::Dsh, &helper).unwrap();
    let other = Manager {
        root: dir.path().join("other"),
        codex: m.codex.clone(),
        dsh: m.dsh.clone(),
    };
    assert!(!other.configured(Source::Dsh));
    assert!(other.configure(Source::Dsh, &helper).is_err());
    other.remove(Source::Dsh).unwrap();
    assert!(m.configured(Source::Dsh));
}
#[test]
fn codex_hook_persists_only_state_and_handles_wait_resume_interrupt_stale_events() {
    let dir = tempfile::tempdir().unwrap();
    let connection = Connection {
        root: dir.path().into(),
        pipe: transport::pipe_name(dir.path()),
    };
    let send = |event: &str, turn: &str, tool: &str| {
        emit(&connection,&json!({"hook_event_name":event,"session_id":"root","turn_id":turn,"tool_use_id":"tool","tool_name":tool,"prompt":"PRIVATE PROMPT","tool_input":{"command":"PRIVATE COMMAND"}}),42,1000).unwrap()
    };
    let read = || {
        serde_json::from_slice::<Message>(
            &fs::read(dir.path().join("integrations/codex-state/42-1000.json")).unwrap(),
        )
        .unwrap()
        .sessions[0]
            .state
    };
    send("SessionStart", "", "");
    assert_eq!(read(), Activity::Unknown);
    send("UserPromptSubmit", "turn1", "");
    assert_eq!(read(), Activity::Running);
    send("PermissionRequest", "turn1", "Bash");
    assert_eq!(read(), Activity::Waiting);
    send("UserPromptSubmit", "turn1", "");
    assert_eq!(read(), Activity::Waiting);
    send("PostToolUse", "turn1", "Bash");
    assert_eq!(read(), Activity::Running);
    send("PreToolUse", "turn1", "functions.request_user_input");
    assert_eq!(read(), Activity::Waiting);
    send("PostToolUse", "turn1", "functions.request_user_input");
    assert_eq!(read(), Activity::Running);
    send("Interrupt", "turn1", "");
    assert_eq!(read(), Activity::Idle);
    send("PostToolUse", "turn1", "Bash");
    assert_eq!(read(), Activity::Idle);
    send("UserPromptSubmit", "turn2", "");
    send("Stop", "turn1", "");
    assert_eq!(read(), Activity::Running);
    send("Stop", "turn2", "");
    assert_eq!(read(), Activity::Idle);
    for entry in fs::read_dir(dir.path().join("integrations/codex-state"))
        .unwrap()
        .flatten()
    {
        let bytes = fs::read(entry.path()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("PRIVATE"));
    }
}
#[test]
fn codex_subagent_events_fold_under_the_parent_and_do_not_close_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let connection = Connection {
        root: dir.path().into(),
        pipe: transport::pipe_name(dir.path()),
    };
    let send = |value: Value| emit(&connection, &value, 42, 1000).unwrap();
    send(json!({"hook_event_name":"UserPromptSubmit","session_id":"root","turn_id":"r1"}));
    send(
        json!({"hook_event_name":"SubagentStart","session_id":"root","turn_id":"r1","agent_id":"child"}),
    );
    send(json!({"hook_event_name":"UserPromptSubmit","session_id":"child","turn_id":"c1"}));
    let load = || {
        serde_json::from_slice::<Message>(
            &fs::read(dir.path().join("integrations/codex-state/42-1000.json")).unwrap(),
        )
        .unwrap()
    };
    assert_eq!(
        load()
            .sessions
            .iter()
            .find(|s| s.id == "child")
            .unwrap()
            .parent
            .as_deref(),
        Some("root")
    );
    send(
        json!({"hook_event_name":"PreToolUse","session_id":"root","turn_id":"c1","tool_name":"Bash","tool_use_id":"child-tool"}),
    );
    send(
        json!({"hook_event_name":"SubagentStop","session_id":"root","turn_id":"r1","agent_id":"child"}),
    );
    send(json!({"hook_event_name":"Stop","session_id":"root","turn_id":"r1"}));
    assert_eq!(load().sessions.len(), 1);
    assert_eq!(load().sessions[0].state, Activity::Idle);
}
#[test]
fn removal_and_new_configuration_do_not_resurrect_previous_activity() {
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path());
    let helper = dir.path().join("helper.exe");
    fs::write(&helper, b"fixture").unwrap();
    m.configure(Source::Codex, &helper).unwrap();
    let connection = Connection {
        root: m.root.clone(),
        pipe: transport::pipe_name(&m.root),
    };
    emit(
        &connection,
        &json!({"hook_event_name":"UserPromptSubmit","session_id":"old","turn_id":"old-turn"}),
        42,
        1000,
    )
    .unwrap();
    m.remove(Source::Codex).unwrap();
    assert!(!m
        .root
        .join("integrations/codex-state/42-1000.json")
        .exists());
    m.configure(Source::Codex, &helper).unwrap();
    emit(
        &connection,
        &json!({"hook_event_name":"UserPromptSubmit","session_id":"new","turn_id":"new-turn"}),
        42,
        1000,
    )
    .unwrap();
    let message: Message = serde_json::from_slice(
        &fs::read(m.root.join("integrations/codex-state/42-1000.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(message.sessions.len(), 1);
    assert_eq!(message.sessions[0].id, "new");
}
