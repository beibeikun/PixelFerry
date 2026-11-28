use crate::ipc::{self, Preview, Request, Response};
use anyhow::{ensure, Context, Result};
use base64::Engine as _;
use pixelferry_core::*;
use pixelferry_render::{DataSnapshot, RenderRequest, Renderer};
use pixelferry_services::agent_status::{
    config::{Integration, Manager},
    Source,
};
use pixelferry_storage::{self as storage, Storage};
use std::{
    path::PathBuf,
    sync::mpsc::{self, SyncSender},
    time::Duration,
};

#[derive(Clone)]
pub(super) struct Backend {
    pub store: Storage,
    render: SyncSender<RenderJob>,
}

pub(super) struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl TryFrom<Preview> for Pixels {
    type Error = anyhow::Error;

    fn try_from(preview: Preview) -> Result<Self> {
        let rgba = base64::engine::general_purpose::STANDARD.decode(preview.rgba)?;
        let pixels = Self {
            width: preview.width,
            height: preview.height,
            rgba,
        };
        OutputFrame {
            width: pixels.width,
            height: pixels.height,
            bytes: &pixels.rgba,
            format: FrameFormat::Rgba8,
        }
        .validate()?;
        Ok(pixels)
    }
}

struct RenderJob {
    state: AppState,
    data: DataSnapshot,
    scene: Option<SceneId>,
    reply: SyncSender<Result<Pixels>>,
}

#[derive(Clone, Copy)]
pub(super) enum IntegrationAction {
    Inspect,
    Configure(Source),
    Remove(Source),
}

#[derive(Clone, Copy)]
pub(super) enum FileAction {
    ImportMedia,
    ImportScene,
    ExportScene(bool),
    Migrate,
}

pub(super) struct FileResult {
    pub doc: Option<AppState>,
    pub message: String,
}

impl Backend {
    pub fn new(store: Storage) -> Self {
        let (render, queue) = mpsc::sync_channel::<RenderJob>(1);
        let media = store.media();
        let tools = storage::default_tools();
        std::thread::spawn(move || {
            let mut editor = Renderer::new(&media, &tools);
            let mut thumbnails = Renderer::new(&media, &tools);
            while let Ok(job) = queue.recv() {
                let renderer = if job.scene.is_some() {
                    &mut thumbnails
                } else {
                    &mut editor
                };
                let _ = job.reply.send(render_scene(
                    &job.state,
                    &job.data,
                    job.scene.as_ref(),
                    renderer,
                ));
            }
        });
        Self { store, render }
    }

    pub fn request(&self, request: Request) -> Result<Response> {
        ipc::request(&self.store.root, request)
    }

    pub fn save(&self, doc: AppState) -> Result<()> {
        doc.validate()?;
        self.request(Request::SetState(doc))?;
        Ok(())
    }

    pub fn render(
        &self,
        state: AppState,
        data: DataSnapshot,
        scene: Option<SceneId>,
    ) -> Result<Pixels> {
        state.validate()?;
        let (reply, result) = mpsc::sync_channel(1);
        self.render
            .try_send(RenderJob {
                state,
                data,
                scene,
                reply,
            })
            .context("渲染队列暂不可用")?;
        result
            .recv_timeout(Duration::from_secs(15))
            .context("等待渲染超时")?
    }

    pub fn integrations(
        &self,
        action: IntegrationAction,
        data: DataSnapshot,
    ) -> Result<Vec<Integration>> {
        let manager = Manager::new(&self.store.root);
        match action {
            IntegrationAction::Inspect => {}
            IntegrationAction::Configure(source) => {
                let helper = std::env::current_exe()?.with_file_name("pixelferry-agent-bridge.exe");
                manager.configure(source, &helper)?;
            }
            IntegrationAction::Remove(source) => manager.remove(source)?,
        }
        Ok(manager.inspect(&data.agent_status))
    }

    pub fn file(
        &self,
        action: FileAction,
        mut doc: AppState,
        owner: Option<DialogOwner>,
    ) -> Result<Option<FileResult>> {
        let mut dialog = rfd::FileDialog::new();
        if let Some(owner) = &owner {
            dialog = dialog.set_parent(owner);
        }
        let result = match action {
            FileAction::ImportMedia => {
                let Some(path) = dialog
                    .add_filter(
                        "媒体",
                        &[
                            "png", "jpg", "jpeg", "webp", "bmp", "avif", "gif", "mp4", "mov",
                            "mkv", "webm", "avi",
                        ],
                    )
                    .pick_file()
                else {
                    return Ok(None);
                };
                ensure!(doc.assets.len() < MAX_ASSETS, "素材数量已达上限");
                let asset =
                    storage::media::import(&path, &self.store.media(), &storage::default_tools())?;
                let message = format!("已导入 {}", asset.name);
                doc.assets.push(asset);
                self.save(doc.clone())?;
                FileResult {
                    doc: Some(doc),
                    message,
                }
            }
            FileAction::ImportScene => {
                let Some(path) = dialog
                    .add_filter("场景包", &["pixelferry", "lg600", "zip"])
                    .pick_file()
                else {
                    return Ok(None);
                };
                let next = storage::packages::import(&self.store, &doc, &path)?;
                self.save(next.clone())?;
                FileResult {
                    doc: Some(next),
                    message: "已导入场景包".into(),
                }
            }
            FileAction::ExportScene(all) => {
                let Some(path) = dialog
                    .add_filter("PixelFerry 场景包", &["pixelferry"])
                    .set_file_name("scenes.pixelferry")
                    .save_file()
                else {
                    return Ok(None);
                };
                storage::packages::export(&self.store, &doc, &path, all)?;
                FileResult {
                    doc: None,
                    message: "已导出场景包".into(),
                }
            }
            FileAction::Migrate => {
                let Some(path) = dialog
                    .set_title("选择包含旧 state.json 的目录")
                    .pick_folder()
                else {
                    return Ok(None);
                };
                let (next, notices) = storage::migrate_legacy(&self.store, &doc, &path)?;
                self.save(next.clone())?;
                let mut message = format!("已迁移旧版数据 {}", notices.join(" · "));
                if let Err(error) = self.request(Request::ReloadServices) {
                    message.push_str(&format!(" · 刷新账户失败：{error}"));
                }
                FileResult {
                    doc: Some(next),
                    message,
                }
            }
        };
        Ok(Some(result))
    }

    pub fn theme_path(&self) -> PathBuf {
        self.store.root.join("ui-preferences.json")
    }
}

// Win32 window identity is an integer, so the file dialog worker can borrow its owner.
pub(super) struct DialogOwner(pub isize);

impl raw_window_handle::HasWindowHandle for DialogOwner {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let hwnd = std::num::NonZeroIsize::new(self.0)
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::Win32WindowHandle::new(hwnd);
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw.into()) })
    }
}
impl raw_window_handle::HasDisplayHandle for DialogOwner {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::windows())
    }
}

fn thumbnail_size(width: u32, height: u32) -> (u32, u32) {
    let scale = (320. / width.max(height) as f64).min(1.);
    (
        (width as f64 * scale).round().max(1.) as u32,
        (height as f64 * scale).round().max(1.) as u32,
    )
}

fn render_scene(
    state: &AppState,
    data: &DataSnapshot,
    scene_id: Option<&SceneId>,
    renderer: &mut Renderer,
) -> Result<Pixels> {
    let scene = match scene_id {
        Some(id) => state
            .scenes
            .iter()
            .find(|scene| &scene.id == id)
            .context("场景不存在")?,
        None => state.active_scene(),
    };
    let thumbnail = scene_id.is_some();
    let request = RenderRequest {
        scene,
        assets: &state.assets,
        data,
        prefs: &state.deepseek,
        size: if thumbnail {
            thumbnail_size(scene.width, scene.height)
        } else {
            (scene.width, scene.height)
        },
        fit: Fit::Contain,
        direction: 0,
        quality: 70,
        format: FrameFormat::Rgba8,
        now: pixelferry_services::now(),
    };
    let frame = if thumbnail {
        renderer.render_thumbnail(request)?
    } else {
        renderer.render(request)?
    };
    Ok(Pixels {
        width: frame.width,
        height: frame.height,
        rgba: frame.rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn thumbnail_dimensions_preserve_landscape_portrait_and_small_scenes() {
        assert_eq!(thumbnail_size(1920, 1080), (320, 180));
        assert_eq!(thumbnail_size(1080, 1920), (180, 320));
        assert_eq!(thumbnail_size(480, 480), (320, 320));
        assert_eq!(thumbnail_size(10, 20), (10, 20));
        assert_eq!(thumbnail_size(8192, 1), (320, 1));
    }

    #[test]
    fn renders_requested_scene_without_changing_document_or_bindings() {
        let mut state = AppState::default();
        state.scenes = vec![
            Scene::blank("red", 640, 320),
            Scene::blank("blue", 320, 640),
        ];
        state.scenes[0].background = "#ff0000".into();
        state.scenes[1].background = "#0000ff".into();
        state.active_scene_id = state.scenes[0].id.clone();
        let saved = state.clone();
        let mut renderer = Renderer::new(Path::new("."), Path::new("."));
        let data = DataSnapshot::default();
        for (index, color) in [(0, [255, 0, 0, 255]), (1, [0, 0, 255, 255])] {
            let frame =
                render_scene(&state, &data, Some(&state.scenes[index].id), &mut renderer).unwrap();
            assert_eq!(
                (frame.width, frame.height),
                if index == 0 { (320, 160) } else { (160, 320) }
            );
            assert!(frame.rgba.chunks_exact(4).all(|pixel| pixel == color));
        }
        assert!(render_scene(
            &state,
            &data,
            Some(&SceneId("missing".into())),
            &mut renderer
        )
        .is_err());
        assert_eq!(state, saved);
        let editor = render_scene(&state, &data, None, &mut renderer).unwrap();
        assert_eq!((editor.width, editor.height), (640, 320));
    }
}
