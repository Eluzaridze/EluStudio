use super::*;
use crate::backend::env::{self, EnvInfo, EnvStage};
use crate::backend::gpu::{self, GpuInfo};
use crate::i18n::{t, tf};
use std::time::Instant;

const STAGE_COUNT: usize = 5;

pub struct SetupPage {
    pub root: gtk::Box,
    pub status: gtk::Label,
    pub detail: gtk::Label,
    pub status_panel: gtk::Box,
    pub badge: gtk::Box,
    pub badge_icon: gtk::Label,
    pub cuda_chip: gtk::Label,
    pub gpu_chips: gtk::Box,
    pub install_btn: gtk::Button,
    pub cancel_btn: gtk::Button,
    pub pipeline_panel: gtk::Box,
    pub progress: gtk::ProgressBar,
    pub stage: gtk::Label,
    pub live_label: gtk::Label,
    pub elapsed_label: gtk::Label,
    pub step_icons: Vec<gtk::Label>,
    pub step_labels: Vec<gtk::Label>,
    pub log_card: gtk::Box,
    pub log_view: gtk::TextView,
    pub log_scroll: gtk::ScrolledWindow,
    pub current_step: Cell<usize>,
    pub started_at: Cell<Option<Instant>>,
}

fn stage_index(stage: EnvStage) -> usize {
    match stage {
        EnvStage::Uv => 0,
        EnvStage::Venv => 1,
        EnvStage::Vllm => 2,
        EnvStage::Kernels => 3,
        EnvStage::Verify => 4,
    }
}

fn stage_labels() -> [&'static str; STAGE_COUNT] {
    [
        "stage_uv",
        "stage_venv",
        "stage_vllm",
        "stage_kernels",
        "stage_verify",
    ]
}

fn clear_variants<T: IsA<gtk::Widget>>(widget: &T, variants: &[&str]) {
    for variant in variants {
        widget.remove_css_class(variant);
    }
}

fn set_chip_variant(label: &gtk::Label, variant: &str) {
    clear_variants(label, &["success", "warning", "error", "accent"]);
    if !variant.is_empty() {
        label.add_css_class(variant);
    }
}

fn set_step_state(icon: &gtk::Label, label: &gtk::Label, state: &str) {
    clear_variants(icon, &["done", "active", "pending", "error"]);
    clear_variants(label, &["done", "active", "pending", "error"]);
    icon.add_css_class(state);
    label.add_css_class(state);
    match state {
        "done" => {
            icon.set_icon_name(Some("elu-check"));
        }
        "active" => {
            icon.set_icon_name(Some("elu-loading"));
        }
        "error" => {
            icon.set_icon_name(Some("elu-error"));
        }
        _ => {
            icon.set_icon_name(Some("elu-pending"));
        }
    }
}

fn format_elapsed(secs: u64) -> String {
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    let sec = secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{sec:02}")
    } else {
        format!("{mins:02}:{sec:02}")
    }
}

pub fn build() -> SetupPage {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 14);
    root.set_margin_top(26);
    root.set_margin_bottom(26);
    root.set_margin_start(28);
    root.set_margin_end(28);

    root.append(&page_header(&t("nav_env"), &t("env_subtitle")));

    let badge_icon = symbol_icon("elu-env");
    badge_icon.set_pixel_size(22);
    let badge = gtk::Box::new(gtk::Orientation::Vertical, 0);
    badge.add_css_class("big-badge");
    badge.set_valign(gtk::Align::Start);
    badge_icon.set_halign(gtk::Align::Center);
    badge_icon.set_valign(gtk::Align::Center);
    badge.append(&badge_icon);

    let status = gtk::Label::new(Some(&t("env_checking")));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.add_css_class("status-title");

    let detail = gtk::Label::new(None);
    detail.set_xalign(0.0);
    detail.set_wrap(true);
    detail.set_selectable(true);
    detail.add_css_class("row-meta");
    detail.set_visible(false);

    let cuda_chip = chip("", "success");
    cuda_chip.set_visible(false);

    let texts = gtk::Box::new(gtk::Orientation::Vertical, 6);
    texts.set_hexpand(true);
    texts.append(&status);
    texts.append(&detail);

    let install_btn = gtk::Button::with_label(&t("btn_install_env"));
    install_btn.add_css_class("primary-btn");
    let cancel_btn = gtk::Button::with_label(&t("btn_cancel"));
    cancel_btn.add_css_class("danger-btn");
    cancel_btn.set_visible(false);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_valign(gtk::Align::Center);
    buttons.append(&install_btn);
    buttons.append(&cancel_btn);

    let top_row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    top_row.append(&badge);
    top_row.append(&texts);
    top_row.append(&buttons);

    let gpu_chips = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let chips_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    chips_row.append(&cuda_chip);
    chips_row.append(&gpu_chips);

    let status_content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    status_content.append(&top_row);
    status_content.append(&chips_row);
    let status_panel = tinted_panel(&status_content, "panel-tinted");
    root.append(&status_panel);

    let pipeline_content = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let pipeline_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let pipeline_title = section_label(&t("env_pipeline"));
    pipeline_title.set_hexpand(true);
    let stage = gtk::Label::new(None);
    stage.set_xalign(1.0);
    stage.set_ellipsize(pango::EllipsizeMode::End);
    stage.add_css_class("row-meta");
    pipeline_header.append(&pipeline_title);
    pipeline_header.append(&stage);
    pipeline_content.append(&pipeline_header);

    let mut step_icons = Vec::new();
    let mut step_labels = Vec::new();
    for key in stage_labels() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("step-row");
        let icon = symbol_icon("elu-pending");
        icon.set_pixel_size(14);
        let label = gtk::Label::new(Some(&t(key)));
        label.set_xalign(0.0);
        label.add_css_class("step-label");
        row.append(&icon);
        row.append(&label);
        pipeline_content.append(&row);
        step_icons.push(icon);
        step_labels.push(label);
    }

    let progress = gtk::ProgressBar::new();
    progress.set_visible(false);
    progress.set_margin_top(6);
    pipeline_content.append(&progress);

    let live_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let live_label = gtk::Label::new(Some(&t("env_live_idle")));
    live_label.set_xalign(0.0);
    live_label.set_hexpand(true);
    live_label.set_ellipsize(pango::EllipsizeMode::End);
    live_label.add_css_class("live-progress");
    live_label.set_visible(false);
    let elapsed_label = gtk::Label::new(None);
    elapsed_label.set_xalign(1.0);
    elapsed_label.add_css_class("elapsed-label");
    elapsed_label.set_visible(false);
    live_row.append(&live_label);
    live_row.append(&elapsed_label);
    pipeline_content.append(&live_row);

    let pipeline_panel = panel(&pipeline_content);
    pipeline_panel.set_visible(false);
    root.append(&pipeline_panel);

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
    log_scroll.set_min_content_height(180);
    log_scroll.set_min_content_height(160);
    log_scroll.add_css_class("console");

    let log_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let log_title = section_label(&t("env_log"));
    log_title.set_hexpand(true);
    let clear_btn = symbol_button("elu-trash");
    clear_btn.add_css_class("flat");
    clear_btn.add_css_class("icon-btn");
    clear_btn.set_tooltip_text(Some(&t("btn_clear_logs")));
    log_header.append(&log_title);
    log_header.append(&clear_btn);

    let log_inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
    log_inner.append(&log_header);
    log_inner.append(&log_scroll);
    let log_card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    log_card.add_css_class("panel");
    let log_body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    log_body.add_css_class("log-panel");
    log_body.append(&log_inner);
    log_card.append(&log_body);
    log_card.set_vexpand(true);
    log_card.set_visible(false);
    root.append(&log_card);

    let log_view_clear = log_view.clone();
    let log_card_clear = log_card.clone();
    clear_btn.connect_clicked(move |_| {
        log_view_clear.buffer().set_text("");
        log_card_clear.set_visible(false);
    });

    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(980);
    clamp.set_child(Some(&root));
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_hexpand(true);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&clamp));
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.set_hexpand(true);
    outer.set_vexpand(true);
    outer.append(&scroll);

    let page = SetupPage {
        root: outer,
        status,
        detail,
        status_panel,
        badge,
        badge_icon,
        cuda_chip,
        gpu_chips,
        install_btn,
        cancel_btn,
        pipeline_panel,
        progress,
        stage,
        live_label,
        elapsed_label,
        step_icons,
        step_labels,
        log_card,
        log_view,
        log_scroll,
        current_step: Cell::new(0),
        started_at: Cell::new(None),
    };
    page.reset_steps();
    page
}

impl SetupPage {
    pub fn append_log(&self, line: &str) {
        self.log_card.set_visible(true);
        append_log(&self.log_view, &self.log_scroll, line, 3000);
    }

    pub fn clear_log(&self) {
        self.log_view.buffer().set_text("");
        self.log_card.set_visible(false);
    }

    pub fn reset_steps(&self) {
        for (icon, label) in self.step_icons.iter().zip(self.step_labels.iter()) {
            set_step_state(icon, label, "pending");
        }
        self.current_step.set(0);
    }

    fn mark_steps(&self, current: usize, active: bool, error: bool) {
        for index in 0..STAGE_COUNT {
            let state = if index < current {
                "done"
            } else if index == current {
                if error {
                    "error"
                } else if active {
                    "active"
                } else {
                    "pending"
                }
            } else {
                "pending"
            };
            set_step_state(&self.step_icons[index], &self.step_labels[index], state);
        }
    }

    pub fn set_installing(&self, installing: bool) {
        self.install_btn.set_sensitive(!installing);
        self.install_btn.set_visible(!installing);
        self.cancel_btn.set_visible(installing);
        self.progress.set_visible(installing);
        self.live_label.set_visible(installing);
        self.elapsed_label.set_visible(installing);
        self.stage.set_visible(true);
        if installing {
            self.progress.set_fraction(0.0);
            self.progress.pulse();
            self.stage.set_label(&t("env_starting"));
            self.live_label.set_label(&t("env_live_idle"));
            self.live_label.set_tooltip_text(None);
            self.elapsed_label
                .set_label(&tf("env_elapsed", &[("time", "00:00".to_string())]));
            self.started_at.set(Some(Instant::now()));
            self.pipeline_panel.set_visible(true);
            self.reset_steps();
            self.mark_steps(0, true, false);
            self.status.set_label(&t("env_installing_status"));
            clear_variants(&self.status, &["success", "warning", "error"]);
            self.status.add_css_class("warning");
            clear_variants(&self.badge, &["success", "warning", "error"]);
            self.badge.add_css_class("warning");
            self.badge_icon.set_icon_name(Some("elu-loading"));
            clear_variants(
                &self.status_panel,
                &[
                    "panel-tinted",
                    "panel-success",
                    "panel-warning",
                    "panel-danger",
                ],
            );
            self.status_panel.add_css_class("panel-warning");
            self.detail.set_visible(false);
        } else {
            self.started_at.set(None);
            self.progress.set_visible(false);
            self.live_label.set_visible(false);
            self.elapsed_label.set_visible(false);
        }
    }

    pub fn set_stage(&self, stage: EnvStage) {
        let index = stage_index(stage);
        self.current_step.set(index);
        self.mark_steps(index, true, false);
        self.stage.set_label(&t(stage.key()));
        self.stage.set_visible(true);
        self.live_label.set_label(&t("env_live_idle"));
        self.live_label.set_tooltip_text(None);
        self.live_label.set_visible(true);
        self.progress.pulse();
    }

    pub fn set_live_progress(&self, line: &str) {
        let text = line.trim();
        if text.is_empty() {
            return;
        }
        self.live_label.set_label(text);
        self.live_label.set_tooltip_text(Some(text));
    }

    pub fn tick_elapsed(&self) {
        let Some(started) = self.started_at.get() else {
            return;
        };
        let secs = started.elapsed().as_secs();
        let text = format_elapsed(secs);
        self.elapsed_label
            .set_label(&tf("env_elapsed", &[("time", text)]));
    }

    pub fn finish_steps(&self, ok: bool) {
        if ok {
            for (icon, label) in self.step_icons.iter().zip(self.step_labels.iter()) {
                set_step_state(icon, label, "done");
            }
        } else {
            let current = self.current_step.get();
            for index in 0..STAGE_COUNT {
                let state = if index < current {
                    "done"
                } else if index == current {
                    "error"
                } else {
                    "pending"
                };
                set_step_state(&self.step_icons[index], &self.step_labels[index], state);
            }
        }
    }

    pub fn set_final_stage(&self, text: &str) {
        self.stage.set_label(text);
        self.stage.set_visible(true);
        self.live_label.set_visible(false);
        self.elapsed_label.set_visible(false);
        self.progress.set_visible(false);
    }

    pub fn apply_info(&self, info: &EnvInfo) {
        clear_variants(&self.status, &["success", "warning", "error"]);
        clear_variants(&self.badge, &["success", "warning", "error"]);
        clear_variants(
            &self.status_panel,
            &[
                "panel-tinted",
                "panel-success",
                "panel-warning",
                "panel-danger",
            ],
        );
        if info.ready {
            let version = info.version.clone().unwrap_or_else(|| "?".to_string());
            self.status
                .set_label(&tf("env_ready_version", &[("version", version)]));
            self.status.add_css_class("success");
            self.badge.add_css_class("success");
            self.badge_icon.set_icon_name(Some("elu-check"));
            self.status_panel.add_css_class("panel-success");
            self.install_btn.set_visible(false);
            self.pipeline_panel.set_visible(false);
            self.stage.set_visible(false);
            self.progress.set_visible(false);
        } else {
            let key = info.message_key.unwrap_or("env_not_installed");
            let warning = key != "env_broken";
            self.status.set_label(&t(key));
            self.status
                .add_css_class(if warning { "warning" } else { "error" });
            self.badge
                .add_css_class(if warning { "warning" } else { "error" });
            let status_icon = if warning { "elu-warning" } else { "elu-error" };
            self.badge_icon.set_icon_name(Some(status_icon));
            self.status_panel.add_css_class(if warning {
                "panel-warning"
            } else {
                "panel-danger"
            });
            self.install_btn.set_visible(true);
            self.pipeline_panel.set_visible(true);
            self.stage.set_visible(false);
            self.live_label.set_visible(false);
            self.elapsed_label.set_visible(false);
            self.progress.set_visible(false);
        }

        let mut parts: Vec<String> = Vec::new();
        if let Some(python) = &info.python {
            parts.push(tf(
                "env_python_path",
                &[("path", python.display().to_string())],
            ));
        }
        if let Some(detail) = &info.detail {
            let trimmed = detail.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
        }
        if parts.is_empty() {
            self.detail.set_visible(false);
        } else {
            self.detail.set_label(&parts.join("\n"));
            self.detail.set_visible(true);
        }

        match info.cuda {
            Some(cuda) => {
                self.cuda_chip
                    .set_label(&t(if cuda { "env_cuda_yes" } else { "env_cuda_no" }));
                set_chip_variant(&self.cuda_chip, if cuda { "success" } else { "warning" });
                self.cuda_chip.set_visible(true);
            }
            None => self.cuda_chip.set_visible(false),
        }
    }

    pub fn apply_gpu(&self, info: Option<&GpuInfo>) {
        clear_box(&self.gpu_chips);
        match info {
            Some(gpu) => {
                self.gpu_chips.append(&chip(&gpu.name, "accent"));
                let mem = tf(
                    "side_gpu_mem",
                    &[
                        ("used", gpu::format_bytes(gpu.memory_used)),
                        ("total", gpu::format_bytes(gpu.memory_total)),
                    ],
                );
                self.gpu_chips.append(&chip(&mem, ""));
                let driver = tf("env_driver_chip", &[("driver", gpu.driver.clone())]);
                self.gpu_chips.append(&chip(&driver, ""));
            }
            None => {
                self.gpu_chips
                    .append(&chip(&t("env_gpu_unknown"), "warning"));
            }
        }
    }
}

impl Ui {
    pub fn connect_setup(self: &Rc<Self>) {
        let ui = self.clone();
        self.setup_page.install_btn.connect_clicked(move |_| {
            ui.start_env_install();
        });
        let ui = self.clone();
        self.setup_page.cancel_btn.connect_clicked(move |_| {
            env::cancel_env(&ui.env_cancel.borrow(), &ui.env_pid.borrow());
        });
    }

    pub fn start_env_install(self: &Rc<Self>) {
        if self.env_installing.get() {
            return;
        }
        self.env_installing.set(true);
        let cancel = Arc::new(AtomicBool::new(false));
        let pid = Arc::new(Mutex::new(None));
        *self.env_cancel.borrow_mut() = cancel.clone();
        *self.env_pid.borrow_mut() = pid.clone();
        self.setup_page.clear_log();
        self.setup_page.set_installing(true);
        self.set_env_banner(false);
        self.update_sidebar_env(None);
        let cfg = self.cfg.borrow().clone();
        env::install_env_async(cfg, self.tx.clone(), cancel, pid);
    }

    pub fn apply_env_info(&self, info: &EnvInfo) {
        self.setup_page.apply_info(info);
        self.update_sidebar_env(Some(info));
    }

    pub fn handle_env_stage(&self, stage: EnvStage) {
        self.setup_page.set_stage(stage);
        self.setup_page.progress.pulse();
        self.update_sidebar_env(None);
    }

    pub fn handle_env_finished(self: &Rc<Self>, result: Result<EnvInfo, String>) {
        self.env_installing.set(false);
        self.setup_page.set_installing(false);
        match result {
            Ok(info) => {
                *self.env_info.borrow_mut() = Some(info.clone());
                self.apply_env_info(&info);
                self.set_env_banner(false);
                self.setup_page.finish_steps(true);
                self.setup_page.set_final_stage(&t("env_done"));
                self.toast(t("toast_env_installed"));
                self.rescan_models();
            }
            Err(err) => {
                let stored = self.env_info.borrow().clone();
                if let Some(info) = stored {
                    self.apply_env_info(&info);
                    if !info.ready {
                        self.set_env_banner(true);
                    }
                } else {
                    let info = EnvInfo {
                        ready: false,
                        message_key: Some("env_not_installed"),
                        ..Default::default()
                    };
                    self.apply_env_info(&info);
                    self.set_env_banner(true);
                }
                if err == env::ERR_CANCELLED {
                    self.setup_page.reset_steps();
                    self.setup_page.set_final_stage(&t("env_cancelled"));
                    self.toast(t("toast_env_cancelled"));
                } else {
                    self.setup_page.append_log(&format!("error: {err}"));
                    self.setup_page.finish_steps(false);
                    self.setup_page.set_final_stage(&t("env_failed"));
                    self.toast(terr(&err));
                }
            }
        }
    }
}
