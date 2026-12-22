mod backend;
mod config;
mod events;
mod i18n;
mod ui;

use adw::prelude::*;
use config::Config;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;

fn main() -> glib::ExitCode {
    let cfg = Config::load();
    i18n::init(&cfg.language);
    let cfg = Rc::new(RefCell::new(cfg));
    let (tx, rx) = mpsc::channel();
    let rx = RefCell::new(Some(rx));
    let ctl = backend::server::new_ctl(&cfg.borrow());

    let app_id = std::env::var("ELUSTUDIO_APP_ID").unwrap_or_else(|_| config::APP_ID.to_string());
    let app = adw::Application::builder()
        .application_id(app_id.as_str())
        .build();

    {
        let cfg = cfg.clone();
        let ctl = ctl.clone();
        app.connect_activate(move |app| {
            if let Some(rx) = rx.borrow_mut().take() {
                ui::load_css();
                ui::Ui::new(app, tx.clone(), rx, cfg.clone(), ctl.clone());
            }
        });
    }

    let code = app.run();
    if cfg.borrow().stop_on_exit {
        backend::server::shutdown_blocking(&ctl);
    }
    code
}
