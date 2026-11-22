use crate::{now, transport, windows, Activity, Message, Session, Source};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Connection {
    pub root: PathBuf,
    pub pipe: String,
}
#[derive(Default, Serialize, Deserialize)]
struct Turn {
    id: String,
    state: Option<Activity>,
    pending: BTreeMap<String, String>,
    #[serde(default)]
    closed: bool,
}
#[derive(Default, Serialize, Deserialize)]
struct Cache {
    sequence: u64,
    turns: BTreeMap<String, Turn>,
    #[serde(default)]
    parents: BTreeMap<String, String>,
}
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    fs::write(&temp, bytes)?;
    if let Err(e) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(e.into());
    }
    Ok(())
}
pub fn run(config: &Path) -> Result<()> {
    let connection: Connection = serde_json::from_slice(&fs::read(config)?)?;
    let mut bytes = vec![];
    std::io::stdin().take(1024 * 1024).read_to_end(&mut bytes)?;
    let input: Value = serde_json::from_slice(&bytes)?;
    let (pid, started) =
        windows::owner().ok_or_else(|| anyhow::anyhow!("未找到 Codex 宿主进程"))?;
    emit(&connection, &input, pid, started)
}
pub fn emit(connection: &Connection, input: &Value, pid: u32, started: u64) -> Result<()> {
    let event = input["hook_event_name"].as_str().unwrap_or_default();
    if ["PreCompact", "PostCompact"].contains(&event) {
        return Ok(());
    }
    ensure!(
        [
            "SessionStart",
            "SessionEnd",
            "UserPromptSubmit",
            "Stop",
            "Interrupt",
            "PermissionRequest",
            "PreToolUse",
            "PostToolUse",
            "SubagentStart",
            "SubagentStop"
        ]
        .contains(&event),
        "未知 Hook"
    );
    let session = input["session_id"].as_str().unwrap_or_default();
    ensure!(!session.is_empty() && session.len() <= 150, "会话标识无效");
    let dir = connection.root.join("integrations/codex-state");
    fs::create_dir_all(&dir)?;
    let instance = format!("{pid}-{started}");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(format!("{instance}.lock")))?;
    let deadline = Instant::now() + Duration::from_millis(150);
    while lock.try_lock().is_err() {
        ensure!(Instant::now() < deadline, "状态锁繁忙");
        std::thread::sleep(Duration::from_millis(5));
    }
    let private = dir.join(format!("{instance}.state"));
    let mut cache: Cache = fs::read(&private)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    update(&mut cache, input);
    cache.sequence += 1;
    if cache.turns.len() > 512 {
        cache
            .turns
            .retain(|_, turn| turn.state != Some(Activity::Idle));
    }
    ensure!(cache.turns.len() <= 512, "活动会话过多");
    let message = Message {
        version: 1,
        source: Source::Codex,
        instance,
        pid,
        started,
        sequence: cache.sequence,
        timestamp: now(),
        sessions: cache
            .turns
            .iter()
            .map(|(id, turn)| Session {
                id: id.clone(),
                parent: cache.parents.get(id).cloned(),
                state: if turn.pending.is_empty() {
                    turn.state.unwrap_or(Activity::Unknown)
                } else {
                    Activity::Waiting
                },
            })
            .collect(),
    };
    atomic_write(&private, &serde_json::to_vec(&cache)?)?;
    atomic_write(
        &dir.join(format!("{}-{}.json", pid, started)),
        &serde_json::to_vec(&message)?,
    )?;
    drop(lock);
    let _ = transport::send(&connection.pipe, &message);
    Ok(())
}
fn update(cache: &mut Cache, input: &Value) {
    let session = input["session_id"].as_str().unwrap_or_default().to_string();
    let event = input["hook_event_name"].as_str().unwrap_or_default();
    let id = input["turn_id"].as_str().unwrap_or_default();
    if event == "SubagentStart" || event == "SubagentStop" {
        if let Some(child) = input["agent_id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 150)
        {
            if event == "SubagentStart" {
                cache.parents.insert(child.into(), session);
            } else {
                cache.turns.remove(child);
                cache.parents.remove(child);
            }
        }
        return;
    }
    let turn = cache.turns.entry(session.clone()).or_default();
    if event == "SessionEnd" {
        cache.turns.remove(&session);
        return;
    }
    if event == "SessionStart" {
        return;
    }
    if ["PreToolUse", "PermissionRequest"].contains(&event)
        && !id.is_empty()
        && !turn.id.is_empty()
        && turn.id != id
        && !turn.closed
    {
        return;
    }
    // A terminal event for an older turn must never stop a newer turn.
    if ["Stop", "Interrupt", "PostToolUse"].contains(&event)
        && !id.is_empty()
        && !turn.id.is_empty()
        && turn.id != id
    {
        return;
    }
    if !id.is_empty() && turn.id == id && turn.closed {
        return;
    }
    if event == "UserPromptSubmit" && turn.id == id && turn.state.is_some() {
        return;
    }
    if !id.is_empty() && turn.id != id {
        turn.id = id.into();
        turn.pending.clear();
        turn.closed = false;
    }
    let tool_id = input["tool_use_id"]
        .as_str()
        .unwrap_or("approval")
        .to_string();
    match event {
        "Stop" | "Interrupt" => {
            turn.state = Some(Activity::Idle);
            turn.pending.clear();
            turn.closed = true;
        }
        "UserPromptSubmit" => {
            turn.state = Some(Activity::Running);
        }
        "PermissionRequest" => {
            turn.state = Some(Activity::Running);
            turn.pending.insert(tool_id, "approval".into());
        }
        "PreToolUse" => {
            turn.state = Some(Activity::Running);
            // A subsequent tool proves a previously denied/auto-approved request
            // no longer blocks execution, even when it had no PostToolUse.
            turn.pending.retain(|_, kind| kind != "approval");
            let name = input["tool_name"].as_str().unwrap_or_default();
            if (name.ends_with("request_user_input") || name.ends_with("ask_user_question"))
                && !name.ends_with("_async")
            {
                turn.pending.insert(tool_id, "input".into());
            }
        }
        "PostToolUse" => {
            turn.pending.remove(&tool_id);
            turn.pending.remove("approval");
            turn.state = Some(Activity::Running);
        }
        _ => {}
    }
}
