use eframe::egui;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Appearance {
    #[default]
    Dark,
    Light,
}
#[allow(dead_code)] // Standalone renderer examples do not persist user preferences.
impl Appearance {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "Dark" => Some(Self::Dark),
            "Light" => Some(Self::Light),
            _ => None,
        }
    }
    pub(crate) fn load(path: &std::path::Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Unknown desktop appearance",
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub(crate) fn save(self, path: &std::path::Path) -> std::io::Result<()> {
        save_preference(path, self.name())
    }
}

#[allow(dead_code)]
fn save_preference(path: &std::path::Path, value: &str) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Appearance path has no parent",
        )
    })?;
    std::fs::create_dir_all(parent)?;
    let tmp = path.with_extension(format!("{}.pending", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = (|| {
        writeln!(file, "{value}")?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum InterfaceScale {
    Compact,
    #[default]
    Standard,
    Large,
}
#[allow(dead_code)]
impl InterfaceScale {
    pub(crate) fn percent(self) -> u32 {
        match self {
            Self::Compact => 90,
            Self::Standard => 100,
            Self::Large => 115,
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Standard => "Standard",
            Self::Large => "Large",
        }
    }
    pub(crate) fn load(path: &std::path::Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => match text.trim() {
                "90" => Ok(Self::Compact),
                "100" => Ok(Self::Standard),
                "115" => Ok(Self::Large),
                _ => Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Invalid interface scale",
                )),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub(crate) fn save(self, path: &std::path::Path) -> std::io::Result<()> {
        save_preference(path, &self.percent().to_string())
    }
    pub(crate) fn apply(self, ctx: &egui::Context) {
        ctx.set_zoom_factor(self.percent() as f32 / 100.);
    }
}

#[allow(dead_code)] // Standalone renderer examples use specialized canvas palettes.
pub(crate) fn tone(ui: &egui::Ui, dark: [u8; 3], light: [u8; 3]) -> egui::Color32 {
    let [r, g, b] = if ui.visuals().dark_mode { dark } else { light };
    egui::Color32::from_rgb(r, g, b)
}

/// A visible keyboard-focus indicator for both workspace palettes.
#[allow(dead_code)] // Standalone scene examples have no workspace rail.
pub(crate) fn focus_color(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(154, 229, 243)
    } else {
        egui::Color32::from_rgb(20, 95, 120)
    }
}

pub(crate) fn apply_desktop_style(ctx: &egui::Context) {
    apply_appearance(ctx, Appearance::Dark);
}

pub(crate) fn apply_appearance(ctx: &egui::Context, appearance: Appearance) {
    ctx.set_theme(match appearance {
        Appearance::Dark => egui::ThemePreference::Dark,
        Appearance::Light => egui::ThemePreference::Light,
    });
    let mut style = (*ctx.global_style()).clone();
    style.visuals = match appearance {
        Appearance::Dark => egui::Visuals::dark(),
        Appearance::Light => egui::Visuals::light(),
    };
    let v = &mut style.visuals;
    v.panel_fill = egui::Color32::from_rgb(21, 28, 39);
    v.window_fill = egui::Color32::from_rgb(29, 40, 53);
    v.window_corner_radius = egui::CornerRadius::same(10);
    v.window_stroke = egui::Stroke::new(1_f32, egui::Color32::from_rgb(65, 84, 104));

    v.extreme_bg_color = egui::Color32::from_rgb(15, 20, 27);
    v.faint_bg_color = egui::Color32::from_rgb(35, 44, 55);
    v.widgets.inactive.bg_fill = egui::Color32::from_rgb(39, 49, 61);
    v.widgets.hovered.bg_fill = egui::Color32::from_rgb(52, 65, 81);
    v.widgets.active.bg_fill = egui::Color32::from_rgb(53, 94, 108);
    v.selection.bg_fill = egui::Color32::from_rgb(34, 94, 112);
    v.selection.stroke.color = egui::Color32::WHITE;
    v.hyperlink_color = egui::Color32::from_rgb(126, 210, 232);
    v.widgets.noninteractive.fg_stroke.color = egui::Color32::from_rgb(181, 199, 215);
    v.widgets.inactive.fg_stroke.color = egui::Color32::from_rgb(221, 231, 240);
    v.widgets.hovered.fg_stroke.color = egui::Color32::WHITE;
    v.widgets.active.fg_stroke.color = egui::Color32::WHITE;
    v.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(39, 49, 61);
    v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(52, 65, 81);
    v.widgets.active.weak_bg_fill = egui::Color32::from_rgb(43, 104, 124);
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1_f32, egui::Color32::from_rgb(57, 73, 89));
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1_f32, egui::Color32::from_rgb(104, 178, 203));
    if appearance == Appearance::Light {
        v.panel_fill = egui::Color32::from_rgb(244, 247, 250);
        v.window_fill = egui::Color32::from_rgb(255, 255, 255);
        v.window_stroke.color = egui::Color32::from_rgb(177, 193, 205);
        v.extreme_bg_color = egui::Color32::from_rgb(255, 255, 255);
        v.faint_bg_color = egui::Color32::from_rgb(231, 237, 243);
        v.widgets.inactive.bg_fill = egui::Color32::from_rgb(227, 234, 241);
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(205, 225, 234);
        v.widgets.active.bg_fill = egui::Color32::from_rgb(187, 219, 230);
        v.widgets.inactive.weak_bg_fill = v.widgets.inactive.bg_fill;
        v.widgets.hovered.weak_bg_fill = v.widgets.hovered.bg_fill;
        v.widgets.active.weak_bg_fill = v.widgets.active.bg_fill;
        v.widgets.noninteractive.fg_stroke.color = egui::Color32::from_rgb(47, 64, 80);
        v.widgets.inactive.fg_stroke.color = egui::Color32::from_rgb(29, 48, 64);
        v.widgets.hovered.fg_stroke.color = egui::Color32::from_rgb(19, 52, 69);
        v.widgets.active.fg_stroke.color = egui::Color32::from_rgb(15, 49, 66);
        v.widgets.inactive.bg_stroke.color = egui::Color32::from_rgb(175, 191, 205);
        v.widgets.hovered.bg_stroke.color = egui::Color32::from_rgb(40, 112, 137);
        v.selection.bg_fill = egui::Color32::from_rgb(193, 225, 235);
        v.selection.stroke.color = egui::Color32::from_rgb(15, 49, 66);
        v.hyperlink_color = egui::Color32::from_rgb(20, 96, 126);
    }
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(12);
    style.spacing.menu_margin = egui::Margin::same(8);
    style.spacing.button_padding = egui::vec2(11.0, 6.0);
    v.widgets.inactive.corner_radius = egui::CornerRadius::same(7);
    v.widgets.hovered.corner_radius = egui::CornerRadius::same(7);
    v.widgets.active.corner_radius = egui::CornerRadius::same(7);
    style.spacing.interact_size.y = 24.0;
    for (kind, size) in [
        (egui::TextStyle::Heading, 26.0),
        (egui::TextStyle::Body, 14.0),
        (egui::TextStyle::Button, 14.0),
        (egui::TextStyle::Small, 12.0),
    ] {
        style
            .text_styles
            .insert(kind, egui::FontId::proportional(size));
    }
    ctx.set_global_style(style);
}

#[allow(dead_code)] // Shared style module is also compiled by standalone renderer examples.
pub(crate) fn navigation_symbol(
    p: &egui::Painter,
    at: egui::Pos2,
    key: usize,
    color: egui::Color32,
) {
    let s = egui::Stroke::new(1.45_f32, color);
    let pt = |x: f32, y: f32| at + egui::vec2(x, y);
    let line = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], s);
    };
    let rect =
        |x: f32, y: f32, w: f32, h: f32| egui::Rect::from_min_size(pt(x, y), egui::vec2(w, h));
    let outline = |x, y, w, h| {
        p.rect_stroke(rect(x, y, w, h), 2., s, egui::StrokeKind::Inside);
    };
    match key {
        0 => {
            p.circle_stroke(pt(0., -4.), 3.2, s);
            p.add(egui::Shape::line(
                vec![pt(-7., 7.), pt(-6., 2.), pt(0., 0.), pt(6., 2.), pt(7., 7.)],
                s,
            ));
        }
        1 => {
            outline(-3., -8., 6., 5.);
            line((0., -3.), (0., 0.));
            line((-6., 0.), (6., 0.));
            for x in [-6., 6.] {
                line((x, 0.), (x, 3.));
                outline(x - 3., 3., 6., 5.);
            }
        }
        2 => {
            p.circle_stroke(at, 8., s);
            p.line_segment([pt(-8., 0.), pt(8., 0.)], s);
            p.add(egui::Shape::line(
                vec![
                    pt(0., -8.),
                    pt(-4., -4.),
                    pt(-5., 0.),
                    pt(-4., 4.),
                    pt(0., 8.),
                ],
                s,
            ));
            p.add(egui::Shape::line(
                vec![pt(0., -8.), pt(4., -4.), pt(5., 0.), pt(4., 4.), pt(0., 8.)],
                s,
            ));
        }
        3 => {
            p.circle_stroke(pt(0., -3.), 5., s);
            p.circle_filled(pt(0., -3.), 1.6, color);
            line((-4., 0.), (0., 8.));
            line((4., 0.), (0., 8.));
        }
        4 => {
            for (x, y) in [(-7., -7.), (1., -7.), (-7., 1.), (1., 1.)] {
                outline(x, y, 6., 6.);
            }
        }
        5 => {
            p.circle_stroke(pt(-2., -2.), 5., s);
            line((2., 2.), (8., 8.));
            line((-4., -2.), (-2., 0.));
            line((-2., 0.), (1., -4.));
        }
        6 => {
            outline(-7., -7., 14., 14.);
            line((0., -6.), (0., 6.));
            for y in [-3., 1.] {
                line((-5., y), (-2., y));
                line((2., y), (5., y));
            }
        }
        7 => {
            outline(-6., -8., 12., 16.);
            for y in [-3., 1., 5.] {
                line((-3., y), (3., y));
            }
        }
        8 => {
            outline(-7., -7., 14., 14.);
            for y in [-3., 2.] {
                line((-5., y), (-3., y + 2.));
                line((-3., y + 2.), (0., y - 1.));
                line((2., y), (5., y));
            }
        }
        9 => {
            for (x, h) in [(-7., 5.), (-2., 10.), (3., 15.)] {
                p.rect_filled(rect(x, 7. - h, 4., h), 1., color);
            }
        }
        10 => {
            line((-7., -3.), (7., -3.));
            line((3., -7.), (7., -3.));
            line((3., 1.), (7., -3.));
            line((7., 4.), (-7., 4.));
            line((-3., 0.), (-7., 4.));
            line((-3., 8.), (-7., 4.));
        }
        _ => {
            p.circle_stroke(at, 5., s);
            p.circle_stroke(at, 2., s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.;
                let v = egui::vec2(a.cos(), a.sin());
                p.line_segment([at + v * 5., at + v * 8.], s);
            }
        }
    }
}

#[allow(dead_code)] // Standalone renderer examples do not use dashboard metrics.
pub(crate) fn metric_tile(ui: &mut egui::Ui, value: usize, label: &str, accent: egui::Color32) {
    egui::Frame::new()
        .fill(tone(ui, [30, 42, 56], [231, 239, 245]))
        .stroke(egui::Stroke::new(
            1_f32,
            tone(ui, [58, 77, 95], [174, 193, 207]),
        ))
        .corner_radius(8.)
        .inner_margin(10.)
        .show(ui, |ui| {
            ui.set_min_width(112.);
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(value.to_string())
                        .size(28.)
                        .strong()
                        .color(accent),
                );
                ui.label(egui::RichText::new(label).size(12.));
            });
        });
}

#[cfg(test)]
mod appearance_tests {
    use super::*;
    #[test]
    fn appearance_round_trip_and_invalid_preference() {
        let dir =
            std::env::temp_dir().join(format!("kinforge-appearance-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("desktop-appearance");
        assert_eq!(Appearance::load(&path).unwrap(), Appearance::Dark);
        Appearance::Light.save(&path).unwrap();
        assert_eq!(Appearance::load(&path).unwrap(), Appearance::Light);
        Appearance::Dark.save(&path).unwrap();
        assert_eq!(Appearance::load(&path).unwrap(), Appearance::Dark);
        std::fs::write(&path, "invalid").unwrap();
        assert!(Appearance::load(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn interface_scale_roundtrip_and_invalid_value() {
        let dir = std::env::temp_dir().join(format!("kinforge-scale-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("desktop-scale");
        assert_eq!(
            InterfaceScale::load(&path).unwrap(),
            InterfaceScale::Standard
        );
        for scale in [
            InterfaceScale::Large,
            InterfaceScale::Compact,
            InterfaceScale::Standard,
        ] {
            scale.save(&path).unwrap();
            assert_eq!(InterfaceScale::load(&path).unwrap(), scale);
        }
        std::fs::write(&path, "1000").unwrap();
        assert!(InterfaceScale::load(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn keyboard_focus_and_normal_text_meet_contrast_targets() {
        fn luminance(c: egui::Color32) -> f64 {
            let convert = |v: u8| {
                let s = f64::from(v) / 255.;
                if s <= 0.04045 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * convert(c.r()) + 0.7152 * convert(c.g()) + 0.0722 * convert(c.b())
        }
        fn contrast(a: egui::Color32, b: egui::Color32) -> f64 {
            let a = luminance(a);
            let b = luminance(b);
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        }
        let ctx = egui::Context::default();
        for appearance in [Appearance::Dark, Appearance::Light] {
            apply_appearance(&ctx, appearance);
            let style = ctx.global_style();
            let v = &style.visuals;
            assert!(contrast(v.panel_fill, v.widgets.noninteractive.fg_stroke.color) >= 4.5);
            for widget in [&v.widgets.inactive, &v.widgets.hovered, &v.widgets.active] {
                assert!(contrast(widget.bg_fill, widget.fg_stroke.color) >= 4.5);
            }
            let focus = focus_color(v.dark_mode);
            let rail_selected = if v.dark_mode {
                egui::Color32::from_rgb(32, 81, 96)
            } else {
                egui::Color32::from_rgb(193, 225, 235)
            };
            assert!(contrast(v.panel_fill, focus) >= 3.);
            assert!(contrast(rail_selected, focus) >= 3.);
        }
    }

    #[test]
    fn light_and_dark_have_distinct_high_contrast_surfaces() {
        let ctx = egui::Context::default();
        for appearance in [Appearance::Dark, Appearance::Light] {
            apply_appearance(&ctx, appearance);
            let v = &ctx.global_style().visuals;
            assert_eq!(v.dark_mode, appearance == Appearance::Dark);
            let a = v.panel_fill.r() as i32;
            let b = v.widgets.noninteractive.fg_stroke.color.r() as i32;
            assert!((a - b).abs() > 140);
        }
    }
}
