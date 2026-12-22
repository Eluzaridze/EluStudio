use super::*;
use crate::backend::gpu::format_bytes;
use crate::backend::models::ModelInfo;
use crate::backend::server::{self as backend_server, MetricsSnapshot, ServerPhase, ServerStatus};
use crate::config::{LaunchSettings, Preset};
use crate::i18n::{t, tf};
use gtk::gdk::prelude::DisplayExt;
use gtk::pango;

const DTYPES: [&str; 5] = ["auto", "float16", "bfloat16", "float32", "half"];

pub struct ServerPage {
    pub root: gtk::Box,
    pub model_entry: gtk::Entry,
    pub model_drop: gtk::DropDown,
    pub model_strings: gtk::StringList,
    pub served_entry: gtk::Entry,
    pub preset_name: gtk::Entry,
    pub preset_save_btn: gtk::Button,
    pub preset_drop: gtk::DropDown,
    pub preset_strings: gtk::StringList,
    pub max_len: gtk::SpinButton,
    pub gpu_mem: gtk::SpinButton,
    pub max_seqs: gtk::SpinButton,
    pub tp: gtk::SpinButton,
    pub dtype: gtk::DropDown,
    pub quant_entry: gtk::Entry,
    pub cuda_entry: gtk::Entry,
    pub api_key_entry: gtk::Entry,
    pub enforce_eager: gtk::CheckButton,
    pub trust_remote: gtk::CheckButton,
    pub extra_args: gtk::Entry,
    pub start_btn: gtk::Button,
    pub stop_btn: gtk::Button,
    pub url_label: gtk::Label,
    pub copy_btn: gtk::Button,
    pub status_label: gtk::Label,
    pub status_panel: gtk::Box,
    pub status_badge: gtk::Box,
    pub status_icon: gtk::Label,
    pub progress: gtk::ProgressBar,
    pub metrics_label: gtk::Label,
    pub log_view: gtk::TextView,
    pub log_scroll: gtk::ScrolledWindow,
    pub log_clear_btn: gtk::Button,
    pub model_guard: Cell<bool>,
    pub preset_guard: Cell<bool>,
    pub widget_guard: Cell<bool>,
}

fn field_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_valign(gtk::Align::Center);
    label.add_css_class("field-label");
    label
}

fn spin(min: f64, max: f64, step: f64, digits: u32, value: f64) -> gtk::SpinButton {
    let button = gtk::SpinButton::with_range(min, max, step);
    button.set_digits(digits);
    button.set_numeric(true);
    button.set_value(value);
    button.set_hexpand(true);
    button
}

fn attach_row(grid: &gtk::Grid, row: i32, label: &str, widget: &impl IsA<gtk::Widget>) {
    grid.attach(&field_label(label), 0, row, 1, 1);
    grid.attach(widget, 1, row, 1, 1);
}

fn clear_variants(widget: &impl IsA<gtk::Widget>, variants: &[&str]) {
    for variant in variants {
        widget.remove_css_class(variant);
    }
}

fn stacked_field(label: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let block = gtk::Box::new(gtk::Orientation::Vertical, 4);
    block.append(&field_label(label));
    block.append(widget);
    block
}

pub fn build(cfg: &Config) -> ServerPage {
    let launch = &cfg.launch;

    let root = gtk::Box::new(gtk::Orientation::Vertical, 14);
    root.set_margin_top(26);
    root.set_margin_bottom(26);
    root.set_margin_start(28);
    root.set_margin_end(28);
    root.set_hexpand(true);
    root.set_vexpand(true);
    root.append(&page_header(&t("nav_server"), &t("server_subtitle")));

    let status_icon = symbol_icon("elu-play");
    status_icon.set_pixel_size(22);
    let status_badge = gtk::Box::new(gtk::Orientation::Vertical, 0);
    status_badge.add_css_class("big-badge");
    status_badge.set_valign(gtk::Align::Start);
    status_icon.set_halign(gtk::Align::Center);
    status_icon.set_valign(gtk::Align::Center);
    status_badge.append(&status_icon);

    let status_label = gtk::Label::new(Some(&t("status_stopped")));
    status_label.set_xalign(0.0);
    status_label.set_wrap(true);
    status_label.add_css_class("status-title");

    let url_label = gtk::Label::new(Some(&t("status_url_idle")));
    url_label.set_xalign(0.0);
    url_label.set_selectable(true);
    url_label.set_hexpand(true);
    url_label.set_ellipsize(pango::EllipsizeMode::Middle);
    url_label.add_css_class("url-label");
    let copy_btn = symbol_button("elu-copy");
    copy_btn.add_css_class("flat");
    copy_btn.add_css_class("icon-btn");
    copy_btn.set_tooltip_text(Some(&t("btn_copy_url")));
    let url_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    url_row.append(&url_label);
    url_row.append(&copy_btn);

    let progress = gtk::ProgressBar::new();
    progress.set_visible(false);
    let metrics_label = gtk::Label::new(None);
    metrics_label.set_xalign(0.0);
    metrics_label.set_wrap(true);
    metrics_label.add_css_class("metric-line");
    metrics_label.set_visible(false);

    let start_btn = gtk::Button::with_label(&t("btn_start_server"));
    start_btn.add_css_class("primary-btn");
    let stop_btn = gtk::Button::with_label(&t("btn_stop_server"));
    stop_btn.add_css_class("danger-btn");
    stop_btn.set_sensitive(false);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_valign(gtk::Align::Center);
    buttons.append(&start_btn);
    buttons.append(&stop_btn);

    let status_texts = gtk::Box::new(gtk::Orientation::Vertical, 6);
    status_texts.set_hexpand(true);
    status_texts.append(&status_label);
    status_texts.append(&url_row);
    status_texts.append(&progress);
    status_texts.append(&metrics_label);
    let status_top = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    status_top.append(&status_badge);
    status_top.append(&status_texts);
    status_top.append(&buttons);
    let status_panel = tinted_panel(&status_top, "panel-tinted");
    root.append(&status_panel);

    let model_grid = gtk::Grid::new();
    model_grid.set_row_spacing(10);
    model_grid.set_column_spacing(12);
    model_grid.set_hexpand(true);

    let model_entry = gtk::Entry::new();
    model_entry.set_text(&launch.model);
    model_entry.set_placeholder_text(Some(&t("server_model_placeholder")));
    model_entry.set_hexpand(true);

    let model_strings = gtk::StringList::new(&["—"]);
    let model_drop = gtk::DropDown::new(Some(model_strings.clone()), None::<gtk::Expression>);
    model_drop.set_hexpand(true);

    let served_entry = gtk::Entry::new();
    served_entry.set_text(&launch.served_name);
    served_entry.set_placeholder_text(Some(&t("server_served_placeholder")));

    let preset_name = gtk::Entry::new();
    preset_name.set_placeholder_text(Some(&t("server_preset_name")));
    preset_name.set_hexpand(true);
    let preset_save_btn = gtk::Button::with_label(&t("btn_save_preset"));
    preset_save_btn.add_css_class("soft-btn");
    let preset_strings = gtk::StringList::new(&["—"]);
    let preset_drop = gtk::DropDown::new(Some(preset_strings.clone()), None::<gtk::Expression>);
    preset_drop.set_hexpand(true);
    let preset_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    preset_row.append(&preset_name);
    preset_row.append(&preset_save_btn);

    let model_fields = gtk::Box::new(gtk::Orientation::Vertical, 10);
    model_fields.append(&stacked_field(&t("field_model"), &model_entry));
    model_fields.append(&model_drop);
    model_fields.append(&stacked_field(&t("field_served_name"), &served_entry));
    model_fields.append(&stacked_field(&t("field_preset"), &preset_row));
    model_fields.append(&preset_drop);
    let config_inner = gtk::Box::new(gtk::Orientation::Vertical, 12);
    config_inner.append(&section_label(&t("server_config")));
    config_inner.append(&model_fields);
    let config_panel = panel(&config_inner);

    let adv_grid = gtk::Grid::new();
    adv_grid.set_row_spacing(10);
    adv_grid.set_column_spacing(12);
    adv_grid.set_margin_top(8);
    adv_grid.set_margin_bottom(4);

    let max_len = spin(0.0, 1_048_576.0, 512.0, 0, launch.max_model_len as f64);
    attach_row(&adv_grid, 0, &t("field_max_model_len"), &max_len);
    let gpu_mem = spin(0.05, 0.99, 0.05, 2, launch.gpu_memory_utilization);
    attach_row(&adv_grid, 1, &t("field_gpu_mem"), &gpu_mem);
    let max_seqs = spin(0.0, 8192.0, 16.0, 0, launch.max_num_seqs as f64);
    attach_row(&adv_grid, 2, &t("field_max_num_seqs"), &max_seqs);
    let tp = spin(1.0, 16.0, 1.0, 0, launch.tensor_parallel.max(1) as f64);
    attach_row(&adv_grid, 3, &t("field_tensor_parallel"), &tp);

    let dtype_index = DTYPES.iter().position(|d| *d == launch.dtype).unwrap_or(0) as u32;
    let dtype = gtk::DropDown::from_strings(&DTYPES);
    dtype.set_selected(dtype_index);
    dtype.set_hexpand(true);
    attach_row(&adv_grid, 4, &t("field_dtype"), &dtype);

    let quant_entry = gtk::Entry::new();
    quant_entry.set_text(&launch.quantization);
    quant_entry.set_placeholder_text(Some(&t("server_quant_placeholder")));
    attach_row(&adv_grid, 5, &t("field_quantization"), &quant_entry);

    let cuda_entry = gtk::Entry::new();
    cuda_entry.set_text(&launch.cuda_devices);
    cuda_entry.set_placeholder_text(Some(&t("server_cuda_placeholder")));
    attach_row(&adv_grid, 6, &t("field_cuda_devices"), &cuda_entry);

    let api_key_entry = gtk::Entry::new();
    api_key_entry.set_text(&launch.api_key);
    api_key_entry.set_visibility(false);
    api_key_entry.set_placeholder_text(Some(&t("server_api_key_placeholder")));
    attach_row(&adv_grid, 7, &t("field_api_key"), &api_key_entry);

    let enforce_eager = gtk::CheckButton::with_label(&t("field_enforce_eager"));
    enforce_eager.set_active(launch.enforce_eager);
    adv_grid.attach(&enforce_eager, 0, 8, 2, 1);
    let trust_remote = gtk::CheckButton::with_label(&t("field_trust_remote_code"));
    trust_remote.set_active(launch.trust_remote_code);
    adv_grid.attach(&trust_remote, 0, 9, 2, 1);

    let extra_args = gtk::Entry::new();
    extra_args.set_text(&launch.extra_args);
    extra_args.set_placeholder_text(Some(&t("server_extra_args_placeholder")));
    attach_row(&adv_grid, 10, &t("field_extra_args"), &extra_args);

    let advanced = gtk::Expander::new(Some(&t("server_advanced")));
    advanced.set_child(Some(&adv_grid));
    advanced.set_expanded(false);
    let adv_panel_inner = gtk::Box::new(gtk::Orientation::Vertical, 0);
    adv_panel_inner.append(&advanced);
    let adv_panel = panel(&adv_panel_inner);

    let left_content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    left_content.append(&config_panel);
    left_content.append(&adv_panel);
    let left_scroll = gtk::ScrolledWindow::new();
    left_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    left_scroll.set_child(Some(&left_content));
    left_scroll.set_vexpand(true);
    left_scroll.set_hexpand(true);
    left_scroll.set_width_request(360);

    let log_view = gtk::TextView::new();
    log_view.set_editable(false);
    log_view.set_monospace(true);
    log_view.set_wrap_mode(gtk::WrapMode::WordChar);
    log_view.set_left_margin(12);
    log_view.set_right_margin(12);
    log_view.set_top_margin(10);
    log_view.set_bottom_margin(10);
    log_view.add_css_class("console-view");
    let log_scroll = gtk::ScrolledWindow::new();
    log_scroll.set_child(Some(&log_view));
    log_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    log_scroll.set_vexpand(true);
    log_scroll.set_hexpand(true);
    log_scroll.set_min_content_height(160);
    log_scroll.add_css_class("console");

    let log_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let log_title = section_label(&t("server_logs"));
    log_title.set_hexpand(true);
    let log_clear_btn = symbol_button("elu-trash");
    log_clear_btn.add_css_class("flat");
    log_clear_btn.add_css_class("icon-btn");
    log_clear_btn.set_tooltip_text(Some(&t("btn_clear_logs")));
    log_header.append(&log_title);
    log_header.append(&log_clear_btn);

    let log_inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
    log_inner.append(&log_header);
    log_inner.append(&log_scroll);
    let log_card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    log_card.add_css_class("panel");
    let log_body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    log_body.add_css_class("log-panel");
    log_body.set_vexpand(true);
    log_body.append(&log_inner);
    log_card.append(&log_body);
    log_card.set_vexpand(true);
    log_card.set_hexpand(true);

    let main_row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    main_row.set_hexpand(true);
    main_row.set_vexpand(true);
    main_row.append(&left_scroll);
    main_row.append(&log_card);
    root.append(&main_row);

    let page = ServerPage {
        root,
        model_entry,
        model_drop,
        model_strings,
        served_entry,
        preset_name,
        preset_save_btn,
        preset_drop,
        preset_strings,
        max_len,
        gpu_mem,
        max_seqs,
        tp,
        dtype,
        quant_entry,
        cuda_entry,
        api_key_entry,
        enforce_eager,
        trust_remote,
        extra_args,
        start_btn,
        stop_btn,
        url_label,
        copy_btn,
        status_label,
        status_panel,
        status_badge,
        status_icon,
        progress,
        metrics_label,
        log_view,
        log_scroll,
        log_clear_btn,
        model_guard: Cell::new(false),
        preset_guard: Cell::new(false),
        widget_guard: Cell::new(false),
    };
    page.rebuild_presets(cfg);
    page
}

impl ServerPage {
    pub fn rebuild_presets(&self, cfg: &Config) {
        self.preset_guard.set(true);
        let n = self.preset_strings.n_items();
        self.preset_strings.splice(0, n, &[] as &[&str]);
        self.preset_strings.append("—");
        for preset in &cfg.presets {
            self.preset_strings.append(&preset.name);
        }
        self.preset_drop.set_selected(0);
        self.preset_guard.set(false);
    }

    pub fn set_model(&self, id: &str) {
        self.model_guard.set(true);
        self.model_entry.set_text(id);
        let mut found: u32 = 0;
        let n = self.model_strings.n_items();
        for index in 1..n {
            if let Some(value) = self.model_strings.string(index)
                && value.as_str() == id
            {
                found = index;
                break;
            }
        }
        self.model_drop.set_selected(found);
        self.model_guard.set(false);
    }

    pub fn set_models(&self, list: &[ModelInfo]) {
        self.model_guard.set(true);
        let mut items: Vec<String> = vec!["—".to_string()];
        for model in list {
            items.push(model.id.clone());
        }
        let refs: Vec<&str> = items.iter().map(|item| item.as_str()).collect();
        let n = self.model_strings.n_items();
        self.model_strings.splice(0, n, &refs);
        let current = self.model_entry.text().to_string();
        let mut selected: u32 = 0;
        for (index, item) in items.iter().enumerate() {
            if *item == current {
                selected = index as u32;
                break;
            }
        }
        self.model_drop.set_selected(selected);
        self.model_guard.set(false);
    }

    pub fn apply_settings_to_widgets(&self, s: &LaunchSettings) {
        self.widget_guard.set(true);
        self.model_guard.set(true);
        self.model_entry.set_text(&s.model);
        let mut selected: u32 = 0;
        let n = self.model_strings.n_items();
        for index in 1..n {
            if let Some(value) = self.model_strings.string(index)
                && value.as_str() == s.model
            {
                selected = index;
                break;
            }
        }
        self.model_drop.set_selected(selected);
        self.model_guard.set(false);
        self.served_entry.set_text(&s.served_name);
        self.max_len.set_value(s.max_model_len as f64);
        self.gpu_mem.set_value(s.gpu_memory_utilization);
        self.max_seqs.set_value(s.max_num_seqs as f64);
        self.tp.set_value(s.tensor_parallel.max(1) as f64);
        let dtype_index = DTYPES.iter().position(|d| *d == s.dtype).unwrap_or(0) as u32;
        self.dtype.set_selected(dtype_index);
        self.quant_entry.set_text(&s.quantization);
        self.cuda_entry.set_text(&s.cuda_devices);
        self.api_key_entry.set_text(&s.api_key);
        self.enforce_eager.set_active(s.enforce_eager);
        self.trust_remote.set_active(s.trust_remote_code);
        self.extra_args.set_text(&s.extra_args);
        self.widget_guard.set(false);
    }

    pub fn read_into(&self, launch: &mut LaunchSettings) {
        launch.model = self.model_entry.text().trim().to_string();
        launch.served_name = self.served_entry.text().trim().to_string();
        launch.max_model_len = self.max_len.value().max(0.0) as u32;
        launch.gpu_memory_utilization = self.gpu_mem.value();
        launch.max_num_seqs = self.max_seqs.value().max(0.0) as u32;
        launch.tensor_parallel = (self.tp.value().max(1.0)) as u32;
        let dtype_index = self.dtype.selected() as usize;
        launch.dtype = DTYPES
            .get(dtype_index)
            .copied()
            .unwrap_or("auto")
            .to_string();
        launch.quantization = self.quant_entry.text().trim().to_string();
        launch.cuda_devices = self.cuda_entry.text().trim().to_string();
        launch.api_key = self.api_key_entry.text().trim().to_string();
        launch.enforce_eager = self.enforce_eager.is_active();
        launch.trust_remote_code = self.trust_remote.is_active();
        launch.extra_args = self.extra_args.text().trim().to_string();
    }

    pub fn apply_status(&self, status: &ServerStatus) {
        clear_variants(&self.status_label, &["success", "warning", "error"]);
        clear_variants(&self.status_badge, &["success", "warning", "error"]);
        clear_variants(
            &self.status_panel,
            &[
                "panel-tinted",
                "panel-success",
                "panel-warning",
                "panel-danger",
            ],
        );
        self.status_label.set_label(&phase_text(status));
        match &status.phase {
            ServerPhase::Starting { progress, .. } => {
                self.status_label.add_css_class("warning");
                self.status_badge.add_css_class("warning");
                self.status_icon.set_icon_name(Some("elu-loading"));
                self.status_panel.add_css_class("panel-warning");
                self.progress.set_visible(true);
                match progress {
                    Some(pct) => self.progress.set_fraction(*pct as f64 / 100.0),
                    None => self.progress.set_fraction(0.0),
                }
            }
            ServerPhase::Running => {
                self.status_label.add_css_class("success");
                self.status_badge.add_css_class("success");
                self.status_icon.set_icon_name(Some("elu-check"));
                self.status_panel.add_css_class("panel-success");
                self.progress.set_visible(false);
            }
            ServerPhase::Failed(_) => {
                self.status_label.add_css_class("error");
                self.status_badge.add_css_class("error");
                self.status_icon.set_icon_name(Some("elu-error"));
                self.status_panel.add_css_class("panel-danger");
                self.progress.set_visible(false);
            }
            ServerPhase::Stopping => {
                self.status_label.add_css_class("warning");
                self.status_badge.add_css_class("warning");
                self.status_icon.set_icon_name(Some("elu-stop"));
                self.status_panel.add_css_class("panel-warning");
                self.progress.set_visible(false);
            }
            ServerPhase::Stopped => {
                self.status_icon.set_icon_name(Some("elu-play"));
                self.status_panel.add_css_class("panel-tinted");
                self.progress.set_visible(false);
            }
        }
        let active = status.phase.is_active();
        self.start_btn.set_sensitive(!active);
        self.stop_btn
            .set_sensitive(active && !matches!(status.phase, ServerPhase::Stopping));
        let url = if matches!(
            status.phase,
            ServerPhase::Starting { .. } | ServerPhase::Running | ServerPhase::Stopping
        ) {
            status.base_url()
        } else {
            t("status_url_idle")
        };
        self.url_label.set_label(&url);
        self.url_label.set_tooltip_text(Some(&url));
    }

    pub fn apply_metrics(&self, metrics: &MetricsSnapshot) {
        let mut parts: Vec<String> = Vec::new();
        if let Some(tps) = metrics.tokens_per_sec {
            parts.push(tf("metrics_tps", &[("value", format!("{tps:.1}"))]));
        }
        if metrics.requests_running.is_some() || metrics.requests_waiting.is_some() {
            parts.push(tf(
                "metrics_requests",
                &[
                    (
                        "running",
                        format!("{:.0}", metrics.requests_running.unwrap_or(0.0)),
                    ),
                    (
                        "waiting",
                        format!("{:.0}", metrics.requests_waiting.unwrap_or(0.0)),
                    ),
                ],
            ));
        }
        if let Some(kv) = metrics.kv_cache_pct {
            parts.push(tf("metrics_kv", &[("value", format!("{kv:.0}"))]));
        }
        if let (Some(used), Some(total)) = (metrics.gpu_used, metrics.gpu_total) {
            parts.push(tf(
                "metrics_gpu_mem",
                &[("used", format_bytes(used)), ("total", format_bytes(total))],
            ));
        }
        if parts.is_empty() {
            self.metrics_label.set_visible(false);
        } else {
            self.metrics_label.set_label(&parts.join(" · "));
            self.metrics_label.set_visible(true);
        }
    }

    pub fn append_log(&self, line: &str) {
        append_log(&self.log_view, &self.log_scroll, line, 2000);
    }
}

impl Ui {
    pub fn handle_server_log(&self, line: &str) {
        self.server_page.append_log(line);
    }

    pub fn handle_server_metrics(&self, metrics: &MetricsSnapshot) {
        self.server_page.apply_metrics(metrics);
    }
}

impl Ui {
    pub fn connect_server(self: &Rc<Self>) {
        {
            let ui = self.clone();
            self.server_page.model_entry.connect_changed(move |entry| {
                if ui.server_page.model_guard.get() {
                    return;
                }
                ui.cfg.borrow_mut().launch.model = entry.text().to_string();
                ui.save_cfg();
            });
        }
        {
            let ui = self.clone();
            self.server_page
                .model_drop
                .connect_selected_notify(move |drop| {
                    if ui.server_page.model_guard.get() {
                        return;
                    }
                    let index = drop.selected();
                    if index == 0 {
                        return;
                    }
                    if let Some(value) = ui.server_page.model_strings.string(index) {
                        let id = value.to_string();
                        ui.server_page.set_model(&id);
                        ui.cfg.borrow_mut().launch.model = id;
                        ui.save_cfg();
                        let models = ui.local_models.borrow().clone();
                        ui.handle_models_scanned(models);
                    }
                });
        }
        {
            let ui = self.clone();
            self.server_page.served_entry.connect_changed(move |entry| {
                if ui.server_page.widget_guard.get() {
                    return;
                }
                ui.cfg.borrow_mut().launch.served_name = entry.text().to_string();
            });
        }
        {
            let ui = self.clone();
            self.server_page.max_len.connect_value_changed(move |spin| {
                if ui.server_page.widget_guard.get() {
                    return;
                }
                ui.cfg.borrow_mut().launch.max_model_len = spin.value().max(0.0) as u32;
            });
        }
        {
            let ui = self.clone();
            self.server_page.gpu_mem.connect_value_changed(move |spin| {
                if ui.server_page.widget_guard.get() {
                    return;
                }
                ui.cfg.borrow_mut().launch.gpu_memory_utilization = spin.value();
            });
        }
        {
            let ui = self.clone();
            self.server_page
                .max_seqs
                .connect_value_changed(move |spin| {
                    if ui.server_page.widget_guard.get() {
                        return;
                    }
                    ui.cfg.borrow_mut().launch.max_num_seqs = spin.value().max(0.0) as u32;
                });
        }
        {
            let ui = self.clone();
            self.server_page.tp.connect_value_changed(move |spin| {
                if ui.server_page.widget_guard.get() {
                    return;
                }
                ui.cfg.borrow_mut().launch.tensor_parallel = spin.value().max(1.0) as u32;
            });
        }
        {
            let ui = self.clone();
            self.server_page.dtype.connect_selected_notify(move |drop| {
                if ui.server_page.widget_guard.get() {
                    return;
                }
                let index = drop.selected() as usize;
                if let Some(dtype) = DTYPES.get(index) {
                    ui.cfg.borrow_mut().launch.dtype = (*dtype).to_string();
                }
            });
        }
        {
            let ui = self.clone();
            self.server_page.quant_entry.connect_changed(move |entry| {
                if ui.server_page.widget_guard.get() {
                    return;
                }
                ui.cfg.borrow_mut().launch.quantization = entry.text().trim().to_string();
            });
        }
        {
            let ui = self.clone();
            self.server_page.cuda_entry.connect_changed(move |entry| {
                if ui.server_page.widget_guard.get() {
                    return;
                }
                ui.cfg.borrow_mut().launch.cuda_devices = entry.text().trim().to_string();
            });
        }
        {
            let ui = self.clone();
            self.server_page
                .api_key_entry
                .connect_changed(move |entry| {
                    if ui.server_page.widget_guard.get() {
                        return;
                    }
                    ui.cfg.borrow_mut().launch.api_key = entry.text().trim().to_string();
                });
        }
        {
            let ui = self.clone();
            self.server_page
                .enforce_eager
                .connect_toggled(move |check| {
                    if ui.server_page.widget_guard.get() {
                        return;
                    }
                    ui.cfg.borrow_mut().launch.enforce_eager = check.is_active();
                });
        }
        {
            let ui = self.clone();
            self.server_page.trust_remote.connect_toggled(move |check| {
                if ui.server_page.widget_guard.get() {
                    return;
                }
                ui.cfg.borrow_mut().launch.trust_remote_code = check.is_active();
            });
        }
        {
            let ui = self.clone();
            self.server_page.extra_args.connect_changed(move |entry| {
                if ui.server_page.widget_guard.get() {
                    return;
                }
                ui.cfg.borrow_mut().launch.extra_args = entry.text().trim().to_string();
            });
        }
        {
            let ui = self.clone();
            self.server_page.preset_save_btn.connect_clicked(move |_| {
                ui.save_preset();
            });
        }
        {
            let ui = self.clone();
            self.server_page
                .preset_drop
                .connect_selected_notify(move |drop| {
                    if ui.server_page.preset_guard.get() {
                        return;
                    }
                    let index = drop.selected();
                    if index == 0 {
                        return;
                    }
                    let preset = ui.cfg.borrow().presets.get(index as usize - 1).cloned();
                    if let Some(preset) = preset {
                        ui.cfg.borrow_mut().launch = preset.settings.clone();
                        ui.server_page.apply_settings_to_widgets(&preset.settings);
                        ui.save_cfg();
                        ui.toast(tf("toast_preset_applied", &[("name", preset.name)]));
                    }
                });
        }
        {
            let ui = self.clone();
            self.server_page.start_btn.connect_clicked(move |_| {
                ui.start_server();
            });
        }
        {
            let ui = self.clone();
            self.server_page.stop_btn.connect_clicked(move |_| {
                backend_server::stop_server(&ui.ctl, &ui.tx);
            });
        }
        {
            let ui = self.clone();
            self.server_page.copy_btn.connect_clicked(move |_| {
                ui.copy_url();
            });
        }
        let ui = self.clone();
        self.server_page.log_clear_btn.connect_clicked(move |_| {
            ui.server_page.log_view.buffer().set_text("");
        });
    }

    fn save_preset(self: &Rc<Self>) {
        let name = self.server_page.preset_name.text().trim().to_string();
        if name.is_empty() {
            self.toast(terr("preset_name_required"));
            return;
        }
        let mut cfg = self.cfg.borrow_mut();
        self.server_page.read_into(&mut cfg.launch);
        let preset = Preset {
            name: name.clone(),
            settings: cfg.launch.clone(),
        };
        if let Some(existing) = cfg.presets.iter_mut().find(|item| item.name == name) {
            *existing = preset;
        } else {
            cfg.presets.push(preset);
        }
        if let Err(err) = cfg.save() {
            drop(cfg);
            self.toast(err);
            return;
        }
        let cfg_clone = cfg.clone();
        drop(cfg);
        self.server_page.rebuild_presets(&cfg_clone);
        self.server_page.preset_name.set_text("");
        self.toast(tf("toast_preset_saved", &[("name", name)]));
    }

    fn start_server(self: &Rc<Self>) {
        {
            let mut cfg = self.cfg.borrow_mut();
            self.server_page.read_into(&mut cfg.launch);
        }
        if self.cfg.borrow().launch.model.trim().is_empty() {
            self.toast(terr("err_no_model"));
            return;
        }
        self.save_cfg();
        let cfg = self.cfg.borrow().clone();
        if let Err(err) =
            backend_server::spawn_server(&cfg, &cfg.launch, self.tx.clone(), self.ctl.clone())
        {
            self.toast(terr(&err));
        }
    }

    fn copy_url(self: &Rc<Self>) {
        let label = self.server_page.url_label.text().to_string();
        let url = if label.starts_with("http") {
            label
        } else {
            let cfg = self.cfg.borrow();
            let host = match cfg.host.trim() {
                "" | "0.0.0.0" | "::" => "127.0.0.1",
                other => other,
            };
            format!("http://{host}:{}", cfg.port)
        };
        if let Some(display) = gtk::gdk::Display::default() {
            display.clipboard().set_text(&url);
            self.toast(t("toast_url_copied"));
        }
    }
}
