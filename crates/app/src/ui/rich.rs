use super::{controls::*, *};
use gpui_kit::{
    base::input::{self, InlineToken, InputContent, InputEditsEvent},
    component::{
        button::ButtonVariants,
        input::{InputToken, Textarea, TextareaState},
        Disableable,
    },
};
use std::ops::Range;

const METRICS: &[(&str, &str)] = &[
    ("balance", "余额"),
    ("granted", "赠送余额"),
    ("toppedUp", "充值余额"),
    ("today", "今日消费估算"),
    ("total", "累计消费估算"),
    ("period", "峰谷时段"),
];

#[derive(Clone)]
struct StyledRange {
    range: Range<usize>,
    style: RichStyle,
}

#[derive(Clone)]
struct DraftDocument {
    content: InputContent,
    styles: Vec<StyledRange>,
    tokens: BTreeMap<SharedString, RichRun>,
}

impl DraftDocument {
    fn project(runs: Vec<RichRun>) -> Result<Self> {
        let mut text = String::new();
        let mut styles = vec![];
        let mut tokens = BTreeMap::new();
        let mut spans = vec![];
        for run in runs {
            if let RichRun::Text { text: part, style } = run {
                let start = text.len();
                text.push_str(&part);
                if style != RichStyle::default() && start < text.len() {
                    styles.push(StyledRange {
                        range: start..text.len(),
                        style,
                    });
                }
            } else {
                let id = SharedString::from(new_id());
                let label = display_text(&run);
                let start = text.len();
                text.push_str(&label);
                spans.push((start..text.len(), InlineToken::new(id.clone(), label)));
                tokens.insert(id, run);
            }
        }
        let mut content = InputContent::new(text);
        for (range, token) in spans {
            content = content.with_token(range, token)?;
        }
        Ok(Self {
            content,
            styles,
            tokens,
        })
    }

    fn edits(&mut self, event: &InputEditsEvent, content: InputContent) {
        for (edit, _) in event.edits() {
            let shift = edit.new_end_byte as isize - edit.old_end_byte as isize;
            let inherited = self
                .styles
                .iter()
                .find(|span| span.range.contains(&edit.start_byte))
                .or_else(|| {
                    self.styles
                        .iter()
                        .find(|span| span.range.end == edit.start_byte)
                })
                .map(|span| span.style.clone());
            let mut styles = Vec::with_capacity(self.styles.len() + 1);
            for span in &self.styles {
                let start = span.range.start;
                let end = span.range.end;
                if start < edit.start_byte {
                    styles.push(StyledRange {
                        range: start..end.min(edit.start_byte),
                        style: span.style.clone(),
                    });
                }
                if end > edit.old_end_byte {
                    styles.push(StyledRange {
                        range: start.max(edit.old_end_byte).saturating_add_signed(shift)
                            ..end.saturating_add_signed(shift),
                        style: span.style.clone(),
                    });
                }
            }
            if let Some(style) = inherited.filter(|_| edit.new_end_byte > edit.start_byte) {
                styles.push(StyledRange {
                    range: edit.start_byte..edit.new_end_byte,
                    style,
                });
            }
            styles.sort_by_key(|span| span.range.start);
            self.styles = styles
                .into_iter()
                .fold(Vec::<StyledRange>::new(), |mut merged, span| {
                    if let Some(last) = merged.last_mut().filter(|last| {
                        last.range.end == span.range.start && last.style == span.style
                    }) {
                        last.range.end = span.range.end;
                    } else {
                        merged.push(span);
                    }
                    merged
                });
        }
        self.tokens
            .retain(|id, _| content.tokens().iter().any(|span| span.token().id() == id));
        self.content = content;
    }

    fn runs(&self, range: Range<usize>) -> Vec<RichRun> {
        let source = self.content.text();
        let mut runs = vec![];
        let mut at = range.start;
        for span in self
            .content
            .tokens()
            .iter()
            .filter(|span| span.range().start < range.end && span.range().end > range.start)
        {
            let token = span.range();
            self.text_runs(at..token.start.max(at), &mut runs);
            if let Some(run) = self.tokens.get(span.token().id()) {
                runs.push(run.clone());
            }
            at = token.end;
        }
        if at < range.end && range.end <= source.len() {
            self.text_runs(at..range.end, &mut runs);
        }
        runs
    }

    fn text_runs(&self, range: Range<usize>, out: &mut Vec<RichRun>) {
        let mut at = range.start;
        let source = self.content.text();
        for styled in self
            .styles
            .iter()
            .filter(|span| span.range.start < range.end && span.range.end > range.start)
        {
            let start = styled.range.start.max(range.start);
            let end = styled.range.end.min(range.end);
            if at < start {
                push_text(
                    out,
                    source.get(at..start).unwrap_or(""),
                    RichStyle::default(),
                );
            }
            push_text(
                out,
                source.get(start..end).unwrap_or(""),
                styled.style.clone(),
            );
            at = end;
        }
        if at < range.end {
            push_text(
                out,
                source.get(at..range.end).unwrap_or(""),
                RichStyle::default(),
            );
        }
    }

    fn token_range(&self, id: &SharedString) -> Option<Range<usize>> {
        self.content
            .tokens()
            .iter()
            .find(|span| span.token().id() == id)
            .map(|span| span.range())
    }

    fn reordered(
        &self,
        source: &SharedString,
        target: &SharedString,
    ) -> Option<(Vec<RichRun>, Range<usize>)> {
        if source == target {
            return None;
        }
        let from = self.token_range(source)?;
        let to = self.token_range(target)?;
        let moved = self.runs(from.clone());
        let len = from.len();
        let mut runs = self.runs(0..from.start.min(to.start));
        let start = if from.start < to.start {
            runs.extend(self.runs(from.end..to.end));
            runs.extend(moved);
            to.end - len
        } else {
            runs.extend(moved);
            runs.extend(self.runs(to.start..from.start));
            to.start
        };
        runs.extend(self.runs(from.end.max(to.end)..self.content.text().len()));
        Some((runs, start..start + len))
    }

    fn all(&self) -> RichText {
        RichText {
            version: 1,
            runs: self.runs(0..self.content.text().len()),
        }
    }
}

struct TokenDrag {
    id: SharedString,
    label: String,
}

pub(super) struct Draft {
    pub layer_id: String,
    pub revision: u64,
    pub session: uuid::Uuid,
    input: Entity<TextareaState>,
    doc: DraftDocument,
    range: Range<usize>,
    undo: Vec<(DraftDocument, Range<usize>)>,
    redo: Vec<(DraftDocument, Range<usize>)>,
    _subscriptions: Vec<Subscription>,
}

impl Draft {
    pub fn validated(&self) -> Option<RichText> {
        let rich = self.doc.all();
        rich.validate().ok()?;
        Some(rich)
    }

    fn remember(&mut self) {
        if self.undo.len() >= 100 {
            self.undo.remove(0);
        }
        self.undo.push((self.doc.clone(), self.range.clone()));
        self.redo.clear();
    }

    fn install(
        &mut self,
        doc: DraftDocument,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        self.range = range.clone();
        self.input.update(cx, |input, cx| {
            input.set_value(doc.content.clone(), window, cx);
            input.set_selected_range(range, cx);
        });
        self.doc = doc;
        self.revision += 1;
        cx.notify();
    }

    fn replace(
        &mut self,
        range: Range<usize>,
        runs: Vec<RichRun>,
        keep_selection: bool,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<()> {
        let mut next = self.doc.runs(0..range.start);
        let middle = range.start
            + runs
                .iter()
                .map(|run| display_text(run).len())
                .sum::<usize>();
        next.extend(runs);
        next.extend(self.doc.runs(range.end..self.doc.content.text().len()));
        let doc = DraftDocument::project(next)?;
        doc.all().validate()?;
        self.remember();
        self.install(
            doc,
            if keep_selection {
                range.start..middle
            } else {
                middle..middle
            },
            window,
            cx,
        );
        Ok(())
    }
}

impl Studio {
    pub(super) fn open_rich(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(layer) = self
            .doc
            .active_scene()
            .layers
            .iter()
            .find(|l| l.id == id && !l.locked)
        else {
            return;
        };
        let doc = DraftDocument::project(layer_runs(layer, &self.snapshot.data.sensors));
        let doc = match doc {
            Ok(doc) => doc,
            Err(error) => {
                self.form_error(error.to_string(), cx);
                return;
            }
        };
        let end = doc.content.text().len();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(8)
                .placeholder("输入文字，或在光标处插入动态参数")
        });
        input.update(cx, |input, cx| {
            input.set_value(doc.content.clone(), window, cx);
            input.set_selected_range(end..end, cx);
            input.focus_handle(cx).focus(window, cx);
        });
        let edits = cx.subscribe_in(
            &input,
            window,
            |this, input, edits: &InputEditsEvent, _, cx| {
                let Some(draft) = &mut this.rich else { return };
                if input.entity_id() != draft.input.entity_id() {
                    return;
                }
                let input = input.read(cx);
                let content = input.content();
                let range = input.selected_range();
                if content != draft.doc.content {
                    draft.remember();
                    draft.doc.edits(edits, content);
                    draft.revision += 1;
                    this.editor_due = Instant::now();
                }
                draft.range = range;
                cx.notify();
            },
        );
        let selection = cx.observe_in(&input, window, |this, input, _, cx| {
            if let Some(draft) = &mut this.rich {
                if input.entity_id() != draft.input.entity_id() {
                    return;
                }
                let range = input.read(cx).selected_range();
                if range != draft.range {
                    draft.range = range;
                    cx.notify();
                }
            }
        });
        self.rich = Some(Draft {
            layer_id: id.to_owned(),
            revision: 0,
            session: uuid::Uuid::new_v4(),
            input,
            doc,
            range: end..end,
            undo: vec![],
            redo: vec![],
            _subscriptions: vec![edits, selection],
        });
        self.editor_due = Instant::now();
        cx.notify();
    }

    pub(super) fn close_rich(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rich = None;
        if let Some(old) = self.draft_preview.take() {
            let _ = window.drop_image(old);
        }
        self.canvas_focus.focus(window, cx);
        self.editor_due = Instant::now();
        cx.notify();
    }

    fn apply_rich(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &self.rich else { return };
        let rich = draft.doc.all();
        if let Err(error) = rich.validate() {
            self.form_error(error.to_string(), cx);
            return;
        }
        let id = draft.layer_id.clone();
        let content = rich.runs.iter().map(token_label).collect::<String>();
        if self.patch_layer(&id, cx, |layer| {
            layer.kind = LayerKind::Text;
            layer.text = content;
            layer.rich_text = Some(rich);
        }) {
            self.save.flush();
            self.close_rich(window, cx);
        }
    }

    fn replace_rich(&mut self, runs: Vec<RichRun>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.rich else { return };
        match draft.replace(draft.range.clone(), runs, false, window, cx) {
            Ok(()) => {
                self.editor_due = Instant::now();
                self.error = None;
            }
            Err(error) => self.form_error(error.to_string(), cx),
        }
    }

    fn format_rich(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut RichRun),
    ) {
        let Some(draft) = &mut self.rich else { return };
        let range = draft.range.clone();
        if range.is_empty() {
            return;
        }
        let mut selected = draft.doc.runs(range.clone());
        selected.iter_mut().for_each(change);
        match draft.replace(range, selected, true, window, cx) {
            Ok(()) => {
                self.editor_due = Instant::now();
                self.error = None;
            }
            Err(error) => self.form_error(error.to_string(), cx),
        }
    }

    fn rich_undo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.rich else { return };
        let (from, to) = if redo {
            (&mut draft.redo, &mut draft.undo)
        } else {
            (&mut draft.undo, &mut draft.redo)
        };
        if let Some((doc, range)) = from.pop() {
            to.push((draft.doc.clone(), draft.range.clone()));
            draft.install(doc, range, window, cx);
            self.editor_due = Instant::now();
        }
    }

    fn rich_copy(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &self.rich else { return };
        if draft.range.is_empty() {
            return;
        }
        let rich = RichText {
            version: 1,
            runs: draft.doc.runs(draft.range.clone()),
        };
        let text = rich.runs.iter().map(token_label).collect();
        cx.write_to_clipboard(ClipboardItem::new_string_with_json_metadata(text, &rich));
        if cut {
            self.replace_rich(vec![], window, cx);
        }
    }

    fn rich_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let Some(text) = item.text() else { return };
        let rich = item
            .metadata()
            .filter(|metadata| metadata.len() < 262_144)
            .and_then(|metadata| serde_json::from_str::<RichText>(metadata).ok())
            .filter(|rich| {
                rich.validate().is_ok()
                    && rich.runs.iter().map(token_label).collect::<String>() == text
            });
        let runs = rich
            .map(|rich| rich.runs)
            .unwrap_or_else(|| vec![plain(text.replace("\r\n", "\n").replace('\r', "\n"))]);
        self.replace_rich(runs, window, cx);
    }

    pub(super) fn rich_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let draft = self.rich.as_ref().expect("opened draft");
        let input = draft.input.clone();
        let (no_undo, no_redo) = (draft.undo.is_empty(), draft.redo.is_empty());
        let order = self.parameter_order(cx);
        let view = cx.weak_entity();
        let active_runs = draft.doc.runs(draft.range.clone());
        let selected = !draft.range.is_empty();
        let label = self
            .doc
            .active_scene()
            .layers
            .iter()
            .find(|l| l.id == draft.layer_id)
            .map(|l| l.name.clone())
            .unwrap_or_default();
        let busy = self.busy();
        let valid = draft.validated().is_some();
        let sensor_items = self
            .snapshot
            .data
            .sensors
            .iter()
            .map(|sensor| {
                (
                    sensor.id.clone(),
                    format!("{} · {} {}", sensor.name, sensor.device, sensor.unit),
                )
            })
            .collect();
        let sensor_picker = self.search_field(
            window,
            cx,
            "rich-sensors".into(),
            "插入传感器",
            None,
            sensor_items,
            busy,
            |this, id, window, cx| {
                if let Some(sensor) = this
                    .snapshot
                    .data
                    .sensors
                    .iter()
                    .find(|sensor| sensor.id == id)
                {
                    this.replace_rich(vec![sensor_run(id, sensor.name.clone(), 1)], window, cx);
                    this.focus_rich(window, cx);
                }
            },
        );
        let tools = row()
            .gap_2()
            .items_end()
            .child(div().flex_1().min_w_0().child(choose(
                cx,
                "rich-deepseek",
                "插入 DeepSeek 参数",
                "",
                options(METRICS),
                busy,
                p,
                |this, metric, window, cx| {
                    this.replace_rich(vec![deepseek(&metric)], window, cx);
                    this.focus_rich(window, cx);
                },
            )))
            .child(div().flex_1().min_w_0().child(sensor_picker));
        let textarea = Textarea::new(&input)
            .aria_label("混排文字")
            .disabled(busy)
            .token(move |context, _, _| InputToken::new(context).text_color(p.accent))
            .on_token_click(move |event, _, cx| {
                let range = event.range();
                let _ = view.update(cx, |this, cx| {
                    if let Some(draft) = &this.rich {
                        draft
                            .input
                            .update(cx, |input, cx| input.set_selected_range(range, cx));
                    }
                });
            });
        let buttons = row()
            .gap_2()
            .child(
                action(cx, "draft-undo", "撤销", |this, window, cx| {
                    this.rich_undo(false, window, cx);
                    this.focus_rich(window, cx);
                })
                .ghost()
                .disabled(no_undo || busy),
            )
            .child(
                action(cx, "draft-redo", "重做", |this, window, cx| {
                    this.rich_undo(true, window, cx);
                    this.focus_rich(window, cx);
                })
                .ghost()
                .disabled(no_redo || busy),
            );
        let style = if selected {
            self.rich_style(&active_runs, window, cx).into_any_element()
        } else {
            note("选中文字或点击参数可编辑样式。", p).into_any_element()
        };
        let picture = self.draft_preview.clone();
        let left = column()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(tools)
            .child(textarea)
            .when_some(order, |col, order| col.child(order))
            .child(buttons)
            .child(style);
        let right = column()
            .w(px(300.))
            .flex_none()
            .gap_2()
            .child(title("实时预览"))
            .child(
                div()
                    .h(px(260.))
                    .bg(p.stage)
                    .rounded_md()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(picture.is_none(), |preview| {
                        preview.child(note("等待画面", p))
                    })
                    .when_some(picture, |preview, image| {
                        preview.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    }),
            );
        column()
            .id("rich-editor")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_5()
            .items_center()
            .capture_action(cx.listener(|this, _: &input::Undo, window, cx| {
                if this.rich_input_focused(window, cx) {
                    this.rich_undo(false, window, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::Redo, window, cx| {
                if this.rich_input_focused(window, cx) {
                    this.rich_undo(true, window, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::Copy, window, cx| {
                if this.rich_input_focused(window, cx) {
                    this.rich_copy(false, window, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::Cut, window, cx| {
                if this.rich_input_focused(window, cx) {
                    this.rich_copy(true, window, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &input::Paste, window, cx| {
                if this.rich_input_focused(window, cx) {
                    this.rich_paste(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                column()
                    .w_full()
                    .max_w(px(1050.))
                    .rounded_lg()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.panel)
                    .p_5()
                    .gap_4()
                    .child(
                        row()
                            .gap_3()
                            .child(
                                column()
                                    .flex_1()
                                    .child(title("编辑文字与参数"))
                                    .child(note(label, p)),
                            )
                            .child(
                                action(cx, "cancel-rich", "取消", |this, window, cx| {
                                    this.close_rich(window, cx)
                                })
                                .outline(),
                            )
                            .child(
                                action(cx, "apply-rich", "应用", |this, window, cx| {
                                    this.apply_rich(window, cx)
                                })
                                .primary()
                                .disabled(!valid || busy),
                            ),
                    )
                    .when(!valid, |editor| {
                        editor.child(
                            div()
                                .text_color(p.error)
                                .child("混排文字超出长度、片段数或样式限制。"),
                        )
                    })
                    .child(div().flex().gap_4().child(left).child(right)),
            )
    }

    fn parameter_order(&self, cx: &Context<Self>) -> Option<Div> {
        let draft = self.rich.as_ref()?;
        let tokens = draft.doc.content.tokens();
        if tokens.len() <= 1 {
            return None;
        }
        let p = self.palette();
        Some(
            column().gap_1().child(note("拖动参数可调整顺序", p)).child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .children(tokens.iter().map(|span| {
                        let id = span.token().id().clone();
                        let drop_id = id.clone();
                        let select_id = id.clone();
                        let label = span.token().label().to_string();
                        row()
                            .id(id.clone())
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .bg(p.selected)
                            .border_color(p.border)
                            .text_color(p.accent)
                            .cursor_pointer()
                            .on_drag(
                                TokenDrag {
                                    id,
                                    label: label.clone(),
                                },
                                move |drag, _, _, cx| {
                                    cx.new(|_| DragPreview {
                                        label: drag.label.clone(),
                                        palette: p,
                                    })
                                },
                            )
                            .on_drop(cx.listener(move |this, drag: &TokenDrag, window, cx| {
                                this.reorder_parameter(&drag.id, &drop_id, window, cx);
                            }))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if let Some(draft) = &this.rich {
                                    if let Some(range) = draft.doc.token_range(&select_id) {
                                        draft.input.update(cx, |input, cx| {
                                            input.set_selected_range(range, cx)
                                        });
                                    }
                                }
                                this.focus_rich(window, cx);
                            }))
                            .child(label)
                    })),
            ),
        )
    }

    fn reorder_parameter(
        &mut self,
        from: &SharedString,
        to: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = &mut self.rich else { return };
        let Some((runs, range)) = draft.doc.reordered(from, to) else {
            return;
        };
        match DraftDocument::project(runs) {
            Ok(doc) => {
                draft.remember();
                draft.install(doc, range, window, cx);
                self.editor_due = Instant::now();
            }
            Err(error) => self.form_error(error.to_string(), cx),
        }
    }

    fn rich_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.rich
            .as_ref()
            .is_some_and(|draft| draft.input.read(cx).focus_handle(cx).is_focused(window))
    }

    fn focus_rich(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(draft) = &self.rich {
            draft.input.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    fn rich_style(&mut self, runs: &[RichRun], window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let disabled = self.busy() || runs.is_empty();
        let style = runs.first().map(|r| r.style().clone()).unwrap_or_default();
        let range = self.rich.as_ref().unwrap().range.clone();
        let prefix = format!("rich-style-{}-{}", range.start, range.end);
        let family = self.text_field(
            window,
            cx,
            format!("{prefix}-family"),
            "字体（空白继承）",
            style.font_family.unwrap_or_default(),
            disabled,
            |this, value, window, cx| {
                this.format_rich(window, cx, |run| {
                    style_mut(run).font_family =
                        (!value.trim().is_empty()).then(|| value.trim().to_owned());
                })
            },
        );
        let size = self.text_field(
            window,
            cx,
            format!("{prefix}-size"),
            "字号 8–240",
            style.font_size.map(|s| s.to_string()).unwrap_or_default(),
            disabled,
            |this, value, window, cx| {
                let value = value.trim();
                let parsed = if value.is_empty() {
                    Some(None)
                } else {
                    value.parse::<f32>().ok().map(Some)
                };
                if let Some(value) = parsed {
                    this.format_rich(window, cx, |run| style_mut(run).font_size = value);
                } else {
                    this.form_error("字号格式无效", cx);
                }
            },
        );
        let color = self.text_field(
            window,
            cx,
            format!("{prefix}-color"),
            "颜色 (#RRGGBB)",
            style.color.unwrap_or_default(),
            disabled,
            |this, value, window, cx| {
                this.format_rich(window, cx, |run| {
                    style_mut(run).color =
                        (!value.trim().is_empty()).then(|| value.trim().to_owned());
                })
            },
        );
        let bold = match style.bold {
            Some(true) => "bold",
            Some(false) => "regular",
            None => "",
        };
        let bold = choose(
            cx,
            "rich-bold",
            "字重",
            bold,
            options(&[("", "继承"), ("regular", "常规"), ("bold", "粗体")]),
            disabled,
            p,
            |this, value, window, cx| {
                this.format_rich(window, cx, |run| {
                    style_mut(run).bold = match value.as_str() {
                        "bold" => Some(true),
                        "regular" => Some(false),
                        _ => None,
                    };
                })
            },
        );
        let mut props = section("选中片段", p)
            .child(family)
            .child(
                row()
                    .gap_2()
                    .child(div().flex_1().child(size))
                    .child(div().flex_1().child(color))
                    .child(div().flex_1().child(bold)),
            )
            .child(
                action(
                    cx,
                    "rich-inherit",
                    "恢复继承样式",
                    |this, window, cx| {
                        this.format_rich(window, cx, |run| *style_mut(run) = RichStyle::default());
                    },
                )
                .ghost()
                .disabled(disabled),
            );
        if let [run] = runs {
            let settings = match run {
                RichRun::Sensor {
                    decimals,
                    show_unit,
                    ..
                } => Some((*decimals, *show_unit, "显示单位")),
                RichRun::Deepseek {
                    decimals,
                    show_currency,
                    ..
                } => Some((*decimals, *show_currency, "显示货币符号")),
                RichRun::Text { .. } => None,
            };
            if let Some((decimals, affix, label)) = settings {
                let decimal_field = self.text_field(
                    window,
                    cx,
                    format!("{prefix}-decimals"),
                    "小数位 0–8",
                    decimals.to_string(),
                    disabled,
                    |this, value, window, cx| match value.parse::<u8>() {
                        Ok(value) => this.format_rich(window, cx, |run| match run {
                            RichRun::Sensor { decimals, .. }
                            | RichRun::Deepseek { decimals, .. } => *decimals = value,
                            _ => {}
                        }),
                        Err(_) => this.form_error("小数位必须是整数", cx),
                    },
                );
                let scale_field = self.text_field(
                    window,
                    cx,
                    format!("{prefix}-affix"),
                    "单位或符号字号 %",
                    (run.affix_scale() * 100.).round().to_string(),
                    disabled || !affix,
                    |this, value, window, cx| match value.parse::<f32>() {
                        Ok(value) => this.format_rich(window, cx, |run| match run {
                            RichRun::Sensor { affix_scale, .. }
                            | RichRun::Deepseek { affix_scale, .. } => {
                                *affix_scale = Some(value / 100.)
                            }
                            _ => {}
                        }),
                        Err(_) => this.form_error("字号比例必须是数值", cx),
                    },
                );
                props = props
                    .child(
                        row()
                            .gap_2()
                            .child(div().flex_1().child(decimal_field))
                            .child(div().flex_1().child(scale_field)),
                    )
                    .child(toggle(
                        cx,
                        "rich-affix",
                        label,
                        affix,
                        disabled,
                        |this, value, window, cx| {
                            this.format_rich(window, cx, |run| match run {
                                RichRun::Sensor { show_unit, .. } => *show_unit = value,
                                RichRun::Deepseek { show_currency, .. } => *show_currency = value,
                                _ => {}
                            });
                        },
                    ));
            }
        }
        props
    }
}

fn style_mut(run: &mut RichRun) -> &mut RichStyle {
    match run {
        RichRun::Text { style, .. }
        | RichRun::Sensor { style, .. }
        | RichRun::Deepseek { style, .. } => style,
    }
}

fn push_text(runs: &mut Vec<RichRun>, part: &str, style: RichStyle) {
    if part.is_empty() {
        return;
    }
    if let Some(RichRun::Text {
        text,
        style: previous,
    }) = runs.last_mut().filter(|run| run.style() == &style)
    {
        text.push_str(part);
        debug_assert_eq!(*previous, style);
    } else {
        runs.push(RichRun::Text {
            text: part.into(),
            style,
        });
    }
}

fn plain(text: impl Into<String>) -> RichRun {
    RichRun::Text {
        text: text.into(),
        style: RichStyle::default(),
    }
}

fn sensor_run(sensor_id: String, label: String, decimals: u8) -> RichRun {
    let mut label = label;
    while label.len() > 600 {
        label.pop();
    }
    RichRun::Sensor {
        sensor_id,
        label,
        decimals,
        show_unit: true,
        affix_scale: None,
        style: RichStyle::default(),
    }
}

fn deepseek(metric: &str) -> RichRun {
    RichRun::Deepseek {
        metric: metric.into(),
        decimals: 4,
        show_currency: metric != "period",
        affix_scale: None,
        style: RichStyle::default(),
    }
}

fn token_label(run: &RichRun) -> String {
    match run {
        RichRun::Text { text, .. } => text.clone(),
        RichRun::Sensor {
            sensor_id, label, ..
        } => format!("[{}]", if label.is_empty() { sensor_id } else { label }),
        RichRun::Deepseek { metric, .. } => {
            let label = METRICS
                .iter()
                .find(|(key, _)| *key == metric)
                .map(|(_, label)| *label)
                .unwrap_or(metric);
            format!("[DeepSeek · {label}]")
        }
    }
}

fn display_text(run: &RichRun) -> String {
    let text = token_label(run);
    if matches!(run, RichRun::Text { .. }) {
        return text;
    }
    text.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

fn layer_runs(layer: &Layer, sensors: &[SensorSample]) -> Vec<RichRun> {
    match layer.kind {
        LayerKind::Sensor => layer
            .sensor_id
            .as_ref()
            .map(|id| {
                let label = sensors
                    .iter()
                    .find(|sensor| &sensor.id == id)
                    .map(|sensor| sensor.name.clone())
                    .unwrap_or_else(|| layer.name.clone());
                vec![sensor_run(
                    id.clone(),
                    label,
                    if layer.text == "integer" { 0 } else { 1 },
                )]
            })
            .unwrap_or_default(),
        LayerKind::Deepseek => match layer.deepseek_metric.as_str() {
            "summary" => vec![
                plain("DeepSeek · "),
                deepseek("period"),
                plain("\n余额 "),
                deepseek("balance"),
                plain("\n今日估算 "),
                deepseek("today"),
                plain("\n累计估算 "),
                deepseek("total"),
            ],
            "today" => vec![plain("今日估算 "), deepseek("today")],
            "total" => vec![plain("累计估算 "), deepseek("total")],
            metric => vec![deepseek(metric)],
        },
        _ => layer
            .rich_text
            .as_ref()
            .map(|rich| rich.runs.clone())
            .unwrap_or_else(|| vec![plain(&layer.text)]),
    }
}

#[cfg(test)]
mod tests {
    use super::{deepseek, plain, sensor_run, DraftDocument, RichRun, RichStyle};

    #[test]
    fn projection_round_trips_unicode_and_atomic_fields() {
        let runs = vec![
            RichRun::Text {
                text: "温度 🌡\n".into(),
                style: RichStyle {
                    font_size: Some(21.),
                    ..Default::default()
                },
            },
            sensor_run("sensor-1".into(), "显卡温度".into(), 2),
            plain("\n余额"),
            deepseek("balance"),
        ];
        let draft = DraftDocument::project(runs.clone()).unwrap();
        assert_eq!(draft.all().runs, runs);
        let token = draft.content.tokens().first().unwrap();
        assert_eq!(draft.runs(token.range()), vec![runs[1].clone()]);
        assert_eq!(
            draft.runs(0.."温度".len()),
            vec![RichRun::Text {
                text: "温度".into(),
                style: runs[0].style().clone(),
            }]
        );
    }
}
