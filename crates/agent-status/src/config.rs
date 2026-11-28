use crate::{
    hook::{atomic_write, Connection},
    transport, Snapshot, Source,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};
const BEGIN: &str = "# BEGIN PixelFerry agent status";
const END: &str = "# END PixelFerry agent status";
pub const HOOKS: [&str; 10] = [
    "SessionStart",
    "SessionEnd",
    "UserPromptSubmit",
    "Stop",
    "Interrupt",
    "PermissionRequest",
    "PreToolUse",
    "PostToolUse",
    "SubagentStop",
    "SubagentStart",
];
pub struct Manager {
    pub root: PathBuf,
    pub codex: PathBuf,
    pub dsh: PathBuf,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Integration {
    pub source: Source,
    pub detected: bool,
    pub configured: bool,
    pub status: String,
    pub updated_at: Option<i64>,
    pub message: String,
    pub config_path: String,
}
impl Manager {
    pub fn new(root: &Path) -> Self {
        let home = PathBuf::from(
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .unwrap_or_default(),
        );
        Self {
            root: root.into(),
            codex: std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".codex")),
            dsh: std::env::var_os("DSH_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".dsh")),
        }
    }
    pub fn directory(&self) -> PathBuf {
        self.root.join("integrations")
    }
    pub fn connection(&self) -> PathBuf {
        self.directory().join("connection.json")
    }
    fn plugin_dir(&self) -> PathBuf {
        self.dsh
            .join("profiles/desktop/node_modules/@pixelferry/agent-status")
    }
    fn target(&self, source: Source) -> PathBuf {
        match source {
            Source::Codex => self.codex.join("hooks.json"),
            Source::Dsh => self.dsh.join("profiles/desktop/cordis.patch.yml"),
        }
    }
    fn command(&self) -> String {
        format!(
            "\"{}\" hook \"{}\"",
            self.directory()
                .join("bin/pixelferry-agent-bridge.exe")
                .display(),
            self.connection().display()
        )
    }
    fn owned(&self, hook: &Value) -> bool {
        ["command", "commandWindows"]
            .iter()
            .any(|k| hook[*k].as_str() == Some(self.command().as_str()))
    }
    pub fn configured(&self, source: Source) -> bool {
        let Ok(text) = fs::read_to_string(self.target(source)) else {
            return false;
        };
        match source {
            Source::Dsh => {
                text.contains(BEGIN)
                    && text.contains(END)
                    && self.plugin_dir().join("bridge.mjs").is_file()
                    && self.owns_dsh()
            }
            Source::Codex => serde_json::from_str::<Value>(&text).ok().is_some_and(|v| {
                HOOKS.iter().all(|event| {
                    v["hooks"][*event].as_array().is_some_and(|groups| {
                        groups.iter().any(|g| {
                            g["hooks"]
                                .as_array()
                                .is_some_and(|hs| hs.iter().any(|h| self.owned(h)))
                        })
                    })
                })
            }),
        }
    }
    fn owns_dsh(&self) -> bool {
        fs::read(self.plugin_dir().join("connection.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Connection>(&bytes).ok())
            .is_some_and(|connection| connection.root == self.root)
    }
    pub fn enabled(&self, source: Source) -> bool {
        if source != Source::Codex {
            return true;
        }
        fs::read_to_string(self.codex.join("config.toml"))
            .ok()
            .and_then(|text| toml::from_str::<toml::Value>(&text).ok())
            .is_none_or(|value| {
                let features = value.get("features");
                features
                    .and_then(|f| f.get("hooks"))
                    .and_then(toml::Value::as_bool)
                    .or_else(|| {
                        features
                            .and_then(|f| f.get("codex_hooks"))
                            .and_then(toml::Value::as_bool)
                    })
                    != Some(false)
            })
    }
    pub fn inspect(&self, snapshot: &Snapshot) -> Vec<Integration> {
        [Source::Dsh,Source::Codex].into_iter().map(|source|{
            let configured=self.configured(source);let target=self.target(source);let p=snapshot.providers.iter().find(|p|p.source==source);
            let status=if configured&&!self.enabled(source){"disabled".into()}else if configured{p.map(|p|p.status.clone()).unwrap_or("awaiting".into())}else{"unconfigured".into()};
            let message=if !configured{"尚未接入；配置后开始采集新的活动"}else if status=="disabled"{"Codex 配置已禁用 Hooks，请在 Codex 中启用后重启；PixelFerry 不会覆盖此设置"}else if source==Source::Codex && ["awaiting","unconfigured","notRunning"].contains(&status.as_str()){"请在 Codex 的 Hooks 中审阅并信任 PixelFerry 条目，重启 Codex 后开始新回合；未收到事件前数量保持未知"}else if source==Source::Dsh && ["awaiting","unconfigured","notRunning"].contains(&status.as_str()){"请重启 DeepSeekHarness 以加载状态插件"}else if status=="disconnected"{"状态桥接连接中断，请检查应用及插件是否启用"}else{"本机状态桥接；工具调用和子代理不会重复计为独立任务"};
            Integration{source,detected:match source{Source::Codex=>self.codex.is_dir(),Source::Dsh=>self.dsh.join("profiles/desktop").is_dir()},configured,status,updated_at:p.and_then(|p|p.updated_at),message:message.into(),config_path:target.display().to_string()}
        }).collect()
    }
    pub fn configure(&self, source: Source, helper: &Path) -> Result<()> {
        let was_configured = self.configured(source);
        ensure!(
            helper.is_file(),
            "缺少随包提供的状态桥接程序，请使用完整安装包或便携版"
        );
        if source == Source::Dsh {
            ensure!(
                self.dsh.join("profiles/desktop").is_dir(),
                "未检测到 DeepSeekHarness 桌面配置，请先启动一次 DeepSeekHarness"
            );
            if self.plugin_dir().join("connection.json").exists() {
                ensure!(
                    self.owns_dsh(),
                    "DeepSeekHarness 已连接另一份 PixelFerry 数据目录，请先从原接入页移除"
                );
            }
        }
        let bin = self.directory().join("bin");
        fs::create_dir_all(&bin)?;
        let destination = bin.join("pixelferry-agent-bridge.exe");
        if helper != destination {
            let bytes = fs::read(helper)?;
            if fs::read(&destination).ok().as_ref() != Some(&bytes) {
                atomic_write(&destination, &bytes)?;
            }
        }
        if let Some(parent) = helper.parent() {
            for name in ["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"] {
                let source = parent.join(name);
                if source.exists() {
                    fs::copy(&source, bin.join(name))?;
                }
            }
        }
        atomic_write(
            &self.connection(),
            &serde_json::to_vec_pretty(&Connection {
                root: self.root.clone(),
                pipe: transport::pipe_name(&self.root),
            })?,
        )?;
        let target = self.target(source);
        fs::create_dir_all(target.parent().unwrap())?;
        let before = match fs::read_to_string(&target) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if source == Source::Codex {
                    "{}".into()
                } else {
                    String::new()
                }
            }
            Err(e) => return Err(e.into()),
        };
        let after = match source {
            Source::Codex => {
                let mut document: Value = serde_json::from_str(&before)
                    .context("Codex hooks.json 不是有效 JSON，已保留原文件")?;
                ensure!(document.is_object(), "Codex hooks.json 必须是对象");
                let hooks = document
                    .as_object_mut()
                    .unwrap()
                    .entry("hooks")
                    .or_insert(json!({}));
                ensure!(hooks.is_object(), "Codex hooks 配置无效");
                for event in HOOKS {
                    let groups = hooks
                        .as_object_mut()
                        .unwrap()
                        .entry(event)
                        .or_insert(json!([]));
                    ensure!(groups.is_array(), "Codex {event} 配置无效");
                    clean_groups(groups, self);
                    groups.as_array_mut().unwrap().push(json!({"hooks":[{"type":"command","command":self.command(),"commandWindows":self.command(),"timeout":1}]}));
                }
                serde_json::to_string_pretty(&document)? + "\n"
            }
            Source::Dsh => {
                let plugin = self.plugin_dir();
                fs::create_dir_all(&plugin)?;
                let manifest = plugin.join("package.json");
                if let Ok(existing) = fs::read_to_string(&manifest) {
                    let value: Value = serde_json::from_str(&existing)?;
                    ensure!(
                        value["pixelferryManaged"] == true,
                        "DSH 插件路径已被其他内容占用"
                    );
                }
                atomic_write(
                    &manifest,
                    &serde_json::to_vec_pretty(
                        &json!({"name":"@pixelferry/agent-status","version":"1.0.0","type":"module","main":"./bridge.mjs","pixelferryManaged":true}),
                    )?,
                )?;
                atomic_write(
                    &plugin.join("bridge.mjs"),
                    include_bytes!("../../../resources/integrations/dsh-status.mjs"),
                )?;
                atomic_write(
                    &plugin.join("connection.json"),
                    &serde_json::to_vec(&Connection {
                        root: self.root.clone(),
                        pipe: transport::pipe_name(&self.root),
                    })?,
                )?;
                let clean = strip_block(&before)?;
                let clean = empty_patch_comments(&clean).unwrap_or(clean);
                format!("{}\n{BEGIN}\n- insert:\n    - id: pixelferry-agent-status\n      name: '@pixelferry/agent-status'\n{END}\n",clean.trim_end())
            }
        };
        backup(&target, &before)?;
        atomic_write(&target, after.as_bytes())?;
        if source == Source::Codex && !was_configured {
            self.clear_codex_cache();
        }
        Ok(())
    }
    pub fn remove(&self, source: Source) -> Result<()> {
        if source == Source::Dsh && !self.owns_dsh() {
            return Ok(());
        }
        let target = self.target(source);
        let before = match fs::read_to_string(&target) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let after = match source {
            Source::Codex => {
                let mut document: Value = serde_json::from_str(&before)?;
                if let Some(hooks) = document["hooks"].as_object_mut() {
                    for groups in hooks.values_mut() {
                        clean_groups(groups, self);
                    }
                }
                serde_json::to_string_pretty(&document)? + "\n"
            }
            Source::Dsh => {
                let clean = strip_block(&before)?;
                if let Some(comments) = empty_patch_comments(&clean) {
                    format!("{}\n[]\n", comments.trim_end())
                } else {
                    clean
                }
            }
        };
        if after != before {
            backup(&target, &before)?;
            atomic_write(&target, after.as_bytes())?;
        }
        if source == Source::Codex {
            self.clear_codex_cache();
        }
        if source == Source::Dsh {
            let plugin = self.plugin_dir();
            let owned = fs::read(plugin.join("package.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .is_some_and(|v| v["pixelferryManaged"] == true);
            if owned {
                for file in ["bridge.mjs", "connection.json", "package.json"] {
                    let _ = fs::remove_file(plugin.join(file));
                }
                let _ = fs::remove_dir(plugin);
            }
        }
        Ok(())
    }
    pub fn clear_codex_cache(&self) {
        if let Ok(entries) = fs::read_dir(self.directory().join("codex-state")) {
            for entry in entries.flatten().take(2048) {
                if entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "json" || ext == "state")
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
}
fn clean_groups(groups: &mut Value, manager: &Manager) {
    if let Some(groups) = groups.as_array_mut() {
        for group in groups.iter_mut() {
            if let Some(hooks) = group["hooks"].as_array_mut() {
                hooks.retain(|h| !manager.owned(h));
            }
        }
        groups.retain(|g| g["hooks"].as_array().is_none_or(|hs| !hs.is_empty()));
    }
}
fn empty_patch_comments(text: &str) -> Option<String> {
    let code: Vec<_> = text
        .lines()
        .map(|line| line.split('#').next().unwrap_or_default().trim())
        .filter(|line| !line.is_empty())
        .collect();
    if !code.is_empty() && code != ["[]"] {
        return None;
    }
    Some(
        text.lines()
            .filter(|line| line.split('#').next().unwrap_or_default().trim() != "[]")
            .collect::<Vec<_>>()
            .join("\n"),
    )
}
fn backup(path: &Path, before: &str) -> Result<()> {
    if path.exists() {
        fs::write(
            path.with_extension(format!(
                "pixelferry-backup-{}-{}",
                crate::now(),
                uuid::Uuid::new_v4()
            )),
            before,
        )?;
    }
    Ok(())
}
fn strip_block(text: &str) -> Result<String> {
    let (begin, end) = (text.find(BEGIN), text.find(END));
    match (begin, end) {
        (None, None) => Ok(text.into()),
        (Some(b), Some(e)) if e > b => {
            ensure!(
                !text[b + BEGIN.len()..].contains(BEGIN),
                "存在重复状态插件标记，请检查配置备份"
            );
            let mut result = text[..b].to_string();
            result.push_str(text[e + END.len()..].trim_start_matches(['\r', '\n']));
            Ok(result)
        }
        _ => anyhow::bail!("状态插件标记不完整，已保留原配置"),
    }
}
