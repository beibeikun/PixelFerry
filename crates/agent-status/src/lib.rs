//! Local-only agent activity. No conversation text or model credentials are retained.
pub mod config;
pub mod hook;
pub mod transport;
pub mod windows;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub const FRESH_MS: i64 = 10_000;
pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Dsh,
    Codex,
}
impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::Dsh => "DeepSeekHarness",
            Self::Codex => "Codex",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Dsh => "dsh",
            Self::Codex => "codex",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Activity {
    Running,
    Waiting,
    Idle,
    Unknown,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Session {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub state: Activity,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Message {
    pub version: u8,
    pub source: Source,
    pub instance: String,
    pub pid: u32,
    pub started: u64,
    pub sequence: u64,
    pub timestamp: i64,
    pub sessions: Vec<Session>,
}
impl Message {
    pub fn validate(&self) -> bool {
        self.version == 1
            && self.pid > 0
            && self.started > 0
            && self.instance.len() <= 150
            && !self.instance.is_empty()
            && self.sessions.len() <= 512
            && self.sessions.iter().all(|s| {
                !s.id.is_empty()
                    && s.id.len() <= 150
                    && s.parent.as_ref().is_none_or(|p| p.len() <= 150)
            })
            && self
                .sessions
                .iter()
                .map(|s| &s.id)
                .collect::<BTreeSet<_>>()
                .len()
                == self.sessions.len()
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub source: Source,
    pub status: String,
    pub running: Option<u32>,
    pub waiting: Option<u32>,
    pub updated_at: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub providers: Vec<Provider>,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            providers: [Source::Dsh, Source::Codex]
                .into_iter()
                .map(|source| Provider {
                    source,
                    status: "unconfigured".into(),
                    running: None,
                    waiting: None,
                    updated_at: None,
                })
                .collect(),
        }
    }
}
impl Snapshot {
    pub fn text(&self, source: &str, counts: bool, current: i64) -> String {
        [Source::Dsh, Source::Codex]
            .into_iter()
            .filter(|s| source == "both" || source == s.key())
            .map(|s| {
                let p = self.providers.iter().find(|p| p.source == s);
                let status = p.map(|p| p.status.as_str()).unwrap_or("unconfigured");
                let stale = p.is_some_and(|p| {
                    p.updated_at.is_some_and(|t| current - t > FRESH_MS)
                        && ["running", "waiting", "idle", "unknown"].contains(&status)
                });
                let status = if stale { "disconnected" } else { status };
                let label = match status {
                    "running" => "工作中",
                    "waiting" => "等待操作",
                    "idle" => "空闲",
                    "notRunning" => "未启动",
                    "disconnected" => "连接中断",
                    "unknown" => "状态未知",
                    "disabled" => "接入已禁用",
                    _ => "等待接入",
                };
                if counts && !stale && p.is_some_and(|p| p.running.is_some() && p.waiting.is_some())
                {
                    let p = p.unwrap();
                    let (r, w) = (p.running.unwrap(), p.waiting.unwrap());
                    if r + w > 0 {
                        if w == 0 {
                            return format!("{}　工作中 {r}", s.name());
                        }
                        if r == 0 {
                            return format!("{}　等待操作 {w}", s.name());
                        }
                        return format!("{}　工作中 {r} · 等待操作 {w}", s.name());
                    }
                }
                if counts && !["idle", "notRunning"].contains(&status) {
                    format!("{}　{label} · --", s.name())
                } else {
                    format!("{}　{label}", s.name())
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
struct Instance {
    message: Message,
    received: i64,
}
#[derive(Default)]
pub struct Collector {
    instances: BTreeMap<(Source, String), Instance>,
}
impl Collector {
    pub fn apply(&mut self, message: Message, received: i64) -> bool {
        if !message.validate() || (received - message.timestamp).abs() > 60_000 {
            return false;
        }
        let key = (message.source, message.instance.clone());
        let same_owner = |old: &Instance| {
            old.message.source == message.source
                && old.message.pid == message.pid
                && old.message.started == message.started
                && old.message.instance != message.instance
        };
        if self
            .instances
            .values()
            .any(|old| same_owner(old) && old.message.timestamp > message.timestamp)
        {
            return false;
        }
        self.instances.retain(|_, old| !same_owner(old));
        if self
            .instances
            .get(&key)
            .is_some_and(|old| old.message.sequence >= message.sequence)
        {
            return false;
        }
        if self.instances.len() >= 64 && !self.instances.contains_key(&key) {
            self.instances
                .retain(|_, value| received - value.received <= FRESH_MS);
            if self.instances.len() >= 64 {
                return false;
            }
        }
        self.instances.insert(key, Instance { message, received });
        true
    }
    pub fn snapshot(
        &mut self,
        current: i64,
        configured: [bool; 2],
        present: [bool; 2],
        alive: impl Fn(u32, u64) -> bool,
    ) -> Snapshot {
        let providers = [Source::Dsh, Source::Codex]
            .into_iter()
            .enumerate()
            .map(|(index, source)| {
                let instances: Vec<_> = self
                    .instances
                    .values_mut()
                    .filter(|i| i.message.source == source)
                    .collect();
                let seen_before = !instances.is_empty();
                let mut updated_at = None;
                let mut sessions = BTreeMap::<String, Session>::new();
                let mut disconnected = false;
                let mut has_live = false;
                for instance in instances {
                    let live = alive(instance.message.pid, instance.message.started);
                    // Codex command hooks publish durable full snapshots. The bridge watches
                    // their owner process between events, including long silent model calls.
                    if source == Source::Codex && live {
                        instance.received = current;
                    }
                    if !live {
                        continue;
                    }
                    has_live = true;
                    updated_at = Some(updated_at.unwrap_or(0).max(instance.received));
                    if current - instance.received > FRESH_MS {
                        disconnected = true;
                        continue;
                    }
                    for s in &instance.message.sessions {
                        sessions.insert(
                            format!("{}:{}", instance.message.instance, s.id),
                            Session {
                                id: format!("{}:{}", instance.message.instance, s.id),
                                parent: s
                                    .parent
                                    .as_ref()
                                    .map(|p| format!("{}:{p}", instance.message.instance)),
                                state: s.state,
                            },
                        );
                    }
                }
                let healthy = updated_at.is_some() && !disconnected;
                let (mut r, mut w, mut unknown) = (0, 0, false);
                let mut roots = BTreeMap::<String, Activity>::new();
                for session in sessions.values() {
                    let mut id = &session.id;
                    let mut seen = BTreeSet::new();
                    while let Some(parent) = sessions.get(id).and_then(|s| s.parent.as_ref()) {
                        if !seen.insert(id) {
                            break;
                        }
                        id = parent;
                    }
                    let state = roots.entry(id.clone()).or_insert(Activity::Idle);
                    *state = match (*state, session.state) {
                        (Activity::Waiting, _) | (_, Activity::Waiting) => Activity::Waiting,
                        (Activity::Running, _) | (_, Activity::Running) => Activity::Running,
                        (Activity::Unknown, _) | (_, Activity::Unknown) => Activity::Unknown,
                        _ => Activity::Idle,
                    };
                }
                for state in roots.values() {
                    match state {
                        Activity::Running => r += 1,
                        Activity::Waiting => w += 1,
                        Activity::Unknown => unknown = true,
                        _ => {}
                    }
                }
                let status = if !configured[index] {
                    "unconfigured"
                } else if !present[index] && !has_live {
                    "notRunning"
                } else if disconnected || (seen_before && !healthy) {
                    "disconnected"
                } else if !healthy {
                    "awaiting"
                } else if unknown {
                    "unknown"
                } else if w > 0 {
                    "waiting"
                } else if r > 0 {
                    "running"
                } else {
                    "idle"
                };
                let known = healthy && !unknown && configured[index];
                Provider {
                    source,
                    status: status.into(),
                    running: known.then_some(r),
                    waiting: known.then_some(w),
                    updated_at: if configured[index] { updated_at } else { None },
                }
            })
            .collect();
        Snapshot { providers }
    }
}

pub struct Service {
    root: PathBuf,
    collector: Collector,
    server: Option<transport::Server>,
    last_scan: i64,
    present: [bool; 2],
    pub error: Option<String>,
    enabled_before: Option<[bool; 2]>,
}
impl Service {
    pub fn new(root: &Path) -> Self {
        let (server, error) = match transport::Server::new(&transport::pipe_name(root)) {
            Ok(server) => (Some(server), None),
            Err(e) => (None, Some(e.to_string())),
        };
        Self {
            root: root.into(),
            collector: Collector::default(),
            server,
            last_scan: 0,
            present: [false; 2],
            error,
            enabled_before: None,
        }
    }
    pub fn tick(&mut self) -> Snapshot {
        let current = now();
        let manager = config::Manager::new(&self.root);
        let configured = [
            manager.configured(Source::Dsh),
            manager.configured(Source::Codex),
        ];
        let enabled = [
            configured[0] && manager.enabled(Source::Dsh),
            configured[1] && manager.enabled(Source::Codex),
        ];
        for (index, source) in [Source::Dsh, Source::Codex].into_iter().enumerate() {
            if !enabled[index] {
                self.collector.instances.retain(|(s, _), _| *s != source);
                if source == Source::Codex && self.enabled_before.is_none_or(|old| old[index]) {
                    manager.clear_codex_cache();
                }
            }
        }
        self.enabled_before = Some(enabled);
        if let Some(server) = &mut self.server {
            for message in server.poll() {
                if enabled[if message.source == Source::Dsh { 0 } else { 1 }] {
                    self.collector.apply(message, current);
                }
            }
        }
        if current - self.last_scan >= 2000 {
            self.last_scan = current;
            self.present = windows::applications_running();
            if let Some(entries) = std::fs::read_dir(self.root.join("integrations/codex-state"))
                .ok()
                .filter(|_| enabled[1])
            {
                for entry in entries
                    .flatten()
                    .filter(|entry| {
                        entry
                            .path()
                            .extension()
                            .is_some_and(|extension| extension == "json")
                    })
                    .take(64)
                {
                    if let Ok(bytes) = std::fs::read(entry.path()) {
                        if bytes.len() <= 262144 {
                            if let Ok(message) = serde_json::from_slice::<Message>(&bytes) {
                                if windows::alive(message.pid, message.started) {
                                    let mut message = message;
                                    message.timestamp = current;
                                    self.collector.apply(message, current);
                                } else {
                                    let _ = std::fs::remove_file(entry.path());
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut snapshot =
            self.collector
                .snapshot(current, configured, self.present, windows::alive);
        if self.server.is_none() {
            for p in &mut snapshot.providers {
                if configured[if p.source == Source::Dsh { 0 } else { 1 }] {
                    p.status = "disconnected".into();
                    p.running = None;
                    p.waiting = None;
                }
            }
        }
        for provider in &mut snapshot.providers {
            if manager.configured(provider.source) && !manager.enabled(provider.source) {
                provider.status = "disabled".into();
                provider.running = None;
                provider.waiting = None;
            }
        }
        snapshot
    }
}
