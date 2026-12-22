use super::*;
use crate::backend::gpu::format_bytes;
use crate::backend::models::{self as backend_models, ModelInfo, RemoteModel};
use crate::i18n::{t, tf};
use gtk::pango;

pub struct ModelsPage {
    pub root: gtk::Box,
    pub local_list: gtk::ListBox,
    pub local_empty: gtk::Box,
    pub local_count: gtk::Label,
    pub refresh_btn: gtk::Button,
    pub open_folder_btn: gtk::Button,
    pub search_entry: gtk::SearchEntry,
    pub search_btn: gtk::Button,
    pub search_spinner: gtk::Spinner,
    pub results_list: gtk::ListBox,
    pub results_status: gtk::Label,
    pub downloads_card: gtk::Box,
    pub downloads_box: gtk::Box,
}

pub struct DownloadRow {
    pub row: gtk::Box,
    pub bar: gtk::ProgressBar,
}

fn empty_state(icon: &str, text: &str) -> gtk::Box {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.add_css_class("empty-state");
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
    inner.set_margin_top(22);
    inner.set_margin_bottom(22);
    inner.set_margin_start(20);
    inner.set_margin_end(20);
    let image = symbol_icon(icon);
    image.set_pixel_size(34);
    image.add_css_class("empty-icon");
    let label = gtk::Label::new(Some(text));
    label.set_wrap(true);
    label.set_justify(gtk::Justification::Center);
    label.add_css_class("row-meta");
    inner.append(&image);
    inner.append(&label);
    outer.append(&inner);
    outer
}

pub fn build() -> ModelsPage {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 14);
    root.set_margin_top(26);
    root.set_margin_bottom(26);
    root.set_margin_start(28);
    root.set_margin_end(28);

    let header_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let header = page_header(&t("nav_models"), &t("models_subtitle"));
    header.set_hexpand(true);
    let open_folder_btn = gtk::Button::new();
    let open_content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let open_icon = symbol_icon("elu-folder-open");
    open_icon.set_pixel_size(16);
    let open_label = gtk::Label::new(Some(&t("btn_open_folder")));
    open_content.append(&open_icon);
    open_content.append(&open_label);
    open_folder_btn.set_child(Some(&open_content));
    open_folder_btn.add_css_class("soft-btn");
    open_folder_btn.set_valign(gtk::Align::Center);
    open_folder_btn.set_tooltip_text(Some(&tf(
        "btn_open_folder_tip",
        &[("path", config::models_dir().display().to_string())],
    )));
    let refresh_btn = symbol_button("elu-refresh");
    refresh_btn.add_css_class("flat");
    refresh_btn.add_css_class("icon-btn");
    refresh_btn.set_tooltip_text(Some(&t("btn_refresh")));
    refresh_btn.set_valign(gtk::Align::Center);
    header_row.append(&header);
    header_row.append(&open_folder_btn);
    header_row.append(&refresh_btn);
    root.append(&header_row);

    let downloads_box = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let downloads_inner = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let downloads_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let downloads_icon = symbol_icon("elu-download");
    let downloads_title = section_label(&t("models_downloading"));
    downloads_header.append(&downloads_icon);
    downloads_header.append(&downloads_title);
    downloads_inner.append(&downloads_header);
    downloads_inner.append(&downloads_box);
    let downloads_card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    downloads_card.add_css_class("panel");
    let downloads_body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    downloads_body.add_css_class("download-panel");
    downloads_body.append(&downloads_inner);
    downloads_card.append(&downloads_body);
    downloads_card.set_visible(false);
    root.append(&downloads_card);

    let local_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let local_title = section_label(&t("models_local"));
    local_title.set_hexpand(true);
    let local_count = chip(&tf("models_count", &[("n", "0".to_string())]), "accent");
    local_count.set_visible(false);
    local_header.append(&local_title);
    local_header.append(&local_count);
    root.append(&local_header);

    let local_empty = empty_state("elu-folder", &t("models_empty"));
    local_empty.set_visible(false);
    root.append(&local_empty);

    let local_list = gtk::ListBox::new();
    local_list.set_selection_mode(gtk::SelectionMode::None);
    local_list.add_css_class("model-list");
    root.append(&local_list);

    root.append(&section_label(&t("models_search")));
    let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    search_row.add_css_class("panel");
    search_row.add_css_class("search-panel");
    let search_entry = gtk::SearchEntry::new();
    search_entry.set_placeholder_text(Some(&t("models_search_placeholder")));
    search_entry.set_hexpand(true);
    let search_spinner = gtk::Spinner::new();
    search_spinner.set_visible(false);
    let search_btn = gtk::Button::with_label(&t("btn_search"));
    search_btn.add_css_class("primary-btn");
    search_row.append(&search_entry);
    search_row.append(&search_spinner);
    search_row.append(&search_btn);
    root.append(&search_row);

    let results_status = gtk::Label::new(Some(&t("search_idle")));
    results_status.set_xalign(0.0);
    results_status.set_wrap(true);
    results_status.add_css_class("row-meta");
    root.append(&results_status);

    let results_list = gtk::ListBox::new();
    results_list.set_selection_mode(gtk::SelectionMode::None);
    results_list.add_css_class("model-list");
    root.append(&results_list);

    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(1040);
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

    ModelsPage {
        root: outer,
        local_list,
        local_empty,
        local_count,
        refresh_btn,
        open_folder_btn,
        search_entry,
        search_btn,
        search_spinner,
        results_list,
        results_status,
        downloads_card,
        downloads_box,
    }
}

impl ModelsPage {
    pub fn set_search_busy(&self, busy: bool) {
        self.search_spinner.set_visible(busy);
        if busy {
            self.search_spinner.start();
            self.search_btn.set_sensitive(false);
            self.results_status.set_label(&t("search_searching"));
        } else {
            self.search_spinner.stop();
            self.search_btn.set_sensitive(true);
        }
    }
}

fn format_count(value: u64) -> String {
    if value >= 1_000_000 {
        format!("{:.1}M", value as f64 / 1_000_000.0)
    } else if value >= 1_000 {
        format!("{:.1}k", value as f64 / 1_000.0)
    } else {
        value.to_string()
    }
}

fn fit_variant(model: &ModelInfo) -> &'static str {
    match model.fit.key() {
        "fit_fits" => "success",
        "fit_tight" => "warning",
        "fit_too_big" => "error",
        _ => "",
    }
}

impl Ui {
    pub fn connect_models(self: &Rc<Self>) {
        let ui = self.clone();
        self.models_page.refresh_btn.connect_clicked(move |_| {
            ui.rescan_models();
        });
        let ui = self.clone();
        self.models_page.open_folder_btn.connect_clicked(move |_| {
            ui.open_models_folder();
        });
        let ui = self.clone();
        self.models_page.search_btn.connect_clicked(move |_| {
            ui.start_search();
        });
        let ui = self.clone();
        self.models_page.search_entry.connect_activate(move |_| {
            ui.start_search();
        });
    }

    pub fn handle_models_scanned(self: &Rc<Self>, list: Vec<ModelInfo>) {
        *self.local_models.borrow_mut() = list.clone();
        self.models_page.local_list.remove_all();
        self.models_page.local_empty.set_visible(list.is_empty());
        self.models_page
            .local_count
            .set_label(&tf("models_count", &[("n", list.len().to_string())]));
        self.models_page.local_count.set_visible(true);
        let last = self.cfg.borrow().launch.model.trim().to_string();
        let mut ordered = list.clone();
        if !last.is_empty()
            && let Some(pos) = ordered.iter().position(|model| model.id == last)
        {
            let model = ordered.remove(pos);
            ordered.insert(0, model);
        }
        for model in &ordered {
            let row = self.build_local_row(model);
            self.models_page.local_list.append(&row);
        }
        self.server_page.set_models(&list);
        if !last.is_empty() {
            self.server_page.set_model(&last);
        }
    }

    fn build_local_row(self: &Rc<Self>, model: &ModelInfo) -> gtk::Box {
        let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row_box.add_css_class("model-row");

        let avatar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        avatar.add_css_class("model-avatar");
        avatar.set_valign(gtk::Align::Center);
        let avatar_icon = symbol_icon("elu-models");
        avatar_icon.set_pixel_size(20);
        avatar.append(&avatar_icon);
        row_box.append(&avatar);

        let left = gtk::Box::new(gtk::Orientation::Vertical, 4);
        left.set_hexpand(true);
        let name = gtk::Label::new(Some(&model.display_name));
        name.set_xalign(0.0);
        name.add_css_class("row-title");
        name.set_ellipsize(pango::EllipsizeMode::Middle);
        let tooltip = model
            .path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| model.id.clone());
        name.set_tooltip_text(Some(&tooltip));
        left.append(&name);

        let mut meta: Vec<String> = Vec::new();
        let source_key = match model.source {
            backend_models::ModelSource::Cache => "models_source_cache",
            backend_models::ModelSource::Directory => "models_source_dir",
            backend_models::ModelSource::Auto => "models_source_auto",
        };
        meta.push(t(source_key));
        if let Some(quant) = &model.quant {
            meta.push(quant.clone());
        }
        if model.size_bytes > 0 {
            meta.push(format_bytes(model.size_bytes));
        }
        if let Some(params) = model.params_b {
            meta.push(tf("models_params", &[("n", format!("{params:.1}"))]));
        }
        if let Some(ctx) = model.max_model_len {
            meta.push(tf("models_ctx", &[("n", ctx.to_string())]));
        }
        if let Some(arch) = &model.architecture {
            meta.push(arch.clone());
        }

        let meta_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let is_last = {
            let cfg = self.cfg.borrow();
            let current = cfg.launch.model.trim();
            !current.is_empty() && current == model.id
        };
        if is_last {
            row_box.add_css_class("last-used");
            meta_row.append(&chip(&t("models_last_used"), "accent"));
        }
        meta_row.append(&chip(&t(model.fit.key()), fit_variant(model)));
        let meta_label = gtk::Label::new(Some(&meta.join(" · ")));
        meta_label.set_xalign(0.0);
        meta_label.set_hexpand(true);
        meta_label.add_css_class("row-meta");
        meta_label.set_ellipsize(pango::EllipsizeMode::End);
        meta_label.set_tooltip_text(Some(&meta.join(" · ")));
        meta_row.append(&meta_label);
        left.append(&meta_row);

        if model.gguf_only() {
            let note = gtk::Label::new(Some(&t("models_gguf_note")));
            note.set_xalign(0.0);
            note.set_wrap(true);
            note.add_css_class("note-warning");
            left.append(&note);
        }
        row_box.append(&left);

        let use_btn = gtk::Button::with_label(&t("btn_use"));
        use_btn.add_css_class("soft-btn");
        use_btn.set_valign(gtk::Align::Center);
        let ui = self.clone();
        let id = model.id.clone();
        use_btn.connect_clicked(move |_| {
            ui.use_model(&id);
        });
        row_box.append(&use_btn);

        if let Some(path) = model.path.clone() {
            let open_btn = symbol_button("elu-folder-open");
            open_btn.set_valign(gtk::Align::Center);
            open_btn.add_css_class("flat");
            open_btn.add_css_class("icon-btn");
            open_btn.set_tooltip_text(Some(&tf(
                "btn_open_folder_tip",
                &[("path", path.display().to_string())],
            )));
            let ui = self.clone();
            open_btn.connect_clicked(move |_| {
                if let Err(err) = open_folder(&path) {
                    ui.toast(tf("toast_folder_error", &[("error", err)]));
                }
            });
            row_box.append(&open_btn);
        }

        if model.deletable {
            let delete_btn = symbol_button("elu-trash");
            delete_btn.set_valign(gtk::Align::Center);
            delete_btn.add_css_class("flat");
            delete_btn.add_css_class("icon-btn");
            delete_btn.set_tooltip_text(Some(&t("btn_delete")));
            let ui = self.clone();
            let model_clone = model.clone();
            delete_btn.connect_clicked(move |_| {
                ui.confirm_delete_model(model_clone.clone());
            });
            row_box.append(&delete_btn);
        }
        row_box
    }

    pub fn use_model(self: &Rc<Self>, id: &str) {
        {
            let mut cfg = self.cfg.borrow_mut();
            cfg.launch.model = id.to_string();
        }
        self.save_cfg();
        self.server_page.set_model(id);
        let models = self.local_models.borrow().clone();
        self.handle_models_scanned(models);
        self.show_page("server");
        self.toast(tf(
            "toast_model_selected",
            &[("name", config::short_model_name(id))],
        ));
    }

    fn confirm_delete_model(self: &Rc<Self>, model: ModelInfo) {
        let dialog = adw::AlertDialog::new(
            Some(&t("models_delete_title")),
            Some(&tf(
                "models_delete_body",
                &[("name", model.display_name.clone())],
            )),
        );
        dialog.add_response("cancel", &t("btn_cancel"));
        dialog.add_response("delete", &t("btn_delete"));
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        let name = model.display_name.clone();
        dialog.choose(
            Some(&self.window),
            None::<&gtk::gio::Cancellable>,
            move |response| {
                if response != "delete" {
                    return;
                }
                let Some(ui) = weak.upgrade() else { return };
                let cfg = ui.cfg.borrow().clone();
                match backend_models::delete_model(&cfg, &model) {
                    Ok(()) => {
                        {
                            let mut current = ui.cfg.borrow_mut();
                            if current.launch.model == model.id {
                                current.launch.model.clear();
                            }
                        }
                        ui.save_cfg();
                        ui.server_page.set_model("");
                        ui.toast(tf("toast_model_deleted", &[("name", name.clone())]));
                        ui.rescan_models();
                    }
                    Err(err) => ui.toast(terr(&err)),
                }
            },
        );
    }

    pub fn start_search(self: &Rc<Self>) {
        if self.search_busy.get() {
            return;
        }
        let cfg = self.cfg.borrow().clone();
        let Some(python) = backend_models::python_for(&cfg) else {
            self.toast(terr("err_env_not_ready"));
            return;
        };
        let query = self.models_page.search_entry.text().trim().to_string();
        self.search_busy.set(true);
        self.models_page.set_search_busy(true);
        self.models_page.results_list.remove_all();
        backend_models::search_remote_async(python, query, self.tx.clone());
    }

    pub fn handle_search_done(self: &Rc<Self>, result: Result<Vec<RemoteModel>, String>) {
        self.search_busy.set(false);
        self.models_page.set_search_busy(false);
        match result {
            Ok(list) => {
                if list.is_empty() {
                    self.models_page
                        .results_status
                        .set_label(&t("search_empty"));
                } else {
                    self.models_page
                        .results_status
                        .set_label(&tf("search_found", &[("n", list.len().to_string())]));
                }
                self.models_page.results_list.remove_all();
                for remote in list.iter().take(80) {
                    let row = self.build_remote_row(remote);
                    self.models_page.results_list.append(&row);
                }
            }
            Err(err) => {
                self.models_page
                    .results_status
                    .set_label(&t("search_failed"));
                self.toast(terr(&err));
            }
        }
    }

    fn build_remote_row(self: &Rc<Self>, remote: &RemoteModel) -> gtk::Box {
        let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row_box.add_css_class("model-row");

        let avatar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        avatar.add_css_class("model-avatar");
        avatar.set_valign(gtk::Align::Center);
        let avatar_icon = symbol_icon("elu-models");
        avatar_icon.set_pixel_size(20);
        avatar.append(&avatar_icon);
        row_box.append(&avatar);

        let left = gtk::Box::new(gtk::Orientation::Vertical, 4);
        left.set_hexpand(true);
        let name = gtk::Label::new(Some(&remote.id));
        name.set_xalign(0.0);
        name.add_css_class("row-title");
        name.set_ellipsize(pango::EllipsizeMode::Middle);
        let tooltip = if remote.tags.is_empty() {
            remote.id.clone()
        } else {
            format!("{}\n{}", remote.id, remote.tags.join(", "))
        };
        name.set_tooltip_text(Some(&tooltip));
        left.append(&name);

        let mut meta: Vec<String> = Vec::new();
        if let Some(downloads) = remote.downloads {
            meta.push(tf("models_downloads", &[("n", format_count(downloads))]));
        }
        if let Some(likes) = remote.likes {
            meta.push(tf("models_likes", &[("n", format_count(likes))]));
        }
        if let Some(quant) = &remote.quant {
            meta.push(quant.clone());
        }
        if remote.gated {
            meta.push(t("models_gated"));
        }
        if !meta.is_empty() {
            let meta_label = gtk::Label::new(Some(&meta.join(" · ")));
            meta_label.set_xalign(0.0);
            meta_label.add_css_class("row-meta");
            meta_label.set_ellipsize(pango::EllipsizeMode::End);
            meta_label.set_tooltip_text(Some(&meta.join(" · ")));
            left.append(&meta_label);
        }
        row_box.append(&left);

        let download_btn = gtk::Button::with_label(&t("btn_download"));
        download_btn.add_css_class("soft-btn");
        download_btn.set_valign(gtk::Align::Center);
        let already = self.downloads.borrow().contains_key(&remote.id);
        download_btn.set_sensitive(!already);
        let ui = self.clone();
        let repo = remote.id.clone();
        download_btn.connect_clicked(move |_| {
            ui.start_download(repo.clone());
        });
        row_box.append(&download_btn);
        row_box
    }

    pub fn start_download(self: &Rc<Self>, repo: String) {
        if self.downloads.borrow().contains_key(&repo) {
            return;
        }
        let cfg = self.cfg.borrow().clone();
        let Some(python) = backend_models::python_for(&cfg) else {
            self.toast(terr("err_env_not_ready"));
            return;
        };

        let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = gtk::Label::new(Some(&repo));
        name.set_xalign(0.0);
        name.set_hexpand(true);
        name.set_ellipsize(pango::EllipsizeMode::Middle);
        name.add_css_class("row-title");
        let cancel_btn = symbol_button("elu-stop");
        cancel_btn.add_css_class("flat");
        cancel_btn.add_css_class("icon-btn");
        cancel_btn.set_tooltip_text(Some(&t("btn_cancel")));
        top.append(&name);
        top.append(&cancel_btn);
        let bar = gtk::ProgressBar::new();
        bar.set_show_text(true);
        bar.set_text(Some(&t("download_preparing")));
        row.append(&top);
        row.append(&bar);

        let cancel = Arc::new(AtomicBool::new(false));
        let pid = Arc::new(Mutex::new(None));
        {
            let cancel_btn_cancel = cancel.clone();
            let cancel_btn_pid = pid.clone();
            cancel_btn.connect_clicked(move |_| {
                backend_models::cancel_download(&cancel_btn_cancel, &cancel_btn_pid);
            });
        }

        self.models_page.downloads_box.append(&row);
        self.models_page.downloads_card.set_visible(true);
        self.downloads
            .borrow_mut()
            .insert(repo.clone(), DownloadRow { row, bar });

        backend_models::start_download(python, repo, cfg, self.tx.clone(), cancel, pid);
    }

    pub fn handle_download_progress(&self, repo: &str, done: u64, total: u64) {
        if let Some(row) = self.downloads.borrow().get(repo) {
            let fraction = if total > 0 {
                (done as f64 / total as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            row.bar.set_fraction(fraction);
            let text = format!("{} / {}", format_bytes(done), format_bytes(total));
            row.bar.set_text(Some(&text));
        }
    }

    pub fn handle_download_finished(
        self: &Rc<Self>,
        repo: &str,
        ok: bool,
        error: Option<String>,
        cancelled: bool,
    ) {
        if let Some(row) = self.downloads.borrow_mut().remove(repo) {
            self.models_page.downloads_box.remove(&row.row);
        }
        if self.downloads.borrow().is_empty() {
            self.models_page.downloads_card.set_visible(false);
        }
        if ok {
            self.toast(tf("toast_download_done", &[("repo", repo.to_string())]));
            self.rescan_models();
        } else if cancelled {
            self.toast(t("toast_download_cancelled"));
        } else if let Some(err) = error {
            self.toast(terr(&err));
        }
    }
}
