//! Settings-only project links and embedded, maintainer-supplied donation QR codes.
use egui::{vec2, Align, ColorImage, Layout, RichText, TextureHandle, TextureOptions, Ui};

use crate::theme::{self, body, bold, space, INK, MUTED};

pub const REPOSITORY: &str = "https://github.com/Gordon-li-PCC/XStreamPad";
pub const MAINTAINER: &str = "Gordon-li-PCC";

#[derive(Default)]
pub struct SupportPanel {
    textures: Option<[TextureHandle; 2]>,
    enlarged: Option<usize>,
}

/// Preserve the menu's existing width and center. Use only its free right margin;
/// on smaller windows place the support card below, in the same scrolling body.
pub fn settings_columns<R, S>(
    ui: &mut Ui,
    menu: impl FnOnce(&mut Ui) -> R,
    support: impl FnOnce(&mut Ui) -> S,
) -> (R, S) {
    const MENU: f32 = 600.0;
    const GAP: f32 = 28.0;
    let width = ui.available_width();
    let left = (width - MENU).max(0.0) / 2.0;
    let right = width - left - MENU - GAP;
    if right >= 220.0 {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(left);
            let menu = ui.allocate_ui_with_layout(vec2(MENU, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(MENU);
                menu(ui)
            }).inner;
            ui.add_space(GAP);
            let support = ui.allocate_ui_with_layout(vec2(right.min(280.0), 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(right.min(280.0));
                support(ui)
            }).inner;
            (menu, support)
        }).inner
    } else {
        let menu = theme::narrow(ui, MENU, menu);
        ui.add_space(space::XL);
        let support = theme::narrow(ui, 280.0, support);
        (menu, support)
    }
}

impl SupportPanel {
    pub fn show(&mut self, ui: &mut Ui, enabled: bool) {
        let textures = self.textures.get_or_insert_with(|| {
            [
                ("support-wechat", include_bytes!("../assets/support/wechat-qr.rgba").as_slice()),
                ("support-alipay", include_bytes!("../assets/support/alipay-qr.rgba").as_slice()),
            ].map(|(name, rgba)| ui.ctx().load_texture(name,
                ColorImage::from_rgba_unmultiplied([512, 512], rgba), TextureOptions::NEAREST))
        });
        let images = [textures[0].clone(), textures[1].clone()];
        ui.add_space(6.0);
        theme::group(ui, |ui| {
            egui::Frame::new().inner_margin(12).show(ui, |ui| {
                ui.label(RichText::new(crate::i18n::t("自愿赞助")).font(bold(16.0)).color(INK));
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(crate::i18n::t(
                    "🙇‍感谢使用这款软件，如果软件实实在在的给你提供了帮助，自愿投喂🥰十分的感谢"
                )).font(egui::FontId::new(12.5, egui::FontFamily::Name("support".into()))).color(MUTED)).wrap());
                ui.add_space(8.0);
                for (index, label) in [crate::i18n::t("微信支付"), crate::i18n::t("支付宝")].into_iter().enumerate() {
                    ui.vertical_centered(|ui| {
                        let side = ui.available_width().min(152.0);
                        let response = ui.add_enabled(enabled, egui::Image::new((images[index].id(), vec2(side, side)))
                            .sense(egui::Sense::click()))
                            .on_hover_text(crate::i18n::t("点击放大二维码"));
                        if response.clicked() { self.enlarged = Some(index); }
                        ui.label(RichText::new(format!("{label} · {}", crate::i18n::t("点击放大")))
                            .font(body(12.0)).color(MUTED));
                    });
                    if index == 0 { ui.add_space(8.0); }
                }
            });
        });
        theme::group(ui, |ui| {
            egui::Frame::new().inner_margin(12).show(ui, |ui| {
                ui.label(RichText::new(crate::i18n::t("项目仓库")).font(bold(14.0)).color(INK));
                ui.add_enabled_ui(enabled, |ui| {
                    ui.hyperlink_to(RichText::new("Gordon-li-PCC / XStreamPad").font(body(12.0)), REPOSITORY);
                });
                ui.label(RichText::new(format!("{} {MAINTAINER}", crate::i18n::t("维护者：")))
                    .font(body(11.5)).color(MUTED));
            });
        });
        if !enabled { self.enlarged = None; }
        if let Some(index) = self.enlarged {
            let mut open = true;
            let bounds = ui.ctx().content_rect();
            let side = (bounds.height() - 160.0).min(bounds.width() - 64.0).clamp(120.0, 512.0);
            egui::Window::new(if index == 0 { crate::i18n::t("微信赞助") } else { crate::i18n::t("支付宝赞助") })
                .id(egui::Id::unique("support-qr-preview"))
                .open(&mut open).collapsible(false).resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    ui.image((images[index].id(), vec2(side, side)));
                    ui.label(crate::i18n::t("自愿赞助，感谢支持！"));
                });
            if !open { self.enlarged = None; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_uses_free_right_margin_or_stacks_below_menu() {
        for width in [360.0, 800.0, 1100.0, 1280.0, 1600.0] {
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 1400.0))),
                ..Default::default()
            };
            let _ = crate::test_frame(&ctx, input, |ui| {
                let available = ui.available_rect_before_wrap();
                let (menu, support) = settings_columns(ui,
                    |ui| ui.allocate_exact_size(vec2(ui.available_width(), 520.0), egui::Sense::hover()).0,
                    |ui| ui.allocate_exact_size(vec2(ui.available_width(), 560.0), egui::Sense::hover()).0);
                assert!(support.left() >= available.left());
                assert!(support.right() <= available.right() + 0.1);
                assert!(!menu.intersects(support), "Overlapping settings at width {width}");
                if support.left() > menu.right() {
                    assert!((menu.center().x - available.center().x).abs() < 0.1);
                } else {
                    assert!(support.top() > menu.bottom());
                }
            });
        }
    }
}
