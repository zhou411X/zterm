use crate::model::{
    blend_colors, contrast_ratio, interface_colors, is_dark_color, terminal_palette, themes,
    Appearance, Theme,
};
use gtk::gdk;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use vte::prelude::*;

fn rgba(value: &str) -> gdk::RGBA {
    gdk::RGBA::parse(value).expect("validated built-in or user color")
}

pub fn apply_terminal(term: &vte::Terminal, settings: &Appearance) {
    term.set_audible_bell(false);
    term.set_font(Some(&gtk::pango::FontDescription::from_string(
        &settings.font,
    )));
    let foreground = rgba(&settings.foreground);
    let mut background = rgba(&settings.background);
    if settings.background_opacity < 1.0 || !settings.background_image.is_empty() {
        background.set_alpha(0.0);
    }
    let palette: Vec<_> = terminal_palette(&settings.theme)
        .iter()
        .map(|value| rgba(value))
        .collect();
    let palette_refs: Vec<_> = palette.iter().collect();
    term.set_colors(Some(&foreground), Some(&background), &palette_refs);
    term.set_color_cursor(Some(&rgba(&settings.cursor)));
    term.set_color_cursor_foreground(Some(&rgba(&settings.background)));
}

pub fn css(settings: &Appearance) -> String {
    // GTK4 paints VTE's CSS background before its terminal content. The terminal
    // already draws its configured solid color; transparent modes reveal our image.
    const TERMINAL_CSS: &str =
        ".zterm vte-terminal, .zterm-ui vte-terminal { background: transparent; }";
    let Some(colors) = interface_colors(settings) else {
        return TERMINAL_CSS.into();
    };
    let pairs = [
        ("@border_subtle", colors.border_subtle),
        ("@accent_fg", colors.accent_fg),
        ("@background", colors.background),
        ("@foreground", colors.foreground),
        ("@elevated", colors.elevated),
        ("@selection", colors.selection),
        ("@surface", colors.surface),
        ("@subtext", colors.subtext),
        ("@border", colors.border),
        ("@crust", colors.crust),
        ("@hover", colors.hover),
        ("@accent", colors.accent),
        ("@opacity", settings.background_opacity.to_string()),
    ];
    let mut result = include_str!("../assets/style.css").to_owned();
    for (token, color) in pairs {
        result = result.replace(token, &color);
    }
    let dialog_css = result
        .replace(".zterm-backdrop", "@@BACKDROP@@")
        .replace(".zterm", ".zterm-ui")
        .replace("@@BACKDROP@@", ".zterm-backdrop");
    result.push_str(&dialog_css);
    result.push_str(TERMINAL_CSS);
    result
}

fn rounded_rect(cr: &gtk::cairo::Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let r = radius.min(width / 2.0).min(height / 2.0);
    cr.new_sub_path();
    cr.arc(x + width - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + width - r, y + height - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + height - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn set_cairo_hex(cr: &gtk::cairo::Context, hex: &str) {
    let c = rgba(hex);
    cr.set_source_rgba(
        f64::from(c.red()),
        f64::from(c.green()),
        f64::from(c.blue()),
        f64::from(c.alpha()),
    );
}

fn theme_swatch(theme: &Theme) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(62);
    area.set_content_height(24);
    let bg = theme.background.clone();
    let fg = theme.foreground.clone();
    let border = blend_colors(&theme.background, &theme.foreground, 0.28);
    let dots = [
        theme.palette[1].clone(),
        theme.palette[2].clone(),
        theme
            .accent
            .clone()
            .unwrap_or_else(|| theme.palette[4].clone()),
        theme.palette[3].clone(),
    ];
    area.set_draw_func(move |_, cr, width, height| {
        let (w, h) = (f64::from(width), f64::from(height));
        rounded_rect(cr, 0.5, 0.5, w - 1.0, h - 1.0, 5.0);
        set_cairo_hex(cr, &bg);
        let _ = cr.fill_preserve();
        set_cairo_hex(cr, &border);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
        cr.select_font_face(
            "Sans",
            gtk::cairo::FontSlant::Normal,
            gtk::cairo::FontWeight::Bold,
        );
        cr.set_font_size(10.5);
        set_cairo_hex(cr, &fg);
        if let Ok(extents) = cr.text_extents("Aa") {
            cr.move_to(6.0, (h + extents.height()) / 2.0);
            let _ = cr.show_text("Aa");
        }
        let start_x = w - 8.0 - (dots.len() as f64 - 1.0) * 7.5;
        for (i, color) in dots.iter().enumerate() {
            cr.arc(start_x + i as f64 * 7.5, h / 2.0, 2.7, 0.0, 2.0 * PI);
            set_cairo_hex(cr, color);
            let _ = cr.fill();
        }
    });
    area
}

fn interface_swatch(state: Rc<RefCell<Option<(String, String, String)>>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(34);
    area.set_content_height(24);
    area.set_draw_func(move |_, cr, width, height| {
        let (w, h) = (f64::from(width), f64::from(height));
        let (surface, border, accent) = state.borrow().clone().unwrap_or_else(|| {
            (
                "#dddddd".to_owned(),
                "#888888".to_owned(),
                "#333333".to_owned(),
            )
        });
        rounded_rect(cr, 0.5, 0.5, w - 1.0, h - 1.0, 5.0);
        set_cairo_hex(cr, &surface);
        let _ = cr.fill_preserve();
        set_cairo_hex(cr, &border);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
        cr.arc(w / 2.0, h / 2.0, 5.0, 0.0, 2.0 * PI);
        set_cairo_hex(cr, &accent);
        let _ = cr.fill();
    });
    area
}

#[derive(Clone)]
pub struct Background {
    overlay: gtk::Overlay,
    base: gtk::Picture,
    image: gtk::Picture,
    generation: Rc<Cell<u64>>,
    state: Rc<RefCell<BackgroundState>>,
    terminal: bool,
}

#[derive(Default)]
struct BackgroundState {
    loading: bool,
    error: String,
    key: Option<(String, u8)>,
}

type Decoded = (Arc<Vec<u8>>, u32, u32);
type DecodeCell = Arc<OnceLock<Result<Decoded, String>>>;
static IMAGE_CACHE: OnceLock<Mutex<HashMap<(String, u8), DecodeCell>>> = OnceLock::new();
thread_local! {
    static TEXTURE_CACHE: RefCell<HashMap<(String, u8), gdk::MemoryTexture>> = RefCell::new(HashMap::new());
}

fn cached_image(key: &(String, u8)) -> Result<Decoded, String> {
    let cache = IMAGE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let entry = {
        let mut cache = cache.lock().expect("background cache lock");
        // A few recent edits stay warm; repeated terminal backgrounds share one decode.
        if cache.len() >= 4 && !cache.contains_key(key) {
            cache.clear();
        }
        cache
            .entry(key.clone())
            .or_insert_with(|| Arc::new(OnceLock::new()))
            .clone()
    };
    entry
        .get_or_init(|| {
            decode_image(&key.0, key.1)
                .map(|(pixels, width, height)| (Arc::new(pixels), width, height))
        })
        .clone()
}

impl Background {
    pub fn new(child: &impl IsA<gtk::Widget>, terminal: bool) -> Self {
        let overlay = gtk::Overlay::new();
        let base = gtk::Picture::new();
        let image = gtk::Picture::new();
        base.set_can_target(false);
        base.set_content_fit(gtk::ContentFit::Fill);
        image.set_can_target(false);
        image.set_content_fit(gtk::ContentFit::Cover);
        overlay.set_child(Some(&base));
        overlay.add_overlay(&image);
        overlay.add_overlay(child);
        overlay.set_measure_overlay(child, true);
        Self {
            overlay,
            base,
            image,
            generation: Rc::new(Cell::new(0)),
            state: Rc::new(RefCell::new(BackgroundState::default())),
            terminal,
        }
    }

    pub fn widget(&self) -> gtk::Overlay {
        self.overlay.clone()
    }
    pub fn loading(&self) -> bool {
        self.state.borrow().loading
    }
    pub fn error(&self) -> String {
        self.state.borrow().error.clone()
    }

    pub fn update(&self, settings: &Appearance) {
        let color = if self.terminal || settings.interface_theme == "system" {
            settings.background.clone()
        } else {
            let name = if settings.interface_theme == "follow-terminal" {
                &settings.theme
            } else {
                &settings.interface_theme
            };
            // Keep the backdrop in step with the window-scoped interface palette.
            themes()[name].background.clone()
        };
        let parsed = rgba(&color);
        let pixel = [
            (parsed.red() * 255.0).round() as u8,
            (parsed.green() * 255.0).round() as u8,
            (parsed.blue() * 255.0).round() as u8,
            (settings.background_opacity * 255.0).round() as u8,
        ];
        let bytes = glib::Bytes::from(&pixel[..]);
        let texture = gdk::MemoryTexture::new(1, 1, gdk::MemoryFormat::R8g8b8a8, &bytes, 4);
        self.base.set_paintable(Some(&texture));
        self.image
            .set_opacity(settings.background_image_opacity * settings.background_opacity);
        let show_image = !settings.background_image.is_empty()
            && (!self.terminal || settings.background_on_terminal);
        self.image.set_visible(show_image);
        let key = (
            settings.background_image.clone(),
            settings.background_blur.round() as u8,
        );
        if self.state.borrow().key.as_ref() == Some(&key) {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            state.key = Some(key.clone());
            state.loading = !key.0.is_empty();
            state.error.clear();
        }
        self.generation.set(self.generation.get() + 1);
        let generation = self.generation.get();
        if key.0.is_empty() {
            self.image.set_paintable(None::<&gdk::Paintable>);
            return;
        }
        if let Some(texture) = TEXTURE_CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
            self.image.set_paintable(Some(&texture));
            self.state.borrow_mut().loading = false;
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let cache_key = key.clone();
        std::thread::spawn(move || {
            let _ = sender.send(cached_image(&cache_key));
        });
        let image = self.image.clone();
        let current = self.generation.clone();
        let state = self.state.clone();
        let texture_key = key.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
            if current.get() != generation {
                return glib::ControlFlow::Break;
            }
            match receiver.try_recv() {
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                result => {
                    let result = match result {
                        Ok(value) => value,
                        Err(_) => Err("背景图片处理线程意外退出".to_owned()),
                    };
                    let mut state = state.borrow_mut();
                    state.loading = false;
                    match result {
                        Ok((pixels, width, height)) => {
                            let texture = TEXTURE_CACHE.with(|cache| {
                                let mut cache = cache.borrow_mut();
                                if let Some(texture) = cache.get(&texture_key) {
                                    return texture.clone();
                                }
                                if cache.len() >= 4 {
                                    cache.clear();
                                }
                                let bytes = glib::Bytes::from(&pixels[..]);
                                let texture = gdk::MemoryTexture::new(
                                    width as i32,
                                    height as i32,
                                    gdk::MemoryFormat::R8g8b8a8,
                                    &bytes,
                                    width as usize * 4,
                                );
                                cache.insert(texture_key.clone(), texture.clone());
                                texture
                            });
                            image.set_paintable(Some(&texture));
                        }
                        Err(error) => {
                            image.set_paintable(None::<&gdk::Paintable>);
                            state.error = error;
                        }
                    }
                    glib::ControlFlow::Break
                }
            }
        });
    }
}

fn decode_image(path: &str, blur: u8) -> Result<(Vec<u8>, u32, u32), String> {
    let reader = image::io::Reader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP)
    ) {
        return Err("请选择 PNG、JPEG 或 WebP 图片".into());
    }
    let (width, height) = reader.into_dimensions().map_err(|e| e.to_string())?;
    if u64::from(width) * u64::from(height) > 40_000_000 {
        return Err("图片超过 4000 万像素，请缩小后再试".into());
    }
    let mut image = image::open(Path::new(path))
        .map_err(|e| e.to_string())?
        .to_rgba8();
    if width.max(height) > 2560 {
        let ratio = 2560.0 / width.max(height) as f64;
        image = image::imageops::resize(
            &image,
            (width as f64 * ratio).round() as u32,
            (height as f64 * ratio).round() as u32,
            image::imageops::FilterType::Triangle,
        );
    }
    if blur > 0 {
        image = image::imageops::blur(&image, blur as f32);
    }
    let (width, height) = image.dimensions();
    Ok((image.into_raw(), width, height))
}

fn form_row(label: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let caption = gtk::Label::new(Some(label));
    caption.set_xalign(0.0);
    caption.set_width_chars(17);
    row.append(&caption);
    widget.set_hexpand(true);
    row.append(widget);
    row
}

fn color_hex(color: gdk::RGBA) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (color.red() * 255.0).round() as u8,
        (color.green() * 255.0).round() as u8,
        (color.blue() * 255.0).round() as u8
    )
}

fn render_preview(terminal: &vte::Terminal, background: &Background, settings: &Appearance) {
    apply_terminal(terminal, settings);
    // Preview the chosen image even when it is only enabled for the main window.
    // The user's terminal-session preference remains unchanged.
    let mut preview = settings.clone();
    preview.background_on_terminal = true;
    background.update(&preview);
}

thread_local! {
    static DIALOGS: RefCell<HashMap<usize, glib::WeakRef<gtk::Window>>> = RefCell::new(HashMap::new());
}

pub fn dialog(
    parent: &gtk::ApplicationWindow,
    settings: Appearance,
    on_preview: impl Fn(Appearance) + 'static,
    on_save: impl Fn(Appearance) + 'static,
) {
    let parent_id = parent.as_ptr() as usize;
    if let Some(existing) = DIALOGS.with(|dialogs| {
        dialogs
            .borrow()
            .get(&parent_id)
            .and_then(glib::WeakRef::upgrade)
    }) {
        if existing.transient_for().as_ref() == Some(parent.upcast_ref::<gtk::Window>()) {
            existing.present();
            return;
        }
    }
    let window = gtk::Window::builder()
        .title("外观设置")
        .transient_for(parent)
        .modal(false)
        .default_width(720)
        .default_height(740)
        .build();
    if let Some(application) = parent.application() {
        window.set_application(Some(&application));
    }
    DIALOGS.with(|dialogs| {
        dialogs.borrow_mut().insert(parent_id, window.downgrade());
    });
    window.add_css_class("zterm");
    let original = settings.clone();
    let value = Rc::new(RefCell::new(settings));
    let preview_callback: Rc<dyn Fn(Appearance)> = Rc::new(on_preview);
    let save_callback: Rc<dyn Fn(Appearance)> = Rc::new(on_save);
    let saved = Rc::new(Cell::new(false));
    let loading = Rc::new(Cell::new(false));
    let blur_timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    let last_blur_dispatch = Rc::new(Cell::new(Instant::now() - Duration::from_secs(1)));

    let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
    root.set_margin_top(14);
    root.set_margin_bottom(14);
    root.set_margin_start(16);
    root.set_margin_end(16);
    window.set_child(Some(&root));
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_overlay_scrolling(false);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    root.append(&scroll);
    let controls = gtk::Box::new(gtk::Orientation::Vertical, 10);
    controls.set_margin_end(8);
    scroll.set_child(Some(&controls));
    let tabs = gtk::Notebook::new();
    tabs.add_css_class("appearance-tabs");
    let colors = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let effects = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for page in [&colors, &effects] {
        crate::widgets::margins(page, 12);
    }
    tabs.append_page(&colors, Some(&gtk::Label::new(Some("字体与配色"))));
    tabs.append_page(&effects, Some(&gtk::Label::new(Some("背景效果"))));
    controls.append(&tabs);

    let font_dialog = gtk::FontDialog::new();
    let font = gtk::FontDialogButton::new(Some(font_dialog));
    font.set_font_desc(&gtk::pango::FontDescription::from_string(
        &value.borrow().font,
    ));
    colors.append(&form_row("字体与字号", &font));

    // Visual ThemePicker: search + light/dark filter + color-swatch list
    let all_themes = themes();
    let light_count = all_themes
        .values()
        .filter(|t| !is_dark_color(&t.background))
        .count();
    let dark_count = all_themes.len() - light_count;
    let picker_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let theme_search = gtk::SearchEntry::new();
    theme_search.set_hexpand(true);
    theme_search.set_placeholder_text(Some("搜索主题…"));
    picker_bar.append(&theme_search);
    let filter_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    filter_box.add_css_class("linked");
    let filter_all = gtk::ToggleButton::with_label(&format!("全部 {}", all_themes.len()));
    let filter_light = gtk::ToggleButton::with_label(&format!("浅色 {light_count}"));
    let filter_dark = gtk::ToggleButton::with_label(&format!("深色 {dark_count}"));
    filter_light.set_group(Some(&filter_all));
    filter_dark.set_group(Some(&filter_all));
    filter_all.set_active(true);
    for btn in [&filter_all, &filter_light, &filter_dark] {
        filter_box.append(btn);
    }
    picker_bar.append(&filter_box);
    colors.append(&picker_bar);

    let theme_list = gtk::ListBox::new();
    theme_list.set_selection_mode(gtk::SelectionMode::Single);
    theme_list.add_css_class("theme-picker-list");
    let mut theme_rows: Vec<(String, String, bool, gtk::ListBoxRow)> = Vec::new();
    let mut row_by_key: HashMap<String, gtk::ListBoxRow> = HashMap::new();
    for (key, item) in &all_themes {
        let dark = is_dark_color(&item.background);
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(key);
        let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        hbox.set_margin_start(6);
        hbox.set_margin_end(8);
        hbox.set_margin_top(3);
        hbox.set_margin_bottom(3);
        hbox.append(&theme_swatch(item));
        let title = gtk::Label::new(Some(&item.name));
        title.set_xalign(0.0);
        title.set_hexpand(true);
        hbox.append(&title);
        let badge = gtk::Label::new(Some(if dark { "深色" } else { "浅色" }));
        badge.add_css_class("dim-label");
        hbox.append(&badge);
        row.set_child(Some(&hbox));
        theme_list.append(&row);
        row_by_key.insert(key.clone(), row.clone());
        theme_rows.push((key.clone(), item.name.clone(), dark, row));
    }
    if let Some(initial_row) = row_by_key.get(&value.borrow().theme) {
        theme_list.select_row(Some(initial_row));
    }
    let theme_scroll = gtk::ScrolledWindow::builder()
        .child(&theme_list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(175)
        .max_content_height(205)
        .build();
    theme_scroll.add_css_class("theme-picker-frame");
    colors.append(&theme_scroll);
    let theme_rows = Rc::new(theme_rows);
    let row_by_key = Rc::new(row_by_key);

    let filter_mode = Rc::new(Cell::new(0u8)); // 0=all, 1=light, 2=dark
    let apply_theme_filter: Rc<dyn Fn()> = {
        let theme_rows = theme_rows.clone();
        let theme_search = theme_search.clone();
        let filter_mode = filter_mode.clone();
        Rc::new(move || {
            let query = theme_search.text().trim().to_lowercase();
            let mode = filter_mode.get();
            for (key, name, dark, row) in theme_rows.iter() {
                let mode_ok = match mode {
                    1 => !*dark,
                    2 => *dark,
                    _ => true,
                };
                let query_ok = query.is_empty()
                    || name.to_lowercase().contains(&query)
                    || key.to_lowercase().contains(&query);
                row.set_visible(mode_ok && query_ok);
            }
        })
    };
    {
        let apply = apply_theme_filter.clone();
        theme_search.connect_search_changed(move |_| apply());
    }
    for (btn, mode) in [
        (&filter_all, 0u8),
        (&filter_light, 1u8),
        (&filter_dark, 2u8),
    ] {
        let apply = apply_theme_filter.clone();
        let filter_mode = filter_mode.clone();
        btn.connect_toggled(move |b| {
            if b.is_active() {
                filter_mode.set(mode);
                apply();
            }
        });
    }

    let interface_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let mut interface_ids: Vec<String> = vec!["follow-terminal".into(), "system".into()];
    let mut interface_labels: Vec<String> =
        vec!["跟随终端配色（推荐）".into(), "跟随系统外观".into()];
    for (key, item) in &all_themes {
        interface_ids.push(key.clone());
        interface_labels.push(item.name.clone());
    }
    let interface_str_refs: Vec<&str> = interface_labels.iter().map(String::as_str).collect();
    let interface = gtk::DropDown::from_strings(&interface_str_refs);
    interface.set_hexpand(true);
    let initial_iface_idx = interface_ids
        .iter()
        .position(|id| id == &value.borrow().interface_theme)
        .unwrap_or(0) as u32;
    interface.set_selected(initial_iface_idx);
    let interface_ids = Rc::new(interface_ids);
    let swatch_state: Rc<RefCell<Option<(String, String, String)>>> = Rc::new(RefCell::new(None));
    let iface_swatch = interface_swatch(swatch_state.clone());
    interface_row.append(&interface);
    interface_row.append(&iface_swatch);
    colors.append(&form_row("界面主题", &interface_row));

    let custom_colors = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let color_dialog = gtk::ColorDialog::builder().with_alpha(false).build();
    let foreground = gtk::ColorDialogButton::new(Some(color_dialog.clone()));
    foreground.set_rgba(&rgba(&value.borrow().foreground));
    let background = gtk::ColorDialogButton::new(Some(color_dialog.clone()));
    background.set_rgba(&rgba(&value.borrow().background));
    let cursor = gtk::ColorDialogButton::new(Some(color_dialog));
    cursor.set_rgba(&rgba(&value.borrow().cursor));
    for (caption, btn) in [
        ("文字", &foreground),
        ("背景", &background),
        ("光标", &cursor),
    ] {
        let pair = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        pair.append(&gtk::Label::new(Some(caption)));
        pair.append(btn);
        custom_colors.append(&pair);
    }
    let reset_colors = gtk::Button::with_label("还原主题默认色");
    reset_colors.set_tooltip_text(Some("仅恢复当前所选主题的文字、背景和光标颜色"));
    let color_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    color_spacer.set_hexpand(true);
    custom_colors.append(&color_spacer);
    custom_colors.append(&reset_colors);
    colors.append(&custom_colors);

    let contrast_warning = gtk::Label::new(None);
    contrast_warning.set_xalign(0.0);
    contrast_warning.set_wrap(true);
    contrast_warning.add_css_class("warning-label");
    contrast_warning.set_visible(false);
    colors.append(&contrast_warning);

    let colors_hint = gtk::Label::new(Some(
        "界面主题控制标题栏、侧栏、标签和底栏；自定义文字/背景色仅作用于终端内容区。",
    ));
    colors_hint.set_xalign(0.0);
    colors_hint.set_wrap(true);
    colors_hint.add_css_class("dim-label");
    colors.append(&colors_hint);

    // Background effects tab
    let image_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let choose_image = gtk::Button::with_label("选择图片…");
    choose_image.set_hexpand(true);
    let clear_image = gtk::Button::with_label("清除");
    image_row.append(&choose_image);
    image_row.append(&clear_image);
    effects.append(&form_row("背景图片", &image_row));
    let image_name = gtk::Label::new(None);
    image_name.set_xalign(0.0);
    image_name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    image_name.set_max_width_chars(60);
    image_name.set_text(&value.borrow().background_image);
    effects.append(&image_name);

    let opacity = gtk::Scale::with_range(gtk::Orientation::Horizontal, 15.0, 100.0, 1.0);
    opacity.set_value(value.borrow().background_opacity * 100.0);
    effects.append(&form_row("背景不透明度 %", &opacity));
    let image_opacity = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    image_opacity.set_value(value.borrow().background_image_opacity * 100.0);
    effects.append(&form_row("图片强度 %", &image_opacity));
    let blur = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 40.0, 1.0);
    blur.set_value(value.borrow().background_blur);
    effects.append(&form_row("图片毛玻璃（0 为关闭）", &blur));
    for scale in [&opacity, &image_opacity, &blur] {
        scale.set_draw_value(true);
        scale.set_digits(0);
    }
    let bg_opts = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let image_on_terminal = gtk::CheckButton::with_label("背景图片同时应用到终端");
    image_on_terminal.set_active(value.borrow().background_on_terminal);
    image_on_terminal.set_hexpand(true);
    let reset_background = gtk::Button::with_label("重置背景效果");
    reset_background.set_tooltip_text(Some("仅清除背景图片并恢复默认不透明度与模糊度"));
    bg_opts.append(&image_on_terminal);
    bg_opts.append(&reset_background);
    effects.append(&bg_opts);

    let bg_hint = gtk::Label::new(Some(
        "100% 为不透明；毛玻璃仅模糊背景图片，文字保持清晰，不会模糊桌面后方的窗口。",
    ));
    bg_hint.set_xalign(0.0);
    bg_hint.set_wrap(true);
    bg_hint.add_css_class("dim-label");
    effects.append(&bg_hint);

    let sync_image_controls: Rc<dyn Fn(&Appearance)> = {
        let clear_image = clear_image.clone();
        let image_opacity = image_opacity.clone();
        let blur = blur.clone();
        let image_on_terminal = image_on_terminal.clone();
        Rc::new(move |settings: &Appearance| {
            let has_image = !settings.background_image.is_empty();
            clear_image.set_sensitive(has_image);
            image_opacity.set_sensitive(has_image);
            blur.set_sensitive(has_image);
            image_on_terminal.set_sensitive(has_image);
        })
    };
    sync_image_controls(&value.borrow());

    // Live terminal preview header + enriched 16-color sample
    let preview_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let preview_title = gtk::Label::new(Some("实时预览"));
    preview_title.add_css_class("section-heading");
    preview_title.set_xalign(0.0);
    preview_title.set_hexpand(true);
    let preview_summary = gtk::Label::new(None);
    preview_summary.add_css_class("dim-label");
    preview_header.append(&preview_title);
    preview_header.append(&preview_summary);
    controls.append(&preview_header);

    let terminal = vte::Terminal::new();
    terminal.set_size(60, 5);
    terminal.set_size_request(-1, 145);
    terminal.set_vexpand(false);
    terminal.set_input_enabled(false);
    terminal.set_cursor_blink_mode(vte::CursorBlinkMode::Off);
    let mut sample = String::from(
        "终端预览  AaBb 0123456789   \x1b[90m# comment\x1b[0m\r\n\
         \x1b[32muser@workbench\x1b[0m:~$ ls\r\n\
         \x1b[34mworkspace/\x1b[0m  \x1b[33mnotes.txt\x1b[0m  \
         \x1b[31merror\x1b[0m  \x1b[35mconst\x1b[0m  \x1b[36m@tag\x1b[0m\r\n",
    );
    for i in 0..8 {
        sample.push_str(&format!("\x1b[{}m  ", 40 + i));
    }
    sample.push_str("\x1b[0m ");
    for i in 0..8 {
        sample.push_str(&format!("\x1b[{}m  ", 100 + i));
    }
    sample.push_str("\x1b[0m\r\n$ ");
    terminal.feed(sample.as_bytes());
    let preview_background = Background::new(&terminal, true);
    preview_background.widget().add_css_class("preview-frame");
    controls.append(&preview_background.widget());

    let error = gtk::Label::new(None);
    error.set_xalign(0.0);
    error.set_wrap(true);
    error.add_css_class("error");
    root.append(&error);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let defaults = gtk::Button::with_label("恢复默认");
    let action_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    action_spacer.set_hexpand(true);
    let cancel = gtk::Button::with_label("取消");
    let save = gtk::Button::with_label("保存并应用");
    save.add_css_class("suggested-action");
    actions.append(&defaults);
    actions.append(&action_spacer);
    actions.append(&cancel);
    actions.append(&save);
    root.append(&actions);

    let refresh: Rc<dyn Fn()> = {
        let value = value.clone();
        let terminal = terminal.clone();
        let preview_background = preview_background.clone();
        let preview_callback = preview_callback.clone();
        let error = error.clone();
        let preview_summary = preview_summary.clone();
        let contrast_warning = contrast_warning.clone();
        let swatch_state = swatch_state.clone();
        let iface_swatch = iface_swatch.clone();
        Rc::new(move || {
            let settings = value.borrow().clone();
            render_preview(&terminal, &preview_background, &settings);
            let theme_name = themes()
                .get(&settings.theme)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| settings.theme.clone());
            preview_summary.set_text(&format!("{theme_name} · {}", settings.font));
            let ratio = contrast_ratio(&settings.foreground, &settings.background);
            if ratio < 4.5 {
                contrast_warning.set_text(&format!(
                    "当前文字与背景对比度较低（{ratio:.1}:1），建议调整颜色以提高可读性。"
                ));
                contrast_warning.set_visible(true);
            } else {
                contrast_warning.set_visible(false);
            }
            *swatch_state.borrow_mut() =
                interface_colors(&settings).map(|c| (c.surface, c.border, c.accent));
            iface_swatch.queue_draw();
            preview_callback(settings);
            error.set_text(&preview_background.error());
        })
    };
    refresh();

    {
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        font.connect_font_desc_notify(move |button| {
            if loading.get() {
                return;
            }
            if let Some(desc) = button.font_desc() {
                value.borrow_mut().font = desc.to_string();
                refresh();
            }
        });
    }
    {
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        let foreground = foreground.clone();
        let background = background.clone();
        let cursor = cursor.clone();
        theme_list.connect_row_selected(move |_, row| {
            if loading.get() {
                return;
            }
            let Some(row) = row else {
                return;
            };
            let name = row.widget_name();
            let Some(theme) = themes().remove(name.as_str()) else {
                return;
            };
            {
                let mut settings = value.borrow_mut();
                if settings.theme == name.as_str() {
                    return;
                }
                settings.theme = name.to_string();
                settings.foreground = theme.foreground.clone();
                settings.background = theme.background.clone();
                settings.cursor = theme.cursor.clone();
            }
            loading.set(true);
            foreground.set_rgba(&rgba(&theme.foreground));
            background.set_rgba(&rgba(&theme.background));
            cursor.set_rgba(&rgba(&theme.cursor));
            loading.set(false);
            refresh();
        });
    }
    {
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        let interface_ids = interface_ids.clone();
        interface.connect_selected_notify(move |dropdown| {
            if loading.get() {
                return;
            }
            if let Some(name) = interface_ids.get(dropdown.selected() as usize) {
                value.borrow_mut().interface_theme = name.clone();
                refresh();
            }
        });
    }
    for (button, field) in [(&foreground, 0), (&background, 1), (&cursor, 2)] {
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        button.connect_rgba_notify(move |button| {
            if loading.get() {
                return;
            }
            let color = color_hex(button.rgba());
            let mut settings = value.borrow_mut();
            match field {
                0 => settings.foreground = color,
                1 => settings.background = color,
                _ => settings.cursor = color,
            }
            drop(settings);
            refresh();
        });
    }
    {
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        let foreground = foreground.clone();
        let background = background.clone();
        let cursor = cursor.clone();
        reset_colors.connect_clicked(move |_| {
            let current_theme = value.borrow().theme.clone();
            if let Some(theme) = themes().remove(&current_theme) {
                loading.set(true);
                {
                    let mut settings = value.borrow_mut();
                    settings.foreground = theme.foreground.clone();
                    settings.background = theme.background.clone();
                    settings.cursor = theme.cursor.clone();
                }
                foreground.set_rgba(&rgba(&theme.foreground));
                background.set_rgba(&rgba(&theme.background));
                cursor.set_rgba(&rgba(&theme.cursor));
                loading.set(false);
                refresh();
            }
        });
    }
    for (scale, field) in [(&opacity, 0), (&image_opacity, 1)] {
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        scale.connect_value_changed(move |scale| {
            if loading.get() {
                return;
            }
            let mut settings = value.borrow_mut();
            match field {
                0 => settings.background_opacity = scale.value() / 100.0,
                _ => settings.background_image_opacity = scale.value() / 100.0,
            }
            drop(settings);
            refresh();
        });
    }
    {
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        let blur_timer = blur_timer.clone();
        let last_blur_dispatch = last_blur_dispatch.clone();
        blur.connect_value_changed(move |scale| {
            if loading.get() {
                return;
            }
            value.borrow_mut().background_blur = scale.value().round();
            let now = Instant::now();
            if blur_timer.borrow().is_none()
                && now.duration_since(last_blur_dispatch.get()) >= Duration::from_millis(120)
            {
                last_blur_dispatch.set(now);
                refresh();
                return;
            }
            if let Some(id) = blur_timer.borrow_mut().take() {
                id.remove();
            }
            let refresh_cb = refresh.clone();
            let timer_ref = blur_timer.clone();
            let last_ref = last_blur_dispatch.clone();
            let id = glib::timeout_add_local_once(Duration::from_millis(100), move || {
                *timer_ref.borrow_mut() = None;
                last_ref.set(Instant::now());
                refresh_cb();
            });
            *blur_timer.borrow_mut() = Some(id);
        });
    }
    {
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        image_on_terminal.connect_toggled(move |button| {
            if loading.get() {
                return;
            }
            value.borrow_mut().background_on_terminal = button.is_active();
            refresh();
        });
    }
    {
        let value = value.clone();
        let refresh = refresh.clone();
        let sync_image_controls = sync_image_controls.clone();
        let image_name = image_name.clone();
        let blur_timer = blur_timer.clone();
        clear_image.connect_clicked(move |_| {
            if let Some(id) = blur_timer.borrow_mut().take() {
                id.remove();
            }
            value.borrow_mut().background_image.clear();
            image_name.set_text("");
            sync_image_controls(&value.borrow());
            refresh();
        });
    }
    {
        let defaults_value = Appearance::default();
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        let sync_image_controls = sync_image_controls.clone();
        let blur_timer = blur_timer.clone();
        let opacity = opacity.clone();
        let image_opacity = image_opacity.clone();
        let blur = blur.clone();
        let image_on_terminal = image_on_terminal.clone();
        let image_name = image_name.clone();
        reset_background.connect_clicked(move |_| {
            if let Some(id) = blur_timer.borrow_mut().take() {
                id.remove();
            }
            loading.set(true);
            {
                let mut settings = value.borrow_mut();
                settings.background_image.clear();
                settings.background_opacity = defaults_value.background_opacity;
                settings.background_image_opacity = defaults_value.background_image_opacity;
                settings.background_blur = defaults_value.background_blur;
                settings.background_on_terminal = defaults_value.background_on_terminal;
            }
            image_name.set_text("");
            opacity.set_value(defaults_value.background_opacity * 100.0);
            image_opacity.set_value(defaults_value.background_image_opacity * 100.0);
            blur.set_value(defaults_value.background_blur);
            image_on_terminal.set_active(defaults_value.background_on_terminal);
            sync_image_controls(&value.borrow());
            loading.set(false);
            refresh();
        });
    }
    {
        let value = value.clone();
        let refresh = refresh.clone();
        let sync_image_controls = sync_image_controls.clone();
        let image_name = image_name.clone();
        let blur_timer = blur_timer.clone();
        let window = window.downgrade();
        let error = error.clone();
        choose_image.connect_clicked(move |_| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("PNG、JPEG 或 WebP 图片"));
            for mime in ["image/png", "image/jpeg", "image/webp"] {
                filter.add_mime_type(mime);
            }
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let chooser = gtk::FileDialog::builder()
                .title("选择背景图片")
                .accept_label("选择")
                .filters(&filters)
                .modal(true)
                .build();
            let value = value.clone();
            let refresh = refresh.clone();
            let sync_image_controls = sync_image_controls.clone();
            let image_name = image_name.clone();
            let blur_timer = blur_timer.clone();
            let error = error.clone();
            let owner = window.downgrade();
            chooser.open(Some(&window), None::<&gio::Cancellable>, move |result| {
                if owner.upgrade().is_none() {
                    return;
                }
                match result {
                    Ok(file) => {
                        if let Some(path) = file.path() {
                            if let Some(id) = blur_timer.borrow_mut().take() {
                                id.remove();
                            }
                            let name = path.to_string_lossy().into_owned();
                            value.borrow_mut().background_image = name.clone();
                            image_name.set_text(&name);
                            sync_image_controls(&value.borrow());
                            refresh();
                        }
                    }
                    Err(e)
                        if e.matches(gtk::DialogError::Dismissed)
                            || e.matches(gtk::DialogError::Cancelled) => {}
                    Err(e) => error.set_text(&format!("无法打开图片选择窗口：{e}")),
                }
            });
        });
    }
    {
        let window = window.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        });
    }
    {
        let defaults_value = Appearance::default();
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        let sync_image_controls = sync_image_controls.clone();
        let blur_timer = blur_timer.clone();
        let font = font.clone();
        let theme_list = theme_list.clone();
        let row_by_key = row_by_key.clone();
        let interface = interface.clone();
        let interface_ids = interface_ids.clone();
        let foreground = foreground.clone();
        let background = background.clone();
        let cursor = cursor.clone();
        let opacity = opacity.clone();
        let image_opacity = image_opacity.clone();
        let blur = blur.clone();
        let image_on_terminal = image_on_terminal.clone();
        let image_name = image_name.clone();
        defaults.connect_clicked(move |_| {
            if let Some(id) = blur_timer.borrow_mut().take() {
                id.remove();
            }
            loading.set(true);
            *value.borrow_mut() = defaults_value.clone();
            font.set_font_desc(&gtk::pango::FontDescription::from_string(
                &defaults_value.font,
            ));
            if let Some(row) = row_by_key.get(&defaults_value.theme) {
                theme_list.select_row(Some(row));
            }
            let idx = interface_ids
                .iter()
                .position(|id| id == &defaults_value.interface_theme)
                .unwrap_or(0) as u32;
            interface.set_selected(idx);
            foreground.set_rgba(&rgba(&defaults_value.foreground));
            background.set_rgba(&rgba(&defaults_value.background));
            cursor.set_rgba(&rgba(&defaults_value.cursor));
            opacity.set_value(defaults_value.background_opacity * 100.0);
            image_opacity.set_value(defaults_value.background_image_opacity * 100.0);
            blur.set_value(defaults_value.background_blur);
            image_on_terminal.set_active(defaults_value.background_on_terminal);
            image_name.set_text("");
            sync_image_controls(&defaults_value);
            loading.set(false);
            refresh();
        });
    }
    {
        let value = value.clone();
        let error = error.clone();
        let window = window.downgrade();
        let saved = saved.clone();
        let save_callback = save_callback.clone();
        let blur_timer = blur_timer.clone();
        let refresh = refresh.clone();
        save.connect_clicked(move |_| {
            if let Some(id) = blur_timer.borrow_mut().take() {
                id.remove();
                refresh();
            }
            let settings = value.borrow().clone();
            if preview_background.loading() {
                error.set_text("正在处理背景图片…");
                return;
            }
            if !preview_background.error().is_empty() {
                error.set_text(&preview_background.error());
                return;
            }
            if let Err(message) = settings.validate().and_then(|_| settings.save()) {
                error.set_text(&format!("保存失败：{message}"));
                return;
            }
            saved.set(true);
            save_callback(settings);
            if let Some(window) = window.upgrade() {
                window.close();
            }
        });
    }
    let blur_timer_close = blur_timer.clone();
    window.connect_close_request(move |_| {
        if let Some(id) = blur_timer_close.borrow_mut().take() {
            id.remove();
        }
        DIALOGS.with(|dialogs| {
            dialogs.borrow_mut().remove(&parent_id);
        });
        if !saved.get() {
            preview_callback(original.clone());
        }
        glib::Propagation::Proceed
    });
    window.present();
}

#[cfg(test)]
#[allow(deprecated)]
pub fn verify_dialog_layout(parent: &gtk::ApplicationWindow) {
    let previewed = Rc::new(RefCell::new(Appearance::default()));
    let observed = previewed.clone();
    dialog(
        parent,
        Appearance::default(),
        move |settings| *observed.borrow_mut() = settings,
        |_| {},
    );
    let window = DIALOGS.with(|dialogs| {
        dialogs.borrow()[&(parent.as_ptr() as usize)]
            .upgrade()
            .unwrap()
    });
    let context = glib::MainContext::default();
    let settle = || {
        for _ in 0..30 {
            while context.pending() {
                context.iteration(false);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    settle();
    let root = window.child().unwrap();
    let scroll = root
        .first_child()
        .unwrap()
        .downcast::<gtk::ScrolledWindow>()
        .unwrap();
    let controls = scroll
        .child()
        .unwrap()
        .downcast::<gtk::Viewport>()
        .unwrap()
        .child()
        .unwrap();
    let tabs = controls
        .first_child()
        .unwrap()
        .downcast::<gtk::Notebook>()
        .unwrap();
    assert_eq!(tabs.n_pages(), 2);
    assert_eq!(
        tabs.tab_label_text(&tabs.nth_page(Some(0)).unwrap())
            .as_deref(),
        Some("字体与配色")
    );
    assert_eq!(
        tabs.tab_label_text(&tabs.nth_page(Some(1)).unwrap())
            .as_deref(),
        Some("背景效果")
    );
    tabs.set_current_page(Some(1));
    settle();
    fn find_choose(widget: &gtk::Widget) -> Option<gtk::Button> {
        if let Ok(button) = widget.clone().downcast::<gtk::Button>() {
            if button.label().as_deref() == Some("选择图片…") {
                return Some(button);
            }
        }
        let mut child = widget.first_child();
        while let Some(widget) = child {
            if let Some(button) = find_choose(&widget) {
                return Some(button);
            }
            child = widget.next_sibling();
        }
        None
    }
    find_choose(&controls).unwrap().emit_clicked();
    settle();
    let chooser = gtk::Window::list_toplevels()
        .into_iter()
        .find_map(|widget| widget.downcast::<gtk::FileChooserDialog>().ok())
        .expect("background image chooser must stay open until response");
    chooser.response(gtk::ResponseType::Cancel);
    settle();
    assert!(previewed.borrow().background_image.is_empty());
    let images = tempfile::tempdir().unwrap();
    let image_path = images.path().join("background.png");
    image::RgbaImage::from_fn(64, 32, |x, y| {
        if (x / 8 + y / 8) % 2 == 0 {
            image::Rgba([32, 72, 128, 255])
        } else {
            image::Rgba([240, 160, 48, 255])
        }
    })
    .save(&image_path)
    .unwrap();
    find_choose(&controls).unwrap().emit_clicked();
    settle();
    let chooser = gtk::Window::list_toplevels()
        .into_iter()
        .filter(|widget| widget.is_visible())
        .find_map(|widget| widget.downcast::<gtk::FileChooserDialog>().ok())
        .unwrap();
    chooser.set_file(&gio::File::for_path(&image_path)).unwrap();
    settle();
    chooser.response(gtk::ResponseType::Accept);
    settle();
    assert_eq!(
        previewed.borrow().background_image,
        image_path.to_string_lossy()
    );
    let preview = controls
        .last_child()
        .unwrap()
        .downcast::<gtk::Overlay>()
        .unwrap();
    let picture = preview
        .first_child()
        .unwrap()
        .next_sibling()
        .unwrap()
        .downcast::<gtk::Picture>()
        .unwrap();
    assert!(
        picture.is_visible() && picture.paintable().is_some(),
        "selected image must be visible in the preview"
    );
    assert!(
        !previewed.borrow().background_on_terminal,
        "preview must not change the user's terminal setting"
    );
    let pixels = || {
        let paintable = gtk::WidgetPaintable::new(Some(&preview));
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(
            &snapshot,
            f64::from(preview.width()),
            f64::from(preview.height()),
        );
        let texture = window
            .renderer()
            .unwrap()
            .render_texture(&snapshot.to_node().unwrap(), None);
        let stride = texture.width() as usize * 4;
        let mut bytes = vec![0; stride * texture.height() as usize];
        texture.download(&mut bytes, stride);
        bytes
    };
    let effects = tabs.nth_page(Some(1)).unwrap();
    let mut scales = Vec::new();
    let mut row = effects.first_child();
    while let Some(widget) = row {
        if let Some(scale) = widget
            .last_child()
            .and_then(|w| w.downcast::<gtk::Scale>().ok())
        {
            scales.push(scale);
        }
        row = widget.next_sibling();
    }
    assert_eq!(scales.len(), 3);
    scales[2].set_value(0.0);
    scales[1].set_value(100.0);
    settle();
    let sharp = pixels();
    scales[1].set_value(0.0);
    settle();
    assert!(
        sharp != pixels(),
        "image intensity must update the rendered preview"
    );
    scales[1].set_value(100.0);
    scales[0].set_value(50.0);
    settle();
    assert!(
        sharp != pixels(),
        "background opacity must update the rendered preview"
    );
    scales[0].set_value(100.0);
    scales[2].set_value(12.0);
    settle();
    assert!(
        sharp != pixels(),
        "blur must update the image without recreating the dialog"
    );
    tabs.set_current_page(Some(0));
    settle();
    assert!(
        preview.is_visible() && picture.is_visible(),
        "both tabs share the live image preview"
    );
    tabs.set_current_page(Some(1));
    settle();
    assert_eq!(
        root.last_child()
            .unwrap()
            .prev_sibling()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap()
            .text(),
        ""
    );
    for height in [690, 480] {
        window.set_default_size(660, height);
        scroll.vadjustment().set_value(0.0);
        settle();
        assert!(
            scroll.height() >= height - 180,
            "appearance controls have no usable viewport: {}",
            scroll.height()
        );
        let first = effects
            .first_child()
            .unwrap()
            .compute_bounds(&scroll)
            .unwrap();
        assert!(first.y() >= 0.0 && first.y() + first.height() <= scroll.height() as f32);
        let actions = root.last_child().unwrap().compute_bounds(&window).unwrap();
        assert!(actions.y() + actions.height() <= window.height() as f32);
        if let Some(path) = std::env::var_os("ZTERM_APPEARANCE_SCREENSHOT") {
            let mut path = std::path::PathBuf::from(path);
            if height == 480 {
                path.set_extension("small.png");
            }
            let paintable = gtk::WidgetPaintable::new(Some(&window));
            let snapshot = gtk::Snapshot::new();
            paintable.snapshot(
                &snapshot,
                f64::from(window.width()),
                f64::from(window.height()),
            );
            let texture = window
                .renderer()
                .unwrap()
                .render_texture(&snapshot.to_node().unwrap(), None);
            texture.save_to_png(path).unwrap();
        }
        let adjustment = scroll.vadjustment();
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
        settle();
        let last = controls
            .last_child()
            .unwrap()
            .compute_bounds(&scroll)
            .unwrap();
        assert!(
            last.y() >= -1.0 && last.y() + last.height() <= scroll.height() as f32 + 1.0,
            "scrolling must expose the entire preview"
        );
    }
    let clear = effects
        .first_child()
        .unwrap()
        .last_child()
        .unwrap()
        .last_child()
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap();
    clear.emit_clicked();
    settle();
    assert!(
        !picture.is_visible() && picture.paintable().is_none(),
        "clearing the image must clear the preview"
    );
    window.close();
    assert!(
        previewed.borrow().background_image.is_empty(),
        "cancelling appearance restores the original background"
    );
    assert_eq!(
        previewed.borrow().background_blur,
        Appearance::default().background_blur
    );
}
