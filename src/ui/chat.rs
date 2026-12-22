use super::*;
use crate::backend::chat::{
    self as backend_chat, ChatMessage, ChatParams, ChatRequest, ChatUsage, Conversation,
};
use crate::backend::server::{ServerPhase, ServerStatus};
use crate::i18n::{t, tf};
use gtk::gdk;
use gtk::glib;
use gtk::pango;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::time::Instant;

pub struct ChatPage {
    pub root: gtk::Box,
    pub conv_list: gtk::ListBox,
    pub new_btn: gtk::Button,
    pub delete_btn: gtk::Button,
    pub title_label: gtk::Label,
    pub model_label: gtk::Label,
    pub messages_box: gtk::Box,
    pub messages_scroll: gtk::ScrolledWindow,
    pub input: gtk::TextView,
    pub send_btn: gtk::Button,
    pub temperature: gtk::SpinButton,
    pub top_p: gtk::SpinButton,
    pub max_tokens: gtk::SpinButton,
    pub system_prompt: gtk::Entry,
    pub conv_guard: Cell<bool>,
}

pub struct StreamState {
    pub conv_id: String,
    pub msg_index: usize,
    pub content: String,
    pub reasoning: String,
    pub content_label: gtk::Label,
    pub reasoning_label: gtk::Label,
    pub footer_label: gtk::Label,
    pub last_render: Instant,
    pub cancel: Arc<AtomicBool>,
}

struct MessageWidgets {
    root: gtk::Box,
    content: gtk::Label,
    reasoning: gtk::Label,
    footer: gtk::Label,
}

pub fn build() -> ChatPage {
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    root.add_css_class("chat-page");
    root.set_hexpand(true);
    root.set_vexpand(true);

    let left_inner = gtk::Box::new(gtk::Orientation::Vertical, 6);
    left_inner.set_margin_top(10);
    left_inner.set_margin_bottom(10);
    left_inner.set_margin_start(10);
    left_inner.set_margin_end(10);
    let left_header = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let conv_title = gtk::Label::new(Some(&t("chat_conversations")));
    conv_title.set_xalign(0.0);
    conv_title.add_css_class("section-title");
    conv_title.set_hexpand(true);
    let new_btn = symbol_button("elu-plus");
    new_btn.add_css_class("flat");
    new_btn.add_css_class("icon-btn");
    new_btn.set_tooltip_text(Some(&t("chat_new")));
    let delete_btn = symbol_button("elu-trash");
    delete_btn.add_css_class("flat");
    delete_btn.add_css_class("icon-btn");
    delete_btn.set_tooltip_text(Some(&t("chat_delete")));
    left_header.append(&conv_title);
    left_header.append(&new_btn);
    left_header.append(&delete_btn);
    left_inner.append(&left_header);

    let conv_list = gtk::ListBox::new();
    conv_list.set_selection_mode(gtk::SelectionMode::Single);
    conv_list.add_css_class("conv-list");
    let conv_scroll = gtk::ScrolledWindow::new();
    conv_scroll.set_child(Some(&conv_list));
    conv_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    conv_scroll.set_min_content_height(260);
    conv_scroll.set_max_content_height(360);
    conv_scroll.set_propagate_natural_height(true);
    left_inner.append(&conv_scroll);

    let conv_popover = gtk::Popover::new();
    conv_popover.set_child(Some(&left_inner));
    conv_popover.set_has_arrow(false);
    let history_btn = gtk::MenuButton::new();
    history_btn.set_child(Some(&symbol_icon("elu-history")));
    history_btn.set_tooltip_text(Some(&t("chat_conversations")));
    history_btn.add_css_class("flat");
    history_btn.add_css_class("icon-btn");
    history_btn.set_popover(Some(&conv_popover));
    left_inner.set_size_request(260, -1);

    let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
    right.add_css_class("chat-main");
    right.set_hexpand(true);
    right.set_vexpand(true);

    let top_bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    top_bar.add_css_class("chat-topbar");
    let title_label = gtk::Label::new(Some(&t("chat_no_conv")));
    title_label.set_xalign(0.0);
    title_label.set_hexpand(true);
    title_label.set_ellipsize(pango::EllipsizeMode::End);
    title_label.add_css_class("chat-title");
    let model_label = gtk::Label::new(Some(&t("chat_model_offline")));
    model_label.set_xalign(1.0);
    model_label.set_ellipsize(pango::EllipsizeMode::End);
    model_label.add_css_class("chip");
    model_label.set_valign(gtk::Align::Center);
    top_bar.append(&history_btn);
    top_bar.append(&title_label);
    top_bar.append(&model_label);
    right.append(&top_bar);

    let temperature = gtk::SpinButton::with_range(0.0, 2.0, 0.05);
    temperature.set_digits(2);
    temperature.set_numeric(true);
    temperature.set_value(0.7);
    temperature.set_width_request(170);
    let top_p = gtk::SpinButton::with_range(0.0, 1.0, 0.05);
    top_p.set_digits(2);
    top_p.set_numeric(true);
    top_p.set_value(0.95);
    top_p.set_width_request(170);
    let max_tokens = gtk::SpinButton::with_range(0.0, 32768.0, 128.0);
    max_tokens.set_digits(0);
    max_tokens.set_numeric(true);
    max_tokens.set_value(0.0);
    max_tokens.set_width_request(170);
    let system_prompt = gtk::Entry::new();
    system_prompt.set_placeholder_text(Some(&t("chat_system_placeholder")));
    system_prompt.set_width_request(360);

    let params_grid = gtk::Grid::new();
    params_grid.set_row_spacing(8);
    params_grid.set_column_spacing(12);
    params_grid.set_margin_top(8);
    params_grid.set_margin_bottom(8);
    let param_label = |text: &str| {
        let label = gtk::Label::new(Some(text));
        label.set_xalign(0.0);
        label.add_css_class("field-label");
        label
    };
    params_grid.attach(&param_label(&t("chat_temperature")), 0, 0, 1, 1);
    params_grid.attach(&temperature, 1, 0, 1, 1);
    params_grid.attach(&param_label(&t("chat_top_p")), 0, 1, 1, 1);
    params_grid.attach(&top_p, 1, 1, 1, 1);
    params_grid.attach(&param_label(&t("chat_max_tokens")), 0, 2, 1, 1);
    params_grid.attach(&max_tokens, 1, 2, 1, 1);
    params_grid.attach(&param_label(&t("chat_system_prompt")), 0, 3, 1, 1);
    params_grid.attach(&system_prompt, 1, 3, 1, 1);
    let params_expander = gtk::Expander::new(Some(&t("chat_params")));
    params_expander.set_child(Some(&params_grid));
    params_expander.set_expanded(false);
    params_expander.set_halign(gtk::Align::Start);
    let params_wrap = gtk::Box::new(gtk::Orientation::Vertical, 0);
    params_wrap.set_margin_top(2);
    params_wrap.set_margin_start(24);
    params_wrap.set_margin_end(24);
    params_wrap.append(&params_expander);
    right.append(&params_wrap);

    let messages_box = gtk::Box::new(gtk::Orientation::Vertical, 18);
    messages_box.set_valign(gtk::Align::Start);
    messages_box.set_margin_top(12);
    messages_box.set_margin_bottom(12);
    messages_box.set_margin_start(24);
    messages_box.set_margin_end(24);
    let messages_clamp = adw::Clamp::new();
    messages_clamp.set_maximum_size(768);
    messages_clamp.set_hexpand(true);
    messages_clamp.set_child(Some(&messages_box));
    let messages_holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    messages_holder.append(&messages_clamp);
    let messages_scroll = gtk::ScrolledWindow::new();
    messages_scroll.set_child(Some(&messages_holder));
    messages_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    messages_scroll.set_vexpand(true);
    messages_scroll.set_hexpand(true);
    messages_scroll.add_css_class("chat-scroll");
    right.append(&messages_scroll);

    let input = gtk::TextView::new();
    input.set_wrap_mode(gtk::WrapMode::WordChar);
    input.set_accepts_tab(false);
    input.set_top_margin(2);
    input.set_bottom_margin(2);
    input.set_left_margin(2);
    input.set_right_margin(2);
    let input_scroll = gtk::ScrolledWindow::new();
    input_scroll.set_child(Some(&input));
    input_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    input_scroll.set_min_content_height(40);
    input_scroll.set_max_content_height(200);
    input_scroll.set_propagate_natural_height(true);
    let bottom_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let hint = gtk::Label::new(Some(&t("chat_hint")));
    hint.set_xalign(0.0);
    hint.set_hexpand(true);
    hint.set_ellipsize(pango::EllipsizeMode::End);
    hint.add_css_class("row-meta");
    let send_btn = symbol_button("elu-send-dark");
    send_btn.add_css_class("send-btn");
    send_btn.set_tooltip_text(Some(&t("btn_send")));
    bottom_row.append(&hint);
    bottom_row.append(&send_btn);
    let composer = gtk::Box::new(gtk::Orientation::Vertical, 8);
    composer.add_css_class("composer");
    composer.append(&input_scroll);
    composer.append(&bottom_row);
    let composer_clamp = adw::Clamp::new();
    composer_clamp.set_maximum_size(768);
    composer_clamp.set_hexpand(true);
    composer_clamp.set_child(Some(&composer));
    let composer_wrap = gtk::Box::new(gtk::Orientation::Vertical, 0);
    composer_wrap.set_margin_top(4);
    composer_wrap.set_margin_bottom(12);
    composer_wrap.set_margin_start(24);
    composer_wrap.set_margin_end(24);
    composer_wrap.append(&composer_clamp);
    right.append(&composer_wrap);

    root.append(&right);

    ChatPage {
        root,
        conv_list,
        new_btn,
        delete_btn,
        title_label,
        model_label,
        messages_box,
        messages_scroll,
        input,
        send_btn,
        temperature,
        top_p,
        max_tokens,
        system_prompt,
        conv_guard: Cell::new(false),
    }
}

impl ChatPage {
    pub fn current_params(&self) -> ChatParams {
        ChatParams {
            system_prompt: self.system_prompt.text().trim().to_string(),
            temperature: self.temperature.value(),
            top_p: self.top_p.value(),
            max_tokens: self.max_tokens.value().max(0.0) as u32,
        }
    }

    pub fn rebuild_conv_list(&self, list: &[Conversation]) {
        self.conv_guard.set(true);
        self.conv_list.remove_all();
        for conv in list {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.set_margin_top(10);
            row.set_margin_bottom(10);
            row.set_margin_start(12);
            row.set_margin_end(12);
            let label = gtk::Label::new(Some(&conv.title));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            label.set_ellipsize(pango::EllipsizeMode::End);
            label.set_tooltip_text(Some(&conv.title));
            row.append(&label);
            self.conv_list.append(&row);
        }
        self.conv_guard.set(false);
    }

    pub fn select_index(&self, index: i32) {
        self.conv_guard.set(true);
        if let Some(row) = self.conv_list.row_at_index(index) {
            self.conv_list.select_row(Some(&row));
        } else {
            self.conv_list.select_row(None::<&gtk::ListBoxRow>);
        }
        self.conv_guard.set(false);
    }

    pub fn update_server_status(&self, status: &ServerStatus) {
        let text = match &status.phase {
            ServerPhase::Running => {
                let model = if !status.served_name.trim().is_empty() {
                    status.served_name.clone()
                } else if !status.model.trim().is_empty() {
                    config::short_model_name(&status.model)
                } else {
                    "vLLM".to_string()
                };
                tf(
                    "chat_model_online",
                    &[("model", model), ("url", status.base_url())],
                )
            }
            ServerPhase::Starting { .. } | ServerPhase::Stopping => t("chat_model_starting"),
            _ => t("chat_model_offline"),
        };
        self.model_label.set_label(&text);
        for variant in ["success", "warning", "error"] {
            self.model_label.remove_css_class(variant);
        }
        match &status.phase {
            ServerPhase::Running => self.model_label.add_css_class("success"),
            ServerPhase::Starting { .. } | ServerPhase::Stopping => {
                self.model_label.add_css_class("warning")
            }
            ServerPhase::Failed(_) => self.model_label.add_css_class("error"),
            ServerPhase::Stopped => {}
        }
        self.model_label.set_tooltip_text(Some(&text));
    }

    pub fn show_empty_state(&self) {
        clear_box(&self.messages_box);
        let state = gtk::Box::new(gtk::Orientation::Vertical, 14);
        state.set_halign(gtk::Align::Center);
        state.set_valign(gtk::Align::Center);
        state.set_margin_top(20);
        state.set_margin_bottom(12);
        state.set_margin_start(24);
        state.set_margin_end(24);
        let avatar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        avatar.add_css_class("empty-avatar");
        avatar.set_halign(gtk::Align::Center);
        avatar.set_valign(gtk::Align::Center);
        let icon = symbol_icon("elu-logo");
        icon.set_pixel_size(26);
        icon.set_halign(gtk::Align::Center);
        icon.set_valign(gtk::Align::Center);
        avatar.append(&icon);
        let label = gtk::Label::new(Some(&t("chat_empty")));
        label.set_wrap(true);
        label.set_max_width_chars(42);
        label.set_justify(gtk::Justification::Center);
        label.add_css_class("chat-empty-title");
        state.append(&avatar);
        state.append(&label);
        self.messages_box.append(&state);
        self.title_label.set_label(&t("chat_no_conv"));
    }

    pub fn render_messages(&self, conv: &Conversation) {
        clear_box(&self.messages_box);
        if conv.messages.is_empty() {
            self.show_empty_state();
            self.title_label.set_label(&conv.title);
            return;
        }
        for msg in &conv.messages {
            let widgets = build_message_widget(msg);
            self.messages_box.append(&widgets.root);
        }
        scroll_to_bottom(&self.messages_scroll);
    }
}

fn build_message_widget(msg: &ChatMessage) -> MessageWidgets {
    let is_user = msg.role == "user";
    let root;
    let body;
    if is_user {
        root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.add_css_class("message");
        root.add_css_class("msg-user");
        root.set_halign(gtk::Align::End);
        root.set_margin_start(120);
        body = root.clone();
    } else {
        root = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        root.add_css_class("message");
        root.add_css_class("msg-assistant");
        root.set_halign(gtk::Align::Fill);
        let avatar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        avatar.add_css_class("assistant-avatar");
        avatar.set_valign(gtk::Align::Start);
        avatar.set_halign(gtk::Align::Center);
        let icon = symbol_icon("elu-logo");
        icon.set_pixel_size(15);
        icon.set_halign(gtk::Align::Center);
        icon.set_valign(gtk::Align::Center);
        avatar.append(&icon);
        body = gtk::Box::new(gtk::Orientation::Vertical, 4);
        body.set_hexpand(true);
        root.append(&avatar);
        root.append(&body);
    }

    let reasoning = gtk::Label::new(None);
    reasoning.set_xalign(0.0);
    reasoning.set_wrap(true);
    reasoning.set_wrap_mode(pango::WrapMode::WordChar);
    reasoning.set_selectable(true);
    reasoning.add_css_class("reasoning");
    if let Some(text) = &msg.reasoning {
        if !text.trim().is_empty() {
            reasoning.set_label(text);
            reasoning.set_visible(true);
        } else {
            reasoning.set_visible(false);
        }
    } else {
        reasoning.set_visible(false);
    }
    body.append(&reasoning);

    let content = gtk::Label::new(None);
    content.set_xalign(0.0);
    content.set_wrap(true);
    content.set_wrap_mode(pango::WrapMode::WordChar);
    content.set_selectable(true);
    if is_user {
        content.set_max_width_chars(70);
        content.set_text(&msg.content);
    } else {
        content.set_hexpand(true);
        content.set_markup(&markdown_to_pango(&msg.content));
    }
    body.append(&content);

    let footer = gtk::Label::new(None);
    footer.set_xalign(0.0);
    footer.set_wrap(true);
    footer.set_selectable(true);
    footer.add_css_class("msg-footer");
    if let Some(tps) = msg.tps {
        footer.set_label(&tf("chat_tps", &[("value", format!("{tps:.1}"))]));
        footer.set_visible(true);
    } else {
        footer.set_visible(false);
    }
    body.append(&footer);

    MessageWidgets {
        root,
        content,
        reasoning,
        footer,
    }
}

pub fn markdown_to_pango(text: &str) -> String {
    let mut out = String::new();
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut in_code_block = false;
    let parser = Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES);
    for event in parser {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                Tag::Heading { level, .. } => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    let size = match level {
                        HeadingLevel::H1 => "x-large",
                        HeadingLevel::H2 => "large",
                        HeadingLevel::H3 => "medium",
                        _ => "small",
                    };
                    out.push_str(&format!("<span size=\"{size}\" weight=\"bold\">"));
                }
                Tag::Strong => out.push_str("<b>"),
                Tag::Emphasis => out.push_str("<i>"),
                Tag::Strikethrough => out.push_str("<s>"),
                Tag::CodeBlock(kind) => {
                    in_code_block = true;
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    if let CodeBlockKind::Fenced(lang) = &kind
                        && !lang.trim().is_empty()
                    {
                        out.push_str(&format!(
                            "<span size=\"small\" foreground=\"#888888\">{}</span>\n",
                            glib::markup_escape_text(lang.trim())
                        ));
                    }
                    out.push_str("<tt>");
                }
                Tag::List(start) => lists.push(start),
                Tag::Item => {
                    let depth = lists.len().saturating_sub(1);
                    let indent = "  ".repeat(depth);
                    let marker = match lists.last_mut() {
                        Some(Some(n)) => {
                            let text = format!("{n}. ");
                            *n += 1;
                            text
                        }
                        _ => "• ".to_string(),
                    };
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str(&format!("{indent}{marker}"));
                }
                Tag::Link { dest_url, .. } => {
                    out.push_str(&format!(
                        "<a href=\"{}\">",
                        glib::markup_escape_text(&dest_url)
                    ));
                }
                Tag::BlockQuote(_) => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str("<i>");
                }
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph => out.push_str("\n\n"),
                TagEnd::Heading(_) => out.push_str("</span>\n"),
                TagEnd::Strong => out.push_str("</b>"),
                TagEnd::Emphasis => out.push_str("</i>"),
                TagEnd::Strikethrough => out.push_str("</s>"),
                TagEnd::CodeBlock => {
                    in_code_block = false;
                    out.push_str("</tt>\n");
                }
                TagEnd::List(_) => {
                    lists.pop();
                    out.push('\n');
                }
                TagEnd::Item => {}
                TagEnd::Link => out.push_str("</a>"),
                TagEnd::BlockQuote(_) => out.push_str("</i>\n"),
                _ => {}
            },
            Event::Text(text) => {
                out.push_str(&glib::markup_escape_text(&text));
            }
            Event::Code(code) => {
                out.push_str("<tt>");
                out.push_str(&glib::markup_escape_text(&code));
                out.push_str("</tt>");
            }
            Event::SoftBreak => {
                if in_code_block {
                    out.push('\n');
                } else {
                    out.push(' ');
                }
            }
            Event::HardBreak => out.push('\n'),
            Event::Rule => out.push_str("\n────────\n"),
            Event::Html(html) => out.push_str(&glib::markup_escape_text(&html)),
            _ => {}
        }
    }
    let trimmed = out.trim_matches('\n').to_string();
    if trimmed.is_empty() {
        String::new()
    } else {
        trimmed
    }
}

fn derive_title(text: &str) -> String {
    let first_line = text.lines().next().unwrap_or(text).trim();
    let mut title: String = first_line.chars().take(48).collect();
    if first_line.chars().count() > 48 {
        title.push('…');
    }
    if title.is_empty() {
        t("chat_new_title")
    } else {
        title
    }
}

impl Ui {
    pub fn connect_chat(self: &Rc<Self>) {
        {
            let ui = self.clone();
            self.chat_page.new_btn.connect_clicked(move |_| {
                ui.new_conversation();
            });
        }
        {
            let ui = self.clone();
            self.chat_page.delete_btn.connect_clicked(move |_| {
                ui.delete_active_conversation();
            });
        }
        {
            let ui = self.clone();
            self.chat_page
                .conv_list
                .connect_row_selected(move |_, row| {
                    if ui.chat_page.conv_guard.get() {
                        return;
                    }
                    if ui.stream.borrow().is_some() {
                        return;
                    }
                    let Some(row) = row else { return };
                    let index = row.index() as usize;
                    let id = ui
                        .conversations
                        .borrow()
                        .get(index)
                        .map(|conv| conv.id.clone());
                    if let Some(id) = id {
                        ui.load_conversation(&id);
                    }
                });
        }
        {
            let ui = self.clone();
            self.chat_page.send_btn.connect_clicked(move |_| {
                ui.on_send_clicked();
            });
        }
        {
            let ui = self.clone();
            let controller = gtk::EventControllerKey::new();
            controller.connect_key_pressed(move |_, key, _, state| {
                if (key == gdk::Key::Return || key == gdk::Key::KP_Enter)
                    && state.contains(gdk::ModifierType::CONTROL_MASK)
                {
                    ui.on_send_clicked();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            });
            self.chat_page.input.add_controller(controller);
        }
    }

    pub fn refresh_initial(self: &Rc<Self>) {
        let list = backend_chat::list_conversations();
        self.conversations.replace(list);
        self.chat_page
            .rebuild_conv_list(&self.conversations.borrow());
        self.chat_page
            .update_server_status(&self.server_status.borrow());
        let first = self
            .conversations
            .borrow()
            .first()
            .map(|conv| conv.id.clone());
        if let Some(id) = first {
            self.load_conversation(&id);
        } else {
            self.chat_page.show_empty_state();
        }
    }

    pub fn refresh_conversations(&self, select_id: Option<&str>) {
        let list = backend_chat::list_conversations();
        let index = select_id.and_then(|id| list.iter().position(|conv| conv.id == id));
        self.conversations.replace(list);
        self.chat_page
            .rebuild_conv_list(&self.conversations.borrow());
        if let Some(index) = index {
            self.chat_page.select_index(index as i32);
        }
    }

    pub fn load_conversation(self: &Rc<Self>, id: &str) {
        let conv = self
            .conversations
            .borrow()
            .iter()
            .find(|conv| conv.id == id)
            .cloned();
        let Some(conv) = conv else { return };
        *self.active_conv.borrow_mut() = Some(conv.clone());
        self.chat_page.title_label.set_label(&conv.title);
        self.chat_page
            .temperature
            .set_value(conv.params.temperature);
        self.chat_page.top_p.set_value(conv.params.top_p);
        self.chat_page
            .max_tokens
            .set_value(conv.params.max_tokens as f64);
        self.chat_page
            .system_prompt
            .set_text(&conv.params.system_prompt);
        self.chat_page.render_messages(&conv);
        if let Some(index) = self
            .conversations
            .borrow()
            .iter()
            .position(|item| item.id == id)
        {
            self.chat_page.select_index(index as i32);
        }
    }

    pub fn new_conversation(self: &Rc<Self>) {
        if self.stream.borrow().is_some() {
            return;
        }
        let params = self.chat_page.current_params();
        let now = backend_chat::now_secs();
        let conv = Conversation {
            id: backend_chat::new_id(),
            title: t("chat_new_title"),
            created_at: now,
            updated_at: now,
            model: self.cfg.borrow().launch.display_name(),
            params,
            messages: Vec::new(),
        };
        if let Err(err) = backend_chat::save_conversation(&conv) {
            self.toast(err);
            return;
        }
        *self.active_conv.borrow_mut() = Some(conv.clone());
        self.chat_page.title_label.set_label(&conv.title);
        self.chat_page.show_empty_state();
        self.chat_page.title_label.set_label(&conv.title);
        self.refresh_conversations(Some(&conv.id));
        self.chat_page.input.grab_focus();
    }

    pub fn delete_active_conversation(self: &Rc<Self>) {
        if self.stream.borrow().is_some() {
            return;
        }
        let active = self.active_conv.borrow_mut().take();
        let Some(conv) = active else { return };
        if let Err(err) = backend_chat::delete_conversation(&conv.id) {
            self.toast(err);
            return;
        }
        self.refresh_conversations(None);
        self.chat_page.show_empty_state();
        self.toast(t("toast_chat_deleted"));
    }

    pub fn on_send_clicked(self: &Rc<Self>) {
        if let Some(stream) = self.stream.borrow().as_ref() {
            stream
                .cancel
                .store(true, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        let status = self.server_status.borrow().clone();
        if !matches!(status.phase, ServerPhase::Running) {
            self.toast(t("chat_server_not_running"));
            return;
        }
        let buffer = self.chat_page.input.buffer();
        let text = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .trim()
            .to_string();
        if text.is_empty() {
            return;
        }
        let params = self.chat_page.current_params();
        let now = backend_chat::now_secs();

        let mut conv = match self.active_conv.borrow().clone() {
            Some(conv) => conv,
            None => Conversation {
                id: backend_chat::new_id(),
                title: t("chat_new_title"),
                created_at: now,
                updated_at: now,
                model: String::new(),
                params: params.clone(),
                messages: Vec::new(),
            },
        };
        if conv.messages.is_empty() {
            conv.title = derive_title(&text);
        }
        let conv_title = conv.title.clone();
        conv.params = params.clone();
        conv.model = if !status.served_name.trim().is_empty() {
            status.served_name.clone()
        } else if !status.model.trim().is_empty() {
            config::short_model_name(&status.model)
        } else {
            self.cfg.borrow().launch.display_name()
        };
        conv.updated_at = now;
        conv.messages.push(ChatMessage {
            role: "user".to_string(),
            content: text.clone(),
            reasoning: None,
            tps: None,
            created_at: now,
        });
        if let Err(err) = backend_chat::save_conversation(&conv) {
            self.toast(err);
            return;
        }
        let request_messages = conv.messages.clone();
        let conv_id = conv.id.clone();

        clear_placeholder_if_needed(&self.chat_page.messages_box);
        let user_widget = build_message_widget(conv.messages.last().unwrap());
        self.chat_page.messages_box.append(&user_widget.root);
        buffer.set_text("");
        scroll_to_bottom(&self.chat_page.messages_scroll);

        conv.messages.push(ChatMessage {
            role: "assistant".to_string(),
            content: String::new(),
            reasoning: None,
            tps: None,
            created_at: now,
        });
        let msg_index = conv.messages.len() - 1;
        let assistant_widget = build_message_widget(conv.messages.last().unwrap());
        assistant_widget.content.set_markup("…");
        self.chat_page.messages_box.append(&assistant_widget.root);
        scroll_to_bottom(&self.chat_page.messages_scroll);

        *self.active_conv.borrow_mut() = Some(conv);
        self.chat_page.title_label.set_label(&conv_title);
        self.refresh_conversations(Some(&conv_id));

        let cancel = Arc::new(AtomicBool::new(false));
        *self.stream.borrow_mut() = Some(StreamState {
            conv_id: conv_id.clone(),
            msg_index,
            content: String::new(),
            reasoning: String::new(),
            content_label: assistant_widget.content,
            reasoning_label: assistant_widget.reasoning,
            footer_label: assistant_widget.footer,
            last_render: Instant::now(),
            cancel: cancel.clone(),
        });
        self.chat_page
            .send_btn
            .set_child(Some(&symbol_icon("elu-stop-dark")));
        self.chat_page
            .send_btn
            .set_tooltip_text(Some(&t("btn_stop")));
        self.chat_page.conv_list.set_sensitive(false);
        self.chat_page.new_btn.set_sensitive(false);
        self.chat_page.delete_btn.set_sensitive(false);

        let request = ChatRequest {
            base_url: status.base_url(),
            api_key: status.api_key.clone(),
            model: if !status.served_name.trim().is_empty() {
                status.served_name.clone()
            } else {
                self.cfg.borrow().launch.display_name()
            },
            conv_id,
            messages: request_messages,
            params,
        };
        backend_chat::spawn_chat(request, self.tx.clone(), cancel);
    }

    pub fn handle_chat_delta(&self, conv_id: &str, delta: &str, reasoning: &str) {
        let mut guard = self.stream.borrow_mut();
        let Some(stream) = guard.as_mut() else { return };
        if stream.conv_id != conv_id {
            return;
        }
        stream.content.push_str(delta);
        stream.reasoning.push_str(reasoning);
        if stream.last_render.elapsed() >= Duration::from_millis(80) {
            render_stream(&self.chat_page.messages_scroll, stream);
            stream.last_render = Instant::now();
        }
    }

    pub fn handle_chat_finished(
        self: &Rc<Self>,
        conv_id: &str,
        usage: ChatUsage,
        error: Option<String>,
        cancelled: bool,
    ) {
        let taken = self.stream.borrow_mut().take();
        let Some(stream) = taken else { return };
        if stream.conv_id != conv_id {
            *self.stream.borrow_mut() = Some(stream);
            return;
        }
        render_stream(&self.chat_page.messages_scroll, &stream);
        if stream.content.is_empty() {
            if cancelled {
                stream
                    .content_label
                    .set_markup(&glib::markup_escape_text(&t("chat_cancelled")));
            } else if error.is_some() {
                stream.content_label.set_markup("");
            }
        }

        let mut parts: Vec<String> = Vec::new();
        if let Some(completion) = usage.completion_tokens {
            parts.push(tf("chat_tokens", &[("n", completion.to_string())]));
        }
        if let Some(tps) = usage.tokens_per_sec {
            parts.push(tf("chat_tps", &[("value", format!("{tps:.1}"))]));
        }
        if let Some(prompt) = usage.prompt_tokens {
            parts.push(tf("chat_prompt_tokens", &[("n", prompt.to_string())]));
        }
        if cancelled {
            parts.push(t("chat_cancelled"));
        }
        if let Some(err) = &error {
            parts.push(format!("{}: {}", t("chat_error"), terr(err)));
            stream.footer_label.add_css_class("error");
        }
        if parts.is_empty() {
            stream.footer_label.set_visible(false);
        } else {
            stream.footer_label.set_label(&parts.join(" · "));
            stream.footer_label.set_visible(true);
        }

        let now = backend_chat::now_secs();
        let mut updated_conv: Option<Conversation> = None;
        {
            let mut guard = self.active_conv.borrow_mut();
            if let Some(conv) = guard.as_mut()
                && conv.id == conv_id
            {
                if let Some(message) = conv.messages.get_mut(stream.msg_index) {
                    message.content = stream.content.clone();
                    message.reasoning = if stream.reasoning.trim().is_empty() {
                        None
                    } else {
                        Some(stream.reasoning.clone())
                    };
                    message.tps = usage.tokens_per_sec;
                }
                conv.updated_at = now;
                let _ = backend_chat::save_conversation(conv);
                updated_conv = Some(conv.clone());
            }
        }
        if let Some(conv) = &updated_conv {
            let mut list = self.conversations.borrow_mut();
            if let Some(existing) = list.iter_mut().find(|item| item.id == conv.id) {
                *existing = conv.clone();
            } else {
                list.push(conv.clone());
            }
        }
        let list_snapshot = self.conversations.borrow().clone();
        self.chat_page.rebuild_conv_list(&list_snapshot);
        if let Some(index) = list_snapshot.iter().position(|conv| conv.id == conv_id) {
            self.chat_page.select_index(index as i32);
        }

        self.chat_page
            .send_btn
            .set_child(Some(&symbol_icon("elu-send-dark")));
        self.chat_page
            .send_btn
            .set_tooltip_text(Some(&t("btn_send")));
        self.chat_page.conv_list.set_sensitive(true);
        self.chat_page.new_btn.set_sensitive(true);
        self.chat_page.delete_btn.set_sensitive(true);
        if let Some(err) = error {
            self.toast(terr(&err));
        }
        scroll_to_bottom(&self.chat_page.messages_scroll);
    }
}

fn render_stream(scroll: &gtk::ScrolledWindow, stream: &StreamState) {
    if stream.content.is_empty() {
        stream.content_label.set_markup("…");
    } else {
        stream
            .content_label
            .set_markup(&markdown_to_pango(&stream.content));
    }
    if stream.reasoning.trim().is_empty() {
        stream.reasoning_label.set_visible(false);
    } else {
        stream.reasoning_label.set_label(&stream.reasoning);
        stream.reasoning_label.set_visible(true);
    }
    scroll_to_bottom(scroll);
}

fn clear_placeholder_if_needed(container: &gtk::Box) {
    let mut child = container.first_child();
    while let Some(widget) = child {
        let next = widget.next_sibling();
        if !widget.has_css_class("message") {
            container.remove(&widget);
        }
        child = next;
    }
}
