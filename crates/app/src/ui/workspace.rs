use super::{controls::*, *};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    Disableable, Selectable, Sizable,
};

const CARD_HEIGHT: f32 = 128.;

pub(super) fn dynamic(scene: &Scene) -> bool {
    scene.layers.iter().any(|l| {
        l.visible
            && (matches!(
                l.kind,
                LayerKind::Video
                    | LayerKind::Clock
                    | LayerKind::Sensor
                    | LayerKind::Deepseek
                    | LayerKind::AgentStatus
                    | LayerKind::Bar
            ) || l.rich_text.as_ref().is_some_and(|text| {
                text.runs
                    .iter()
                    .any(|run| !matches!(run, RichRun::Text { .. }))
            }))
    })
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette();
        let content = if self.rich.is_some() {
            self.rich_editor(window, cx).into_any_element()
        } else {
            match self.route {
                Route::Studio => self.workbench(window, cx).into_any_element(),
                Route::Devices => self.devices(window, cx).into_any_element(),
                Route::Assets => self.assets(cx).into_any_element(),
                Route::Settings => self.settings(window, cx).into_any_element(),
            }
        };
        self.fields.finish_render();
        column()
            .id("pixel-ferry")
            .track_focus(&self.focus)
            .tab_group()
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.modifiers.control && key.key.as_str() == "s" {
                    this.save.flush();
                    cx.notify();
                    cx.stop_propagation();
                } else if this.rich.is_some() && key.key.as_str() == "escape" {
                    this.close_rich(window, cx);
                    cx.stop_propagation();
                } else if (this.canvas_focus.is_focused(window) || this.focus.is_focused(window))
                    && this.canvas_key(key, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .min_w_0()
            .bg(palette.base)
            .text_color(palette.text)
            .font_family("Microsoft YaHei UI")
            .text_size(px(13.))
            .child(self.topbar(cx))
            .child(content)
            .child(self.statusbar(cx))
    }
}

impl Studio {
    fn topbar(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        let busy = self.busy() || self.rich.is_some();
        let nav = [
            ("工作台", Route::Studio),
            ("设备港口", Route::Devices),
            ("素材库", Route::Assets),
            ("设置", Route::Settings),
        ];
        row()
            .h(px(64.))
            .flex_none()
            .px_4()
            .gap_6()
            .bg(p.panel)
            .border_b_1()
            .border_color(p.border)
            .child(
                row()
                    .gap_3()
                    .child(
                        div()
                            .size(px(34.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_lg()
                            .bg(p.selected)
                            .text_color(p.accent)
                            .child(brand_mark(p)),
                    )
                    .child(
                        column()
                            .child(div().font_semibold().text_size(px(16.)).child("PixelFerry"))
                            .child(note("像素渡轮", p)),
                    ),
            )
            .child(row().gap_1().children(nav.into_iter().enumerate().map(
                |(i, (label, route))| {
                    let selected = self.route == route;
                    action(cx, ("navigate", i), label, move |this, _, cx| {
                        this.route = route;
                        this.drag = None;
                        if route != Route::Settings {
                            this.calendar = None;
                        }
                        this.snapshot_due = Instant::now();
                        this.editor_due = Instant::now();
                        cx.notify();
                    })
                    .ghost()
                    .selected(selected)
                    .disabled(busy)
                },
            )))
            .child(div().flex_1())
            .when(self.simulate, |bar| {
                bar.child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(p.selected)
                        .text_color(p.accent)
                        .text_size(px(11.))
                        .child("模拟模式"),
                )
            })
            .child(
                action(cx, "save-now", "保存", |this, _, cx| {
                    this.save.flush();
                    cx.notify();
                })
                .tooltip("Ctrl+S 保存修改")
                .disabled(self.busy()),
            )
    }

    fn statusbar(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        let count: usize = self
            .snapshot
            .devices
            .iter()
            .map(|device| device.screens.len())
            .sum();
        let status = if self.busy() {
            "正在处理"
        } else if self.save.in_flight {
            "正在保存"
        } else if self.save.dirty() {
            "有待保存的修改"
        } else {
            "已保存"
        };
        let message = self
            .error
            .as_deref()
            .filter(|text| !text.is_empty())
            .unwrap_or(&self.notice);
        row()
            .h(px(34.))
            .flex_none()
            .bg(p.panel)
            .border_t_1()
            .border_color(p.border)
            .px_4()
            .gap_3()
            .child(
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(if self.error.is_some() {
                        p.error
                    } else {
                        p.accent
                    }),
            )
            .child(note(status, p))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(if self.error.is_some() {
                        p.error
                    } else {
                        p.muted
                    })
                    .child(message.to_owned()),
            )
            .when(!message.is_empty(), |bar| {
                bar.child(
                    action(cx, "dismiss-status", "清除", |this, _, cx| {
                        this.error = None;
                        this.notice.clear();
                        cx.notify();
                    })
                    .ghost(),
                )
            })
            .child(note(format!("{count} 块屏幕"), p))
    }

    fn workbench(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let inspector = self.inspector(window, cx);
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(self.library(cx))
            .child(
                column()
                    .min_w_0()
                    .min_h_0()
                    .flex_1()
                    .child(self.canvas_toolbar(cx))
                    .child(self.viewport(cx))
                    .child(self.canvas_footer(cx)),
            )
            .child(inspector)
            .bg(p.stage)
    }

    fn library(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        let scenes = self.library_tab == LibraryTab::Scenes;
        let heading = row()
            .gap_1()
            .child(
                action(cx, "scene-tab", "场景库", |this, _, cx| {
                    this.library_tab = LibraryTab::Scenes;
                    cx.notify();
                })
                .ghost()
                .selected(scenes),
            )
            .child(
                action(cx, "component-tab", "组件库", |this, _, cx| {
                    this.library_tab = LibraryTab::Components;
                    cx.notify();
                })
                .ghost()
                .selected(!scenes),
            );
        let bar = if scenes {
            row()
                .gap_2()
                .px_3()
                .pb_2()
                .child(
                    action(cx, "new-scene", "＋ 新建", |this, _, cx| {
                        this.new_scene(cx)
                    })
                    .primary()
                    .disabled(self.busy() || self.doc.scenes.len() >= MAX_SCENES),
                )
                .child(self.exchange_menu(cx))
        } else {
            row().px_3().pb_2().child(note("添加到当前场景", p))
        };
        let list =
            if scenes {
                column()
                    .id("scene-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.thumbnail_scroll)
                    .px_3()
                    .pb_2()
                    .gap_2()
                    .children(
                        self.doc
                            .scenes
                            .iter()
                            .map(|scene| self.scene_card(scene, cx)),
                    )
                    .into_any_element()
            } else {
                column()
                    .id("components")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_4()
                    .gap_2()
                    .children(components().into_iter().enumerate().map(
                        |(i, (kind, glyph, detail))| {
                            let disabled =
                                self.busy() || self.doc.active_scene().layers.len() >= 128;
                            action(
                                cx,
                                ("component", i),
                                kind.label(),
                                move |this, window, cx| {
                                    this.add_layer(Layer::new(kind), window, cx)
                                },
                            )
                            .outline()
                            .w_full()
                            .disabled(disabled)
                            .tooltip(detail)
                            .child(div().text_color(p.accent).child(glyph))
                        },
                    ))
                    .into_any_element()
            };
        column()
            .w(px(214.))
            .flex_none()
            .min_h_0()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.border)
            .child(heading.px_3().h(px(52.)))
            .child(bar)
            .child(list)
    }

    fn scene_card(&self, scene: &Scene, cx: &Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let id = scene.id.clone();
        let selected = id == self.doc.active_scene_id;
        let thumb = self
            .thumbnails
            .get(&id)
            .map(|thumbnail| thumbnail.image.clone());
        let index = scene.id.0.clone();
        column()
            .id(SharedString::from(format!("scene:{index}")))
            .h(px(CARD_HEIGHT))
            .flex_none()
            .rounded_lg()
            .overflow_hidden()
            .bg(if selected { p.selected } else { p.raised })
            .border_1()
            .border_color(if selected { p.accent } else { p.border })
            .cursor_pointer()
            .hover(|style| style.border_color(p.accent))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.activate_scene(id.clone(), cx);
                this.canvas_focus.focus(window, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(p.stage)
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(thumb, |this, image| {
                        this.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    })
                    .when(!self.thumbnails.contains_key(&scene.id), |this| {
                        this.child(note("正在生成缩略图", p))
                    }),
            )
            .child(
                column()
                    .px_2()
                    .py_1()
                    .gap_0p5()
                    .child(div().truncate().font_semibold().child(scene.name.clone()))
                    .child(note(
                        format!(
                            "{} × {}  ·  {} 图层",
                            scene.width,
                            scene.height,
                            scene.layers.len()
                        ),
                        p,
                    )),
            )
    }

    pub(super) fn visible_thumbnail_ids(&self) -> Vec<SceneId> {
        let bounds = self.thumbnail_scroll.bounds();
        let visible = (f32::from(bounds.size.height) / (CARD_HEIGHT + 8.))
            .ceil()
            .max(4.) as usize
            + 2;
        let start =
            (-f32::from(self.thumbnail_scroll.offset().y) / (CARD_HEIGHT + 8.)).max(0.) as usize;
        self.doc
            .scenes
            .iter()
            .skip(start.min(self.doc.scenes.len().saturating_sub(1)))
            .take(visible)
            .map(|scene| scene.id.clone())
            .collect()
    }

    fn exchange_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        Button::new("exchange-scenes")
            .small()
            .label("场景包")
            .icon(component::IconName::ChevronDown)
            .disabled(self.busy())
            .dropdown_menu(move |menu, _, _| {
                [
                    ("导入场景包", FileAction::ImportScene),
                    ("导出当前场景", FileAction::ExportScene(false)),
                    ("导出全部场景", FileAction::ExportScene(true)),
                ]
                .into_iter()
                .fold(menu, |menu, (label, action)| {
                    let view = view.clone();
                    menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| this.request_file(action, window, cx));
                    }))
                })
            })
    }

    fn new_scene(&mut self, cx: &mut Context<Self>) {
        let (width, height) = self
            .selected_screen()
            .map(|(_, screen)| (screen.width, screen.height))
            .unwrap_or((480, 480));
        let scene = Scene::blank("新场景", width, height);
        if self.edit(true, cx, |doc| {
            doc.active_scene_id = scene.id.clone();
            doc.scenes.push(scene);
        }) {
            self.selected.clear();
            self.drag = None;
            self.inspector_tab = InspectorTab::Properties;
            self.thumbnail_scroll
                .scroll_to_item(self.doc.scenes.len() - 1);
        }
    }

    fn canvas_toolbar(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        let scene = self.doc.active_scene();
        let view = cx.weak_entity();
        let add = Button::new("quick-add")
            .small()
            .label("＋ 添加组件")
            .disabled(self.busy())
            .dropdown_menu(move |menu, _, _| {
                components().into_iter().fold(menu, |menu, (kind, _, _)| {
                    let view = view.clone();
                    menu.item(
                        PopupMenuItem::new(kind.label()).on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.add_layer(Layer::new(kind), window, cx);
                            });
                        }),
                    )
                })
            });
        row()
            .h(px(52.))
            .flex_none()
            .px_3()
            .gap_2()
            .bg(p.panel)
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(15.))
                    .font_semibold()
                    .child(scene.name.clone()),
            )
            .child(add)
            .child(
                action(cx, "undo", "撤销", |this, window, cx| {
                    this.undo(false, cx);
                    this.canvas_focus.focus(window, cx);
                })
                .ghost()
                .tooltip("Ctrl+Z")
                .disabled(self.busy()),
            )
            .child(
                action(cx, "redo", "重做", |this, window, cx| {
                    this.undo(true, cx);
                    this.canvas_focus.focus(window, cx);
                })
                .ghost()
                .tooltip("Ctrl+Shift+Z")
                .disabled(self.busy()),
            )
    }

    fn canvas_footer(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        row()
            .h(px(46.))
            .flex_none()
            .px_3()
            .gap_1()
            .bg(p.panel)
            .border_t_1()
            .border_color(p.border)
            .child(
                action(cx, "mode-edit", "场景", |this, _, cx| {
                    this.output_mode = false;
                    this.editor_due = Instant::now();
                    cx.notify();
                })
                .ghost()
                .selected(!self.output_mode),
            )
            .child(
                action(cx, "mode-output", "设备画面", |this, _, cx| {
                    if this.target.is_none() {
                        this.target =
                            this.snapshot.devices.iter().find_map(|d| {
                                d.screens.first().map(|s| (d.id.clone(), s.id.clone()))
                            });
                    }
                    this.output_mode = true;
                    this.snapshot_due = Instant::now();
                    cx.notify();
                })
                .ghost()
                .selected(self.output_mode),
            )
            .when(self.output_mode, |bar| {
                bar.child(note(
                    self.selected_screen()
                        .map(|(_, screen)| screen.name.clone())
                        .unwrap_or_else(|| "等待选择屏幕".into()),
                    p,
                ))
            })
            .child(div().flex_1())
            .child(
                action(cx, "zoom-out", "−", |this, _, cx| {
                    this.zoom = (this.zoom - 0.1).max(0.25);
                    cx.notify();
                })
                .ghost()
                .tooltip("缩小"),
            )
            .child(
                action(
                    cx,
                    "zoom-fit",
                    format!("{}%", (self.zoom * 100.).round()),
                    |this, _, cx| {
                        this.zoom = 1.;
                        cx.notify();
                    },
                )
                .ghost()
                .tooltip("适合窗口"),
            )
            .child(
                action(cx, "zoom-in", "+", |this, _, cx| {
                    this.zoom = (this.zoom + 0.1).min(2.);
                    cx.notify();
                })
                .ghost()
                .tooltip("放大"),
            )
    }

    fn assets(&self, cx: &Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let internal = column()
            .w_full()
            .max_w(px(1050.))
            .gap_4()
            .child(
                row()
                    .child(
                        column()
                            .gap_1()
                            .flex_1()
                            .child(div().text_size(px(24.)).font_semibold().child("素材库"))
                            .child(note(format!("{} 项素材", self.doc.assets.len()), p)),
                    )
                    .child(
                        action(cx, "import-media", "导入媒体", |this, window, cx| {
                            this.request_file(FileAction::ImportMedia, window, cx);
                        })
                        .primary()
                        .disabled(self.busy()),
                    ),
            )
            .when(self.doc.assets.is_empty(), |main| {
                main.child(
                    column()
                        .p_6()
                        .gap_2()
                        .bg(p.panel)
                        .rounded_lg()
                        .child(title("素材库为空"))
                        .child(note("导入图片、GIF 或视频后，可添加到任意场景。", p)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .children(self.doc.assets.iter().map(|asset| {
                        let a = asset.clone();
                        let still = a.kind == "image";
                        let file = self.backend.store.media().join(&a.file);
                        let name = a.name.clone();
                        let size_label = format!(
                            "{} × {} px{}",
                            a.width,
                            a.height,
                            a.duration
                                .map(|time| format!(" · {time:.1} 秒"))
                                .unwrap_or_default()
                        );
                        column()
                            .id(SharedString::from(format!("asset:{}", a.id)))
                            .w(px(224.))
                            .min_w_0()
                            .bg(p.panel)
                            .border_1()
                            .border_color(p.border)
                            .rounded_lg()
                            .overflow_hidden()
                            .child(
                                div()
                                    .h(px(112.))
                                    .bg(p.stage)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(still, |card| {
                                        card.child(
                                            img(file).size_full().object_fit(ObjectFit::Contain),
                                        )
                                    })
                                    .when(!still, |card| card.child(note("动态媒体", p))),
                            )
                            .child(
                                column()
                                    .p_3()
                                    .gap_2()
                                    .child(div().truncate().font_semibold().child(name))
                                    .child(note(size_label, p))
                                    .child(
                                        action(
                                            cx,
                                            "add-asset",
                                            "添加到场景",
                                            move |this, window, cx| {
                                                let mut layer = Layer::new(if still {
                                                    LayerKind::Image
                                                } else {
                                                    LayerKind::Video
                                                });
                                                layer.name = a.name.chars().take(150).collect();
                                                layer.asset_id = Some(a.id.clone());
                                                let max = this
                                                    .doc
                                                    .active_scene()
                                                    .width
                                                    .min(this.doc.active_scene().height)
                                                    as f32
                                                    * 0.75;
                                                let scale = (max
                                                    / a.width.max(a.height).max(1) as f32)
                                                    .min(1.);
                                                layer.width = (a.width as f32 * scale).max(4.);
                                                layer.height = (a.height as f32 * scale).max(4.);
                                                this.add_layer(layer, window, cx);
                                            },
                                        )
                                        .disabled(self.busy()),
                                    ),
                            )
                    })),
            );
        column()
            .id("asset-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .items_center()
            .p_6()
            .child(internal)
    }
}

fn brand_mark(palette: Palette) -> impl IntoElement {
    gpui_kit::canvas(
        |bounds, _, _| bounds,
        move |_, bounds, window, _| {
            let at = |x, y| bounds.origin + point(px(x), px(y));
            let mut hull = PathBuilder::fill();
            hull.move_to(at(0., 10.));
            hull.line_to(at(23., 10.));
            hull.line_to(at(18., 17.));
            hull.line_to(at(5., 17.));
            hull.close();
            if let Ok(hull) = hull.build() {
                window.paint_path(hull, palette.accent);
            }
            window.paint_quad(fill(
                gpui_kit::Bounds::new(at(7., 6.), size(px(12.), px(4.))),
                palette.accent,
            ));
            window.paint_quad(fill(
                gpui_kit::Bounds::new(at(10., 2.), size(px(6.), px(4.))),
                palette.accent,
            ));
            let mut wave = PathBuilder::stroke(px(1.25));
            wave.move_to(at(1., 20.));
            wave.line_to(at(5., 19.));
            wave.line_to(at(9., 20.));
            wave.line_to(at(13., 19.));
            wave.line_to(at(17., 20.));
            wave.line_to(at(21., 19.));
            if let Ok(wave) = wave.build() {
                window.paint_path(wave, palette.accent);
            }
        },
    )
    .w(px(23.))
    .h(px(21.))
}

fn components() -> [(LayerKind, &'static str, &'static str); 10] {
    use LayerKind::*;
    [
        (Text, "T", "文字与动态参数"),
        (Clock, "◷", "本地时间"),
        (Sensor, "≋", "Afterburner 传感器"),
        (Deepseek, "◇", "DeepSeek 账户参数"),
        (AgentStatus, "●", "本机 AI 会话状态"),
        (Bar, "━", "进度条"),
        (Rect, "□", "矩形与毛玻璃"),
        (Circle, "○", "圆形"),
        (Image, "▧", "静态图片"),
        (Video, "▷", "视频或 GIF"),
    ]
}
