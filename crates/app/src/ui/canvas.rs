use super::{controls::Palette, *};
use gpui_kit::Bounds as WindowBounds;
use pixelferry_core::Bounds as SceneBounds;

#[derive(Clone, Copy)]
pub(super) struct CanvasLayout {
    image: WindowBounds<Pixels>,
    scale: f32,
}

#[derive(Clone, Copy)]
enum Gesture {
    Marquee,
    Move,
    Resize(f32, f32),
    Rotate,
}

pub(super) struct Drag {
    gesture: Gesture,
    start: (f32, f32),
    layers: Vec<Layer>,
    previous: BTreeSet<String>,
    started: bool,
    guides: (Option<f32>, Option<f32>),
    marquee: Option<SceneBounds>,
}

const HANDLES: [(f32, f32); 8] = [
    (0., 0.),
    (0.5, 0.),
    (1., 0.),
    (1., 0.5),
    (1., 1.),
    (0.5, 1.),
    (0., 1.),
    (0., 0.5),
];

impl CanvasLayout {
    fn new(bounds: WindowBounds<Pixels>, width: u32, height: u32, zoom: f32) -> Self {
        let fit = ((f32::from(bounds.size.width) - 72.) / width as f32)
            .min((f32::from(bounds.size.height) - 72.) / height as f32)
            .clamp(0.005, 1.5);
        let scale = fit * zoom;
        let image_size = size(px(width as f32 * scale), px(height as f32 * scale));
        let image = WindowBounds::new(
            bounds.origin
                + point(
                    (bounds.size.width - image_size.width) / 2.,
                    (bounds.size.height - image_size.height) / 2.,
                ),
            image_size,
        );
        Self { image, scale }
    }

    fn screen(self, xy: (f32, f32)) -> Point<Pixels> {
        self.image.origin + point(px(xy.0 * self.scale), px(xy.1 * self.scale))
    }

    fn scene(self, p: Point<Pixels>) -> (f32, f32) {
        (
            (p.x - self.image.origin.x) / px(self.scale),
            (p.y - self.image.origin.y) / px(self.scale),
        )
    }
}

fn world(l: &Layer, x: f32, y: f32) -> (f32, f32) {
    let (sin, cos) = l.rotation.to_radians().sin_cos();
    (l.x + x * cos - y * sin, l.y + x * sin + y * cos)
}

fn local(l: &Layer, p: (f32, f32)) -> (f32, f32) {
    let (sin, cos) = l.rotation.to_radians().sin_cos();
    let x = p.0 - l.x;
    let y = p.1 - l.y;
    (x * cos + y * sin, y * cos - x * sin)
}

fn resized(l: &Layer, ax: f32, ay: f32, p: (f32, f32), centered: bool) -> Layer {
    let (sin, cos) = l.rotation.to_radians().sin_cos();
    let (x, y) = local(l, p);
    let fx = if centered { 0.5 } else { 1. - ax };
    let fy = if centered { 0.5 } else { 1. - ay };
    let mut width = if ax == 0.5 {
        l.width
    } else {
        (x - l.width * fx) / (ax - fx)
    };
    let mut height = if ay == 0.5 {
        l.height
    } else {
        (y - l.height * fy) / (ay - fy)
    };
    if ax != 0.5 && ay != 0.5 {
        let min = (4. / l.width).max(4. / l.height);
        let max = (8192. / l.width).min(8192. / l.height);
        let ratio = (width / l.width).max(height / l.height).clamp(min, max);
        width = l.width * ratio;
        height = l.height * ratio;
    }
    let width = width.clamp(4., 8192.);
    let height = height.clamp(4., 8192.);
    let fixed = world(l, l.width * fx, l.height * fy);
    Layer {
        width,
        height,
        x: fixed.0 - width * fx * cos + height * fy * sin,
        y: fixed.1 - width * fx * sin - height * fy * cos,
        ..l.clone()
    }
}

fn rotated(l: &Layer, p: (f32, f32), aligned: bool) -> Layer {
    let center = world(l, l.width / 2., l.height / 2.);
    let mut rotation = (p.1 - center.1).atan2(p.0 - center.0).to_degrees() + 90.;
    if aligned {
        rotation = (rotation / 15.).round() * 15.;
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    Layer {
        rotation,
        x: center.0 - l.width / 2. * cos + l.height / 2. * sin,
        y: center.1 - l.width / 2. * sin - l.height / 2. * cos,
        ..l.clone()
    }
}

fn path(window: &mut Window, points: &[Point<Pixels>], color: Rgba) {
    let mut path = PathBuilder::stroke(px(1.25));
    path.move_to(points[0]);
    for point in &points[1..] {
        path.line_to(*point);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn handle(window: &mut Window, at: Point<Pixels>, radius: f32, curve: f32, palette: Palette) {
    let bounds = WindowBounds::new(
        at - point(px(radius), px(radius)),
        size(px(radius * 2.), px(radius * 2.)),
    );
    window.paint_quad(quad(
        bounds,
        px(curve),
        palette.stage,
        px(1.5),
        palette.accent,
        BorderStyle::Solid,
    ));
}

impl Studio {
    pub(super) fn viewport(&self, cx: &Context<Self>) -> impl IntoElement {
        let scene = self.doc.active_scene();
        let output = self
            .output
            .as_ref()
            .filter(|(target, _)| self.target.as_ref() == Some(target));
        let picture = if self.output_mode {
            output.map(|(_, image)| image.clone())
        } else {
            self.preview
                .as_ref()
                .filter(|(id, _)| id == &scene.id)
                .map(|(_, image)| image.clone())
        };
        let (width, height) = if self.output_mode {
            picture
                .as_ref()
                .map(|image| {
                    let dimensions = image.size(0);
                    (
                        usize::from(dimensions.width) as u32,
                        usize::from(dimensions.height) as u32,
                    )
                })
                .or_else(|| {
                    self.selected_screen()
                        .map(|(_, screen)| (screen.width, screen.height))
                })
                .unwrap_or((scene.width, scene.height))
        } else {
            (scene.width, scene.height)
        };
        let selected: Vec<_> = scene
            .layers
            .iter()
            .filter(|layer| layer.visible && self.selected.contains(&layer.id) && !self.output_mode)
            .cloned()
            .collect();
        let guides = self
            .drag
            .as_ref()
            .map(|drag| drag.guides)
            .unwrap_or_default();
        let marquee = self.drag.as_ref().and_then(|drag| drag.marquee);
        let palette = self.palette();
        let zoom = self.zoom;
        let layout_target = self.canvas_layout.clone();
        let zoomed = gpui_kit::canvas(
            move |bounds, _, _| {
                let layout = CanvasLayout::new(bounds, width, height, zoom);
                *layout_target.borrow_mut() = Some(layout);
                layout
            },
            move |bounds, layout, window, _| {
                paint_grid(bounds, window, palette);
                let image = layout.image;
                let shadow = WindowBounds::new(
                    image.origin - point(px(7.), px(7.)),
                    image.size + size(px(14.), px(14.)),
                );
                window.paint_quad(quad(
                    shadow,
                    px(7.),
                    palette.base,
                    px(1.),
                    palette.border,
                    BorderStyle::Solid,
                ));
                window.paint_quad(fill(image, palette.stage));
                if let Some(picture) = picture {
                    let _ = window.paint_image(image, image, (0.).into(), picture, 0, false);
                }
                for layer in &selected {
                    paint_selection(window, layout, layer, palette);
                }
                if let Some(x) = guides.0 {
                    path(
                        window,
                        &[layout.screen((x, 0.)), layout.screen((x, height as f32))],
                        palette.accent,
                    );
                }
                if let Some(y) = guides.1 {
                    path(
                        window,
                        &[layout.screen((0., y)), layout.screen((width as f32, y))],
                        palette.accent,
                    );
                }
                if let Some(m) = marquee {
                    let area = WindowBounds::new(
                        layout.screen((m.x, m.y)),
                        size(px(m.width * layout.scale), px(m.height * layout.scale)),
                    );
                    window.paint_quad(quad(
                        area,
                        px(0.),
                        gpui_kit::rgba(0x80dcb32a),
                        px(1.),
                        palette.accent,
                        BorderStyle::Solid,
                    ));
                }
            },
        )
        .size_full();
        div()
            .id("scene-canvas")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(palette.stage)
            .track_focus(&self.canvas_focus)
            .tab_index(0)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| this.canvas_down(event, window, cx)),
            )
            .on_mouse_move(cx.listener(|this, event, _, cx| this.canvas_move(event, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_drag(cx)),
            )
            .child(zoomed)
            .child(
                div()
                    .absolute()
                    .left_4()
                    .top_4()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(palette.base)
                    .text_color(palette.muted)
                    .text_size(px(11.))
                    .child(format!("{width} × {height} px")),
            )
    }

    fn canvas_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.canvas_focus.focus(window, cx);
        self.drag = None;
        if self.output_mode || self.busy() {
            return;
        }
        let Some(layout) = *self.canvas_layout.borrow() else {
            return;
        };
        let position = layout.scene(event.position);
        let additive = event.modifiers.shift || event.modifiers.control;
        let scene = self.doc.active_scene();
        let handle_hit = scene
            .layers
            .iter()
            .rev()
            .filter(|l| !l.locked && l.visible && self.selected.contains(&l.id))
            .find_map(|l| {
                let near = |p: Point<Pixels>| {
                    (f32::from(p.x - event.position.x)).hypot(f32::from(p.y - event.position.y))
                        <= 7.
                };
                if near(layout.screen(world(l, l.width / 2., -22. / layout.scale))) {
                    return Some((l, Gesture::Rotate));
                }
                HANDLES
                    .into_iter()
                    .find(|&(x, y)| near(layout.screen(world(l, x * l.width, y * l.height))))
                    .map(|(x, y)| (l, Gesture::Resize(x, y)))
            });
        let body_hit = || {
            scene
                .layers
                .iter()
                .rev()
                .filter(|l| l.visible && !l.locked)
                .find(|l| {
                    let (x, y) = local(l, position);
                    (0. ..=l.width).contains(&x) && (0. ..=l.height).contains(&y)
                })
                .map(|l| (l, Gesture::Move))
        };
        let (gesture, layers) = match handle_hit.or_else(body_hit) {
            Some((l, gesture)) => {
                if additive && matches!(gesture, Gesture::Move) && self.selected.remove(&l.id) {
                    cx.notify();
                    return;
                }
                if !additive && !self.selected.contains(&l.id) {
                    self.selected.clear();
                }
                self.selected.insert(l.id.clone());
                let layers = scene
                    .layers
                    .iter()
                    .filter(|candidate| {
                        !candidate.locked
                            && candidate.visible
                            && if matches!(gesture, Gesture::Move) {
                                self.selected.contains(&candidate.id)
                            } else {
                                candidate.id == l.id
                            }
                    })
                    .cloned()
                    .collect();
                (gesture, layers)
            }
            None => {
                if !additive {
                    self.selected.clear();
                }
                (Gesture::Marquee, vec![])
            }
        };
        self.drag = Some(Drag {
            gesture,
            start: position,
            layers,
            previous: self.selected.clone(),
            started: false,
            guides: (None, None),
            marquee: None,
        });
        cx.notify();
    }

    fn canvas_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) || self.busy() {
            self.end_drag(cx);
            return;
        }
        let Some(layout) = *self.canvas_layout.borrow() else {
            return;
        };
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let p = layout.scene(event.position);
        let scene = self.doc.active_scene();
        let (dx, dy) = (p.0 - drag.start.0, p.1 - drag.start.1);
        if matches!(drag.gesture, Gesture::Marquee) {
            let bounds = SceneBounds {
                x: drag.start.0.min(p.0),
                y: drag.start.1.min(p.1),
                width: dx.abs(),
                height: dy.abs(),
            };
            drag.marquee = Some(bounds);
            self.selected = drag.previous.clone();
            self.selected.extend(
                scene
                    .layers
                    .iter()
                    .filter(|l| !l.locked && l.visible && bounds.intersects(layer_bounds(l)))
                    .map(|layer| layer.id.clone()),
            );
        } else if drag.started || dx.hypot(dy) >= 0.5 {
            let others = scene
                .layers
                .iter()
                .filter(|l| l.visible && !drag.layers.iter().any(|d| d.id == l.id))
                .map(layer_bounds)
                .collect::<Vec<_>>();
            let snap_box = |bounds| {
                if event.modifiers.alt {
                    (0., 0., None, None)
                } else {
                    snap(bounds, &others, scene.width as f32, scene.height as f32, 5.)
                }
            };
            drag.guides = (None, None);
            let updates = match drag.gesture {
                Gesture::Move => {
                    let mut moving =
                        union_bounds(&drag.layers.iter().map(layer_bounds).collect::<Vec<_>>());
                    moving.x += dx;
                    moving.y += dy;
                    let (sx, sy, v, h) = snap_box(moving);
                    drag.guides = (v, h);
                    drag.layers
                        .iter()
                        .map(|l| Layer {
                            x: (l.x + dx + sx).round(),
                            y: (l.y + dy + sy).round(),
                            ..l.clone()
                        })
                        .collect()
                }
                Gesture::Resize(x, y) => {
                    let (sx, sy, v, h) = snap_box(SceneBounds {
                        x: p.0,
                        y: p.1,
                        width: 0.,
                        height: 0.,
                    });
                    drag.guides = (v, h);
                    vec![resized(
                        &drag.layers[0],
                        x,
                        y,
                        (p.0 + sx, p.1 + sy),
                        event.modifiers.alt,
                    )]
                }
                Gesture::Rotate => vec![rotated(&drag.layers[0], p, event.modifiers.shift)],
                Gesture::Marquee => unreachable!(),
            };
            let revision = self.save.revision;
            self.edit(!drag.started, cx, |doc| {
                for mut change in updates {
                    change.x = change.x.clamp(-16384., 16384.);
                    change.y = change.y.clamp(-16384., 16384.);
                    if let Some(layer) = doc
                        .active_scene_mut()
                        .layers
                        .iter_mut()
                        .find(|layer| layer.id == change.id)
                    {
                        *layer = change;
                    }
                }
            });
            drag.started |= self.save.revision != revision;
        }
        self.drag = Some(drag);
        cx.notify();
    }

    pub(super) fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn canvas_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.route != Route::Studio || self.output_mode || self.rich.is_some() || self.busy() {
            return false;
        }
        if key.modifiers.control {
            match key.key.as_str() {
                "a" => {
                    self.selected = self
                        .doc
                        .active_scene()
                        .layers
                        .iter()
                        .filter(|l| !l.locked && l.visible)
                        .map(|l| l.id.clone())
                        .collect();
                    cx.notify();
                }
                "z" => self.undo(key.modifiers.shift, cx),
                "y" => self.undo(true, cx),
                _ => return false,
            }
            return true;
        }
        match key.key.as_str() {
            "escape" => {
                self.selected.clear();
                self.end_drag(cx);
                cx.notify();
            }
            "backspace" | "delete" => self.delete_layers(cx),
            "left" | "up" | "down" | "right" => {
                let n = if key.modifiers.shift { 10. } else { 1. };
                let x = match key.key.as_str() {
                    "left" => -n,
                    "right" => n,
                    _ => 0.,
                };
                let y = match key.key.as_str() {
                    "up" => -n,
                    "down" => n,
                    _ => 0.,
                };
                let selected = self.selected.clone();
                self.edit(true, cx, |doc| {
                    for l in &mut doc.active_scene_mut().layers {
                        if !l.locked && selected.contains(&l.id) {
                            l.x = (l.x + x).clamp(-16384., 16384.);
                            l.y = (l.y + y).clamp(-16384., 16384.);
                        }
                    }
                });
            }
            _ => return false,
        }
        true
    }
}

fn paint_grid(bounds: WindowBounds<Pixels>, window: &mut Window, palette: Palette) {
    let color = palette.border;
    let cell = 24.;
    let columns = (f32::from(bounds.size.width) / cell) as usize;
    let rows = (f32::from(bounds.size.height) / cell) as usize;
    for y in 1..=rows {
        for x in 1..=columns {
            let p = bounds.origin + point(px(x as f32 * cell), px(y as f32 * cell));
            window.paint_quad(fill(WindowBounds::new(p, size(px(1.5), px(1.5))), color));
        }
    }
}

fn paint_selection(window: &mut Window, layout: CanvasLayout, l: &Layer, palette: Palette) {
    let at = |x, y| layout.screen(world(l, x, y));
    path(
        window,
        &[
            at(0., 0.),
            at(l.width, 0.),
            at(l.width, l.height),
            at(0., l.height),
            at(0., 0.),
        ],
        palette.accent,
    );
    if l.locked {
        return;
    }
    let rotation = at(l.width / 2., -22. / layout.scale);
    path(window, &[at(l.width / 2., 0.), rotation], palette.accent);
    handle(window, rotation, 4.5, 5., palette);
    for (x, y) in HANDLES {
        handle(window, at(x * l.width, y * l.height), 3.5, 1., palette);
    }
}

#[cfg(test)]
mod tests {
    use super::{resized, rotated, world, Layer};

    fn close(a: (f32, f32), b: (f32, f32)) {
        assert!(
            (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01,
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn rotated_resize_keeps_its_anchor_and_aspect_ratio() {
        let layer = Layer {
            x: 10.,
            y: 20.,
            width: 100.,
            height: 50.,
            rotation: 35.,
            ..Layer::default()
        };
        let fixed = world(&layer, 0., 0.);
        let moved = resized(&layer, 1., 1., world(&layer, 210., 100.), false);
        close(world(&moved, 0., 0.), fixed);
        assert!((moved.width / moved.height - 2.).abs() < 0.01);
        let center = world(&layer, 50., 25.);
        let moved = resized(&layer, 0., 0.5, world(&layer, -80., 25.), true);
        close(world(&moved, moved.width / 2., moved.height / 2.), center);
        assert_eq!(moved.height, 50.);
        let moved = rotated(&layer, (center.0 + 20., center.1), true);
        close(world(&moved, moved.width / 2., moved.height / 2.), center);
        assert_eq!(moved.rotation, 90.);
    }
}
