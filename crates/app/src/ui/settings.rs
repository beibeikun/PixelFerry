use super::{controls::*, *};
use gpui_kit::component::{
    button::ButtonVariants,
    input::{Input, InputState, Textarea, TextareaState},
    Disableable, Selectable, Sizable,
};

pub(super) struct Calendar {
    dates: Entity<TextareaState>,
    years: Entity<InputState>,
}

impl Studio {
    pub(super) fn settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let busy = self.busy();
        let panel = match self.settings_tab {
            SettingsTab::Application => self.app_settings(cx),
            SettingsTab::Account => self.account(window, cx),
            SettingsTab::Calendar => self.calendar(window, cx),
            SettingsTab::Integrations => self.integration_panel(cx),
        };
        let tabs = [
            ("应用", SettingsTab::Application),
            ("DeepSeek", SettingsTab::Account),
            ("峰谷日历", SettingsTab::Calendar),
            ("状态接入", SettingsTab::Integrations),
        ];
        column()
            .id("settings-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_6()
            .items_center()
            .child(
                column()
                    .w_full()
                    .max_w(px(800.))
                    .gap_4()
                    .child(div().text_size(px(24.)).font_semibold().child("设置"))
                    .child(row().gap_2().children(tabs.into_iter().enumerate().map(
                        |(i, (label, tab))| {
                            action(cx, ("settings", i), label, move |this, _, cx| {
                                this.settings_tab = tab;
                                this.integrations_due = Instant::now();
                                cx.notify();
                            })
                            .ghost()
                            .selected(self.settings_tab == tab)
                            .disabled(busy)
                        },
                    )))
                    .child(
                        panel
                            .bg(p.panel)
                            .p_5()
                            .rounded_lg()
                            .border_1()
                            .border_color(p.border),
                    ),
            )
    }

    fn app_settings(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        let busy = self.busy();
        column()
            .gap_4()
            .child(title("外观和启动"))
            .child(toggle(
                cx,
                "theme",
                "浅色主题",
                self.preferences.light,
                busy,
                |this, light, _, cx| {
                    this.request_operation(Operation::Theme(Preferences { light }), cx);
                },
            ))
            .child(toggle(
                cx,
                "autostart",
                "登录 Windows 后启动",
                self.doc.settings.auto_start,
                busy,
                |this, value, _, cx| {
                    this.edit(false, cx, |doc| doc.settings.auto_start = value);
                },
            ))
            .child(note(
                "关闭窗口后收起到托盘，屏幕继续播放。完全退出会停止设备输出。",
                p,
            ))
            .child(
                row()
                    .gap_2()
                    .child(
                        action(cx, "legacy", "迁移旧版数据", |this, window, cx| {
                            this.request_file(FileAction::Migrate, window, cx);
                        })
                        .outline()
                        .disabled(busy),
                    )
                    .child(
                        action(cx, "exit-app", "完全退出", |this, _, cx| {
                            this.request_quit(cx)
                        })
                        .ghost()
                        .disabled(busy),
                    ),
            )
            .child(note(format!("PixelFerry {}", env!("CARGO_PKG_VERSION")), p))
    }

    fn account(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let busy = self.busy();
        let key = self.password(window, cx);
        let snapshot = &self.snapshot.data.deepseek;
        let state = if snapshot.status == "ok" {
            "已连接"
        } else if snapshot.configured {
            "连接待检查"
        } else {
            "尚未配置"
        };
        let summary = pixelferry_services::deepseek::text(
            "summary",
            snapshot,
            &self.doc.deepseek,
            pixelferry_services::now(),
        );
        column()
            .gap_4()
            .child(
                row()
                    .gap_3()
                    .child(title("DeepSeek 账户"))
                    .child(note(state, p)),
            )
            .child(
                div()
                    .whitespace_normal()
                    .text_size(px(14.))
                    .p_3()
                    .bg(p.raised)
                    .rounded_md()
                    .child(summary),
            )
            .when_some(snapshot.error.clone(), |col, message| {
                col.child(div().text_color(p.error).child(message))
            })
            .when_some(snapshot.statistics_error.clone(), |col, message| {
                col.child(note(message, p))
            })
            .child(
                column()
                    .gap_1()
                    .child(note("API Key", p))
                    .child(Input::new(&key).small().disabled(busy)),
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        action(
                            cx,
                            "account-connect",
                            "保存并连接",
                            move |this, window, cx| {
                                let value = key.read(cx).value().trim().to_owned();
                                if value.is_empty() {
                                    this.form_error("请输入 DeepSeek API Key", cx);
                                    return;
                                }
                                key.update(cx, |state, cx| state.set_value("", window, cx));
                                this.request_operation(
                                    Operation::Runtime(Request::SetKey(value)),
                                    cx,
                                );
                            },
                        )
                        .primary()
                        .disabled(busy),
                    )
                    .child(
                        action(cx, "account-refresh", "刷新", |this, _, cx| {
                            this.request_operation(Operation::Runtime(Request::Refresh), cx);
                        })
                        .outline()
                        .disabled(busy),
                    )
                    .child(
                        action(cx, "account-remove", "移除密钥", |this, _, cx| {
                            this.request_operation(Operation::Runtime(Request::ClearKey), cx);
                        })
                        .ghost()
                        .disabled(busy || !snapshot.configured),
                    ),
            )
            .child(choose(
                cx,
                "account-currency",
                "显示币种",
                &self.doc.deepseek.currency,
                options(&[("CNY", "人民币 · CNY"), ("USD", "美元 · USD")]),
                busy,
                p,
                |this, value, _, cx| {
                    this.edit(false, cx, |doc| doc.deepseek.currency = value);
                },
            ))
            .child(note(
                "密钥保存在 Windows 加密存储中。消费金额按本机观察到的余额变化估算。",
                p,
            ))
    }

    fn calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let busy = self.busy();
        let calendar = self.calendar.get_or_insert_with(|| Calendar {
            dates: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(9)
                    .default_value(self.doc.deepseek.holidays.join("\n"))
            }),
            years: cx.new(|cx| {
                InputState::new(window, cx).default_value(
                    self.doc
                        .deepseek
                        .calendar_years
                        .iter()
                        .map(i32::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            }),
        });
        let dates = calendar.dates.clone();
        let years = calendar.years.clone();
        column()
            .gap_3()
            .child(title("峰谷日历"))
            .child(
                column()
                    .gap_1()
                    .child(note("节假日，每行 YYYY-MM-DD", p))
                    .child(Textarea::new(&dates).disabled(busy)),
            )
            .child(
                column()
                    .gap_1()
                    .child(note("已核对年份，用逗号分隔", p))
                    .child(Input::new(&years).small().disabled(busy)),
            )
            .child(
                action(cx, "calendar-save", "保存日历", move |this, _, cx| {
                    let days: Vec<String> = dates
                        .read(cx)
                        .value()
                        .lines()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    let value = years.read(cx).value();
                    let parsed = value
                        .split([',', '，'])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::parse::<i32>)
                        .collect::<Result<Vec<_>, _>>();
                    match parsed {
                        Ok(years)
                            if days.len() <= 1500
                                && days.iter().all(|day| {
                                    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok_and(
                                        |date| date.format("%Y-%m-%d").to_string() == *day,
                                    )
                                })
                                && years.iter().all(|year| (2026..=2100).contains(year)) =>
                        {
                            if this.edit(false, cx, |doc| {
                                doc.deepseek.holidays = days;
                                doc.deepseek.calendar_years = years;
                            }) {
                                this.save.flush();
                                this.notice = "日历已更新".into();
                            }
                        }
                        _ => this.form_error("日期或年份格式无效", cx),
                    }
                })
                .primary()
                .disabled(busy),
            )
            .child(note("峰谷时段按北京时间计算。未核对的年份会提示。", p))
    }

    fn integration_panel(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        let busy = self.busy();
        column()
            .gap_3()
            .child(
                row()
                    .child(div().flex_1().child(title("AI 状态接入")))
                    .child(
                        action(cx, "check-integrations", "检查", |this, _, cx| {
                            this.integrations_due = Instant::now();
                            cx.notify();
                        })
                        .outline()
                        .disabled(busy),
                    ),
            )
            .child(note(
                "汇总本机应用的会话状态和数量。Codex Hooks 配置后需在 Codex 中审阅并信任。",
                p,
            ))
            .when(self.integrations.is_empty(), |panel| {
                panel.child(note("正在检测本地应用…", p))
            })
            .children(self.integrations.iter().map(|item| {
                let source = item.source;
                let color = match item.status.as_str() {
                    "running" | "idle" => p.accent,
                    "waiting" | "awaiting" => p.warning,
                    "disconnected" => p.error,
                    _ => p.muted,
                };
                column()
                    .gap_2()
                    .p_4()
                    .border_1()
                    .border_color(p.border)
                    .rounded_md()
                    .bg(p.raised)
                    .child(
                        row()
                            .gap_3()
                            .child(div().flex_1().child(title(source.name())))
                            .child(div().text_color(color).child(agent_state(&item.status))),
                    )
                    .child(note(
                        if item.detected {
                            "已找到应用配置"
                        } else {
                            "尚未找到应用配置"
                        },
                        p,
                    ))
                    .child(note(item.message.clone(), p))
                    .when_some(
                        item.updated_at
                            .and_then(chrono::DateTime::from_timestamp_millis),
                        |card, time| {
                            card.child(note(
                                format!(
                                    "最近更新 {}",
                                    time.with_timezone(&chrono::Local).format("%H:%M:%S")
                                ),
                                p,
                            ))
                        },
                    )
                    .child(
                        row()
                            .gap_2()
                            .child(
                                action(
                                    cx,
                                    SharedString::from(format!("connect-agent:{}", source.key())),
                                    if item.configured {
                                        "修复配置"
                                    } else {
                                        "配置接入"
                                    },
                                    move |this, _, cx| {
                                        this.request_operation(
                                            Operation::Integrations(IntegrationAction::Configure(
                                                source,
                                            )),
                                            cx,
                                        );
                                    },
                                )
                                .primary()
                                .disabled(busy || !item.detected),
                            )
                            .child(
                                action(
                                    cx,
                                    SharedString::from(format!("remove-agent:{}", source.key())),
                                    "移除",
                                    move |this, _, cx| {
                                        this.request_operation(
                                            Operation::Integrations(IntegrationAction::Remove(
                                                source,
                                            )),
                                            cx,
                                        );
                                    },
                                )
                                .ghost()
                                .disabled(busy || !item.configured),
                            ),
                    )
            }))
    }
}

fn agent_state(state: &str) -> &'static str {
    match state {
        "unconfigured" => "等待接入",
        "disabled" => "接入已禁用",
        "awaiting" => "等待接入事件",
        "notRunning" => "未启动",
        "disconnected" => "连接中断",
        "running" => "工作中",
        "waiting" => "等待操作",
        "idle" => "空闲",
        _ => "状态未知",
    }
}
