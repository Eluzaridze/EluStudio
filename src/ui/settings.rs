use super::*;
use crate::config::EnvMode;
use crate::i18n::t;
use gtk::pango;

pub struct SettingsPage {
    pub root: gtk::Box,
    pub env_mode: gtk::DropDown,
    pub custom_python: gtk::Entry,
    pub host: gtk::Entry,
    pub port: gtk::SpinButton,
    pub stop_on_exit: gtk::Switch,
    pub hf_home: gtk::Entry,
    pub hf_token: gtk::Entry,
    pub dirs_list: gtk::ListBox,
    pub dirs_empty: gtk::Label,
    pub add_dir_btn: gtk::Button,
    pub open_models_btn: gtk::Button,
    pub language: gtk::DropDown,
    pub apply_btn: gtk::Button,
}

fn field_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class("field-label");
    label
}

fn stacked_field(label: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let block = gtk::Box::new(gtk::Orientation::Vertical, 4);
    block.append(&field_label(label));
    block.append(widget);
    block
}

fn switch_row(label: &str, switch: &gtk::Switch) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let title = gtk::Label::new(Some(label));
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.set_hexpand(true);
    title.add_css_class("row-title");
    switch.set_valign(gtk::Align::Center);
    row.append(&title);
    row.append(switch);
    row
}

fn section_block(title: &str, content: &gtk::Box) -> gtk::Box {
    let block = gtk::Box::new(gtk::Orientation::Vertical, 8);
    block.append(&section_label(title));
    block.append(&panel(content));
    block
}

fn icon_label_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::new();
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let image = symbol_icon(icon);
    let text = gtk::Label::new(Some(label));
    content.append(&image);
    content.append(&text);
    button.set_child(Some(&content));
    button.add_css_class("soft-btn");
    button
}

pub fn build(cfg: &Config) -> SettingsPage {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 16);
    root.set_margin_top(26);
    root.set_margin_bottom(26);
    root.set_margin_start(28);
    root.set_margin_end(28);

    let apply_btn = gtk::Button::with_label(&t("btn_apply"));
    apply_btn.add_css_class("primary-btn");
    apply_btn.set_valign(gtk::Align::Center);

    let header_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let header = page_header(&t("nav_settings"), &t("settings_subtitle"));
    header.set_hexpand(true);
    header_row.append(&header);
    header_row.append(&apply_btn);
    root.append(&header_row);

    let env_grid = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let env_mode =
        gtk::DropDown::from_strings(&[&t("settings_env_managed"), &t("settings_env_custom")]);
    let env_index = match cfg.env_mode {
        EnvMode::Managed => 0,
        EnvMode::Custom => 1,
    };
    env_mode.set_selected(env_index);
    env_mode.set_hexpand(true);
    let custom_python = gtk::Entry::new();
    custom_python.set_text(&cfg.custom_python);
    custom_python.set_placeholder_text(Some(&t("settings_custom_python_placeholder")));
    custom_python.set_hexpand(true);
    custom_python.set_sensitive(cfg.env_mode == EnvMode::Custom);
    env_grid.append(&stacked_field(&t("field_env_mode"), &env_mode));
    env_grid.append(&stacked_field(&t("field_custom_python"), &custom_python));
    root.append(&section_block(&t("settings_group_env"), &env_grid));

    let server_grid = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let host = gtk::Entry::new();
    host.set_text(&cfg.host);
    host.set_placeholder_text(Some("127.0.0.1"));
    host.set_hexpand(true);
    let port = gtk::SpinButton::with_range(1.0, 65535.0, 1.0);
    port.set_digits(0);
    port.set_numeric(true);
    port.set_value(cfg.port as f64);
    port.set_hexpand(true);
    let host_port_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let host_block = stacked_field(&t("field_host"), &host);
    host_block.set_hexpand(true);
    let port_block = stacked_field(&t("field_port"), &port);
    port_block.set_width_request(150);
    host_port_row.append(&host_block);
    host_port_row.append(&port_block);
    server_grid.append(&host_port_row);
    let stop_on_exit = gtk::Switch::new();
    stop_on_exit.set_active(cfg.stop_on_exit);
    stop_on_exit.set_halign(gtk::Align::End);
    server_grid.append(&switch_row(&t("field_stop_on_exit"), &stop_on_exit));
    root.append(&section_block(&t("settings_group_server"), &server_grid));

    let models_grid = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let hf_home = gtk::Entry::new();
    hf_home.set_text(&cfg.hf_home);
    hf_home.set_placeholder_text(Some(&config::default_hf_home().display().to_string()));
    hf_home.set_hexpand(true);
    let hf_token = gtk::Entry::new();
    hf_token.set_text(&cfg.hf_token);
    hf_token.set_visibility(false);
    hf_token.set_placeholder_text(Some(&t("settings_hf_token_placeholder")));
    hf_token.set_hexpand(true);
    models_grid.append(&stacked_field(&t("field_hf_home"), &hf_home));
    models_grid.append(&stacked_field(&t("field_hf_token"), &hf_token));

    let models_dir_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let models_dir_label = gtk::Label::new(Some(&config::models_dir().display().to_string()));
    models_dir_label.set_xalign(0.0);
    models_dir_label.set_hexpand(true);
    models_dir_label.set_ellipsize(pango::EllipsizeMode::Middle);
    models_dir_label.add_css_class("row-meta");
    models_dir_label.set_tooltip_text(Some(&config::models_dir().display().to_string()));
    let open_models_btn = icon_label_button("elu-folder-open", &t("btn_open_folder"));
    models_dir_row.append(&models_dir_label);
    models_dir_row.append(&open_models_btn);
    models_grid.append(&stacked_field(&t("field_models_folder"), &models_dir_row));

    let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
    separator.set_margin_top(2);
    separator.set_margin_bottom(2);
    models_grid.append(&separator);

    let dirs_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let dirs_title = field_label(&t("settings_extra_dirs"));
    dirs_title.set_hexpand(true);
    let add_dir_btn = icon_label_button("elu-folder-open", &t("btn_add_folder"));
    dirs_header.append(&dirs_title);
    dirs_header.append(&add_dir_btn);
    models_grid.append(&dirs_header);

    let dirs_empty = gtk::Label::new(Some(&t("settings_no_dirs")));
    dirs_empty.set_xalign(0.0);
    dirs_empty.set_wrap(true);
    dirs_empty.add_css_class("row-meta");
    dirs_empty.set_visible(cfg.extra_model_dirs.is_empty());
    models_grid.append(&dirs_empty);

    let dirs_list = gtk::ListBox::new();
    dirs_list.set_selection_mode(gtk::SelectionMode::None);
    dirs_list.add_css_class("dir-list");
    dirs_list.set_visible(!cfg.extra_model_dirs.is_empty());
    models_grid.append(&dirs_list);
    root.append(&section_block(&t("settings_group_models"), &models_grid));

    let ui_grid = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let language = gtk::DropDown::from_strings(&[
        &t("settings_lang_system"),
        &t("settings_lang_en"),
        &t("settings_lang_ru"),
    ]);
    let lang_index = match cfg.language.as_str() {
        "en" => 1,
        "ru" => 2,
        _ => 0,
    };
    language.set_selected(lang_index);
    language.set_hexpand(true);
    ui_grid.append(&stacked_field(&t("field_language"), &language));
    root.append(&section_block(&t("settings_group_ui"), &ui_grid));

    let apply_hint = gtk::Label::new(Some(&t("settings_apply_hint")));
    apply_hint.set_xalign(0.0);
    apply_hint.set_wrap(true);
    apply_hint.add_css_class("row-meta");
    root.append(&apply_hint);

    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(920);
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

    SettingsPage {
        root: outer,
        env_mode,
        custom_python,
        host,
        port,
        stop_on_exit,
        hf_home,
        hf_token,
        dirs_list,
        dirs_empty,
        add_dir_btn,
        open_models_btn,
        language,
        apply_btn,
    }
}

impl SettingsPage {
    pub fn collect_into(&self, cfg: &mut Config) {
        cfg.env_mode = if self.env_mode.selected() == 1 {
            EnvMode::Custom
        } else {
            EnvMode::Managed
        };
        cfg.custom_python = self.custom_python.text().trim().to_string();
        let host = self.host.text().trim().to_string();
        cfg.host = if host.is_empty() {
            "127.0.0.1".to_string()
        } else {
            host
        };
        cfg.port = (self.port.value() as i64).clamp(1, 65535) as u16;
        cfg.stop_on_exit = self.stop_on_exit.is_active();
        cfg.hf_home = self.hf_home.text().trim().to_string();
        cfg.hf_token = self.hf_token.text().trim().to_string();
        cfg.language = match self.language.selected() {
            1 => "en".to_string(),
            2 => "ru".to_string(),
            _ => "system".to_string(),
        };
    }
}

impl Ui {
    pub fn connect_settings(self: &Rc<Self>) {
        {
            let ui = self.clone();
            self.settings_page
                .env_mode
                .connect_selected_notify(move |drop| {
                    ui.settings_page
                        .custom_python
                        .set_sensitive(drop.selected() == 1);
                });
        }
        {
            let ui = self.clone();
            self.settings_page.apply_btn.connect_clicked(move |_| {
                ui.apply_settings();
            });
        }
        {
            let ui = self.clone();
            self.settings_page.add_dir_btn.connect_clicked(move |_| {
                ui.choose_model_dir();
            });
        }
        {
            let ui = self.clone();
            self.settings_page
                .open_models_btn
                .connect_clicked(move |_| {
                    ui.open_models_folder();
                });
        }
        self.render_dirs();
    }

    pub fn render_dirs(self: &Rc<Self>) {
        self.settings_page.dirs_list.remove_all();
        let dirs = self.cfg.borrow().extra_model_dirs.clone();
        self.settings_page.dirs_empty.set_visible(dirs.is_empty());
        self.settings_page.dirs_list.set_visible(!dirs.is_empty());
        for path in dirs {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.add_css_class("dir-row");
            let icon = symbol_icon("elu-folder");
            icon.add_css_class("row-meta");
            let label = gtk::Label::new(Some(&path));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            label.set_ellipsize(pango::EllipsizeMode::Middle);
            label.set_tooltip_text(Some(&path));
            let remove_btn = symbol_button("elu-trash");
            remove_btn.add_css_class("flat");
            remove_btn.add_css_class("icon-btn");
            remove_btn.set_tooltip_text(Some(&t("btn_remove")));
            let weak = Rc::downgrade(self);
            let path_clone = path.clone();
            remove_btn.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.remove_dir(&path_clone);
                }
            });
            row.append(&icon);
            row.append(&label);
            row.append(&remove_btn);
            self.settings_page.dirs_list.append(&row);
        }
    }

    fn remove_dir(self: &Rc<Self>, path: &str) {
        {
            let mut cfg = self.cfg.borrow_mut();
            cfg.extra_model_dirs.retain(|item| item != path);
            let _ = cfg.save();
        }
        self.render_dirs();
        self.rescan_models();
        self.toast(t("toast_dir_removed"));
    }

    fn choose_model_dir(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::new();
        dialog.set_title(&t("settings_choose_dir"));
        dialog.set_accept_label(Some(&t("btn_select")));
        let weak = Rc::downgrade(self);
        dialog.select_folder(
            Some(&self.window),
            None::<&gtk::gio::Cancellable>,
            move |result| {
                let Ok(file) = result else { return };
                let Some(path) = file.path() else { return };
                let Some(ui) = weak.upgrade() else { return };
                let path_text = path.to_string_lossy().to_string();
                {
                    let mut cfg = ui.cfg.borrow_mut();
                    if !cfg.extra_model_dirs.contains(&path_text) {
                        cfg.extra_model_dirs.push(path_text);
                    }
                    let _ = cfg.save();
                }
                ui.render_dirs();
                ui.rescan_models();
                ui.toast(t("toast_dir_added"));
            },
        );
    }

    fn apply_settings(self: &Rc<Self>) {
        let (old_lang, old_env_mode, old_custom_python, old_hf_home) = {
            let cfg = self.cfg.borrow();
            (
                cfg.language.clone(),
                cfg.env_mode,
                cfg.custom_python.clone(),
                cfg.hf_home.clone(),
            )
        };
        {
            let mut cfg = self.cfg.borrow_mut();
            self.settings_page.collect_into(&mut cfg);
            if let Err(err) = cfg.save() {
                drop(cfg);
                self.toast(err);
                return;
            }
        }
        self.toast(t("toast_settings_saved"));
        let (new_lang, env_changed) = {
            let cfg = self.cfg.borrow();
            (
                cfg.language.clone(),
                cfg.env_mode != old_env_mode
                    || cfg.custom_python != old_custom_python
                    || cfg.hf_home != old_hf_home,
            )
        };
        if new_lang != old_lang {
            self.toast(t("toast_language_restart"));
        }
        if env_changed {
            self.recheck_env();
        }
        self.rescan_models();
    }
}
