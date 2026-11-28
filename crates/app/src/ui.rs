mod backend;
mod canvas;
mod controls;
mod devices;
mod inspector;
mod rich;
mod settings;
mod tray;
mod workspace;

use crate::{
    ipc::{Request, Response},
    runtime,
};
use anyhow::Result;
use backend::{Backend, DialogOwner, FileAction, FileResult, IntegrationAction};
use gpui_kit::{
    base::StyledExt as _,
    component::{Theme, ThemeMode},
    prelude::*,
    *,
};
use pixelferry_core::{
    layer_bounds, new_id, snap, union_bounds, AppState, DeviceDescriptor, DeviceId, Fit,
    FrameFormat, History, Layer, LayerKind, OutputBinding, RichRun, RichStyle, RichText, Scene,
    SceneId, ScreenDescriptor, ScreenId, SensorSample, MAX_SCENES,
};
use pixelferry_services::agent_status::config::Integration;
use pixelferry_storage::Storage;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) use tray::activate_existing;

const TITLE: &str = "PixelFerry · 像素渡轮";
const SAVE_DELAY: Duration = Duration::from_millis(350);

pub fn run(store: Storage, simulate: bool) -> Result<()> {
    let Some(_instance) = crate::instance::acquire(&store.root)? else {
        return Ok(());
    };
    let doc = store.load()?;
    if !store.root.join("state.json").exists() {
        store.save(&doc)?;
    }
    runtime::ensure_runtime(&store, simulate)?;
    let backend = Backend::new(store);
    let preferences = std::fs::read(backend.theme_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Preferences>(&bytes).ok())
        .unwrap_or_default();
    let minimized = std::env::args().any(|arg| arg == "--minimized");
    let boot_error = Rc::new(RefCell::new(None));
    let run_error = boot_error.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::component::set_locale("zh-CN");
            cx.bind_keys([
                KeyBinding::new("tab", FocusNext, None),
                KeyBinding::new("shift-tab", FocusPrevious, None),
            ]);
            apply_theme(preferences.light, cx);
            let bounds = Bounds::centered(None, size(px(1360.), px(860.)), cx);
            let window_options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some(TITLE.into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1020.), px(640.))),
                show: !minimized,
                focus: !minimized,
                app_id: Some("pixelferry".into()),
                ..Default::default()
            };
            let result = gpui_kit::open_window(window_options, cx, |window, cx| {
                tray::apply_titlebar(window, preferences.light);
                let tray = tray::Tray::new(window, &backend.store.root);
                let tray = match tray {
                    Ok(tray) => Some(tray),
                    Err(error) => {
                        *run_error.borrow_mut() = Some(error);
                        None
                    }
                };
                cx.new(|cx| Studio::new(doc, backend, simulate, preferences, tray, window, cx))
            });
            if let Err(error) = result {
                *run_error.borrow_mut() = Some(error);
            }
            if run_error.borrow().is_some() {
                cx.quit();
            }
        });
    boot_error.take().map_or(Ok(()), Err)
}

actions!(pixelferry, [FocusNext, FocusPrevious]);

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    light: bool,
}

fn apply_theme(light: bool, cx: &mut App) {
    Theme::change(
        if light {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        },
        None,
        cx,
    );
    let palette = controls::Palette::new(light);
    let contrast = rgb(if light { 0xf4fffa } else { 0x12261d }).into();
    Theme::update(cx, |theme| {
        theme.font_family = "Microsoft YaHei UI".into();
        theme.radius = px(6.);
        let accent = Hsla::from(palette.accent);
        let hover = rgb(if light { 0x185540 } else { 0xa6eccd }).into();
        let active = rgb(if light { 0x104633 } else { 0x72cea9 }).into();
        theme.colors.primary = accent;
        theme.colors.primary_foreground = contrast;
        theme.colors.primary_hover = hover;
        theme.colors.primary_active = active;
        theme.colors.button_primary = accent;
        theme.colors.button_primary_foreground = contrast;
        theme.colors.button_primary_hover = hover;
        theme.colors.button_primary_active = active;
        theme.colors.ring = accent;
        theme.colors.selection = accent.alpha(0.25);
    });
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Route {
    #[default]
    Studio,
    Devices,
    Assets,
    Settings,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SettingsTab {
    #[default]
    Application,
    Account,
    Calendar,
    Integrations,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum LibraryTab {
    #[default]
    Scenes,
    Components,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum InspectorTab {
    #[default]
    Properties,
    Layers,
}

type Target = (DeviceId, ScreenId);
type Picture = Arc<RenderImage>;

struct Thumbnail {
    scene: Scene,
    preferences: pixelferry_core::DeepSeekPreferences,
    at: Instant,
    image: Picture,
}

#[derive(Default)]
struct SaveQueue {
    revision: u64,
    saved: u64,
    in_flight: bool,
    due: Option<Instant>,
}

impl SaveQueue {
    fn changed(&mut self) {
        self.revision += 1;
        self.due = Some(Instant::now() + SAVE_DELAY);
    }

    fn dirty(&self) -> bool {
        self.revision != self.saved
    }

    fn flush(&mut self) {
        if self.dirty() {
            self.due = Some(Instant::now());
        }
    }

    fn start(&mut self, now: Instant) -> Option<u64> {
        if self.in_flight || !self.dirty() || self.due.is_none_or(|due| due > now) {
            return None;
        }
        self.in_flight = true;
        self.due = None;
        Some(self.revision)
    }

    fn finish(&mut self, revision: u64, success: bool) {
        self.in_flight = false;
        if success {
            self.saved = revision;
            if !self.dirty() {
                self.due = None;
            }
        }
    }
}

enum Operation {
    File(FileAction, Option<DialogOwner>),
    Runtime(Request),
    Integrations(IntegrationAction),
    Theme(Preferences),
}

enum OperationResult {
    File(Option<Box<FileResult>>),
    Integrations(Vec<Integration>),
    Theme(Preferences),
    Message(&'static str),
    Quit,
}

struct Studio {
    backend: Backend,
    doc: AppState,
    history: History,
    selected: BTreeSet<String>,
    snapshot: Response,
    simulate: bool,
    preferences: Preferences,
    route: Route,
    library_tab: LibraryTab,
    inspector_tab: InspectorTab,
    settings_tab: SettingsTab,
    target: Option<Target>,
    output_mode: bool,
    zoom: f32,
    error: Option<String>,
    notice: String,
    integrations: Vec<Integration>,
    fields: controls::Fields,
    rich: Option<rich::Draft>,
    focus: FocusHandle,
    canvas_focus: FocusHandle,
    drag: Option<canvas::Drag>,
    canvas_layout: Rc<RefCell<Option<canvas::CanvasLayout>>>,
    calendar: Option<settings::Calendar>,
    thumbnail_scroll: ScrollHandle,
    thumbnails: BTreeMap<SceneId, Thumbnail>,
    preview: Option<(SceneId, Picture)>,
    preview_revision: Option<u64>,
    output: Option<(Target, Picture)>,
    draft_preview: Option<Picture>,
    editor_due: Instant,
    thumbnail_due: Instant,
    render_busy: bool,
    snapshot_due: Instant,
    snapshot_busy: bool,
    integrations_due: Instant,
    integrations_busy: bool,
    save: SaveQueue,
    operation: Option<Operation>,
    operation_busy: bool,
    quit_when_idle: bool,
    tray: Option<tray::Tray>,
}

impl Studio {
    fn new(
        doc: AppState,
        backend: Backend,
        simulate: bool,
        preferences: Preferences,
        tray: Option<tray::Tray>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let now = Instant::now();
        let focus = cx.focus_handle();
        let canvas_focus = cx.focus_handle();
        focus.focus(window, cx);
        let target = doc
            .bindings
            .first()
            .map(|b| (b.device_id.clone(), b.screen_id.clone()));
        cx.spawn_in(window, async move |view, cx| loop {
            if view
                .update_in(cx, |this, window, cx| this.tick(window, cx))
                .is_err()
            {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(35))
                .await;
        })
        .detach();
        Self {
            backend,
            doc,
            history: History::default(),
            selected: BTreeSet::new(),
            snapshot: Response::default(),
            simulate,
            preferences,
            route: Route::Studio,
            library_tab: LibraryTab::Scenes,
            inspector_tab: InspectorTab::Properties,
            settings_tab: SettingsTab::Application,
            target,
            output_mode: false,
            zoom: 1.,
            error: None,
            notice: String::new(),
            integrations: vec![],
            fields: controls::Fields::default(),
            rich: None,
            focus,
            canvas_focus,
            drag: None,
            canvas_layout: Rc::default(),
            calendar: None,
            thumbnail_scroll: ScrollHandle::new(),
            thumbnails: BTreeMap::new(),
            preview: None,
            preview_revision: None,
            output: None,
            draft_preview: None,
            editor_due: now,
            thumbnail_due: now,
            render_busy: false,
            snapshot_due: now,
            snapshot_busy: false,
            integrations_due: now,
            integrations_busy: false,
            save: SaveQueue::default(),
            operation: None,
            operation_busy: false,
            quit_when_idle: false,
            tray,
        }
    }

    fn busy(&self) -> bool {
        self.operation_busy || self.operation.is_some() || self.quit_when_idle
    }

    fn edit(
        &mut self,
        history: bool,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut AppState),
    ) -> bool {
        if self.busy() {
            return false;
        }
        let mut next = self.doc.clone();
        edit(&mut next);
        if let Err(error) = next.validate() {
            self.error = Some(error.to_string());
            cx.notify();
            return false;
        }
        if next == self.doc {
            return true;
        }
        if history {
            self.history.record(&self.doc);
        }
        self.doc = next;
        self.changed(cx);
        true
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.save.changed();
        self.editor_due = Instant::now();
        cx.notify();
    }

    fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let settings = self.doc.settings.clone();
        let account = self.doc.deepseek.clone();
        let migration = self.doc.migrated_from.clone();
        let changed = if redo {
            self.history.redo(&mut self.doc)
        } else {
            self.history.undo(&mut self.doc)
        };
        if changed {
            self.doc.settings = settings;
            self.doc.deepseek = account;
            self.doc.migrated_from = migration;
            self.selected.clear();
            self.drag = None;
            self.changed(cx);
        }
    }

    fn activate_scene(&mut self, id: SceneId, cx: &mut Context<Self>) {
        if self.doc.active_scene_id != id && self.edit(true, cx, |doc| doc.active_scene_id = id) {
            self.selected.clear();
            self.drag = None;
        }
    }

    fn add_layer(&mut self, mut layer: Layer, window: &mut Window, cx: &mut Context<Self>) {
        let scene = self.doc.active_scene();
        layer.width = layer.width.min((scene.width as f32).max(4.));
        layer.height = layer.height.min((scene.height as f32).max(4.));
        layer.x = ((scene.width as f32 - layer.width) / 2.).round();
        layer.y = ((scene.height as f32 - layer.height) / 2.).round();
        let id = layer.id.clone();
        if self.edit(true, cx, |doc| doc.active_scene_mut().layers.push(layer)) {
            self.selected = BTreeSet::from([id]);
            self.inspector_tab = InspectorTab::Properties;
            self.route = Route::Studio;
            self.output_mode = false;
            self.canvas_focus.focus(window, cx);
        }
    }

    fn delete_layers(&mut self, cx: &mut Context<Self>) {
        let ids = self.selected.clone();
        if self.edit(true, cx, |doc| {
            doc.active_scene_mut()
                .layers
                .retain(|layer| layer.locked || !ids.contains(&layer.id))
        }) {
            self.selected.clear();
            cx.notify();
        }
    }

    fn request_operation(&mut self, operation: Operation, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.operation = Some(operation);
        self.save.flush();
        self.error = None;
        cx.notify();
    }

    fn request_file(&mut self, action: FileAction, window: &Window, cx: &mut Context<Self>) {
        self.request_operation(
            Operation::File(action, tray::window_id(window).map(DialogOwner)),
            cx,
        );
    }

    fn request_quit(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            self.quit_when_idle = true;
        } else {
            self.request_operation(Operation::Runtime(Request::Quit), cx);
        }
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let events: Vec<_> = self
            .tray
            .as_ref()
            .map(|tray| tray.events.try_iter().collect())
            .unwrap_or_default();
        for event in events {
            match event {
                tray::Event::Save => self.save.flush(),
                tray::Event::Quit => self.request_quit(cx),
            }
        }
        if self.quit_when_idle && !self.operation_busy && self.operation.is_none() {
            self.quit_when_idle = false;
            self.request_quit(cx);
        }

        let now = Instant::now();
        if let Some(revision) = self.save.start(now) {
            let doc = self.doc.clone();
            let backend = self.backend.clone();
            let task = cx
                .background_executor()
                .spawn(async move { backend.save(doc) });
            cx.spawn_in(window, async move |view, cx| {
                let result = task.await;
                let _ = view.update_in(cx, |this, window, cx| {
                    this.save.finish(revision, result.is_ok());
                    if let Err(error) = result {
                        this.operation = None;
                        this.quit_when_idle = false;
                        this.error = Some(format!("保存失败：{error}。按 Ctrl+S 重试。"));
                        if !tray::visible(window) {
                            tray::activate_existing(&this.backend.store.root);
                        }
                    } else if !this.save.dirty()
                        && this
                            .error
                            .as_ref()
                            .is_some_and(|value| value.starts_with("保存失败"))
                    {
                        this.error = None;
                    }
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
        } else if !self.save.dirty() && !self.save.in_flight {
            if let Some(operation) = self.operation.take() {
                self.execute(operation, window, cx);
            }
        }

        if tray::visible(window) {
            self.poll_snapshot(now, window, cx);
            self.poll_render(now, window, cx);
            self.poll_integrations(now, window, cx);
        }
    }

    fn execute(&mut self, operation: Operation, window: &mut Window, cx: &mut Context<Self>) {
        self.operation_busy = true;
        let backend = self.backend.clone();
        let doc = self.doc.clone();
        let data = self.snapshot.data.clone();
        let task = cx.background_executor().spawn(async move {
            let result = match operation {
                Operation::File(action, owner) => {
                    OperationResult::File(backend.file(action, doc, owner)?.map(Box::new))
                }
                Operation::Runtime(request) => {
                    let reply = match request {
                        Request::Quit => OperationResult::Quit,
                        Request::SetKey(_) => OperationResult::Message("密钥已保存"),
                        Request::ClearKey => OperationResult::Message("密钥已移除"),
                        Request::Refresh => OperationResult::Message("已请求刷新账户"),
                        _ => OperationResult::Message("已请求重新连接"),
                    };
                    backend.request(request)?;
                    reply
                }
                Operation::Integrations(action) => {
                    OperationResult::Integrations(backend.integrations(action, data)?)
                }
                Operation::Theme(preferences) => {
                    pixelferry_services::deepseek::atomic(
                        &backend.theme_path(),
                        &serde_json::to_vec(&preferences)?,
                    )?;
                    OperationResult::Theme(preferences)
                }
            };
            Result::<_>::Ok(result)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.operation_busy = false;
                this.snapshot_due = Instant::now();
                match result {
                    Ok(OperationResult::Quit) => {
                        this.tray.take();
                        cx.quit();
                    }
                    Ok(OperationResult::File(Some(result))) => {
                        if let Some(next) = result.doc {
                            let media_only = next.scenes == this.doc.scenes
                                && next.bindings == this.doc.bindings;
                            if !media_only {
                                this.history.record(&this.doc);
                                this.selected.clear();
                            } else if next.assets.len() > this.doc.assets.len() {
                                this.route = Route::Assets;
                            }
                            this.doc = next;
                            this.save.revision += 1;
                            this.save.saved = this.save.revision;
                            this.editor_due = Instant::now();
                        }
                        this.notice = result.message;
                    }
                    Ok(OperationResult::File(None)) => {}
                    Ok(OperationResult::Integrations(items)) => {
                        this.integrations = items;
                        this.integrations_due = Instant::now() + Duration::from_secs(1);
                    }
                    Ok(OperationResult::Theme(preferences)) => {
                        this.preferences = preferences;
                        apply_theme(preferences.light, cx);
                        tray::apply_titlebar(window, preferences.light);
                        window.refresh();
                    }
                    Ok(OperationResult::Message(message)) => this.notice = message.into(),
                    Err(error) => {
                        this.error = Some(error.to_string());
                        if !tray::visible(window) {
                            tray::activate_existing(&this.backend.store.root);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn poll_snapshot(&mut self, now: Instant, window: &mut Window, cx: &mut Context<Self>) {
        if self.snapshot_busy || now < self.snapshot_due {
            return;
        }
        self.snapshot_busy = true;
        let target = (self.route == Route::Devices
            || (self.route == Route::Studio && self.output_mode))
            .then(|| self.target.clone())
            .flatten();
        let show_live = target.is_some();
        let backend = self.backend.clone();
        let task = cx.background_executor().spawn(async move {
            let mut snapshot = backend.request(Request::Snapshot {
                preview: target.clone(),
            })?;
            let preview = snapshot
                .preview
                .take()
                .map(|bytes| picture(backend::Pixels::try_from(bytes)?))
                .transpose()?;
            Result::<_>::Ok((snapshot, target, preview))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.snapshot_busy = false;
                this.snapshot_due =
                    Instant::now() + Duration::from_millis(if show_live { 220 } else { 800 });
                match result {
                    Ok((snapshot, target, frame)) => {
                        this.snapshot = snapshot;
                        if let Some(target) =
                            target.filter(|target| this.target.as_ref() == Some(target))
                        {
                            let frame = frame.map(|frame| (target, frame));
                            if let Some((_, old)) = std::mem::replace(&mut this.output, frame) {
                                let _ = window.drop_image(old);
                            }
                        }
                        if this
                            .error
                            .as_ref()
                            .is_some_and(|message| message.starts_with("后台连接："))
                        {
                            this.error = None;
                        }
                    }
                    Err(error) if this.error.is_none() => {
                        this.error = Some(format!("后台连接：{error}"))
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn poll_integrations(&mut self, now: Instant, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != Route::Settings
            || self.settings_tab != SettingsTab::Integrations
            || self.integrations_busy
            || self.busy()
            || now < self.integrations_due
        {
            return;
        }
        self.integrations_busy = true;
        let backend = self.backend.clone();
        let data = self.snapshot.data.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.integrations(IntegrationAction::Inspect, data) });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |this, _, cx| {
                this.integrations_busy = false;
                this.integrations_due = Instant::now() + Duration::from_secs(1);
                if !this.busy() {
                    match result {
                        Ok(integrations) => this.integrations = integrations,
                        Err(error) => this.error = Some(error.to_string()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn pick_target(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.target.as_ref() != Some(&target) {
            self.target = Some(target);
            self.snapshot_due = Instant::now();
            if let Some((_, old)) = self.output.take() {
                let _ = window.drop_image(old);
            }
            cx.notify();
        }
    }

    fn poll_render(&mut self, now: Instant, window: &mut Window, cx: &mut Context<Self>) {
        if self.render_busy || self.route != Route::Studio {
            return;
        }
        self.thumbnails.retain(|id, thumbnail| {
            let keep = self.doc.scenes.iter().any(|scene| &scene.id == id);
            if !keep {
                let _ = window.drop_image(thumbnail.image.clone());
            }
            keep
        });
        let mut doc = self.doc.clone();
        let draft_revision = self
            .rich
            .as_ref()
            .map(|draft| (draft.session, draft.revision));
        let render_draft = draft_revision.is_some();
        let active = self.doc.active_scene();
        let editor_dynamic = workspace::dynamic(active);
        let needs_editor = (!self.output_mode || render_draft)
            && now >= self.editor_due
            && (render_draft
                || editor_dynamic
                || self.preview_revision != Some(self.save.revision)
                || self.preview.as_ref().is_none_or(|(id, _)| id != &active.id));
        let thumbnail =
            if self.library_tab == LibraryTab::Scenes && !render_draft && now >= self.thumbnail_due
            {
                self.visible_thumbnail_ids().into_iter().find_map(|id| {
                    let scene = self.doc.scenes.iter().find(|scene| scene.id == id)?;
                    let fresh = self.thumbnails.get(&id).is_some_and(|item| {
                        item.scene == *scene
                            && item.preferences == self.doc.deepseek
                            && (!workspace::dynamic(scene)
                                || now.duration_since(item.at) < Duration::from_secs(10))
                    });
                    (!fresh).then(|| scene.clone())
                })
            } else {
                None
            };
        let thumbnail = if needs_editor && (self.editor_first() || thumbnail.is_none()) {
            None
        } else {
            thumbnail
        };
        if thumbnail.is_none() && !needs_editor {
            return;
        }
        if let Some(draft) = &self.rich {
            if let Some(rich) = draft.validated() {
                if let Some(layer) = doc
                    .active_scene_mut()
                    .layers
                    .iter_mut()
                    .find(|layer| layer.id == draft.layer_id)
                {
                    layer.kind = LayerKind::Text;
                    layer.rich_text = Some(rich);
                }
            } else {
                return;
            }
        }
        self.render_busy = true;
        if thumbnail.is_none() {
            self.editor_due = now + Duration::from_millis(if render_draft { 350 } else { 135 });
        }
        let thumbnail_job = thumbnail.is_some();
        let requested_scene = thumbnail.as_ref().map(|scene| scene.id.clone());
        let preferences = doc.deepseek.clone();
        let current_scene = active.id.clone();
        let revision = self.save.revision;
        let data = self.snapshot.data.clone();
        let backend = self.backend.clone();
        let task = cx
            .background_executor()
            .spawn(async move { picture(backend.render(doc, data, requested_scene)?) });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.render_busy = false;
                match result {
                    Ok(image) if let Some(scene) = thumbnail => {
                        let id = scene.id.clone();
                        if this.doc.deepseek == preferences
                            && this.doc.scenes.iter().any(|current| current == &scene)
                        {
                            if let Some(old) = this.thumbnails.insert(
                                id,
                                Thumbnail {
                                    scene,
                                    preferences,
                                    at: Instant::now(),
                                    image,
                                },
                            ) {
                                let _ = window.drop_image(old.image);
                            }
                        }
                    }
                    Ok(image)
                        if this.doc.active_scene_id == current_scene
                            && this.save.revision == revision
                            && this
                                .rich
                                .as_ref()
                                .map(|draft| (draft.session, draft.revision))
                                == draft_revision =>
                    {
                        if render_draft {
                            if let Some(old) = this.draft_preview.replace(image) {
                                let _ = window.drop_image(old);
                            }
                        } else {
                            this.preview_revision = Some(revision);
                            if let Some((_, old)) = this.preview.replace((current_scene, image)) {
                                let _ = window.drop_image(old);
                            }
                        }
                    }
                    Err(error) => {
                        if thumbnail_job {
                            this.thumbnail_due = Instant::now() + Duration::from_secs(2);
                        } else {
                            this.editor_due = Instant::now() + Duration::from_secs(1);
                        }
                        if this.error.is_none() {
                            this.error = Some(format!("画面生成失败：{error}"));
                        }
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn editor_first(&self) -> bool {
        self.preview
            .as_ref()
            .is_none_or(|(id, _)| id != &self.doc.active_scene_id)
            || self.rich.is_some()
            || self.drag.is_some()
    }
}

fn picture(mut data: backend::Pixels) -> Result<Picture> {
    for pixel in data.rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(data.width, data.height, data.rgba)
        .ok_or_else(|| anyhow::anyhow!("预览数据长度无效"))?;
    Ok(Arc::new(RenderImage::new([image::Frame::new(image)])))
}

#[cfg(test)]
mod tests {
    use super::{Instant, SaveQueue, SAVE_DELAY};

    #[test]
    fn save_queue_keeps_newer_edits_and_retries_failed_writes() {
        let mut queue = SaveQueue::default();
        queue.changed();
        assert_eq!(queue.start(Instant::now()), None);
        queue.flush();
        assert_eq!(queue.start(Instant::now()), Some(1));
        queue.changed();
        assert_eq!(queue.start(Instant::now() + SAVE_DELAY), None);
        queue.finish(1, true);
        assert!(queue.dirty());
        queue.flush();
        assert_eq!(queue.start(Instant::now()), Some(2));
        queue.finish(2, false);
        assert!(queue.dirty());
        queue.flush();
        assert_eq!(queue.start(Instant::now()), Some(2));
        queue.finish(2, true);
        assert!(!queue.dirty());
    }
}
