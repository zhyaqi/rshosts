use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontFamily, FontId, Response, RichText, Sense, Stroke,
    TextStyle, Ui, Vec2,
};
use switchhosts_core::ThemeMode;

pub use egui_phosphor::regular as icons;
use egui_phosphor::Variant;

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub ink: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub background: Color32,
    pub background_top: Color32,
    pub titlebar: Color32,
    pub layer: Color32,
    pub layer_strong: Color32,
    pub editor: Color32,
    pub control: Color32,
    pub control_hover: Color32,
    pub control_pressed: Color32,
    pub hover: Color32,
    pub selection: Color32,
    pub stroke: Color32,
    pub stroke_strong: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub on_danger: Color32,
}

impl Palette {
    pub fn current(ctx: &egui::Context) -> Self {
        if ctx.style().visuals.dark_mode {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            ink: Color32::from_rgb(27, 28, 34),
            muted: Color32::from_rgb(91, 95, 109),
            faint: Color32::from_rgb(142, 146, 160),
            background: Color32::from_rgb(243, 243, 243),
            background_top: Color32::from_rgb(235, 242, 248),
            titlebar: Color32::from_rgb(248, 249, 251),
            layer: Color32::from_rgb(251, 251, 252),
            layer_strong: Color32::WHITE,
            editor: Color32::from_rgb(253, 253, 254),
            control: Color32::WHITE,
            control_hover: Color32::from_rgb(247, 249, 251),
            control_pressed: Color32::from_rgb(237, 243, 248),
            hover: Color32::from_rgba_unmultiplied(0, 0, 0, 10),
            selection: Color32::from_rgb(229, 241, 250),
            stroke: Color32::from_rgb(226, 227, 231),
            stroke_strong: Color32::from_rgb(204, 207, 214),
            accent: Color32::from_rgb(0, 103, 192),
            on_accent: Color32::WHITE,
            success: Color32::from_rgb(31, 157, 85),
            warning: Color32::from_rgb(194, 122, 0),
            danger: Color32::from_rgb(196, 43, 28),
            on_danger: Color32::WHITE,
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            ink: Color32::from_rgb(241, 242, 246),
            muted: Color32::from_rgb(169, 173, 187),
            faint: Color32::from_rgb(111, 115, 132),
            background: Color32::from_rgb(32, 32, 32),
            background_top: Color32::from_rgb(27, 31, 37),
            titlebar: Color32::from_rgb(37, 38, 42),
            layer: Color32::from_rgb(39, 39, 43),
            layer_strong: Color32::from_rgb(47, 48, 53),
            editor: Color32::from_rgb(35, 35, 38),
            control: Color32::from_rgb(45, 45, 50),
            control_hover: Color32::from_rgb(54, 55, 61),
            control_pressed: Color32::from_rgb(44, 68, 83),
            hover: Color32::from_rgba_unmultiplied(255, 255, 255, 12),
            selection: Color32::from_rgb(38, 66, 83),
            stroke: Color32::from_rgb(56, 56, 62),
            stroke_strong: Color32::from_rgb(72, 72, 80),
            accent: Color32::from_rgb(76, 194, 255),
            on_accent: Color32::from_rgb(0, 33, 59),
            success: Color32::from_rgb(79, 209, 139),
            warning: Color32::from_rgb(244, 180, 70),
            danger: Color32::from_rgb(255, 106, 92),
            on_danger: Color32::from_rgb(42, 4, 0),
        }
    }

    pub fn card(self) -> egui::Frame {
        egui::Frame::new()
            .fill(self.layer)
            .stroke(Stroke::new(1.0_f32, self.stroke))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(egui::Margin::same(12))
    }
}

pub fn install(ctx: &egui::Context, mode: ThemeMode) {
    install_fonts(ctx);
    match mode {
        ThemeMode::Light => ctx.set_visuals(light_visuals()),
        ThemeMode::Dark => ctx.set_visuals(dark_visuals()),
        ThemeMode::System => {
            if ctx.input(|input| input.raw.system_theme) == Some(egui::Theme::Dark) {
                ctx.set_visuals(dark_visuals());
            } else {
                ctx.set_visuals(light_visuals());
            }
        }
    }

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(7.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.floating = true;
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(22.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(13.5, FontFamily::Monospace),
    );
    for widget in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
    ] {
        widget.corner_radius = CornerRadius::same(6);
        widget.fg_stroke.width = 1.0_f32;
    }
    style.visuals.window_corner_radius = CornerRadius::same(9);
    style.visuals.menu_corner_radius = CornerRadius::same(8);
    style.visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(if style.visuals.dark_mode { 80 } else { 34 }),
    };
    style.visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if style.visuals.dark_mode { 72 } else { 28 }),
    };
    ctx.set_style(style);
}

pub fn paint_background(ctx: &egui::Context) {
    let palette = Palette::current(ctx);
    let rect = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(rect, 0.0, palette.background);

    let gradient_height = 130.0_f32.min(rect.height() * 0.28);
    let strips = 28;
    for index in 0..strips {
        let t0 = index as f32 / strips as f32;
        let t1 = (index + 1) as f32 / strips as f32;
        let color = mix(palette.background_top, palette.background, ease_out(t0));
        let strip = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.top() + gradient_height * t0),
            egui::pos2(rect.right(), rect.top() + gradient_height * t1 + 1.0),
        );
        painter.rect_filled(strip, 0.0, color);
    }
}

pub fn separator(ui: &mut Ui, palette: Palette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0_f32, palette.stroke),
    );
}

pub fn card_frame(palette: Palette) -> egui::Frame {
    palette.card()
}

pub fn toggle(ui: &mut Ui, palette: Palette, on: bool) -> Response {
    let desired = Vec2::new(34.0, 20.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    let t = ui.ctx().animate_bool_with_time(response.id, on, 0.14);
    let track = mix(
        if palette.dark {
            Color32::from_rgb(65, 66, 73)
        } else {
            Color32::from_rgb(205, 208, 215)
        },
        palette.accent,
        t,
    );
    let track = if response.hovered() {
        mix(track, palette.ink, 0.05)
    } else {
        track
    };
    let radius = rect.height() / 2.0;
    ui.painter().rect_filled(rect, radius, track);
    let knob_radius = radius - 2.5;
    let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
    ui.painter().circle_filled(
        egui::pos2(knob_x, rect.center().y),
        knob_radius,
        Color32::WHITE,
    );
    response.on_hover_text(if on { "停用" } else { "启用" })
}

pub fn icon_label(icon: &str, size: f32, color: Color32) -> RichText {
    RichText::new(icon)
        .font(FontId::new(size, FontFamily::Proportional))
        .color(color)
}

pub fn icon_button(ui: &mut Ui, palette: Palette, icon: &str, tooltip: &str) -> Response {
    let response = ui.add(
        egui::Button::new(icon_label(icon, 15.0, palette.muted))
            .frame(false)
            .min_size(Vec2::new(30.0, 28.0)),
    );
    response.on_hover_text(tooltip)
}

pub fn badge(ui: &mut Ui, palette: Palette, text: impl Into<String>, color: Color32) {
    let fill = color.gamma_multiply(if palette.dark { 0.16 } else { 0.10 });
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(color));
        });
}

pub fn primary_button(ui: &mut Ui, palette: Palette, icon: &str, label: &str) -> Response {
    ui.add(
        egui::Button::new(
            RichText::new(format!("{icon}  {label}"))
                .strong()
                .color(palette.on_accent),
        )
        .fill(palette.accent)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(6))
        .min_size(Vec2::new(88.0, 31.0)),
    )
}

pub fn secondary_button(ui: &mut Ui, palette: Palette, icon: &str, label: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(format!("{icon}  {label}")).color(palette.ink))
            .fill(palette.control)
            .stroke(Stroke::new(1.0_f32, palette.stroke_strong))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(72.0, 31.0)),
    )
}

pub fn window_button(
    ui: &mut Ui,
    palette: Palette,
    icon: &str,
    tooltip: &str,
    close: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(46.0, 32.0), Sense::click());
    if response.hovered() {
        let fill = if close {
            Color32::from_rgb(196, 43, 28)
        } else {
            palette.hover
        };
        ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
    }
    let color = if close && response.hovered() {
        Color32::WHITE
    } else {
        palette.muted
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        FontId::new(14.0, FontFamily::Proportional),
        color,
    );
    response.on_hover_text(tooltip)
}

pub fn field_label(ui: &mut Ui, palette: Palette, label: &str) {
    ui.label(RichText::new(label).size(11.5).color(palette.muted));
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(2)
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\SegUIVar.ttf")
        .or_else(|_| std::fs::read(r"C:\Windows\Fonts\segoeui.ttf"))
    {
        fonts.font_data.insert(
            "switchhosts-ui".into(),
            Arc::new(FontData::from_owned(bytes)),
        );
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\Deng.ttf")
        .or_else(|_| std::fs::read(r"C:\Windows\Fonts\msyh.ttc"))
        .or_else(|_| std::fs::read("/System/Library/Fonts/PingFang.ttc"))
        .or_else(|_| std::fs::read("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"))
    {
        fonts.font_data.insert(
            "switchhosts-cjk".into(),
            Arc::new(FontData::from_owned(bytes)),
        );
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts.font_data.insert(
            "switchhosts-mono".into(),
            Arc::new(FontData::from_owned(bytes)),
        );
    }

    egui_phosphor::add_to_fonts(&mut fonts, Variant::Regular);
    if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
        if fonts.font_data.contains_key("switchhosts-ui") {
            family.insert(0, "switchhosts-ui".into());
        }
        if fonts.font_data.contains_key("switchhosts-cjk") {
            family.insert(0, "switchhosts-cjk".into());
        }
    }
    if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
        if fonts.font_data.contains_key("switchhosts-cjk") {
            family.insert(0, "switchhosts-cjk".into());
        }
        if fonts.font_data.contains_key("switchhosts-mono") {
            family.insert(0, "switchhosts-mono".into());
        }
    }
    ctx.set_fonts(fonts);
}

fn light_visuals() -> egui::Visuals {
    let p = Palette::light();
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = p.background;
    visuals.window_fill = p.layer_strong;
    visuals.faint_bg_color = p.layer;
    visuals.extreme_bg_color = p.editor;
    visuals.override_text_color = Some(p.ink);
    visuals.widgets.noninteractive.bg_fill = p.layer;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.stroke);
    visuals.widgets.inactive.bg_fill = p.control;
    visuals.widgets.inactive.weak_bg_fill = p.control_hover;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.stroke_strong);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.ink);
    visuals.widgets.hovered.bg_fill = p.control_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.stroke_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.ink);
    visuals.widgets.active.bg_fill = p.control_pressed;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.ink);
    visuals.selection.bg_fill = p.selection;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.hyperlink_color = p.accent;
    visuals
}

fn dark_visuals() -> egui::Visuals {
    let p = Palette::dark();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = p.background;
    visuals.window_fill = p.layer_strong;
    visuals.faint_bg_color = p.layer;
    visuals.extreme_bg_color = p.editor;
    visuals.override_text_color = Some(p.ink);
    visuals.widgets.noninteractive.bg_fill = p.layer;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.stroke);
    visuals.widgets.inactive.bg_fill = p.control;
    visuals.widgets.inactive.weak_bg_fill = p.control_hover;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.stroke_strong);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.ink);
    visuals.widgets.hovered.bg_fill = p.control_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.stroke_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.ink);
    visuals.widgets.active.bg_fill = p.control_pressed;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.ink);
    visuals.selection.bg_fill = p.selection;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.hyperlink_color = p.accent;
    visuals
}
