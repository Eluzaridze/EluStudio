use crate::backend::chat::Conversation;
use crate::backend::env;
use crate::backend::gpu::{self, GpuInfo};
use crate::backend::models::{self as backend_models, ModelInfo};
use crate::backend::server::{ServerCtl, ServerPhase, ServerStatus};
use crate::config::{self, APP_NAME, Config};
use crate::events::UiEvent;
use crate::i18n::{t, tf};
use adw::prelude::*;
use gtk::glib;
use gtk::pango;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub mod chat;
pub mod models;
pub mod server;
pub mod settings;
pub mod setup;

const PAGE_NAMES: [&str; 5] = ["models", "server", "chat", "env", "settings"];
const CSS: &str = include_str!("../../data/style.css");
pub fn icon_symbol(name: &str) -> &'static str {
    match name {
        "elu-logo" | "elu-logo-dark" => "◆",
        "elu-models" => "▦",
        "elu-server" | "elu-play" => "▶",
        "elu-chat" => "◉",
        "elu-env" | "elu-settings" => "⚙",
        "elu-history" => "☰",
        "elu-plus" => "+",
        "elu-trash" => "×",
        "elu-copy" => "□",
        "elu-folder" | "elu-folder-open" => "▱",
        "elu-download" => "↓",
        "elu-send" | "elu-send-dark" => "↗",
        "elu-stop" | "elu-stop-dark" => "■",
        "elu-refresh" => "↻",
        "elu-status" | "elu-dot-success" | "elu-dot-warning" | "elu-dot-error" => "●",
        "elu-warning" | "elu-error" => "!",
        "elu-pending" => "○",
        "elu-check" => "✓",
        "elu-loading" => "◐",
        _ => "•",
    }
}

pub fn symbol_icon(name: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(icon_symbol(name)));
    label.add_css_class("symbol-icon");
    label.set_halign(gtk::Align::Center);
    label.set_valign(gtk::Align::Center);
    label
}

pub fn symbol_button(name: &str) -> gtk::Button {
    let button = gtk::Button::new();
    button.set_child(Some(&symbol_icon(name)));
    button.add_css_class("symbol-button");
    button
}

pub trait SymbolLabelExt {
    fn set_icon_name(&self, name: Option<&str>);
    fn set_pixel_size(&self, size: i32);
}

impl SymbolLabelExt for gtk::Label {
    fn set_icon_name(&self, name: Option<&str>) {
        self.set_text(name.map(icon_symbol).unwrap_or(""));
    }

    fn set_pixel_size(&self, size: i32) {
        let class = match size {
            0..=11 => "symbol-xs",
            12..=17 => "symbol-sm",
            18..=25 => "symbol-md",
            _ => "symbol-lg",
        };
        self.add_css_class(class);
    }
}

pub fn open_folder(path: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|err| err.to_string())?;
    std::process::Command::new("xdg-open")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|err| err.to_string())?;
    Ok(())
}

pub fn load_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

pub fn terr(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("err_spawn: ") {
        return tf("err_spawn", &[("msg", rest.to_string())]);
    }
    if raw == env::ERR_CANCELLED {
        return t("err_cancelled");
    }
    if raw == "GGUF_ONLY" {
        return t("err_gguf_only");
    }
    let translated = t(raw);
    if translated == raw {
        raw.to_string()
    } else {
        translated
    }
}

pub fn nav_row(icon: &str, title: &str, subtitle: &str) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    content.add_css_class("nav-item");
    let icon_holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    icon_holder.add_css_class("nav-icon");
    icon_holder.set_valign(gtk::Align::Center);
    icon_holder.set_halign(gtk::Align::Center);
    let image = symbol_icon(icon);
    image.set_pixel_size(16);
    icon_holder.append(&image);
    content.append(&icon_holder);

    let texts = gtk::Box::new(gtk::Orientation::Vertical, 1);
    texts.set_valign(gtk::Align::Center);
    texts.set_hexpand(true);
    let title_label = gtk::Label::new(Some(title));
    title_label.set_xalign(0.0);
    title_label.add_css_class("nav-title");
    let sub_label = gtk::Label::new(Some(subtitle));
    sub_label.set_xalign(0.0);
    sub_label.set_ellipsize(pango::EllipsizeMode::End);
    sub_label.add_css_class("nav-sub");
    texts.append(&title_label);
    texts.append(&sub_label);
    content.append(&texts);
    row.set_child(Some(&content));
    row
}

pub fn page_header(title: &str, subtitle: &str) -> gtk::Box {
    let header = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let title_label = gtk::Label::new(Some(title));
    title_label.set_xalign(0.0);
    title_label.add_css_class("page-title");
    let sub = gtk::Label::new(Some(subtitle));
    sub.set_xalign(0.0);
    sub.set_wrap(true);
    sub.add_css_class("page-subtitle");
    header.append(&title_label);
    header.append(&sub);
    header
}

pub fn panel(child: &impl IsA<gtk::Widget>) -> gtk::Box {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.add_css_class("panel");
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 0);
    inner.add_css_class("panel-body");
    inner.append(child);
    outer.append(&inner);
    outer
}

pub fn tinted_panel(child: &impl IsA<gtk::Widget>, variant: &str) -> gtk::Box {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.add_css_class("panel");
    outer.add_css_class(variant);
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 0);
    inner.add_css_class("panel-body");
    inner.append(child);
    outer.append(&inner);
    outer
}

pub fn section_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class("section-title");
    label.set_margin_top(6);
    label
}

pub fn chip(text: &str, variant: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("chip");
    if !variant.is_empty() {
        label.add_css_class(variant);
    }
    label.set_valign(gtk::Align::Center);
    label
}

pub fn dot_image() -> gtk::Label {
    let image = symbol_icon("elu-status");
    image.set_pixel_size(9);
    image.add_css_class("dot-idle");
    image
}

pub fn set_dot(image: &gtk::Label, class: &str) {
    for item in ["dot-success", "dot-warning", "dot-error", "dot-idle"] {
        image.remove_css_class(item);
    }
    let icon = match class {
        "dot-success" => "elu-dot-success",
        "dot-warning" => "elu-dot-warning",
        "dot-error" => "elu-dot-error",
        _ => "elu-status",
    };
    image.set_icon_name(Some(icon));
    image.add_css_class(class);
}

pub fn clear_box(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn append_log(view: &gtk::TextView, scroll: &gtk::ScrolledWindow, line: &str, max_lines: i32) {
    let buffer = view.buffer();
    if buffer.line_count() > max_lines {
        let mut start = buffer.start_iter();
        let mut end = buffer.start_iter();
        end.forward_lines((max_lines / 4).max(1));
        buffer.delete(&mut start, &mut end);
    }
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, line);
    buffer.insert(&mut end, "\n");
    scroll_to_bottom(scroll);
}

pub fn scroll_to_bottom(scroll: &gtk::ScrolledWindow) {
    let adjustment = scroll.vadjustment();
    glib::timeout_add_local_once(Duration::from_millis(40), move || {
        adjustment.set_value(adjustment.upper());
    });
}

pub struct Ui {
    pub window: adw::ApplicationWindow,
    pub cfg: Rc<RefCell<Config>>,
    pub tx: Sender<UiEvent>,
    pub rx: RefCell<Receiver<UiEvent>>,
    pub ctl: Arc<Mutex<ServerCtl>>,
    pub stack: gtk::Stack,
    pub nav: gtk::ListBox,
    pub toast_overlay: adw::ToastOverlay,
    pub env_banner: gtk::Revealer,
    pub env_banner_btn: gtk::Button,
    pub side_env_dot: gtk::Label,
    pub side_env_label: gtk::Label,
    pub side_server_dot: gtk::Label,
    pub side_server_label: gtk::Label,
    pub side_gpu_name: gtk::Label,
    pub side_gpu_mem: gtk::Label,
    pub side_gpu_bar: gtk::ProgressBar,
    pub setup_page: setup::SetupPage,
    pub models_page: models::ModelsPage,
    pub server_page: server::ServerPage,
    pub chat_page: chat::ChatPage,
    pub settings_page: settings::SettingsPage,
    pub env_info: RefCell<Option<env::EnvInfo>>,
    pub env_installing: Cell<bool>,
    pub env_cancel: RefCell<Arc<AtomicBool>>,
    pub env_pid: RefCell<Arc<Mutex<Option<u32>>>>,
    pub server_status: RefCell<ServerStatus>,
    pub local_models: RefCell<Vec<ModelInfo>>,
    pub downloads: RefCell<HashMap<String, models::DownloadRow>>,
    pub search_busy: Cell<bool>,
    pub conversations: RefCell<Vec<Conversation>>,
    pub active_conv: RefCell<Option<Conversation>>,
    pub stream: RefCell<Option<chat::StreamState>>,
    pub closing: Cell<bool>,
}

impl Ui {
    pub fn new(
        app: &adw::Application,
        tx: Sender<UiEvent>,
        rx: Receiver<UiEvent>,
        cfg: Rc<RefCell<Config>>,
        ctl: Arc<Mutex<ServerCtl>>,
    ) -> Rc<Self> {
        let (width, height) = {
            let guard = cfg.borrow();
            (guard.window_width, guard.window_height)
        };
        let _ = std::fs::create_dir_all(config::models_dir());
        let cfg_snapshot = cfg.borrow().clone();

        let setup_page = setup::build();
        let models_page = models::build();
        let server_page = server::build(&cfg_snapshot);
        let chat_page = chat::build();
        let settings_page = settings::build(&cfg_snapshot);

        let stack = gtk::Stack::new();
        stack.add_titled(&models_page.root, Some("models"), &t("nav_models"));
        stack.add_titled(&server_page.root, Some("server"), &t("nav_server"));
        stack.add_titled(&chat_page.root, Some("chat"), &t("nav_chat"));
        stack.add_titled(&setup_page.root, Some("env"), &t("nav_env"));
        stack.add_titled(&settings_page.root, Some("settings"), &t("nav_settings"));
        stack.set_vexpand(true);
        stack.set_hexpand(true);

        let nav = gtk::ListBox::new();
        nav.set_selection_mode(gtk::SelectionMode::Single);
        nav.set_activate_on_single_click(true);
        nav.add_css_class("studio-nav");
        nav.set_margin_top(10);
        nav.set_margin_bottom(6);
        nav.set_margin_start(10);
        nav.set_margin_end(10);
        let nav_items = [
            ("elu-models", t("nav_models"), t("nav_models_desc")),
            ("elu-server", t("nav_server"), t("nav_server_desc")),
            ("elu-chat", t("nav_chat"), t("nav_chat_desc")),
            ("elu-env", t("nav_env"), t("nav_env_desc")),
            ("elu-settings", t("nav_settings"), t("nav_settings_desc")),
        ];
        for (icon, title, subtitle) in &nav_items {
            nav.append(&nav_row(icon, title, subtitle));
        }

        let side_env_dot = dot_image();
        let side_env_label = gtk::Label::new(Some(&t("side_env_missing")));
        side_env_label.add_css_class("side-value");
        side_env_label.set_ellipsize(pango::EllipsizeMode::End);
        let side_server_dot = dot_image();
        let side_server_label = gtk::Label::new(Some(&t("status_stopped")));
        side_server_label.add_css_class("side-value");
        side_server_label.set_ellipsize(pango::EllipsizeMode::End);
        let side_gpu_name = gtk::Label::new(Some(&t("side_gpu_none")));
        side_gpu_name.set_xalign(0.0);
        side_gpu_name.set_ellipsize(pango::EllipsizeMode::End);
        let side_gpu_mem = gtk::Label::new(None);
        side_gpu_mem.set_xalign(0.0);
        side_gpu_mem.add_css_class("side-dim");
        let side_gpu_bar = gtk::ProgressBar::new();
        side_gpu_bar.add_css_class("side-gpu-bar");
        side_gpu_bar.set_show_text(false);
        side_gpu_bar.set_visible(false);

        let side_card = gtk::Box::new(gtk::Orientation::Vertical, 10);
        side_card.add_css_class("side-card");
        side_card.set_margin_start(12);
        side_card.set_margin_end(12);
        side_card.set_margin_bottom(14);
        let side_inner = gtk::Box::new(gtk::Orientation::Vertical, 9);
        side_inner.set_margin_top(12);
        side_inner.set_margin_bottom(12);
        side_inner.set_margin_start(12);
        side_inner.set_margin_end(12);
        let side_heading = gtk::Label::new(Some(&t("side_status")));
        side_heading.set_xalign(0.0);
        side_heading.add_css_class("side-heading");
        side_inner.append(&side_heading);

        let env_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let env_caption = gtk::Label::new(Some(&t("side_env")));
        env_caption.set_xalign(0.0);
        env_caption.set_hexpand(true);
        env_caption.add_css_class("side-dim");
        env_row.append(&side_env_dot);
        env_row.append(&env_caption);
        env_row.append(&side_env_label);
        side_inner.append(&env_row);

        let server_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let server_caption = gtk::Label::new(Some(&t("side_server")));
        server_caption.set_xalign(0.0);
        server_caption.set_hexpand(true);
        server_caption.add_css_class("side-dim");
        server_row.append(&side_server_dot);
        server_row.append(&server_caption);
        server_row.append(&side_server_label);
        side_inner.append(&server_row);

        let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
        side_inner.append(&sep);

        let gpu_caption = gtk::Label::new(Some(&t("side_gpu")));
        gpu_caption.set_xalign(0.0);
        gpu_caption.add_css_class("side-heading");
        side_inner.append(&gpu_caption);
        side_inner.append(&side_gpu_name);
        side_inner.append(&side_gpu_mem);
        side_inner.append(&side_gpu_bar);
        side_card.append(&side_inner);

        let sidebar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sidebar_box.add_css_class("studio-sidebar");
        sidebar_box.set_width_request(248);
        sidebar_box.set_vexpand(true);
        sidebar_box.append(&nav);
        let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        spacer.set_vexpand(true);
        sidebar_box.append(&spacer);
        sidebar_box.append(&side_card);

        let env_banner = gtk::Revealer::new();
        env_banner.set_transition_type(gtk::RevealerTransitionType::SlideDown);
        env_banner.set_reveal_child(true);
        let banner_box = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        banner_box.add_css_class("banner");
        banner_box.set_margin_top(12);
        banner_box.set_margin_start(28);
        banner_box.set_margin_end(28);
        let banner_icon = symbol_icon("elu-warning");
        let banner_label = gtk::Label::new(Some(&t("env_banner_not_ready")));
        banner_label.set_xalign(0.0);
        banner_label.set_hexpand(true);
        banner_label.set_wrap(true);
        let env_banner_btn = gtk::Button::with_label(&t("btn_setup_env"));
        env_banner_btn.add_css_class("soft-btn");
        banner_box.append(&banner_icon);
        banner_box.append(&banner_label);
        banner_box.append(&env_banner_btn);
        env_banner.set_child(Some(&banner_box));

        let content_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content_box.add_css_class("studio-content");
        content_box.set_hexpand(true);
        content_box.set_vexpand(true);
        content_box.append(&env_banner);
        content_box.append(&stack);

        let body_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body_box.set_hexpand(true);
        body_box.set_vexpand(true);
        body_box.append(&sidebar_box);
        body_box.append(&content_box);

        let header = adw::HeaderBar::new();
        header.add_css_class("studio-topbar");
        header.set_show_title(false);
        let brand_box = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let brand_mark = gtk::Box::new(gtk::Orientation::Vertical, 0);
        brand_mark.add_css_class("brand-mark");
        brand_mark.set_halign(gtk::Align::Center);
        brand_mark.set_valign(gtk::Align::Center);
        let brand_icon = symbol_icon("elu-logo-dark");
        brand_icon.set_pixel_size(16);
        brand_icon.set_halign(gtk::Align::Center);
        brand_icon.set_valign(gtk::Align::Center);
        brand_mark.append(&brand_icon);
        let brand_texts = gtk::Box::new(gtk::Orientation::Vertical, 0);
        brand_texts.set_valign(gtk::Align::Center);
        let brand_title = gtk::Label::new(Some(APP_NAME));
        brand_title.set_xalign(0.0);
        brand_title.add_css_class("brand-title");
        let brand_sub = gtk::Label::new(Some("LOCAL AI WORKSPACE"));
        brand_sub.set_xalign(0.0);
        brand_sub.add_css_class("brand-sub");
        brand_texts.append(&brand_title);
        brand_texts.append(&brand_sub);
        brand_box.append(&brand_mark);
        brand_box.append(&brand_texts);
        header.pack_start(&brand_box);

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&body_box));

        let toast_overlay = adw::ToastOverlay::new();
        toast_overlay.set_child(Some(&toolbar));

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(APP_NAME)
            .default_width(width)
            .default_height(height)
            .content(&toast_overlay)
            .build();

        let ui = Rc::new(Self {
            window,
            cfg,
            tx,
            rx: RefCell::new(rx),
            ctl,
            stack,
            nav,
            toast_overlay,
            env_banner,
            env_banner_btn,
            side_env_dot,
            side_env_label,
            side_server_dot,
            side_server_label,
            side_gpu_name,
            side_gpu_mem,
            side_gpu_bar,
            setup_page,
            models_page,
            server_page,
            chat_page,
            settings_page,
            env_info: RefCell::new(None),
            env_installing: Cell::new(false),
            env_cancel: RefCell::new(Arc::new(AtomicBool::new(false))),
            env_pid: RefCell::new(Arc::new(Mutex::new(None))),
            server_status: RefCell::new(ServerStatus::default()),
            local_models: RefCell::new(Vec::new()),
            downloads: RefCell::new(HashMap::new()),
            search_busy: Cell::new(false),
            conversations: RefCell::new(Vec::new()),
            active_conv: RefCell::new(None),
            stream: RefCell::new(None),
            closing: Cell::new(false),
        });
        ui.connect_all();
        ui.window.present();
        ui
    }

    fn connect_all(self: &Rc<Self>) {
        self.connect_setup();
        self.connect_models();
        self.connect_server();
        self.connect_chat();
        self.connect_settings();

        let ui = self.clone();
        self.nav.connect_row_selected(move |_, row| {
            let Some(row) = row else { return };
            let index = row.index();
            if let Some(name) = PAGE_NAMES.get(index as usize)
                && ui.stack.visible_child_name().as_deref() != Some(*name)
            {
                ui.stack.set_visible_child_name(name);
            }
        });

        let ui = self.clone();
        self.env_banner_btn.connect_clicked(move |_| {
            ui.show_page("env");
        });

        let ui = self.clone();
        self.window.connect_close_request(move |_| {
            if ui.env_installing.get() && !ui.closing.get() {
                let dialog = adw::AlertDialog::new(
                    Some(&t("close_while_installing_title")),
                    Some(&t("close_while_installing_body")),
                );
                dialog.add_response("stay", &t("btn_stay"));
                dialog.add_response("close", &t("btn_close_anyway"));
                dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
                dialog.set_default_response(Some("stay"));
                dialog.set_close_response("stay");
                let weak = Rc::downgrade(&ui);
                dialog.choose(
                    Some(&ui.window),
                    None::<&gtk::gio::Cancellable>,
                    move |response| {
                        if response != "close" {
                            return;
                        }
                        let Some(ui) = weak.upgrade() else { return };
                        ui.closing.set(true);
                        env::cancel_env(&ui.env_cancel.borrow(), &ui.env_pid.borrow());
                        ui.window.close();
                    },
                );
                return glib::Propagation::Stop;
            }
            {
                let mut cfg = ui.cfg.borrow_mut();
                ui.settings_page.collect_into(&mut cfg);
                ui.server_page.read_into(&mut cfg.launch);
                let _ = cfg.save();
            }
            glib::Propagation::Proceed
        });

        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(40), move || {
            let Some(ui) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            ui.drain_events();
            ui.tick_animations();
            glib::ControlFlow::Continue
        });

        let initial = std::env::var("ELUSTUDIO_PAGE")
            .ok()
            .and_then(|name| PAGE_NAMES.iter().position(|item| *item == name))
            .unwrap_or(0);
        if let Some(row) = self.nav.row_at_index(initial as i32) {
            self.nav.select_row(Some(&row));
            self.stack.set_visible_child_name(PAGE_NAMES[initial]);
        }

        self.update_sidebar_env(None);
        self.update_sidebar_gpu(None);
        self.refresh_initial();
        self.recheck_env();
        self.rescan_models();

        let tx_gpu = self.tx.clone();
        std::thread::spawn(move || {
            loop {
                let info = gpu::gpu_info();
                if tx_gpu.send(UiEvent::GpuUpdated(info)).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_secs(4));
            }
        });
    }

    pub fn toast(&self, message: impl AsRef<str>) {
        let text = message.as_ref();
        if text.is_empty() {
            return;
        }
        let toast = adw::Toast::new(text);
        toast.set_timeout(3);
        self.toast_overlay.add_toast(toast);
    }

    pub fn save_cfg(&self) {
        if let Err(err) = self.cfg.borrow().save() {
            self.toast(err);
        }
    }

    pub fn show_page(&self, name: &str) {
        self.stack.set_visible_child_name(name);
        if let Some(index) = PAGE_NAMES.iter().position(|item| *item == name)
            && let Some(row) = self.nav.row_at_index(index as i32)
        {
            self.nav.select_row(Some(&row));
        }
    }

    pub fn set_env_banner(&self, visible: bool) {
        self.env_banner.set_reveal_child(visible);
    }

    pub fn recheck_env(&self) {
        let cfg = self.cfg.borrow().clone();
        env::check_env_async(cfg, self.tx.clone());
    }

    pub fn rescan_models(&self) {
        let cfg = self.cfg.borrow().clone();
        backend_models::scan_local_async(cfg, self.tx.clone());
    }

    pub fn open_models_folder(&self) {
        if let Err(err) = open_folder(&config::models_dir()) {
            self.toast(tf("toast_folder_error", &[("error", err)]));
        }
    }

    fn tick_animations(&self) {
        if self.env_installing.get() {
            self.setup_page.progress.pulse();
            self.setup_page.tick_elapsed();
        }
        if let ServerPhase::Starting { progress: None, .. } = self.server_status.borrow().phase {
            self.server_page.progress.pulse();
        }
    }

    pub fn drain_events(self: &Rc<Self>) {
        let events: Vec<UiEvent> = {
            let rx = self.rx.borrow();
            let mut out = Vec::new();
            while let Ok(event) = rx.try_recv() {
                out.push(event);
            }
            out
        };
        for event in events {
            self.handle_event(event);
        }
    }

    fn handle_event(self: &Rc<Self>, event: UiEvent) {
        match event {
            UiEvent::EnvChecked(info) => {
                *self.env_info.borrow_mut() = Some(info.clone());
                if self.env_installing.get() {
                    return;
                }
                self.apply_env_info(&info);
                if info.ready {
                    self.set_env_banner(false);
                } else {
                    self.set_env_banner(true);
                }
            }
            UiEvent::EnvStage(stage) => self.handle_env_stage(stage),
            UiEvent::EnvLog(line) => self.setup_page.append_log(&line),
            UiEvent::EnvProgress(line) => self.setup_page.set_live_progress(&line),
            UiEvent::EnvFinished(result) => self.handle_env_finished(result),
            UiEvent::GpuUpdated(info) => {
                self.setup_page.apply_gpu(info.as_ref());
                self.update_sidebar_gpu(info.as_ref());
            }
            UiEvent::ModelsScanned(list) => self.handle_models_scanned(list),
            UiEvent::SearchStarted => self.models_page.set_search_busy(true),
            UiEvent::SearchDone(result) => self.handle_search_done(result),
            UiEvent::DownloadProgress { repo, done, total } => {
                self.handle_download_progress(&repo, done, total)
            }
            UiEvent::DownloadFinished {
                repo,
                ok,
                error,
                cancelled,
            } => self.handle_download_finished(&repo, ok, error, cancelled),
            UiEvent::ServerStatus(status) => self.handle_server_status(status),
            UiEvent::ServerLog(line) => self.handle_server_log(&line),
            UiEvent::ServerMetrics(metrics) => self.handle_server_metrics(&metrics),
            UiEvent::ChatDelta {
                conv_id,
                delta,
                reasoning,
            } => self.handle_chat_delta(&conv_id, &delta, &reasoning),
            UiEvent::ChatFinished {
                conv_id,
                usage,
                error,
                cancelled,
            } => self.handle_chat_finished(&conv_id, usage, error, cancelled),
            UiEvent::Toast(message) => self.toast(message),
        }
    }

    pub fn handle_server_status(&self, status: ServerStatus) {
        let previous_failed = matches!(self.server_status.borrow().phase, ServerPhase::Failed(_));
        *self.server_status.borrow_mut() = status.clone();
        self.server_page.apply_status(&status);
        self.chat_page.update_server_status(&status);
        self.update_sidebar_server(&status);
        if let ServerPhase::Failed(key) = &status.phase
            && !previous_failed
        {
            self.toast(format!("{}: {}", t("status_failed"), terr(key)));
        }
    }

    pub fn update_sidebar_env(&self, info: Option<&env::EnvInfo>) {
        let (class, text) = if self.env_installing.get() {
            ("dot-warning", t("side_env_installing"))
        } else {
            match info {
                Some(info) if info.ready => ("dot-success", t("side_env_ready")),
                Some(info) => {
                    let key = info.message_key.unwrap_or("env_not_installed");
                    if key == "env_broken" {
                        ("dot-error", t("side_env_error"))
                    } else if key == "env_incomplete" {
                        ("dot-warning", t("env_incomplete"))
                    } else {
                        ("dot-idle", t("side_env_missing"))
                    }
                }
                None => ("dot-idle", t("side_env_missing")),
            }
        };
        set_dot(&self.side_env_dot, class);
        self.side_env_label.set_label(&text);
        self.side_env_label.set_tooltip_text(Some(&text));
    }

    pub fn update_sidebar_server(&self, status: &ServerStatus) {
        let (class, text) = match &status.phase {
            ServerPhase::Stopped => ("dot-idle", t("status_stopped")),
            ServerPhase::Starting { phase_key, .. } => ("dot-warning", t(phase_key)),
            ServerPhase::Running => ("dot-success", t("status_running")),
            ServerPhase::Stopping => ("dot-warning", t("status_stopping")),
            ServerPhase::Failed(_) => ("dot-error", t("status_failed")),
        };
        set_dot(&self.side_server_dot, class);
        self.side_server_label.set_label(&text);
        self.side_server_label
            .set_tooltip_text(Some(&phase_text(status)));
    }

    pub fn update_sidebar_gpu(&self, info: Option<&GpuInfo>) {
        match info {
            Some(gpu) => {
                self.side_gpu_name.set_label(&gpu.name);
                self.side_gpu_name.set_tooltip_text(Some(&gpu.name));
                let mem = tf(
                    "side_gpu_mem",
                    &[
                        ("used", gpu::format_bytes(gpu.memory_used)),
                        ("total", gpu::format_bytes(gpu.memory_total)),
                    ],
                );
                self.side_gpu_mem.set_label(&mem);
                self.side_gpu_mem.set_visible(true);
                let fraction = if gpu.memory_total > 0 {
                    (gpu.memory_used as f64 / gpu.memory_total as f64).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                self.side_gpu_bar.set_fraction(fraction);
                self.side_gpu_bar.set_visible(true);
            }
            None => {
                self.side_gpu_name.set_label(&t("side_gpu_none"));
                self.side_gpu_name.set_tooltip_text(None);
                self.side_gpu_mem.set_label("");
                self.side_gpu_mem.set_visible(false);
                self.side_gpu_bar.set_visible(false);
            }
        }
    }
}

pub fn phase_text(status: &ServerStatus) -> String {
    match &status.phase {
        ServerPhase::Stopped => t("status_stopped"),
        ServerPhase::Starting {
            phase_key,
            progress,
        } => match progress {
            Some(pct) => format!("{} {}%", t(phase_key), pct),
            None => t(phase_key),
        },
        ServerPhase::Running => {
            let name = if status.served_name.trim().is_empty() {
                config::short_model_name(&status.model)
            } else {
                status.served_name.clone()
            };
            tf("status_running_model", &[("model", name)])
        }
        ServerPhase::Stopping => t("status_stopping"),
        ServerPhase::Failed(key) => format!("{}: {}", t("status_failed"), terr(key)),
    }
}

#[allow(dead_code)]
pub fn server_ctl_snapshot(ctl: &Arc<Mutex<ServerCtl>>) -> ServerStatus {
    ctl.lock().unwrap_or_else(|e| e.into_inner()).status.clone()
}
