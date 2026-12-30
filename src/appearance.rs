use crate::model::{
    blend_colors, contrast_ratio, interface_colors, is_dark_color, terminal_palette, themes,
    Appearance, Theme,
};
use adw::prelude::*;
use glib::translate::IntoGlib;
use gtk::gdk;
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

fn font_size_pt(font: &str) -> f64 {
    let desc = gtk::pango::FontDescription::from_string(font);
    if desc.size() > 0 {
        f64::from(desc.size()) / f64::from(gtk::pango::SCALE)
    } else {
        11.0
    }
}

fn with_font_size(font: &str, size_pt: f64) -> String {
    let mut desc = gtk::pango::FontDescription::from_string(font);
    desc.set_size((size_pt * f64::from(gtk::pango::SCALE)).round() as i32);
    desc.to_string()
}

fn font_button_label(font: &str) -> String {
    let mut desc = gtk::pango::FontDescription::from_string(font);
    desc.unset_fields(gtk::pango::FontMask::SIZE);
    let label = desc.to_string();
    if label.trim().is_empty() {
        font.to_owned()
    } else {
        label
    }
}

fn best_face_index(faces: &[gtk::pango::FontFace], target: &gtk::pango::FontDescription) -> usize {
    let target_weight: i32 = target.weight().into_glib();
    let target_style = target.style();
    let target_stretch = target.stretch();
    faces
        .iter()
        .enumerate()
        .min_by_key(|(_, face)| {
            let d = face.describe();
            let weight: i32 = d.weight().into_glib();
            (
                i32::from(d.style() != target_style),
                i32::from(d.stretch() != target_stretch),
                (weight - target_weight).abs(),
            )
        })
        .map(|(i, _)| i)
        .unwrap_or(0)
}

fn open_font_picker(
    parent: &gtk::Window,
    current_font: &str,
    on_select: impl Fn(String) + 'static,
) -> adw::Window {
    let picker = adw::Window::builder()
        .title("选择字体与字号")
        .transient_for(parent)
        .modal(true)
        .default_width(640)
        .default_height(500)
        .build();
    picker.add_css_class("zterm-ui");

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    let cancel = gtk::Button::with_label("取消");
    let choose = gtk::Button::with_label("选择");
    choose.add_css_class("suggested-action");
    header.pack_start(&cancel);
    header.pack_end(&choose);
    toolbar.add_top_bar(&header);

    let pango_ctx = parent.pango_context();
    let font_map = pango_ctx.font_map().expect("pango font map");
    let mut families = font_map.list_families();
    families.sort_by(|a, b| {
        a.name()
            .to_lowercase()
            .cmp(&b.name().to_lowercase())
            .then_with(|| a.name().cmp(&b.name()))
    });

    let current_desc = gtk::pango::FontDescription::from_string(current_font);
    let initial_size = font_size_pt(current_font).clamp(6.0, 48.0);
    let target_family_name = current_desc
        .family()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let matched_family_idx = families
        .iter()
        .position(|f| f.name().eq_ignore_ascii_case(&target_family_name))
        .or_else(|| {
            font_map
                .load_font(&pango_ctx, &current_desc)
                .and_then(|loaded| loaded.describe().family().map(|s| s.to_string()))
                .and_then(|resolved| {
                    families
                        .iter()
                        .position(|f| f.name().eq_ignore_ascii_case(&resolved))
                })
        })
        .unwrap_or(0);
    let initial_is_mono = families
        .get(matched_family_idx)
        .map(|f| f.is_monospace())
        .unwrap_or(false);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    crate::widgets::margins(&body, 14);

    let search_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let search = gtk::SearchEntry::new();
    search.set_hexpand(true);
    search.set_placeholder_text(Some("搜索字体名称…"));
    let mono_only = gtk::ToggleButton::with_label("仅等宽字体");
    mono_only.set_active(initial_is_mono);
    search_bar.append(&search);
    search_bar.append(&mono_only);
    body.append(&search_bar);

    let columns = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    columns.set_vexpand(true);

    let family_list = gtk::ListBox::new();
    family_list.set_selection_mode(gtk::SelectionMode::Single);
    family_list.add_css_class("theme-picker-list");
    let mut family_rows: Vec<(String, bool, gtk::ListBoxRow)> = Vec::new();
    for (idx, fam) in families.iter().enumerate() {
        let name = fam.name().to_string();
        let is_mono = fam.is_monospace();
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(&idx.to_string());
        let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        hbox.set_margin_start(8);
        hbox.set_margin_end(8);
        hbox.set_margin_top(4);
        hbox.set_margin_bottom(4);
        let lbl = gtk::Label::new(Some(&name));
        lbl.set_xalign(0.0);
        lbl.set_hexpand(true);
        lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
        hbox.append(&lbl);
        if is_mono {
            let badge = gtk::Label::new(Some("等宽"));
            badge.add_css_class("dim-label");
            hbox.append(&badge);
        }
        row.set_child(Some(&hbox));
        row.set_visible(!initial_is_mono || is_mono);
        family_list.append(&row);
        family_rows.push((name, is_mono, row));
    }
    let family_scroll = gtk::ScrolledWindow::builder()
        .child(&family_list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .build();
    family_scroll.add_css_class("theme-picker-frame");
    columns.append(&family_scroll);

    let right_col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    right_col.set_size_request(196, -1);
    let style_heading = gtk::Label::new(Some("字形 / 字重"));
    style_heading.set_xalign(0.0);
    style_heading.add_css_class("dim-label");
    right_col.append(&style_heading);

    let face_list = gtk::ListBox::new();
    face_list.set_selection_mode(gtk::SelectionMode::Single);
    face_list.add_css_class("theme-picker-list");
    let face_scroll = gtk::ScrolledWindow::builder()
        .child(&face_list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    face_scroll.add_css_class("theme-picker-frame");
    right_col.append(&face_scroll);

    let size_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let size_lbl = gtk::Label::new(Some("字号"));
    size_lbl.set_xalign(0.0);
    size_lbl.set_hexpand(true);
    let size_spin = gtk::SpinButton::with_range(6.0, 48.0, 1.0);
    size_spin.set_digits(0);
    size_spin.set_numeric(true);
    size_spin.set_value(initial_size);
    size_row.append(&size_lbl);
    size_row.append(&size_spin);
    right_col.append(&size_row);
    columns.append(&right_col);
    body.append(&columns);

    let preview_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    preview_box.add_css_class("preview-frame");
    crate::widgets::margins(&preview_box, 10);
    let preview_label = gtk::Label::new(Some("终端字体预览  AaBb 0123456789  ~/workspace $"));
    preview_label.set_xalign(0.0);
    preview_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    preview_label.set_size_request(-1, 40);
    preview_box.append(&preview_label);
    body.append(&preview_box);

    toolbar.set_content(Some(&body));
    picker.set_content(Some(&toolbar));

    let families = Rc::new(families);
    let family_rows = Rc::new(family_rows);
    let current_faces: Rc<RefCell<Vec<gtk::pango::FontFace>>> = Rc::new(RefCell::new(Vec::new()));
    let selected_desc = Rc::new(RefCell::new(current_desc.clone()));

    let update_preview: Rc<dyn Fn()> = {
        let selected_desc = selected_desc.clone();
        let size_spin = size_spin.clone();
        let preview_label = preview_label.clone();
        Rc::new(move || {
            let mut desc = selected_desc.borrow().clone();
            desc.set_size((size_spin.value() * f64::from(gtk::pango::SCALE)).round() as i32);
            *selected_desc.borrow_mut() = desc.clone();
            let attrs = gtk::pango::AttrList::new();
            attrs.insert(gtk::pango::AttrFontDesc::new(&desc));
            preview_label.set_attributes(Some(&attrs));
        })
    };

    let populate_faces: Rc<dyn Fn(usize, &gtk::pango::FontDescription)> = {
        let families = families.clone();
        let face_list = face_list.clone();
        let current_faces = current_faces.clone();
        let selected_desc = selected_desc.clone();
        let update_preview = update_preview.clone();
        Rc::new(
            move |fam_idx: usize, prefer: &gtk::pango::FontDescription| {
                while let Some(child) = face_list.first_child() {
                    face_list.remove(&child);
                }
                let Some(fam) = families.get(fam_idx) else {
                    return;
                };
                let faces = fam.list_faces();
                let best_idx = best_face_index(&faces, prefer);
                let mut target_row = None;
                for (idx, face) in faces.iter().enumerate() {
                    let row = gtk::ListBoxRow::new();
                    row.set_widget_name(&idx.to_string());
                    let lbl = gtk::Label::new(Some(face.face_name().as_str()));
                    lbl.set_xalign(0.0);
                    lbl.set_margin_start(8);
                    lbl.set_margin_end(8);
                    lbl.set_margin_top(4);
                    lbl.set_margin_bottom(4);
                    row.set_child(Some(&lbl));
                    face_list.append(&row);
                    if idx == best_idx {
                        target_row = Some(row);
                    }
                }
                if let Some(face) = faces.get(best_idx) {
                    *selected_desc.borrow_mut() = face.describe();
                }
                *current_faces.borrow_mut() = faces;
                if let Some(row) = target_row {
                    face_list.select_row(Some(&row));
                }
                update_preview();
            },
        )
    };

    {
        let populate_faces = populate_faces.clone();
        let selected_desc = selected_desc.clone();
        family_list.connect_row_selected(move |_, row| {
            let Some(row) = row else {
                return;
            };
            if let Ok(idx) = row.widget_name().parse::<usize>() {
                let prefer = selected_desc.borrow().clone();
                populate_faces(idx, &prefer);
            }
        });
    }
    {
        let current_faces = current_faces.clone();
        let selected_desc = selected_desc.clone();
        let update_preview = update_preview.clone();
        face_list.connect_row_selected(move |_, row| {
            let Some(row) = row else {
                return;
            };
            if let Ok(idx) = row.widget_name().parse::<usize>() {
                if let Some(face) = current_faces.borrow().get(idx) {
                    *selected_desc.borrow_mut() = face.describe();
                    update_preview();
                }
            }
        });
    }
    {
        let update_preview = update_preview.clone();
        size_spin.connect_value_changed(move |_| update_preview());
    }

    let apply_filter: Rc<dyn Fn()> = {
        let family_rows = family_rows.clone();
        let search = search.clone();
        let mono_only = mono_only.clone();
        Rc::new(move || {
            let query = search.text().trim().to_lowercase();
            let only_mono = mono_only.is_active();
            for (name, is_mono, row) in family_rows.iter() {
                let mono_ok = !only_mono || *is_mono;
                let query_ok = query.is_empty() || name.to_lowercase().contains(&query);
                row.set_visible(mono_ok && query_ok);
            }
        })
    };
    {
        let apply = apply_filter.clone();
        search.connect_search_changed(move |_| apply());
    }
    {
        let apply = apply_filter.clone();
        mono_only.connect_toggled(move |_| apply());
    }

    if let Some((_, _, row)) = family_rows.get(matched_family_idx) {
        family_list.select_row(Some(row));
        populate_faces(matched_family_idx, &current_desc);
        let scroll = family_scroll.clone();
        let row = row.clone();
        glib::idle_add_local_once(move || {
            if let Some(bounds) = row.compute_bounds(&family_list) {
                let vadj = scroll.vadjustment();
                let center =
                    f64::from(bounds.y()) - (vadj.page_size() - f64::from(bounds.height())) / 2.0;
                vadj.set_value(center.clamp(0.0, (vadj.upper() - vadj.page_size()).max(0.0)));
            }
        });
    } else {
        update_preview();
    }

    let on_select = Rc::new(on_select);
    {
        let picker = picker.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(p) = picker.upgrade() {
                p.close();
            }
        });
    }
    {
        let picker = picker.downgrade();
        let selected_desc = selected_desc.clone();
        let size_spin = size_spin.clone();
        let on_select = on_select.clone();
        choose.connect_clicked(move |_| {
            size_spin.update();
            let mut desc = selected_desc.borrow().clone();
            desc.set_size((size_spin.value() * f64::from(gtk::pango::SCALE)).round() as i32);
            on_select(desc.to_string());
            if let Some(p) = picker.upgrade() {
                p.close();
            }
        });
    }
    picker.present();
    picker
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
    static DIALOGS: RefCell<HashMap<usize, glib::WeakRef<adw::Window>>> = RefCell::new(HashMap::new());
}

fn build_about_page() -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 16);
    crate::widgets::margins(&page, 16);
    let status = adw::StatusPage::builder()
        .icon_name("local.zterm.App")
        .title("zTerm")
        .description(format!(
            "v{} · Rust · GTK4 · Libadwaita · VTE",
            env!("CARGO_PKG_VERSION")
        ))
        .build();
    page.append(&status);
    let info = adw::PreferencesGroup::builder()
        .title("应用信息与诊断")
        .build();
    let repo_row = adw::ActionRow::builder()
        .title("项目主页")
        .subtitle("https://github.com/zhou411X/zterm")
        .build();
    let open_repo = gtk::LinkButton::with_label("https://github.com/zhou411X/zterm", "打开");
    open_repo.set_valign(gtk::Align::Center);
    repo_row.add_suffix(&open_repo);
    info.add(&repo_row);

    let license_row = adw::ActionRow::builder()
        .title("开源许可证")
        .subtitle("GPL-3.0-only")
        .build();
    info.add(&license_row);

    let log_row = adw::ActionRow::builder()
        .title("诊断日志")
        .subtitle(crate::diagnostics::path().to_string_lossy().as_ref())
        .build();
    info.add(&log_row);

    let config_row = adw::ActionRow::builder()
        .title("配置目录")
        .subtitle(crate::model::config_dir().to_string_lossy().as_ref())
        .build();
    info.add(&config_row);
    page.append(&info);
    page
}

pub fn dialog(
    parent: &gtk::ApplicationWindow,
    settings: Appearance,
    initial_preferences: crate::preferences::Preferences,
    on_preview: impl Fn(Appearance) + 'static,
    on_save: impl Fn(Appearance, crate::preferences::Preferences) + 'static,
) {
    let parent_id = parent.as_ptr() as usize;
    if let Some(existing) = DIALOGS.with(|dialogs| {
        dialogs
            .borrow()
            .get(&parent_id)
            .and_then(glib::WeakRef::upgrade)
    }) {
        existing.present();
        return;
    }
    // Truly independent top-level Settings window: non-modal, no transient_for,
    // own minimize/maximize/close buttons and taskbar entry.
    let window = adw::Window::builder()
        .title("偏好设置")
        .modal(false)
        .default_width(880)
        .default_height(740)
        .build();
    if let Some(application) = parent.application() {
        window.set_application(Some(&application));
    }
    DIALOGS.with(|dialogs| {
        dialogs.borrow_mut().insert(parent_id, window.downgrade());
    });
    window.add_css_class("zterm");
    let window_for_parent = window.downgrade();
    let parent_destroy_id = Rc::new(RefCell::new(Some(parent.connect_destroy(move |_| {
        if let Some(w) = window_for_parent.upgrade() {
            w.close();
        }
    }))));
    let parent_weak = parent.downgrade();

    let original = settings.clone();
    let value = Rc::new(RefCell::new(settings));
    let preview_callback: Rc<dyn Fn(Appearance)> = Rc::new(on_preview);
    let save_callback: Rc<dyn Fn(Appearance, crate::preferences::Preferences)> = Rc::new(on_save);
    let saved = Rc::new(Cell::new(false));
    let loading = Rc::new(Cell::new(false));
    let blur_timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    let last_blur_dispatch = Rc::new(Cell::new(Instant::now() - Duration::from_secs(1)));

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(
        "偏好设置",
        "外观、终端与快捷键",
    )));
    toolbar.add_top_bar(&header);

    let shell = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let nav_list = gtk::ListBox::new();
    nav_list.set_selection_mode(gtk::SelectionMode::Single);
    nav_list.add_css_class("settings-nav");
    nav_list.set_size_request(158, -1);

    let right_root = gtk::Box::new(gtk::Orientation::Vertical, 10);
    right_root.set_hexpand(true);
    right_root.set_margin_top(12);
    right_root.set_margin_bottom(12);
    right_root.set_margin_start(16);
    right_root.set_margin_end(16);

    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_overlay_scrolling(false);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    right_root.append(&scroll);
    let controls = gtk::Box::new(gtk::Orientation::Vertical, 10);
    controls.set_margin_end(8);
    scroll.set_child(Some(&controls));

    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_vhomogeneous(false);
    let colors = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let effects = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for page in [&colors, &effects] {
        crate::widgets::margins(page, 6);
    }
    let (terminal_page, scrollback_spin) =
        crate::preferences::build_terminal_page(&initial_preferences);
    let (shortcuts_page, shortcut_fields) =
        crate::preferences::build_shortcuts_page(&initial_preferences);
    let about_page = build_about_page();

    let nav_items: &[(&str, &str, &str, gtk::Widget)] = &[
        (
            "colors",
            "字体与配色",
            "zterm-palette-symbolic",
            colors.clone().upcast(),
        ),
        (
            "background",
            "背景效果",
            "zterm-image-symbolic",
            effects.clone().upcast(),
        ),
        (
            "terminal",
            "终端",
            "zterm-scroll-symbolic",
            terminal_page.upcast(),
        ),
        (
            "shortcuts",
            "快捷键",
            "zterm-keyboard-symbolic",
            shortcuts_page.upcast(),
        ),
        ("about", "关于", "zterm-info-symbolic", about_page.upcast()),
    ];
    let mut nav_rows = HashMap::new();
    for (id, title, icon_name, widget) in nav_items {
        stack.add_titled(widget, Some(id), title);
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(id);
        let item = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        item.set_margin_start(6);
        item.set_margin_end(6);
        item.set_margin_top(4);
        item.set_margin_bottom(4);
        item.append(&gtk::Image::from_icon_name(icon_name));
        let lbl = gtk::Label::new(Some(title));
        lbl.set_xalign(0.0);
        item.append(&lbl);
        row.set_child(Some(&item));
        nav_list.append(&row);
        nav_rows.insert((*id).to_string(), row);
    }
    if let Some(first) = nav_rows.get("colors") {
        nav_list.select_row(Some(first));
    }
    controls.append(&stack);
    shell.append(&nav_list);
    shell.append(&right_root);
    toolbar.set_content(Some(&shell));
    window.set_content(Some(&toolbar));

    let font_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let font_button = gtk::Button::with_label(&font_button_label(&value.borrow().font));
    font_button.set_hexpand(true);
    font_button.set_tooltip_text(Some("点击选择字体与字重（默认定位到当前字体）"));
    let font_size = gtk::SpinButton::with_range(6.0, 48.0, 1.0);
    font_size.set_digits(0);
    font_size.set_numeric(true);
    font_size.set_value(font_size_pt(&value.borrow().font).clamp(6.0, 48.0));
    font_size.set_tooltip_text(Some("字号（pt）"));
    font_row.append(&font_button);
    font_row.append(&font_size);
    colors.append(&form_row("字体与字号", &font_row));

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

    // Keep preview visible on appearance/background pages; give full vertical space to terminal/shortcuts/about.
    {
        let stack = stack.clone();
        let preview_header = preview_header.clone();
        let preview_widget = preview_background.widget();
        let scroll = scroll.clone();
        nav_list.connect_row_selected(move |_, row| {
            let Some(row) = row else {
                return;
            };
            let id = row.widget_name();
            stack.set_visible_child_name(id.as_str());
            let show_preview = matches!(id.as_str(), "colors" | "background");
            preview_header.set_visible(show_preview);
            preview_widget.set_visible(show_preview);
            scroll.vadjustment().set_value(0.0);
        });
    }

    let error = gtk::Label::new(None);
    error.set_xalign(0.0);
    error.set_wrap(true);
    error.add_css_class("warning-label");
    right_root.append(&error);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_margin_start(16);
    actions.set_margin_end(16);
    actions.set_margin_top(8);
    actions.set_margin_bottom(10);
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
    let bottom_bar = gtk::Box::new(gtk::Orientation::Vertical, 0);
    bottom_bar.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    bottom_bar.append(&actions);
    toolbar.add_bottom_bar(&bottom_bar);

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
        let font_size = font_size.clone();
        let window = window.downgrade();
        font_button.connect_clicked(move |btn| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let current = value.borrow().font.clone();
            let value = value.clone();
            let refresh = refresh.clone();
            let loading = loading.clone();
            let font_button = btn.clone();
            let font_size = font_size.clone();
            open_font_picker(window.upcast_ref(), &current, move |picked| {
                loading.set(true);
                value.borrow_mut().font = picked.clone();
                font_button.set_label(&font_button_label(&picked));
                font_size.set_value(font_size_pt(&picked).clamp(6.0, 48.0));
                loading.set(false);
                refresh();
            });
        });
    }
    {
        let value = value.clone();
        let refresh = refresh.clone();
        let loading = loading.clone();
        font_size.connect_value_changed(move |spin| {
            if loading.get() {
                return;
            }
            let updated = with_font_size(&value.borrow().font, spin.value());
            value.borrow_mut().font = updated;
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
        let font_button = font_button.clone();
        let font_size = font_size.clone();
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
        let scrollback_spin = scrollback_spin.clone();
        let shortcut_fields = shortcut_fields.clone();
        defaults.connect_clicked(move |_| {
            if let Some(id) = blur_timer.borrow_mut().take() {
                id.remove();
            }
            loading.set(true);
            *value.borrow_mut() = defaults_value.clone();
            font_button.set_label(&font_button_label(&defaults_value.font));
            font_size.set_value(font_size_pt(&defaults_value.font).clamp(6.0, 48.0));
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
            scrollback_spin
                .set_value(crate::preferences::Preferences::default().scrollback_lines as f64);
            crate::preferences::reset_shortcut_fields(&shortcut_fields);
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
        let scrollback_spin = scrollback_spin.clone();
        let shortcut_fields = shortcut_fields.clone();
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
            let prefs = crate::preferences::collect_preferences(&scrollback_spin, &shortcut_fields);
            if let Err(message) = settings.validate() {
                error.set_text(&format!("保存失败：{message}"));
                return;
            }
            if let Err(message) = prefs.validate() {
                error.set_text(&format!("保存失败：{message}"));
                return;
            }
            if let Err(message) = settings.save() {
                error.set_text(&format!("保存失败：{message}"));
                return;
            }
            if let Err(message) = prefs.save() {
                error.set_text(&format!("保存失败：{message}"));
                return;
            }
            saved.set(true);
            save_callback(settings, prefs);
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
        if let (Some(parent), Some(handler)) =
            (parent_weak.upgrade(), parent_destroy_id.borrow_mut().take())
        {
            parent.disconnect(handler);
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
        crate::preferences::Preferences::default(),
        move |settings| *observed.borrow_mut() = settings,
        |_, _| {},
    );
    let window = DIALOGS.with(|dialogs| {
        dialogs.borrow()[&(parent.as_ptr() as usize)]
            .upgrade()
            .unwrap()
    });
    // Must be a truly independent, non-modal top-level window.
    assert!(
        window.transient_for().is_none(),
        "settings must be an independent window"
    );
    assert!(!window.is_modal(), "settings must be non-modal");
    // Re-opening must reuse the exact same window instance.
    dialog(
        parent,
        Appearance::default(),
        crate::preferences::Preferences::default(),
        |_| {},
        |_, _| {},
    );
    let reused = DIALOGS.with(|dialogs| {
        dialogs.borrow()[&(parent.as_ptr() as usize)]
            .upgrade()
            .unwrap()
    });
    assert_eq!(window, reused, "settings window must be reused");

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

    fn find_widgets(root: &gtk::Widget, out: &mut Vec<gtk::Widget>) {
        out.push(root.clone());
        let mut child = root.first_child();
        while let Some(w) = child {
            find_widgets(&w, out);
            child = w.next_sibling();
        }
    }
    let mut all = Vec::new();
    find_widgets(window.upcast_ref(), &mut all);
    let nav_list = all
        .iter()
        .find_map(|w| {
            w.clone()
                .downcast::<gtk::ListBox>()
                .ok()
                .filter(|l| l.has_css_class("settings-nav"))
        })
        .unwrap();
    let stack = all
        .iter()
        .find_map(|w| w.clone().downcast::<gtk::Stack>().ok())
        .unwrap();
    let scroll = stack
        .ancestor(gtk::ScrolledWindow::static_type())
        .unwrap()
        .downcast::<gtk::ScrolledWindow>()
        .unwrap();
    let controls = stack.parent().unwrap();

    // Verify all 5 settings navigation pages exist and switch cleanly.
    let mut nav_rows = Vec::new();
    let mut row = nav_list.first_child();
    while let Some(w) = row {
        if let Ok(r) = w.clone().downcast::<gtk::ListBoxRow>() {
            nav_rows.push(r);
        }
        row = w.next_sibling();
    }
    assert_eq!(nav_rows.len(), 5);
    for (idx, expected_id) in ["colors", "background", "terminal", "shortcuts", "about"]
        .iter()
        .enumerate()
    {
        nav_list.select_row(Some(&nav_rows[idx]));
        settle();
        assert_eq!(stack.visible_child_name().as_deref(), Some(*expected_id));
    }
    nav_list.select_row(Some(&nav_rows[1]));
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
    let effects = stack.child_by_name("background").unwrap();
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
    nav_list.select_row(Some(&nav_rows[0]));
    settle();
    assert!(
        preview.is_visible() && picture.is_visible(),
        "both appearance pages share the live image preview"
    );
    nav_list.select_row(Some(&nav_rows[1]));
    settle();
    for height in [740, 520] {
        window.set_default_size(880, height);
        scroll.vadjustment().set_value(0.0);
        settle();
        assert!(
            scroll.height() >= height - 220,
            "appearance controls have no usable viewport: {}",
            scroll.height()
        );
        let first = effects
            .first_child()
            .unwrap()
            .compute_bounds(&scroll)
            .unwrap();
        assert!(first.y() >= 0.0 && first.y() + first.height() <= scroll.height() as f32);
        if let Some(path) = std::env::var_os("ZTERM_APPEARANCE_SCREENSHOT") {
            let mut path = std::path::PathBuf::from(path);
            if height == 520 {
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

    // Regression: opening the font picker must pre-select the current font instead of index 0.
    let font_map = parent.pango_context().font_map().unwrap();
    let mut families = font_map.list_families();
    families.sort_by(|a, b| {
        a.name()
            .to_lowercase()
            .cmp(&b.name().to_lowercase())
            .then_with(|| a.name().cmp(&b.name()))
    });
    if let Some((expected_idx, fam)) = families
        .iter()
        .enumerate()
        .rev()
        .find(|(idx, f)| *idx > 0 && f.is_monospace())
    {
        let target_font = format!("{} Bold 15", fam.name());
        let picked = Rc::new(RefCell::new(None::<String>));
        let picked_out = picked.clone();
        let picker = open_font_picker(parent.upcast_ref(), &target_font, move |value| {
            *picked_out.borrow_mut() = Some(value);
        });
        settle();
        let mut all = Vec::new();
        find_widgets(picker.upcast_ref(), &mut all);
        let family_list = all
            .iter()
            .find_map(|w| w.clone().downcast::<gtk::ListBox>().ok())
            .unwrap();
        let selected_row = family_list
            .selected_row()
            .expect("current font must be selected");
        assert_eq!(
            selected_row.widget_name().as_str(),
            expected_idx.to_string(),
            "font picker must select the current font instead of resetting to index 0"
        );
        let choose_btn = all
            .iter()
            .find_map(|w| {
                w.clone()
                    .downcast::<gtk::Button>()
                    .ok()
                    .filter(|b| b.label().as_deref() == Some("选择"))
            })
            .unwrap();
        choose_btn.emit_clicked();
        settle();
        let result = picked.borrow().clone().expect("font selection returned");
        assert!(
            result.contains(fam.name().as_str()) && result.ends_with(" 15"),
            "unexpected picked font: {result}"
        );
    }
}
