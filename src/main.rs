mod appearance;
mod credentials;
mod diagnostics;
mod files;
mod model;
mod preferences;
mod quota;
mod terminal_search;
mod transfer;
mod ui;
mod widgets;

use adw::prelude::*;
use std::{cell::RefCell, rc::Rc};

fn main() -> glib::ExitCode {
    glib::set_prgname(Some("zterm"));
    if std::env::var_os("ZTERM_ASKPASS").is_some() {
        return askpass();
    }
    if std::env::args().any(|a| a == "--version") {
        println!(
            "zterm {} (Rust / GTK4 / Libadwaita)",
            env!("CARGO_PKG_VERSION")
        );
        return glib::ExitCode::SUCCESS;
    }
    glib::set_application_name("zTerm");
    let app = adw::Application::builder()
        .application_id("local.zterm.App")
        .build();
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else {
            ui::Workbench::new(app);
        }
    });
    let _watchdog = diagnostics::start();
    app.run()
}

fn askpass() -> glib::ExitCode {
    let prompt = std::env::args().nth(1).unwrap_or_default();
    match credentials::saved_answer(&prompt) {
        Ok(Some(answer)) => {
            println!("{answer}");
            return glib::ExitCode::SUCCESS;
        }
        Err(_) | Ok(None) if std::env::var("ZTERM_SSH_BACKGROUND").as_deref() == Ok("1") => {
            return glib::ExitCode::FAILURE
        }
        _ => {}
    }
    if adw::init().is_err() {
        return glib::ExitCode::FAILURE;
    }
    let is_confirm = std::env::var("SSH_ASKPASS_PROMPT").as_deref() == Ok("confirm");
    let dialog = adw::Window::builder()
        .title("zTerm · SSH 登录确认")
        .default_width(480)
        .resizable(false)
        .build();
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_end_title_buttons(false);
    header.set_show_start_title_buttons(false);
    let cancel = gtk::Button::with_label("取消");
    let accept = gtk::Button::with_label("确认");
    accept.add_css_class("suggested-action");
    header.pack_start(&cancel);
    header.pack_end(&accept);
    toolbar.add_top_bar(&header);
    let area = gtk::Box::new(gtk::Orientation::Vertical, 14);
    widgets::margins(&area, 20);
    let text = widgets::label(&prompt, "body");
    text.set_wrap(true);
    text.set_selectable(true);
    area.append(&text);
    let entry = gtk::PasswordEntry::new();
    entry.set_show_peek_icon(true);
    if !is_confirm {
        area.append(&entry);
    }
    toolbar.set_content(Some(&area));
    dialog.set_content(Some(&toolbar));
    let answer = Rc::new(RefCell::new(None));
    let main_loop = glib::MainLoop::new(None, false);
    let submit = {
        let answer = answer.clone();
        let entry = entry.clone();
        let dialog = dialog.downgrade();
        move || {
            *answer.borrow_mut() = Some(if is_confirm {
                "yes".to_string()
            } else {
                entry.text().to_string()
            });
            if let Some(d) = dialog.upgrade() {
                d.close();
            }
        }
    };
    {
        let dialog = dialog.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(d) = dialog.upgrade() {
                d.close();
            }
        });
    }
    {
        let submit = submit.clone();
        accept.connect_clicked(move |_| submit());
    }
    if !is_confirm {
        let submit = submit.clone();
        entry.connect_activate(move |_| submit());
    }
    let finished = main_loop.clone();
    dialog.connect_close_request(move |_| {
        finished.quit();
        glib::Propagation::Proceed
    });
    dialog.present();
    main_loop.run();
    let result = answer.borrow_mut().take();
    if let Some(answer) = result {
        println!("{answer}");
        glib::ExitCode::SUCCESS
    } else {
        glib::ExitCode::FAILURE
    }
}
