use super::{Studio, *};
use gpui_kit::component::{
    button::Button,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
    switch::Switch,
    Disableable, Sizable,
};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub base: Rgba,
    pub panel: Rgba,
    pub raised: Rgba,
    pub stage: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub selected: Rgba,
    pub error: Rgba,
    pub warning: Rgba,
}

impl Palette {
    pub fn new(light: bool) -> Self {
        let [base, panel, raised, stage, border, text, muted, accent, selected, error, warning] =
            if light {
                [
                    0xebeff1, 0xf8faf9, 0xffffff, 0xe3e9e9, 0xd1dadb, 0x182523, 0x536561, 0x11634d,
                    0xd6ebe1, 0xa8313d, 0x7c500c,
                ]
            } else {
                [
                    0x131619, 0x1a1e22, 0x22282d, 0x101316, 0x30383f, 0xeff4f3, 0xa6b2b8, 0x8be4bd,
                    0x243b33, 0xff9b9e, 0xf0be7a,
                ]
            }
            .map(rgb);
        Self {
            base,
            panel,
            raised,
            stage,
            border,
            text,
            muted,
            accent,
            selected,
            error,
            warning,
        }
    }
}

pub(super) struct DragPreview {
    pub label: String,
    pub palette: Palette,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(self.palette.selected)
            .text_color(self.palette.text)
            .border_1()
            .border_color(self.palette.accent)
            .child(self.label.clone())
    }
}

pub(super) fn column() -> Div {
    div().flex().flex_col()
}
pub(super) fn row() -> Div {
    div().flex().items_center()
}

pub(super) fn title(label: impl Into<SharedString>) -> Div {
    div().text_size(px(16.)).font_semibold().child(label.into())
}

pub(super) fn note(label: impl Into<SharedString>, palette: Palette) -> Div {
    div()
        .text_size(px(13.))
        .text_color(palette.muted)
        .child(label.into())
}

pub(super) fn section(label: &'static str, palette: Palette) -> Div {
    column()
        .gap_2()
        .pb_3()
        .border_b_1()
        .border_color(palette.border)
        .child(title(label))
}

pub(super) fn action(
    cx: &Context<Studio>,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    handler: impl Fn(&mut Studio, &mut Window, &mut Context<Studio>) + 'static,
) -> Button {
    Button::new(id)
        .small()
        .label(label)
        .on_click(cx.listener(move |this, _, window, cx| handler(this, window, cx)))
}

pub(super) fn toggle(
    cx: &Context<Studio>,
    id: impl Into<ElementId>,
    label: &'static str,
    value: bool,
    disabled: bool,
    handler: impl Fn(&mut Studio, bool, &mut Window, &mut Context<Studio>) + 'static,
) -> Switch {
    let studio = cx.weak_entity();
    Switch::new(id)
        .label(label)
        .checked(value)
        .disabled(disabled)
        .on_change(move |value, window, cx| {
            let _ = studio.update(cx, |this, cx| handler(this, *value, window, cx));
        })
}

pub(super) fn options(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(key, label)| ((*key).into(), (*label).into()))
        .collect()
}

#[expect(
    clippy::too_many_arguments,
    reason = "The control needs an ID, label, value, choices, state, and action"
)]
pub(super) fn choose(
    cx: &Context<Studio>,
    id: impl Into<ElementId>,
    label: &'static str,
    selected: &str,
    items: Vec<(String, String)>,
    disabled: bool,
    palette: Palette,
    handler: impl Fn(&mut Studio, String, &mut Window, &mut Context<Studio>) + 'static,
) -> Div {
    let studio = cx.weak_entity();
    let handler = Rc::new(handler);
    let selected = selected.to_owned();
    let text = items
        .iter()
        .find(|(key, _)| key == &selected)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| {
            if selected.is_empty() {
                "请选择".to_owned()
            } else {
                selected.clone()
            }
        });
    column()
        .gap_1()
        .min_w_0()
        .child(note(label, palette))
        .child(
            Button::new(id)
                .small()
                .w_full()
                .label(text)
                .icon(component::IconName::ChevronDown)
                .disabled(disabled || items.is_empty())
                .dropdown_menu(move |mut menu, _, _| {
                    if items.len() > 8 {
                        menu = menu.scrollable(true);
                    }
                    for (key, label) in &items {
                        let studio = studio.clone();
                        let handler = handler.clone();
                        let value = key.clone();
                        menu = menu.item(
                            PopupMenuItem::new(label.clone())
                                .checked(key == &selected)
                                .on_click(move |_, window, cx| {
                                    let _ = studio.update(cx, |this, cx| {
                                        handler(this, value.clone(), window, cx)
                                    });
                                }),
                        );
                    }
                    menu
                }),
        )
}

#[derive(Default)]
pub(super) struct Fields {
    entries: HashMap<String, Field>,
    selects: HashMap<String, SearchField>,
    displayed: BTreeSet<String>,
}

#[derive(Clone, PartialEq)]
struct SearchOption {
    value: String,
    label: SharedString,
}
impl SelectItem for SearchOption {
    type Value = String;

    fn title(&self) -> SharedString {
        self.label.clone()
    }
    fn value(&self) -> &String {
        &self.value
    }
}

type SearchItems = SearchableVec<SearchOption>;

struct SearchField {
    select: Entity<SelectState<SearchItems>>,
    items: Vec<SearchOption>,
    _subscription: Subscription,
}

struct Field {
    input: Entity<InputState>,
    value: Option<String>,
    _subscription: Option<Subscription>,
}

impl Fields {
    pub fn finish_render(&mut self) {
        self.entries.retain(|id, _| self.displayed.contains(id));
        self.selects.retain(|id, _| self.displayed.contains(id));
        self.displayed.clear();
    }
}

impl Studio {
    pub(super) fn palette(&self) -> Palette {
        Palette::new(self.preferences.light)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "GPUI window and context accompany the field definition"
    )]
    pub(super) fn text_field(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        key: impl Into<String>,
        label: &'static str,
        value: impl Into<String>,
        disabled: bool,
        commit: impl Fn(&mut Studio, String, &mut Window, &mut Context<Studio>) + 'static,
    ) -> Div {
        let key = key.into();
        let value = value.into();
        self.fields.displayed.insert(key.clone());
        let field = self.fields.entries.entry(key.clone()).or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value.clone()));
            let subscription =
                cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
                    if !matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        return;
                    }
                    let value = input.read(cx).value().to_string();
                    if this
                        .fields
                        .entries
                        .get(&key)
                        .is_some_and(|field| field.value.as_deref() != Some(value.as_str()))
                    {
                        // Commit against the model. The next render restores the authoritative
                        // value if validation failed and synchronizes normalized input.
                        commit(this, value, window, cx);
                        if let Some(field) = this.fields.entries.get_mut(&key) {
                            field.value = None;
                        }
                        cx.notify();
                    }
                });
            Field {
                input,
                value: Some(value.clone()),
                _subscription: Some(subscription),
            }
        });
        if field.value.as_deref() != Some(value.as_str()) {
            field.value = Some(value.clone());
            if field.input.read(cx).value().as_ref() != value {
                field
                    .input
                    .update(cx, |field, cx| field.set_value(value, window, cx));
            }
        }
        let input = field.input.clone();
        column()
            .gap_1()
            .min_w_0()
            .child(note(label, self.palette()))
            .child(
                Input::new(&input)
                    .aria_label(label)
                    .small()
                    .disabled(disabled),
            )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "GPUI window and context accompany the field definition"
    )]
    pub(super) fn search_field(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        key: String,
        label: &'static str,
        selected: Option<&str>,
        items: Vec<(String, String)>,
        disabled: bool,
        select: impl Fn(&mut Studio, String, &mut Window, &mut Context<Studio>) + 'static,
    ) -> Div {
        let items = items
            .into_iter()
            .map(|(value, label)| SearchOption {
                value,
                label: label.into(),
            })
            .collect::<Vec<_>>();
        self.fields.displayed.insert(key.clone());
        let insert_only = selected.is_none();
        let selected = selected.unwrap_or_default().to_owned();
        let field = self.fields.selects.entry(key).or_insert_with(|| {
            let state = cx.new(|cx| {
                SelectState::new(SearchItems::new(items.clone()), None, window, cx).searchable(true)
            });
            let subscription = cx.subscribe_in(
                &state,
                window,
                move |this, state, event: &SelectEvent<SearchItems>, window, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        select(this, value.clone(), window, cx);
                        if insert_only {
                            state
                                .update(cx, |state, cx| state.set_selected_index(None, window, cx));
                        }
                    }
                },
            );
            SearchField {
                select: state,
                items: items.clone(),
                _subscription: subscription,
            }
        });
        if field.items != items {
            field.select.update(cx, |state, cx| {
                state.set_items(SearchItems::new(items.clone()), window, cx)
            });
            field.items = items;
        }
        let current = field.select.read(cx).selected_value().map(String::as_str);
        if !insert_only
            && current != Some(selected.as_str())
            && (current.is_some() || field.items.iter().any(|item| item.value == selected))
        {
            field.select.update(cx, |state, cx| {
                state.set_selected_value(&selected, window, cx)
            });
        }
        let state = field.select.clone();
        let unavailable = field.items.is_empty();
        column()
            .gap_1()
            .min_w_0()
            .child(note(label, self.palette()))
            .child(
                Select::new(&state)
                    .small()
                    .w_full()
                    .placeholder(if unavailable {
                        "暂无传感器"
                    } else if selected.is_empty() {
                        "请选择"
                    } else {
                        &selected
                    })
                    .search_placeholder("搜索名称、设备或单位")
                    .highlight_matches(true)
                    .disabled(disabled || unavailable),
            )
    }

    pub(super) fn password(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        const KEY: &str = "account-key";
        self.fields.displayed.insert(KEY.into());
        self.fields
            .entries
            .entry(KEY.into())
            .or_insert_with(|| Field {
                input: cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(true)
                        .placeholder("输入 DeepSeek API Key")
                }),
                value: None,
                _subscription: None,
            })
            .input
            .clone()
    }

    pub(super) fn form_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.error = Some(message.into());
        cx.notify();
    }
}
