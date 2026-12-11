//! Home account / console card adapted from XStreamPad 1.1.0.

use egui::{vec2, CornerRadius, Margin, RichText, Stroke, Ui};

use crate::i18n::text;
use crate::profile::Profile;
use crate::theme::*;
use crate::xhome::ConsoleInfo;

pub(crate) struct Account {
    pub state: &'static str,
    pub value: String,
    pub ready: bool,
}

impl Account {
    pub fn xbox(signed_in: bool, gamertag: Option<&Result<String, ()>>) -> Self {
        Self {
            state: if signed_in {
                "Signed in"
            } else {
                "Not signed in"
            },
            value: if !signed_in {
                text("Not signed in")
            } else {
                match gamertag {
                    Some(Ok(name)) => name.clone(),
                    Some(Err(())) => text("Unavailable"),
                    None => text("Loading…"),
                }
            },
            ready: signed_in,
        }
    }

    pub fn plugin(platform: &str, account: Option<&str>, requires_account: bool) -> Self {
        let account = account.filter(|a| !a.trim().is_empty());
        Self {
            // An account ID is configuration, not proof of a signed-in PSN session.
            state: if account.is_some() {
                "Account configured"
            } else if requires_account {
                "Account required"
            } else {
                "Managed by plugin"
            },
            value: account.unwrap_or(platform).to_owned(),
            ready: account.is_some() || !requires_account,
        }
    }
}

pub(crate) fn power_label(console: Option<&ConsoleInfo>) -> &'static str {
    match console.map(|c| c.power_state.as_str()) {
        Some("On") => "Online",
        Some("ConnectedStandby") => "Standby",
        Some("Asleep" | "Off") => "Sleeping",
        _ => "Unknown",
    }
}

#[derive(Default)]
pub(crate) struct Actions {
    pub settings: bool,
    pub profile: Option<usize>,
}

/// Same top-left position, keycap colours and controls as the 1.1.0 home card.
pub(crate) fn panel(
    ui: &mut Ui,
    account: &Account,
    console: Option<&ConsoleInfo>,
    link: &str,
    profiles: &[Profile],
    current: usize,
) -> egui::InnerResponse<Actions> {
    let width = if ui.available_width() < 1000.0 {
        200.0
    } else {
        228.0
    };
    egui::Area::new(egui::Id::unique("home-status-panel"))
        .anchor(egui::Align2::LEFT_TOP, vec2(16.0, 84.0))
        .show(ui.ctx(), |ui| {
            let mut actions = Actions::default();
            egui::Frame::new()
                .fill(KEY)
                .stroke(Stroke::new(1.0, EDGE))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.label(RichText::new(text("Account")).font(mono(11.0)).color(MUTED));
                    ui.label(
                        RichText::new(text(account.state))
                            .font(bold(14.0))
                            .color(if account.ready { OK } else { SIGNAL_TEXT }),
                    );
                    // Translate labels separately: arbitrary account / console names stay literal.
                    let name = format!("{}{}", text("Account: "), account.value);
                    ui.add(
                        egui::Label::new(RichText::new(&name).font(body(12.0)).color(INK))
                            .truncate(),
                    )
                    .on_hover_text(&account.value);
                    ui.add_space(6.0);
                    ui.label(RichText::new(text("Console")).font(mono(11.0)).color(MUTED));
                    let name = console
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| text("Not selected"));
                    ui.add(
                        egui::Label::new(RichText::new(&name).font(bold(13.0)).color(INK))
                            .truncate(),
                    )
                    .on_hover_text(&name);
                    ui.label(
                        RichText::new(format!("{}{}", text("State: "), text(power_label(console))))
                            .font(body(12.0))
                            .color(LABEL),
                    );
                    ui.label(
                        RichText::new(format!("{}{}", text("Link: "), text(link)))
                            .font(body(12.0))
                            .color(LABEL),
                    );
                    ui.add_space(8.0);
                    actions.settings = gear_button(ui).clicked();
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(text("Controller profile"))
                            .font(mono(11.0))
                            .color(MUTED),
                    );
                    egui::ComboBox::from_id_salt("home-profile-pick")
                        .selected_text(
                            profiles
                                .get(current)
                                .map(|p| text(&p.name))
                                .unwrap_or_else(|| text("Default")),
                        )
                        .width(width - 28.0)
                        .truncate()
                        .show_ui(ui, |ui| {
                            for (i, profile) in profiles.iter().enumerate() {
                                if ui
                                    .selectable_label(i == current, text(&profile.name))
                                    .clicked()
                                {
                                    actions.profile = Some(i);
                                }
                            }
                        });
                });
            actions
        })
}

/// Reuse the hand-drawn gear from 1.1.0, with the current language's label.
fn gear_button(ui: &mut Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(152.0, 30.0), egui::Sense::click());
    let fill = if resp.hovered() { HOVER } else { KEY };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, EDGE),
        egui::StrokeKind::Inside,
    );
    let c = egui::pos2(rect.left() + 16.0, rect.center().y);
    let color = if resp.hovered() { SIGNAL_TEXT } else { LABEL };
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let p = egui::pos2(c.x + a.cos() * 7.0, c.y + a.sin() * 7.0);
        ui.painter().circle_filled(p, 2.0, color);
    }
    ui.painter().circle_stroke(c, 5.5, Stroke::new(1.6, color));
    ui.painter().circle_filled(c, 2.0, color);
    ui.painter().text(
        egui::pos2(rect.left() + 30.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text("Settings"),
        body(13.0),
        INK,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(text("Settings"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_card_dispatches_settings_and_profile_choices() {
        crate::i18n::with_language(true, || {
            let ctx = egui::Context::default();
            install(&ctx);
            let account = Account::xbox(true, Some(&Ok("DemoPlayer".into())));
            let mut profiles = crate::profile::builtin_profiles();
            profiles[0].name = "Profile Alpha".into();
            profiles[1].name = "Profile Beta".into();
            let mut time = 0.0;
            let mut draw = |events| {
                time += 0.1;
                let mut result = Actions::default();
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        time: Some(time),
                        events,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(900.0, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        top_bar(ui, None, None, 1.0);
                        status_bar(ui, "Signed in");
                        egui::CentralPanel::default().show(ui, |ui| {
                            result = panel(ui, &account, None, "Not connected", &profiles, 0).inner;
                        });
                    },
                );
                let labels: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|clipped| {
                        if let egui::Shape::Text(shape) = &clipped.shape {
                            Some((shape.galley.job.text.clone(), shape.pos))
                        } else {
                            None
                        }
                    })
                    .collect();
                output.textures_delta.clear();
                (result, labels)
            };
            let point = |labels: &[(String, egui::Pos2)], text: &str| {
                labels
                    .iter()
                    .find(|(label, _)| label == text)
                    .unwrap_or_else(|| panic!("missing {text}: {labels:?}"))
                    .1
                    + vec2(10.0, 2.0)
            };
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            draw(vec![]); // Area sizing pass.
            let (_, labels) = draw(vec![]);
            let at = point(&labels, "Settings");
            draw(vec![egui::Event::PointerMoved(at)]);
            draw(vec![button(at, true)]);
            assert!(draw(vec![button(at, false)]).0.settings);

            let (_, labels) = draw(vec![]);
            let at = point(&labels, "Profile Alpha");
            draw(vec![egui::Event::PointerMoved(at)]);
            draw(vec![button(at, true)]);
            draw(vec![button(at, false)]);
            let (_, labels) = draw(vec![]); // Popup sizing pass.
            let at = point(&labels, "Profile Beta");
            draw(vec![egui::Event::PointerMoved(at)]);
            draw(vec![button(at, true)]);
            assert_eq!(draw(vec![button(at, false)]).0.profile, Some(1));
        });
    }

    #[test]
    fn status_card_fits_the_minimum_window_with_long_names_in_both_languages() {
        for english in [false, true] {
            crate::i18n::with_language(english, || {
                let ctx = egui::Context::default();
                install(&ctx);
                let account = Account::xbox(true, Some(&Ok("A very long player name ".repeat(20))));
                let console = ConsoleInfo {
                    server_id: "demo".into(),
                    name: "A very long console name ".repeat(20),
                    console_type: "XboxSeriesX".into(),
                    power_state: "On".into(),
                    out_of_home: false,
                };
                let mut profiles = crate::profile::builtin_profiles();
                profiles[0].name = "A very long profile name ".repeat(20);
                let mut rect = egui::Rect::NOTHING;
                let mut shown = Vec::new();
                for frame in 0..3 {
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(900.0, 600.0),
                        )),
                        time: Some(frame as f64 * 0.1),
                        ..Default::default()
                    };
                    let mut output = ctx.run_ui(input, |ui| {
                        top_bar(ui, None, None, 1.0);
                        status_bar(ui, "Signed in");
                        egui::CentralPanel::default().show(ui, |ui| {
                            rect =
                                panel(ui, &account, Some(&console), "Not connected", &profiles, 0)
                                    .response
                                    .rect;
                        });
                    });
                    shown.clear();
                    for clipped in &output.shapes {
                        if let egui::Shape::Text(shape) = &clipped.shape {
                            shown.push(shape.galley.job.text.clone());
                        }
                    }
                    output.textures_delta.clear();
                }
                assert!((rect.left() - 16.0).abs() < 1.0, "{rect:?}");
                assert!((rect.top() - 84.0).abs() < 1.0, "{rect:?}");
                assert!(
                    rect.width() <= 228.0,
                    "long values must not widen the card: {rect:?}"
                );
                assert!(
                    rect.bottom() < 570.0,
                    "card must stay above the bottom band: {rect:?}"
                );
                for label in ["Account", "Console", "Controller profile", "Settings"] {
                    assert!(
                        shown.contains(&text(label)),
                        "missing localized label {label}: {shown:?}"
                    );
                }
            });
        }
    }

    #[test]
    fn reused_gear_button_remains_clickable_in_both_languages() {
        for english in [false, true] {
            crate::i18n::with_language(english, || {
                let ctx = egui::Context::default();
                install(&ctx);
                let draw = |time, events| {
                    let mut response = None;
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            time: Some(time),
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            egui::CentralPanel::default()
                                .show(ui, |ui| response = Some(gear_button(ui)));
                        },
                    );
                    output.textures_delta.clear();
                    response.unwrap()
                };
                let at = draw(0.0, vec![]).rect.center();
                let click = |pressed| egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                draw(0.1, vec![egui::Event::PointerMoved(at)]);
                draw(0.2, vec![click(true)]);
                assert!(draw(0.3, vec![click(false)]).clicked());
            });
        }
    }

    #[test]
    fn xbox_account_preserves_names_and_distinguishes_loading_from_failure() {
        crate::i18n::with_language(false, || {
            let name = Ok("Ready · My account🎮".to_string());
            assert_eq!(
                Account::xbox(true, Some(&name)).value,
                "Ready · My account🎮"
            );
            assert_eq!(Account::xbox(true, None).value, "读取中…");
            let failure = Account::xbox(true, Some(&Err(())));
            assert!(
                failure.ready,
                "a profile lookup failure does not sign the user out"
            );
            assert_eq!(failure.value, "无法获取");
            let signed_out = Account::xbox(false, Some(&name));
            assert!(!signed_out.ready);
            assert_eq!(
                signed_out.value, "未登录",
                "never show a previous account's name after sign-out"
            );
        });
    }

    #[test]
    fn plugin_configuration_is_not_reported_as_xbox_sign_in() {
        let ps = Account::plugin("PlayStation", Some("1234567890123456789"), true);
        assert_eq!(ps.state, "Account configured");
        assert_eq!(ps.value, "1234567890123456789");
        assert!(ps.ready);
        assert!(!Account::plugin("PlayStation", Some(" "), true).ready);
        let managed = Account::plugin("Other console", None, false);
        assert!(managed.ready);
        assert_eq!(managed.state, "Managed by plugin");
    }

    #[test]
    fn xbox_and_plugin_power_values_follow_the_1_1_0_card() {
        let mut console = ConsoleInfo {
            server_id: "test".into(),
            name: "Console".into(),
            console_type: "XboxSeriesX".into(),
            power_state: String::new(),
            out_of_home: false,
        };
        for (state, expected) in [
            ("On", "Online"),
            ("ConnectedStandby", "Standby"),
            ("Asleep", "Sleeping"),
            ("Off", "Sleeping"),
            ("FutureState", "Unknown"),
        ] {
            console.power_state = state.into();
            assert_eq!(power_label(Some(&console)), expected);
        }
        assert_eq!(power_label(None), "Unknown");
    }
}
