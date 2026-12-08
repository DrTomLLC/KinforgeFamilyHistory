use eframe::egui;

pub(crate) fn apply_desktop_style(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    style.visuals = egui::Visuals::dark();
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
        .fill(egui::Color32::from_rgb(30, 42, 56))
        .stroke(egui::Stroke::new(
            1_f32,
            egui::Color32::from_rgb(58, 77, 95),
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
