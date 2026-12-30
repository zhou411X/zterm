use gtk::prelude::*;
use std::path::PathBuf;
use std::sync::{mpsc, OnceLock};

const BUNDLED_ICONS: &[(&str, &str)] = &[
    (
        "zterm-arrow-down-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-arrow-down-symbolic.svg"),
    ),
    (
        "zterm-arrow-up-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-arrow-up-symbolic.svg"),
    ),
    (
        "zterm-chevron-right-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-chevron-right-symbolic.svg"),
    ),
    (
        "zterm-close-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-close-symbolic.svg"),
    ),
    (
        "zterm-copy-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-copy-symbolic.svg"),
    ),
    (
        "zterm-download-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-download-symbolic.svg"),
    ),
    (
        "zterm-file-text-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-file-text-symbolic.svg"),
    ),
    (
        "zterm-folder-plus-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-folder-plus-symbolic.svg"),
    ),
    (
        "zterm-folder-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-folder-symbolic.svg"),
    ),
    (
        "zterm-folder-up-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-folder-up-symbolic.svg"),
    ),
    (
        "zterm-gauge-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-gauge-symbolic.svg"),
    ),
    (
        "zterm-image-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-image-symbolic.svg"),
    ),
    (
        "zterm-info-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-info-symbolic.svg"),
    ),
    (
        "zterm-keyboard-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-keyboard-symbolic.svg"),
    ),
    (
        "zterm-link-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-link-symbolic.svg"),
    ),
    (
        "zterm-palette-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-palette-symbolic.svg"),
    ),
    (
        "zterm-pencil-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-pencil-symbolic.svg"),
    ),
    (
        "zterm-plus-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-plus-symbolic.svg"),
    ),
    (
        "zterm-refresh-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-refresh-symbolic.svg"),
    ),
    (
        "zterm-scroll-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-scroll-symbolic.svg"),
    ),
    (
        "zterm-search-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-search-symbolic.svg"),
    ),
    (
        "zterm-server-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-server-symbolic.svg"),
    ),
    (
        "zterm-settings-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-settings-symbolic.svg"),
    ),
    (
        "zterm-sidebar-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-sidebar-symbolic.svg"),
    ),
    (
        "zterm-sliders-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-sliders-symbolic.svg"),
    ),
    (
        "zterm-terminal-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-terminal-symbolic.svg"),
    ),
    (
        "zterm-trash-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-trash-symbolic.svg"),
    ),
    (
        "zterm-type-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-type-symbolic.svg"),
    ),
    (
        "zterm-upload-symbolic",
        include_str!("../assets/icons/hicolor/scalable/actions/zterm-upload-symbolic.svg"),
    ),
];

#[cfg(test)]
pub fn bundled_icon_names() -> Vec<&'static str> {
    BUNDLED_ICONS.iter().map(|(name, _)| *name).collect()
}

pub fn register_icons(display: &gtk::gdk::Display) {
    static ICON_ROOT: OnceLock<PathBuf> = OnceLock::new();
    let root = ICON_ROOT.get_or_init(|| {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("zterm-icons-{}", env!("CARGO_PKG_VERSION")));
        let actions = base.join("hicolor/scalable/actions");
        if std::fs::create_dir_all(&actions).is_ok() {
            for (name, svg) in BUNDLED_ICONS {
                let path = actions.join(format!("{name}.svg"));
                if std::fs::read_to_string(&path).ok().as_deref() != Some(*svg) {
                    let _ = std::fs::write(&path, svg);
                }
            }
        }
        base
    });
    let theme = gtk::IconTheme::for_display(display);
    if !theme.search_path().iter().any(|p| p == root) {
        theme.add_search_path(root);
    }
}

pub fn icon(name: &str, tip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(name);
    button.set_tooltip_text(Some(tip));
    button.add_css_class("flat");
    button
}

pub fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class(class);
    label
}

pub fn margins(widget: &impl IsA<gtk::Widget>, value: i32) {
    widget.set_margin_start(value);
    widget.set_margin_end(value);
    widget.set_margin_top(value);
    widget.set_margin_bottom(value);
}

pub fn message(parent: &gtk::ApplicationWindow, title: &str, detail: &str) {
    let dialog = gtk::MessageDialog::builder()
        .transient_for(parent)
        .modal(false)
        .message_type(gtk::MessageType::Error)
        .buttons(gtk::ButtonsType::Close)
        .text(title)
        .secondary_text(detail)
        .build();
    dialog.connect_response(|dialog, _| dialog.close());
    dialog.present();
}

pub fn confirm(
    parent: &gtk::ApplicationWindow,
    title: &str,
    detail: &str,
    yes: impl Fn() + 'static,
) {
    let dialog = gtk::MessageDialog::builder()
        .transient_for(parent)
        .modal(true)
        .message_type(gtk::MessageType::Question)
        .buttons(gtk::ButtonsType::None)
        .text(title)
        .secondary_text(detail)
        .build();
    dialog.add_button("取消", gtk::ResponseType::Cancel);
    dialog.add_button("确认", gtk::ResponseType::Accept);
    dialog.set_default_response(gtk::ResponseType::Cancel);
    dialog.connect_response(move |dialog, response| {
        dialog.close();
        if response == gtk::ResponseType::Accept {
            yes();
        }
    });
    dialog.present();
}

pub fn background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    // Keep the main loop alive until the worker has cleaned up its subprocesses,
    // including when its owning window has already closed.
    let mut hold = gio::Application::default().map(|app| app.hold());
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    let mut done = Some(done);
    glib::timeout_add_local(
        std::time::Duration::from_millis(40),
        move || match receiver.try_recv() {
            Ok(value) => {
                done.take().unwrap()(value);
                hold.take();
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                hold.take();
                glib::ControlFlow::Break
            }
        },
    );
}

pub fn prompt(
    parent: &gtk::ApplicationWindow,
    title: &str,
    detail: &str,
    initial: &str,
    accept: impl Fn(String) + 'static,
) {
    let dialog = gtk::Dialog::builder()
        .title(title)
        .transient_for(parent)
        .modal(false)
        .default_width(440)
        .build();
    dialog.add_button("取消", gtk::ResponseType::Cancel);
    dialog.add_button("确认", gtk::ResponseType::Accept);
    let area = dialog.content_area();
    margins(&area, 20);
    area.set_spacing(12);
    let explanation = label(detail, "dim-label");
    explanation.set_wrap(true);
    area.append(&explanation);
    let entry = gtk::Entry::new();
    entry.set_text(initial);
    area.append(&entry);
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Accept {
            accept(entry.text().to_string());
        }
        dialog.close();
    });
    dialog.present();
}
