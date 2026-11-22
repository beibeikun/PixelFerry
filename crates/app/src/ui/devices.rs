use super::{controls::*, *};
use gpui_kit::component::{button::ButtonVariants, Disableable, Selectable};

impl Studio {
    pub(super) fn selected_screen(&self) -> Option<(&DeviceDescriptor, &ScreenDescriptor)> {
        let (device, screen) = self.target.as_ref()?;
        let device = self
            .snapshot
            .devices
            .iter()
            .find(|item| &item.id == device)?;
        let screen = device.screens.iter().find(|item| &item.id == screen)?;
        Some((device, screen))
    }

    fn binding(&self, target: &Target) -> Option<&OutputBinding> {
        self.doc
            .bindings
            .iter()
            .find(|b| b.device_id == target.0 && b.screen_id == target.1)
    }

    fn bind(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        if self.binding(&target).is_none() {
            let (device_id, screen_id) = target.clone();
            self.edit(true, cx, |doc| {
                doc.bindings.push(OutputBinding {
                    device_id,
                    screen_id,
                    scene_id: doc.active_scene_id.clone(),
                    fit: Fit::Contain,
                    settings: doc.settings.clone(),
                })
            });
        }
        self.pick_target(target, window, cx);
    }

    fn change_binding(
        &mut self,
        target: &Target,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut OutputBinding),
    ) {
        self.edit(true, cx, |doc| {
            if let Some(binding) = doc
                .bindings
                .iter_mut()
                .find(|b| b.device_id == target.0 && b.screen_id == target.1)
            {
                change(binding);
            }
        });
    }

    pub(super) fn devices(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let count: usize = self
            .snapshot
            .devices
            .iter()
            .map(|device| device.screens.len())
            .sum();
        let disconnected: Vec<_> = self
            .doc
            .bindings
            .iter()
            .filter(|binding| {
                !self.snapshot.devices.iter().any(|d| {
                    d.id == binding.device_id && d.screens.iter().any(|s| s.id == binding.screen_id)
                })
            })
            .collect();
        let list = column()
            .id("device-list")
            .min_w_0()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_4()
            .p_5()
            .child(
                column()
                    .gap_1()
                    .child(div().text_size(px(24.)).font_semibold().child("设备港口"))
                    .child(note(
                        format!(
                            "{count} 块可用屏幕 · {} 项场景绑定",
                            self.doc.bindings.len()
                        ),
                        p,
                    )),
            )
            .when(self.snapshot.devices.is_empty(), |main| {
                main.child(
                    column()
                        .p_5()
                        .bg(p.panel)
                        .rounded_lg()
                        .child(title("暂未检测到 USB 屏幕"))
                        .child(note("连接屏幕后，它会自动出现在这里。", p)),
                )
            })
            .children(
                self.snapshot
                    .devices
                    .iter()
                    .map(|device| self.device_card(device, cx)),
            )
            .when(!disconnected.is_empty(), |main| {
                main.child(
                    section("已断开连接", p).children(disconnected.into_iter().map(|binding| {
                        let target = (binding.device_id.clone(), binding.screen_id.clone());
                        action(
                            cx,
                            SharedString::from(format!("offline:{}:{}", target.0, target.1)),
                            format!("{} · {}", binding.screen_id, binding.device_id),
                            move |this, window, cx| {
                                this.pick_target(target.clone(), window, cx);
                            },
                        )
                        .selected(self.target.as_ref().is_some_and(
                            |key| key.0 == binding.device_id && key.1 == binding.screen_id,
                        ))
                    })),
                )
            });
        let image = self
            .output
            .as_ref()
            .filter(|(target, _)| self.target.as_ref() == Some(target))
            .map(|(_, image)| image.clone());
        let settings = self.output_settings(window, cx);
        let right = column()
            .id("device-details")
            .w(px(360.))
            .flex_none()
            .min_h_0()
            .overflow_y_scroll()
            .bg(p.panel)
            .border_l_1()
            .border_color(p.border)
            .p_4()
            .gap_4()
            .child(title("输出预览"))
            .child(
                div()
                    .h(px(200.))
                    .flex_none()
                    .bg(p.stage)
                    .rounded_lg()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(image.is_none(), |face| face.child(note("等待设备画面", p)))
                    .when_some(image, |face, image| {
                        face.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    }),
            )
            .child(settings);
        div().flex().flex_1().min_h_0().child(list).child(right)
    }

    fn device_card(&self, device: &DeviceDescriptor, cx: &Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let status = self
            .snapshot
            .statuses
            .iter()
            .find(|s| s.device_id == device.id);
        let (state, color) = match status.map(|s| s.state.as_str()) {
            Some("connected") => ("输出中", p.accent),
            Some("connecting") => ("连接中", p.warning),
            Some("error") => ("连接异常", p.error),
            Some("disconnected") => ("已断开", p.warning),
            _ => ("待绑定", p.muted),
        };
        let id = device.id.clone();
        column()
            .id(SharedString::from(format!("device:{}", id)))
            .p_4()
            .gap_3()
            .bg(p.panel)
            .border_1()
            .border_color(p.border)
            .rounded_lg()
            .child(
                row()
                    .gap_3()
                    .child(
                        column()
                            .flex_1()
                            .gap_1()
                            .child(title(device.name.clone()))
                            .child(note(
                                format!(
                                    "{} · {} 块屏幕",
                                    device.serial.as_deref().unwrap_or(&device.adapter),
                                    device.screens.len()
                                ),
                                p,
                            )),
                    )
                    .child(
                        row()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(p.raised)
                            .text_color(color)
                            .child(div().size(px(6.)).rounded_full().bg(color))
                            .child(state),
                    ),
            )
            .when_some(status, |card, status| {
                card.child(note(
                    format!(
                        "{} · {:.1} FPS · {} 帧",
                        status.message, status.fps, status.frames
                    ),
                    p,
                ))
            })
            .children(device.screens.iter().enumerate().map(|(i, screen)| {
                let target = (device.id.clone(), screen.id.clone());
                let bound = self.binding(&target).is_some();
                let selected = self.target.as_ref() == Some(&target);
                let select_target = target.clone();
                let encoding = match screen.encoding {
                    FrameFormat::Jpeg => "JPEG",
                    FrameFormat::Rgba8 => "RGBA8",
                    FrameFormat::Rgb565Le => "RGB565",
                };
                let label = if bound {
                    "查看画面"
                } else if device.requires_confirmation {
                    "确认并绑定"
                } else {
                    "绑定场景"
                };
                row()
                    .id(("screen-row", i))
                    .gap_3()
                    .px_3()
                    .py_2()
                    .bg(if selected { p.selected } else { p.raised })
                    .rounded_md()
                    .child(
                        column()
                            .flex_1()
                            .child(div().font_medium().child(screen.name.clone()))
                            .child(note(
                                format!("{} × {} · {encoding}", screen.width, screen.height),
                                p,
                            )),
                    )
                    .child(
                        action(cx, "screen-settings", "设置", move |this, window, cx| {
                            this.pick_target(select_target.clone(), window, cx);
                        })
                        .ghost()
                        .selected(selected),
                    )
                    .child(
                        action(cx, "screen-bind", label, move |this, window, cx| {
                            if bound {
                                this.pick_target(target.clone(), window, cx);
                                this.route = Route::Studio;
                                this.output_mode = true;
                                this.snapshot_due = Instant::now();
                                cx.notify();
                            } else {
                                this.bind(target.clone(), window, cx);
                            }
                        })
                        .disabled(self.busy()),
                    )
            }))
            .child(
                row().justify_end().child(
                    action(cx, "reconnect", "重新连接", move |this, _, cx| {
                        this.request_operation(
                            Operation::Runtime(Request::Reconnect(id.clone())),
                            cx,
                        );
                    })
                    .ghost()
                    .disabled(self.busy()),
                ),
            )
    }

    pub(super) fn output_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let mut content = section("屏幕输出", p);
        let Some(target) = self.target.clone() else {
            return content.child(note("在设备港口选择一块屏幕。", p));
        };
        let descriptor = self
            .selected_screen()
            .map(|(d, s)| (d.name.clone(), d.requires_confirmation, s.clone()));
        let item_prefix = format!("{}:{}", target.0, target.1);
        let busy = self.busy();
        if let Some((device, _, screen)) = &descriptor {
            content = content.child(
                div()
                    .font_semibold()
                    .child(format!("{device} · {}", screen.name)),
            );
        } else {
            content = content.child(note("上次选择的屏幕尚未连接。", p));
        }
        let Some(binding) = self.binding(&target).cloned() else {
            return if let Some((_, confirmation, _)) = descriptor {
                content.child(
                    action(
                        cx,
                        "bind-current",
                        if confirmation {
                            "确认并绑定当前场景"
                        } else {
                            "绑定当前场景"
                        },
                        move |this, window, cx| this.bind(target.clone(), window, cx),
                    )
                    .primary()
                    .disabled(busy),
                )
            } else {
                content
            };
        };
        let binding_scene = target.clone();
        let binding_fit = target.clone();
        let binding_fps = target.clone();
        content = content
            .child(choose(
                cx,
                "binding-scene",
                "播放场景",
                &binding.scene_id.0,
                self.doc
                    .scenes
                    .iter()
                    .map(|scene| (scene.id.0.clone(), scene.name.clone()))
                    .collect(),
                busy,
                p,
                move |this, value, _, cx| {
                    this.change_binding(&binding_scene, cx, |b| b.scene_id = SceneId(value))
                },
            ))
            .child(choose(
                cx,
                "binding-fit",
                "画面适配",
                fit_key(binding.fit),
                fit_options(),
                busy,
                p,
                move |this, value, _, cx| {
                    this.change_binding(&binding_fit, cx, |b| b.fit = parse_fit(&value))
                },
            ))
            .child(self.text_field(
                window,
                cx,
                format!("{item_prefix}:fps"),
                "渲染帧率 (1–30)",
                binding.settings.render_fps.to_string(),
                busy,
                move |this, text, _, cx| match text.parse::<u8>() {
                    Ok(value) => {
                        this.change_binding(&binding_fps, cx, |b| b.settings.render_fps = value)
                    }
                    Err(_) => this.form_error("帧率必须是整数", cx),
                },
            ));
        if let Some((_, _, screen)) = descriptor {
            if screen.power {
                let target = target.clone();
                content = content.child(toggle(
                    cx,
                    "output-power",
                    "屏幕开启",
                    binding.settings.power,
                    busy,
                    move |this, value, _, cx| {
                        this.change_binding(&target, cx, |b| b.settings.power = value)
                    },
                ));
            }
            if screen.brightness {
                let target = target.clone();
                content = content.child(self.text_field(
                    window,
                    cx,
                    format!("{item_prefix}:brightness"),
                    "亮度 (0–100%)",
                    binding.settings.brightness.to_string(),
                    busy,
                    move |this, text, _, cx| match text.parse::<u8>() {
                        Ok(value) => {
                            this.change_binding(&target, cx, |b| b.settings.brightness = value)
                        }
                        Err(_) => this.form_error("亮度必须是整数", cx),
                    },
                ));
            }
            if screen.direction {
                let target = target.clone();
                content = content.child(choose(
                    cx,
                    "output-direction",
                    "安装方向",
                    &binding.settings.direction.to_string(),
                    options(&[("0", "0°"), ("1", "90°"), ("2", "180°"), ("3", "270°")]),
                    busy,
                    p,
                    move |this, value, _, cx| {
                        if let Ok(value) = value.parse() {
                            this.change_binding(&target, cx, |b| b.settings.direction = value)
                        }
                    },
                ));
            }
            if screen.encoding == FrameFormat::Jpeg {
                let target = target.clone();
                content = content.child(self.text_field(
                    window,
                    cx,
                    format!("{item_prefix}:quality"),
                    "JPEG 质量 (40–90)",
                    binding.settings.quality.to_string(),
                    busy,
                    move |this, text, _, cx| match text.parse::<u8>() {
                        Ok(value) => {
                            this.change_binding(&target, cx, |b| b.settings.quality = value)
                        }
                        Err(_) => this.form_error("JPEG 质量必须是整数", cx),
                    },
                ));
            }
        }
        content.child(
            action(
                cx,
                "unbind-screen",
                "解除场景绑定",
                move |this, _, cx| {
                    this.edit(true, cx, |doc| {
                        doc.bindings
                            .retain(|b| b.device_id != target.0 || b.screen_id != target.1)
                    });
                },
            )
            .ghost()
            .disabled(busy),
        )
    }
}

pub(super) fn fit_key(fit: Fit) -> &'static str {
    match fit {
        Fit::Contain => "contain",
        Fit::Cover => "cover",
    }
}

pub(super) fn fit_options() -> Vec<(String, String)> {
    options(&[("contain", "等比留边"), ("cover", "居中裁切")])
}

pub(super) fn parse_fit(key: &str) -> Fit {
    if key == "cover" {
        Fit::Cover
    } else {
        Fit::Contain
    }
}
