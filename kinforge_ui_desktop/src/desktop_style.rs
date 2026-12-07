use eframe::egui;

pub(crate) fn apply_desktop_style(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    style.visuals = egui::Visuals::dark();
    let v = &mut style.visuals;
    v.panel_fill = egui::Color32::from_rgb(23, 29, 37);
    v.window_fill = egui::Color32::from_rgb(30, 38, 48);
    v.extreme_bg_color = egui::Color32::from_rgb(15, 20, 27);
    v.faint_bg_color = egui::Color32::from_rgb(35, 44, 55);
    v.widgets.inactive.bg_fill = egui::Color32::from_rgb(39, 49, 61);
    v.widgets.hovered.bg_fill = egui::Color32::from_rgb(52, 65, 81);
    v.widgets.active.bg_fill = egui::Color32::from_rgb(53, 94, 108);
    v.selection.bg_fill = egui::Color32::from_rgb(34, 94, 112);
    v.selection.stroke.color = egui::Color32::WHITE;
    v.hyperlink_color = egui::Color32::from_rgb(113, 198, 220);
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(11.0, 6.0);
    v.widgets.inactive.corner_radius = egui::CornerRadius::same(5);
    v.widgets.hovered.corner_radius = egui::CornerRadius::same(5);
    v.widgets.active.corner_radius = egui::CornerRadius::same(5);
    style.spacing.interact_size.y = 24.0;
    for (kind, size) in [
        (egui::TextStyle::Heading, 24.0),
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
