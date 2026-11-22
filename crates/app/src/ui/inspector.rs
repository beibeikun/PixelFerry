use super::{
    controls::*,
    devices::{fit_key, fit_options, parse_fit},
    *,
};
use gpui_kit::component::{button::ButtonVariants, Disableable, Selectable};

const HORIZONTAL: &[(&str, &str)] = &[("left", "靠左"), ("center", "居中"), ("right", "靠右")];
const VERTICAL: &[(&str, &str)] = &[("top", "靠上"), ("middle", "居中"), ("bottom", "靠下")];
const METRICS: &[(&str, &str)] = &[
    ("summary", "账户概览"),
    ("balance", "余额"),
    ("today", "今日消费估算"),
    ("total", "累计消费估算"),
    ("period", "峰谷时段"),
];

struct LayerDrag {
    id: String,
    name: String,
}
impl Studio {
    pub(super) fn inspector(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let props = self.inspector_tab == InspectorTab::Properties;
        let view = if self.output_mode {
            self.output_settings(window, cx).into_any_element()
        } else if !props {
            self.layer_list(cx).into_any_element()
        } else {
            let selected: Vec<_> = self
                .doc
                .active_scene()
                .layers
                .iter()
                .filter(|l| self.selected.contains(&l.id))
                .cloned()
                .collect();
            match selected.as_slice() {
                [layer] => self.layer_props(layer, window, cx).into_any_element(),
                [] => self.scene_props(window, cx).into_any_element(),
                _ => section("多选", p)
                    .child(note(format!("已选择 {} 个图层", selected.len()), p))
                    .child(self.alignment(cx))
                    .child(
                        action(
                            cx,
                            "remove-selected",
                            "删除选中的未锁定图层",
                            |this, _, cx| this.delete_layers(cx),
                        )
                        .disabled(self.busy()),
                    )
                    .into_any_element(),
            }
        };
        column()
            .min_h_0()
            .w(px(288.))
            .flex_none()
            .bg(p.panel)
            .border_l_1()
            .border_color(p.border)
            .child(
                row()
                    .h(px(52.))
                    .flex_none()
                    .border_b_1()
                    .border_color(p.border)
                    .px_3()
                    .gap_1()
                    .when(self.output_mode, |bar| bar.child(title("输出设置")))
                    .when(!self.output_mode, |bar| {
                        bar.child(
                            action(cx, "props-tab", "属性", |this, _, cx| {
                                this.inspector_tab = InspectorTab::Properties;
                                cx.notify();
                            })
                            .ghost()
                            .selected(props),
                        )
                        .child(
                            action(cx, "layers-tab", "图层", |this, _, cx| {
                                this.inspector_tab = InspectorTab::Layers;
                                cx.notify();
                            })
                            .ghost()
                            .selected(!props),
                        )
                        .child(div().flex_1())
                        .child(note(
                            format!("{} 图层", self.doc.active_scene().layers.len()),
                            p,
                        ))
                    }),
            )
            .child(
                column()
                    .id("inspector-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3()
                    .gap_3()
                    .child(view),
            )
    }

    fn scene_props(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let scene = self.doc.active_scene().clone();
        let id = &scene.id;
        let busy = self.busy();
        let name = self.text_field(
            window,
            cx,
            format!("{id}:name"),
            "场景名称",
            scene.name,
            busy,
            |this, text, _, cx| {
                this.edit(true, cx, |doc| {
                    doc.active_scene_mut().name = text.trim().to_owned()
                });
            },
        );
        let width = self.text_field(
            window,
            cx,
            format!("{id}:width"),
            "宽度",
            scene.width.to_string(),
            busy,
            |this, text, _, cx| match text.parse() {
                Ok(value) => {
                    this.edit(true, cx, |doc| doc.active_scene_mut().width = value);
                }
                Err(_) => this.form_error("宽度必须是整数", cx),
            },
        );
        let height = self.text_field(
            window,
            cx,
            format!("{id}:height"),
            "高度",
            scene.height.to_string(),
            busy,
            |this, text, _, cx| match text.parse() {
                Ok(value) => {
                    this.edit(true, cx, |doc| doc.active_scene_mut().height = value);
                }
                Err(_) => this.form_error("高度必须是整数", cx),
            },
        );
        let color = self.text_field(
            window,
            cx,
            format!("{id}:fill"),
            "背景颜色 (#RRGGBB)",
            scene.background,
            busy,
            |this, text, _, cx| {
                this.edit(true, cx, |doc| {
                    doc.active_scene_mut().background = text.trim().to_owned()
                });
            },
        );
        column()
            .gap_4()
            .child(
                section("画布设置", p)
                    .child(name)
                    .child(
                        row()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(width))
                            .child(div().flex_1().min_w_0().child(height)),
                    )
                    .child(color)
                    .child(
                        row()
                            .gap_2()
                            .child(
                                action(cx, "copy-scene", "复制场景", |this, _, cx| {
                                    this.copy_scene(cx)
                                })
                                .outline()
                                .disabled(busy || self.doc.scenes.len() >= MAX_SCENES),
                            )
                            .child(
                                action(cx, "remove-scene", "删除场景", |this, _, cx| {
                                    this.remove_scene(cx)
                                })
                                .ghost()
                                .disabled(busy || self.doc.scenes.len() <= 1),
                            ),
                    ),
            )
            .child(self.output_settings(window, cx))
    }

    fn copy_scene(&mut self, cx: &mut Context<Self>) {
        if self.edit(true, cx, |doc| {
            let mut scene = doc.active_scene().clone();
            scene.id = SceneId(new_id());
            while scene.name.len() > 390 {
                scene.name.pop();
            }
            scene.name.push_str(" 副本");
            for layer in &mut scene.layers {
                layer.id = new_id();
            }
            doc.active_scene_id = scene.id.clone();
            doc.scenes.push(scene);
        }) {
            self.selected.clear();
            self.thumbnail_scroll
                .scroll_to_item(self.doc.scenes.len() - 1);
        }
    }

    fn remove_scene(&mut self, cx: &mut Context<Self>) {
        if self.doc.scenes.len() <= 1 {
            return;
        }
        if self.edit(true, cx, |doc| {
            let id = doc.active_scene_id.clone();
            if let Some(index) = doc.scenes.iter().position(|scene| scene.id == id) {
                doc.scenes.remove(index);
                let next = doc.scenes[index.min(doc.scenes.len() - 1)].id.clone();
                for binding in &mut doc.bindings {
                    if binding.scene_id == id {
                        binding.scene_id = next.clone();
                    }
                }
                doc.active_scene_id = next;
            }
        }) {
            self.selected.clear();
        }
    }

    pub(super) fn patch_layer(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Layer),
    ) -> bool {
        self.edit(true, cx, |doc| {
            if let Some(layer) = doc
                .active_scene_mut()
                .layers
                .iter_mut()
                .find(|layer| layer.id == id)
            {
                change(layer);
            }
        })
    }

    fn layer_props(&mut self, layer: &Layer, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let locked = self.busy() || layer.locked;
        let busy = self.busy();
        macro_rules! field {
            ($name:literal, $prop:ident, $value:expr, $parse:expr) => {{
                let id = layer.id.clone();
                self.text_field(
                    window,
                    cx,
                    format!("{id}:{}", stringify!($prop)),
                    $name,
                    $value,
                    locked,
                    move |this, text, _, cx| match ($parse)(&text) {
                        Some(value) => {
                            this.patch_layer(&id, cx, |l| l.$prop = value);
                        }
                        None => this.form_error(concat!($name, "格式无效"), cx),
                    },
                )
            }};
        }
        macro_rules! number {
            ($name:literal, $prop:ident) => {
                field!($name, $prop, compact(layer.$prop as f64), |text: &str| text
                    .trim()
                    .parse()
                    .ok())
            };
        }
        macro_rules! choice {
            ($name:literal, $prop:ident, $value:expr, $items:expr, $map:expr) => {{
                let id = layer.id.clone();
                choose(
                    cx,
                    stringify!($prop),
                    $name,
                    $value,
                    $items,
                    locked,
                    p,
                    move |this, value, _, cx| {
                        this.patch_layer(&id, cx, |l| l.$prop = ($map)(value));
                    },
                )
            }};
        }
        macro_rules! flag {
            ($label:literal, $prop:ident, $disabled:expr) => {{
                let id = layer.id.clone();
                toggle(
                    cx,
                    stringify!($prop),
                    $label,
                    layer.$prop,
                    $disabled,
                    move |this, value, _, cx| {
                        this.patch_layer(&id, cx, |l| l.$prop = value);
                    },
                )
            }};
        }

        let info = section(layer.kind.label(), p)
            .child(field!(
                "图层名称",
                name,
                layer.name.clone(),
                |text: &str| Some(text.trim().to_owned())
            ))
            .child(pair(number!("X", x), number!("Y", y)))
            .child(pair(number!("宽度", width), number!("高度", height)))
            .child(pair(
                number!("旋转角度", rotation),
                field!(
                    "不透明度 %",
                    opacity,
                    compact((layer.opacity * 100.) as f64),
                    |text: &str| text.trim().parse::<f32>().ok().map(|value| value / 100.)
                ),
            ))
            .child(
                row()
                    .gap_3()
                    .child(flag!("显示", visible, busy))
                    .child(flag!("锁定", locked, busy)),
            );

        let mut kind = section("内容与样式", p);
        if matches!(
            layer.kind,
            LayerKind::Text
                | LayerKind::Sensor
                | LayerKind::Deepseek
                | LayerKind::AgentStatus
                | LayerKind::Clock
        ) {
            kind = kind
                .child(field!(
                    "字体",
                    font_family,
                    layer.font_family.clone(),
                    |s: &str| Some(s.trim().to_owned())
                ))
                .child(pair(
                    number!("字号", font_size),
                    column()
                        .justify_end()
                        .pb_1()
                        .child(flag!("粗体", bold, locked)),
                ))
                .child(pair(
                    choice!("水平对齐", align, &layer.align, options(HORIZONTAL), |s| s),
                    choice!(
                        "垂直对齐",
                        vertical_align,
                        &layer.vertical_align,
                        options(VERTICAL),
                        |s| s
                    ),
                ));
        }
        if !matches!(layer.kind, LayerKind::Image | LayerKind::Video) {
            kind = kind.child(field!(
                "颜色 (#RRGGBB)",
                color,
                layer.color.clone(),
                |s: &str| Some(s.trim().to_owned())
            ));
        }
        match layer.kind {
            LayerKind::Text | LayerKind::Sensor | LayerKind::Deepseek => {
                let id = layer.id.clone();
                let label = if layer.kind == LayerKind::Text {
                    "编辑文字与参数"
                } else {
                    "转换为混排文字"
                };
                kind = kind.child(
                    action(cx, "rich-edit", label, move |this, window, cx| {
                        this.open_rich(&id, window, cx);
                    })
                    .primary()
                    .disabled(
                        locked || (layer.kind == LayerKind::Sensor && layer.sensor_id.is_none()),
                    ),
                );
                if layer.kind == LayerKind::Deepseek {
                    kind = kind.child(choice!(
                        "显示内容",
                        deepseek_metric,
                        &layer.deepseek_metric,
                        options(METRICS),
                        |s| s
                    ));
                }
            }
            LayerKind::Bar => {
                kind = kind
                    .child(field!(
                        "进度条底色",
                        bar_background,
                        layer.bar_background.clone(),
                        |s: &str| Some(s.trim().to_owned())
                    ))
                    .child(choice!(
                        "进度来源",
                        bar_source,
                        &layer.bar_source,
                        options(&[
                            ("sensor", "Afterburner 传感器"),
                            ("deepseek-period", "DeepSeek 峰谷时段")
                        ]),
                        |s| s
                    ));
                if layer.bar_source == "sensor" {
                    kind = kind.child(pair(number!("最小值", min), number!("最大值", max)));
                } else {
                    kind = kind.child(choice!(
                        "进度方向",
                        bar_direction,
                        &layer.bar_direction,
                        options(&[("elapsed", "已过时间"), ("remaining", "剩余时间")]),
                        |s| s
                    ));
                }
            }
            LayerKind::Image | LayerKind::Video => {
                let asset_kind = if layer.kind == LayerKind::Image {
                    "image"
                } else {
                    "video"
                };
                let assets = std::iter::once((String::new(), "未绑定素材".into()))
                    .chain(
                        self.doc
                            .assets
                            .iter()
                            .filter(|a| a.kind == asset_kind)
                            .map(|a| (a.id.clone(), a.name.clone())),
                    )
                    .collect();
                kind = kind
                    .child(choice!(
                        "素材",
                        asset_id,
                        layer.asset_id.as_deref().unwrap_or(""),
                        assets,
                        non_empty
                    ))
                    .child(choice!(
                        "填充方式",
                        fit,
                        fit_key(layer.fit),
                        fit_options(),
                        |s: String| parse_fit(&s)
                    ));
            }
            LayerKind::AgentStatus => {
                let status = layer.agent_status.clone().unwrap_or_default();
                let source = layer.id.clone();
                let counts = layer.id.clone();
                kind = kind
                    .child(choose(
                        cx,
                        "agent-source",
                        "状态来源",
                        &status.source,
                        options(&[
                            ("both", "DeepSeekHarness 与 Codex"),
                            ("dsh", "DeepSeekHarness"),
                            ("codex", "Codex"),
                        ]),
                        locked,
                        p,
                        move |this, value, _, cx| {
                            this.patch_layer(&source, cx, |l| {
                                l.agent_status.get_or_insert_with(Default::default).source = value
                            });
                        },
                    ))
                    .child(toggle(
                        cx,
                        "agent-counts",
                        "显示任务数量",
                        status.show_counts,
                        locked,
                        move |this, value, _, cx| {
                            this.patch_layer(&counts, cx, |l| {
                                l.agent_status
                                    .get_or_insert_with(Default::default)
                                    .show_counts = value
                            });
                        },
                    ))
                    .child(
                        action(cx, "open-integrations", "状态接入", |this, _, cx| {
                            this.route = Route::Settings;
                            this.settings_tab = SettingsTab::Integrations;
                            this.integrations_due = Instant::now();
                            cx.notify();
                        })
                        .outline()
                        .disabled(busy),
                    );
            }
            _ => {}
        }
        if layer.kind == LayerKind::Sensor {
            let id = layer.id.clone();
            kind = kind.child(toggle(
                cx,
                "sensor-integer",
                "显示整数",
                layer.text == "integer",
                locked,
                move |this, value, _, cx| {
                    this.patch_layer(&id, cx, |layer| {
                        layer.text = if value {
                            "integer".into()
                        } else {
                            String::new()
                        }
                    });
                },
            ));
        }
        if layer.kind == LayerKind::Sensor
            || (layer.kind == LayerKind::Bar && layer.bar_source == "sensor")
        {
            let sensors = std::iter::once((String::new(), "未绑定传感器".into()))
                .chain(self.snapshot.data.sensors.iter().map(|s| {
                    (
                        s.id.clone(),
                        format!("{} · {} {}", s.name, s.device, s.unit),
                    )
                }))
                .collect();
            let id = layer.id.clone();
            kind = kind.child(self.search_field(
                window,
                cx,
                format!("{id}:sensor"),
                "传感器",
                Some(layer.sensor_id.as_deref().unwrap_or("")),
                sensors,
                locked,
                move |this, value, _, cx| {
                    this.patch_layer(&id, cx, |layer| layer.sensor_id = non_empty(value));
                },
            ));
            if let Some(error) = &self.snapshot.data.sensor_error {
                kind = kind.child(note(error.clone(), p));
            }
        }
        if matches!(layer.kind, LayerKind::Rect | LayerKind::Circle) {
            kind = kind.child(flag!("毛玻璃", glass, locked));
            if layer.kind == LayerKind::Rect {
                kind = kind.child(number!("圆角", corner_radius));
            }
            if layer.glass {
                kind = kind.child(number!("背景模糊", glass_blur)).child(field!(
                    "着色强度 %",
                    glass_tint_opacity,
                    compact((layer.glass_tint_opacity * 100.) as f64),
                    |s: &str| s.parse::<f32>().ok().map(|n| n / 100.)
                ));
            }
        }
        let up = layer.id.clone();
        let down = layer.id.clone();
        column()
            .gap_4()
            .child(info)
            .child(kind)
            .child(self.alignment(cx))
            .child(
                row()
                    .gap_2()
                    .child(
                        action(cx, "layer-up", "上移", move |this, _, cx| {
                            this.move_layer(&up, 1, cx)
                        })
                        .outline()
                        .disabled(busy),
                    )
                    .child(
                        action(cx, "layer-down", "下移", move |this, _, cx| {
                            this.move_layer(&down, -1, cx)
                        })
                        .outline()
                        .disabled(busy),
                    ),
            )
            .child(
                action(cx, "remove-layer", "删除组件", |this, _, cx| {
                    this.delete_layers(cx)
                })
                .ghost()
                .disabled(locked),
            )
            .child(self.output_settings(window, cx))
    }

    fn alignment(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        section("画布对齐", p).child(
            row()
                .gap_2()
                .child(
                    action(cx, "align-x", "水平居中", |this, _, cx| {
                        this.align_selection(true, cx)
                    })
                    .outline()
                    .disabled(self.busy()),
                )
                .child(
                    action(cx, "align-y", "垂直居中", |this, _, cx| {
                        this.align_selection(false, cx)
                    })
                    .outline()
                    .disabled(self.busy()),
                ),
        )
    }

    fn align_selection(&mut self, horizontal: bool, cx: &mut Context<Self>) {
        let ids = self.selected.clone();
        self.edit(true, cx, |doc| {
            let scene = doc.active_scene_mut();
            let mut selected = scene
                .layers
                .iter_mut()
                .filter(|l| !l.locked && ids.contains(&l.id))
                .collect::<Vec<_>>();
            if selected.is_empty() {
                return;
            }
            let bounds =
                union_bounds(&selected.iter().map(|l| layer_bounds(l)).collect::<Vec<_>>());
            for layer in &mut selected {
                if horizontal {
                    layer.x += (scene.width as f32 - bounds.width) / 2. - bounds.x;
                } else {
                    layer.y += (scene.height as f32 - bounds.height) / 2. - bounds.y;
                }
            }
        });
    }

    fn move_layer(&mut self, id: &str, delta: isize, cx: &mut Context<Self>) {
        self.edit(true, cx, |doc| {
            let layers = &mut doc.active_scene_mut().layers;
            if let Some(from) = layers.iter().position(|l| l.id == id) {
                if let Some(to) = from
                    .checked_add_signed(delta)
                    .filter(|&to| to < layers.len())
                {
                    layers.swap(from, to);
                }
            }
        });
    }

    fn layer_list(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        column()
            .gap_2()
            .when(self.doc.active_scene().layers.is_empty(), |list| {
                list.child(note("当前场景没有图层", p))
            })
            .children(self.doc.active_scene().layers.iter().rev().map(|layer| {
                let id = layer.id.clone();
                let select = id.clone();
                let drop = id.clone();
                let lock = id.clone();
                let show = id.clone();
                let visible = layer.visible;
                let locked = layer.locked;
                let active = self.selected.contains(&id);
                row()
                    .id(SharedString::from(format!("layer:{id}")))
                    .px_2()
                    .py_1()
                    .gap_1()
                    .rounded_md()
                    .bg(if active { p.selected } else { p.raised })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.modifiers().shift || event.modifiers().control {
                            if !this.selected.remove(&select) {
                                this.selected.insert(select.clone());
                            }
                        } else {
                            this.selected = BTreeSet::from([select.clone()]);
                        }
                        this.canvas_focus.focus(window, cx);
                        cx.notify();
                    }))
                    .when(!self.busy(), |row| {
                        row.on_drag(
                            LayerDrag {
                                id,
                                name: layer.name.clone(),
                            },
                            move |drag, _, _, cx| {
                                cx.new(|_| DragPreview {
                                    label: drag.name.clone(),
                                    palette: p,
                                })
                            },
                        )
                        .on_drop(cx.listener(
                            move |this, dragged: &LayerDrag, _, cx| {
                                if dragged.id == drop {
                                    return;
                                }
                                this.edit(true, cx, |doc| {
                                    let layers = &mut doc.active_scene_mut().layers;
                                    if let (Some(from), Some(to)) = (
                                        layers.iter().position(|l| l.id == dragged.id),
                                        layers.iter().position(|l| l.id == drop),
                                    ) {
                                        let layer = layers.remove(from);
                                        layers.insert(to, layer);
                                    }
                                });
                            },
                        ))
                    })
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(layer.name.clone()))
                            .child(note(layer.kind.label(), p)),
                    )
                    .child(
                        action(
                            cx,
                            "visibility",
                            if visible { "显示" } else { "隐藏" },
                            move |this, _, cx| {
                                this.patch_layer(&show, cx, |l| l.visible = !l.visible);
                            },
                        )
                        .ghost()
                        .disabled(self.busy())
                        .tooltip("切换显示"),
                    )
                    .child(
                        action(
                            cx,
                            "lock",
                            if locked { "解锁" } else { "锁定" },
                            move |this, _, cx| {
                                this.patch_layer(&lock, cx, |l| l.locked = !l.locked);
                            },
                        )
                        .ghost()
                        .disabled(self.busy())
                        .tooltip("切换锁定"),
                    )
            }))
    }
}

fn pair(left: impl IntoElement, right: impl IntoElement) -> Div {
    row()
        .items_end()
        .gap_2()
        .child(div().flex_1().min_w_0().child(left))
        .child(div().flex_1().min_w_0().child(right))
}

fn non_empty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

fn compact(value: f64) -> String {
    let value = format!("{value:.3}");
    value.trim_end_matches('0').trim_end_matches('.').to_owned()
}
