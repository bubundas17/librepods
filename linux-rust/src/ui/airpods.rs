use crate::bluetooth::aacp::{
    AACPManager, BatteryComponent, BatteryInfo, ControlCommandIdentifiers, EarDetectionStatus,
};
use crate::devices::enums::{AirPodsNoiseControlMode, AirPodsState, DeviceData, DeviceInformation};
use crate::ui::components::{self, battery_ring, card, chip, muted_text, section, setting_row};
use crate::ui::window::{AirPodsChange, Message};
use iced::widget::{Space, button, column, container, row, text, text_input, toggler};
use iced::{Alignment, Background, Border, Color, Element, Length, Theme};
use log::error;
use std::collections::HashMap;
use std::sync::Arc;

fn mode_label(mode: AirPodsNoiseControlMode) -> &'static str {
    match mode {
        AirPodsNoiseControlMode::Off => "Off",
        AirPodsNoiseControlMode::NoiseCancellation => "Noise Cancellation",
        AirPodsNoiseControlMode::Transparency => "Transparency",
        AirPodsNoiseControlMode::Adaptive => "Adaptive",
    }
}

fn mode_description(mode: AirPodsNoiseControlMode) -> &'static str {
    match mode {
        AirPodsNoiseControlMode::Off => "No noise control. Loud sounds are not reduced.",
        AirPodsNoiseControlMode::NoiseCancellation => "Blocks out sounds around you.",
        AirPodsNoiseControlMode::Transparency => "Lets sounds around you in.",
        AirPodsNoiseControlMode::Adaptive => "Adjusts noise control to your surroundings.",
    }
}

/// "both in ear", "one in ear", "in case", "out of ear".
fn ear_summary(status: &[EarDetectionStatus]) -> (String, bool) {
    let in_ear = status.iter().filter(|s| **s == EarDetectionStatus::InEar).count();
    match in_ear {
        n if n >= 2 => ("both in ear".to_string(), true),
        1 => ("one in ear".to_string(), true),
        _ if status.iter().all(|s| *s == EarDetectionStatus::InCase) && !status.is_empty() => {
            ("in case".to_string(), false)
        }
        _ if status.is_empty() => (String::new(), false),
        _ => ("out of ear".to_string(), false),
    }
}

fn find(battery: &[BatteryInfo], c: BatteryComponent) -> Option<&BatteryInfo> {
    battery.iter().find(|b| b.component == c)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Audio,
    Controls,
    Hearing,
}

pub fn product(width: u32) -> iced::widget::Svg<'static> {
    use iced::widget::svg;
    svg(svg::Handle::from_memory(include_bytes!("../../assets/earbuds.svg").as_slice()))
        .width(width)
        .height(width * 3 / 5)
}

fn hero<'a>(
    state: &'a AirPodsState,
    last_case: Option<(BatteryInfo, String)>,
    compact: bool,
) -> Element<'a, Message> {
    let (ear, _) = ear_summary(&state.ear_status);
    let status = if ear.is_empty() { "Connected".to_string() } else { format!("Connected · {ear}") };
    let rings: Element<'a, Message> = if let Some(h) = find(&state.battery, BatteryComponent::Headphone)
    {
        battery_ring("Battery", Some(h), None)
    } else {
        // The buds only know the case battery while they're in it or its lid is
        // open; otherwise show the last value we saw, marked as such.
        let (case, case_age) = match find(&state.battery, BatteryComponent::Case) {
            Some(c) => (Some(c), None),
            None => match &last_case {
                Some((c, age)) => (Some(c), Some(age.as_str())),
                None => (None, None),
            },
        };
        row![
            battery_ring("Left", find(&state.battery, BatteryComponent::Left), None),
            battery_ring("Right", find(&state.battery, BatteryComponent::Right), None),
            battery_ring("Case", case, case_age),
        ]
        .spacing(16)
        .into()
    };
    let illustration: Element<'a, Message> =
        if find(&state.battery, BatteryComponent::Headphone).is_some() {
            components::glyph::icon(components::glyph::HEADPHONES, 72).into()
        } else {
            product(if compact { 144 } else { 184 }).into()
        };
    let info = column![
        text(state.device_name.clone()).size(if compact { 22 } else { 27 }).align_x(Alignment::Center),
        chip(status, Some(iced::color!(0x30c65e))),
    ]
    .spacing(7)
    .align_x(Alignment::Center);
    let content: Element<'a, Message> = if compact {
        column![illustration, info, rings].spacing(12).align_x(Alignment::Center).into()
    } else {
        row![illustration, column![info, rings].spacing(17).align_x(Alignment::Center)]
            .spacing(32)
            .align_y(Alignment::Center)
            .into()
    };
    container(content).center_x(Length::Fill).padding([4, 0]).into()
}

fn change<'a>(mac: &str, c: AirPodsChange) -> Message {
    Message::AirPodsChanged(mac.to_string(), c)
}

/// The AirPods overview page.
pub fn airpods_view<'a>(
    mac: &'a str,
    devices_list: &HashMap<String, DeviceData>,
    state: &'a AirPodsState,
    pane: Pane,
    about_expanded: bool,
    last_case: Option<(BatteryInfo, String)>,
    compact: bool,
    advanced: Option<&'a crate::ui::advanced::AdvancedUi>,
    general_message: Option<&'a str>,
    hearing_confirm: bool,
) -> Element<'a, Message> {
    let padding = if compact { [8, 12] } else { [10, 28] };
    if pane != Pane::Audio {
        let hearing = pane == Pane::Hearing;
        let mut page = column![].spacing(20);
        if let Some(general) = crate::ui::general::view(mac, state, hearing_confirm, hearing) {
            page = page.push(general);
        } else if !hearing {
            page = page.push(text("No additional controls reported by this device.").style(muted_text));
        }
        if let Some(message) = general_message {
            page = page.push(text(message).size(13).style(muted_text));
        }
        if hearing {
            page = page.push(crate::ui::advanced::view(mac, advanced, compact));
        }
        return page.padding(padding).into();
    }
    // Noise control
    let mut modes = vec![];
    if state.allow_off_mode {
        modes.push(AirPodsNoiseControlMode::Off);
    }
    modes.extend([
        AirPodsNoiseControlMode::NoiseCancellation,
        AirPodsNoiseControlMode::Transparency,
        AirPodsNoiseControlMode::Adaptive,
    ]);
    let mut choices = column![].spacing(6);
    for group in modes.chunks(if compact { 2 } else { 4 }) {
        let mut line = row![].spacing(6);
        for &mode in group {
            let active = mode == state.noise_control_mode;
            let path = match mode {
                AirPodsNoiseControlMode::Off => include_bytes!("../../assets/icons/off.svg").as_slice(),
                AirPodsNoiseControlMode::NoiseCancellation => {
                    include_bytes!("../../assets/icons/cancel.svg").as_slice()
                }
                AirPodsNoiseControlMode::Transparency => {
                    include_bytes!("../../assets/icons/transparent.svg").as_slice()
                }
                AirPodsNoiseControlMode::Adaptive => {
                    include_bytes!("../../assets/icons/adaptive.svg").as_slice()
                }
            };
            let symbol =
                components::glyph::icon(path, 26).style(move |theme, _| iced::widget::svg::Style {
                    color: Some(if active { Color::WHITE } else { theme.palette().primary }),
                });
            let label = if mode == AirPodsNoiseControlMode::NoiseCancellation {
                "Cancellation"
            } else {
                mode_label(mode)
            };
            let body = column![symbol, text(label).size(if compact { 12 } else { 13 })]
                .spacing(5)
                .align_x(Alignment::Center)
                .width(Length::Fill);
            line = line.push(
                button(body)
                    .width(Length::Fill)
                    .padding([10, 2])
                    .style(move |theme: &Theme, status| {
                        let p = theme.palette();
                        let bg = if active {
                            iced::color!(0x0071e3)
                        } else if status == button::Status::Hovered {
                            p.primary.scale_alpha(0.14)
                        } else {
                            p.text.scale_alpha(0.05)
                        };
                        button::Style {
                            background: Some(bg.into()),
                            text_color: if active { Color::WHITE } else { p.text },
                            border: Border::default().rounded(12),
                            ..Default::default()
                        }
                    })
                    .on_press(change(mac, AirPodsChange::NoiseControlMode(mode))),
            );
        }
        choices = choices.push(line);
    }
    let noise_control = section(
        "Noise Control",
        vec![
            column![
                choices,
                text(mode_description(state.noise_control_mode)).size(12).style(muted_text),
            ]
            .spacing(8)
            .padding([12, 16])
            .into(),
            setting_row(
                "Allow Off mode",
                Some("Adds an Off option to the listening modes.".to_string()),
                toggler(state.allow_off_mode)
                    .style(crate::ui::components::switch)
                    .on_toggle(move |v| change(mac, AirPodsChange::AllowOffMode(v)))
                    .size(22),
            ),
        ],
    );

    let audio = section(
        "Audio",
        vec![
            setting_row(
                "Conversation awareness",
                Some("Lowers the volume when you start speaking.".to_string()),
                toggler(state.conversation_awareness_enabled)
                    .style(crate::ui::components::switch)
                    .on_toggle(move |v| change(mac, AirPodsChange::ConversationAwareness(v)))
                    .size(22),
            ),
            setting_row(
                "Personalized volume",
                Some("Adjusts the volume in response to your environment.".to_string()),
                toggler(state.personalized_volume_enabled)
                    .style(crate::ui::components::switch)
                    .on_toggle(move |v| change(mac, AirPodsChange::PersonalizedVolume(v)))
                    .size(22),
            ),
        ],
    );

    let about = about_section(mac, devices_list, state, about_expanded);

    column![hero(state, last_case, compact), noise_control, audio, about, Space::new().height(12)]
        .spacing(18)
        .padding(padding)
        .into()
}

fn copyable<'a>(value: String) -> Element<'a, Message> {
    button(text(value.clone()).size(14))
        .padding(0)
        .style(|theme: &Theme, status| button::Style {
            background: Some(Background::Color(Color::TRANSPARENT)),
            text_color: if matches!(status, button::Status::Hovered) {
                theme.extended_palette().primary.base.color
            } else {
                theme.extended_palette().background.base.text
            },
            ..Default::default()
        })
        .on_press(Message::CopyToClipboard(value))
        .into()
}

fn value_row<'a>(label: &'a str, value: Element<'a, Message>) -> Element<'a, Message> {
    row![text(label).size(14).style(muted_text).width(Length::Fill), value]
        .align_y(Alignment::Center)
        .padding([10, 16])
        .into()
}

fn about_section<'a>(
    mac: &'a str,
    devices_list: &HashMap<String, DeviceData>,
    state: &'a AirPodsState,
    expanded: bool,
) -> Element<'a, Message> {
    let header = button(
        row![
            text("About this device").size(15).font(components::bold()),
            Space::new().width(Length::Fill),
            text(if expanded { "Hide" } else { "Show" }).size(13).style(|theme: &Theme| {
                text::Style { color: Some(theme.extended_palette().primary.base.color) }
            }),
        ]
        .align_y(Alignment::Center),
    )
    .padding(0)
    .style(|theme: &Theme, _| button::Style {
        background: None,
        text_color: theme.extended_palette().background.base.text,
        ..Default::default()
    })
    .on_press(Message::ToggleAboutDevice);

    if !expanded {
        return header.into();
    }

    let mut rows: Vec<Element<'a, Message>> = vec![value_row(
        "Name",
        text_input("", &state.device_name)
            .on_input(move |n| Message::RenameEdited(mac.to_string(), n))
            .on_submit(Message::RenameCommit(None))
            .size(14)
            .width(220)
            .align_x(Alignment::End)
            .style(|theme: &Theme, _| text_input::Style {
                background: Background::Color(theme.extended_palette().background.base.color),
                border: Border::default().rounded(8),
                icon: Color::TRANSPARENT,
                placeholder: components::muted(theme),
                value: theme.extended_palette().background.base.text,
                selection: theme.extended_palette().primary.weak.color,
            })
            .into(),
    )];

    match devices_list.get(mac).and_then(|d| d.information.as_ref()) {
        Some(DeviceInformation::AirPods(info)) => {
            rows.push(value_row("Model", text(info.model_number.clone()).size(14).into()));
            rows.push(value_row("Manufacturer", text(info.manufacturer.clone()).size(14).into()));
            rows.push(value_row("Serial number", copyable(info.serial_number.clone())));
            rows.push(value_row("Left bud serial", copyable(info.left_serial_number.clone())));
            rows.push(value_row("Right bud serial", copyable(info.right_serial_number.clone())));
            rows.push(value_row("Firmware", text(info.version1.clone()).size(14).into()));
            if !info.version2.is_empty() && info.version2 != info.version1 {
                rows.push(value_row("Additional version", text(info.version2.clone()).size(14).into()));
            }
            rows.push(value_row("Build", text(info.version3.clone()).size(14).into()));
            if !info.hardware_revision.is_empty() {
                rows.push(value_row(
                    "Hardware revision",
                    text(info.hardware_revision.clone()).size(14).into(),
                ));
            }
            if !info.updater_identifier.is_empty() {
                rows.push(value_row("Updater identifier", copyable(info.updater_identifier.clone())));
            }
        }
        Some(_) => error!("Expected AirPodsInformation for device {}", mac),
        None => {}
    }
    rows.push(value_row("Bluetooth address", copyable(mac.to_string())));

    let mut body = column![];
    let count = rows.len();
    for (i, r) in rows.into_iter().enumerate() {
        body = body.push(r);
        if i + 1 < count {
            body = body.push(container(Space::new().height(1)).width(Length::Fill).style(
                |theme: &Theme| {
                    iced::widget::container::Style::default()
                        .background(theme.extended_palette().background.base.text.scale_alpha(0.08))
                },
            ));
        }
    }
    column![
        header,
        card(body),
        text("Click a highlighted value to copy it.").size(12).style(muted_text),
    ]
    .spacing(8)
    .into()
}

/// Sends an AirPods setting change to the device.
pub fn send_change(aacp_manager: Arc<AACPManager>, change: &AirPodsChange) {
    let (id, value): (ControlCommandIdentifiers, u8) = match change {
        AirPodsChange::DeviceName(name) => {
            let name = name.clone();
            crate::utils::spawn_bg(async move {
                if let Err(e) = aacp_manager.send_rename_packet(&name).await {
                    error!("Failed to rename AirPods: {}", e);
                }
            });
            return;
        }
        AirPodsChange::NoiseControlMode(mode) => {
            (ControlCommandIdentifiers::ListeningMode, mode.to_byte())
        }
        AirPodsChange::ConversationAwareness(v) => {
            (ControlCommandIdentifiers::ConversationDetectConfig, if *v { 0x01 } else { 0x02 })
        }
        AirPodsChange::PersonalizedVolume(v) => {
            (ControlCommandIdentifiers::AdaptiveVolumeConfig, if *v { 0x01 } else { 0x02 })
        }
        AirPodsChange::AllowOffMode(v) => {
            (ControlCommandIdentifiers::AllowOffOption, if *v { 0x01 } else { 0x02 })
        }
    };
    crate::utils::spawn_bg(async move {
        if let Err(e) = aacp_manager.send_control_command(id, &[value]).await {
            error!("Failed to send {:?}: {}", id, e);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use EarDetectionStatus::*;

    fn state(battery: Vec<BatteryInfo>, ear: Vec<EarDetectionStatus>) -> AirPodsState {
        AirPodsState {
            device_name: "Test Pods".into(),
            noise_control_mode: AirPodsNoiseControlMode::Adaptive,
            noise_control_state: iced::widget::combo_box::State::new(vec![]),
            conversation_awareness_enabled: true,
            personalized_volume_enabled: false,
            allow_off_mode: true,
            battery,
            ear_status: ear,
            control_values: HashMap::new(),
        }
    }

    fn bat(
        c: BatteryComponent,
        level: u8,
        status: crate::bluetooth::aacp::BatteryStatus,
    ) -> BatteryInfo {
        BatteryInfo { component: c, level, status }
    }

    /// Building every variant of the page must not panic (release builds abort).
    #[test]
    fn view_builds_for_all_kinds_of_state() {
        use crate::bluetooth::aacp::BatteryStatus::*;
        let devices = HashMap::new();
        let last_case = bat(BatteryComponent::Case, 40, Disconnected);
        let states = [
            state(vec![], vec![]),
            state(
                vec![
                    bat(BatteryComponent::Left, 5, NotCharging),
                    bat(BatteryComponent::Right, 87, Disconnected),
                    bat(BatteryComponent::Case, 100, Charging),
                ],
                vec![InEar, InCase],
            ),
            state(vec![bat(BatteryComponent::Headphone, 50, Charging)], vec![InEar, InEar]),
        ];
        for st in &states {
            for about in [false, true] {
                for compact in [false, true] {
                    let _ = airpods_view(
                        "AA:BB:CC:DD:EE:FF",
                        &devices,
                        st,
                        Pane::Audio,
                        about,
                        Some((last_case.clone(), "2 h ago".into())),
                        compact,
                        None,
                        None,
                        false,
                    );
                    for pane in [Pane::Audio, Pane::Controls, Pane::Hearing] {
                        let _ = airpods_view(
                            "AA:BB:CC:DD:EE:FF",
                            &devices,
                            st,
                            pane,
                            about,
                            None,
                            compact,
                            None,
                            None,
                            false,
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_mode_has_label_and_description() {
        for m in [
            AirPodsNoiseControlMode::Off,
            AirPodsNoiseControlMode::NoiseCancellation,
            AirPodsNoiseControlMode::Transparency,
            AirPodsNoiseControlMode::Adaptive,
        ] {
            assert!(!mode_label(m).is_empty());
            assert!(mode_description(m).ends_with('.'));
        }
    }

    #[test]
    fn summarizes_ear_status() {
        assert_eq!(ear_summary(&[InEar, InEar]), ("both in ear".to_string(), true));
        assert_eq!(ear_summary(&[InEar, InCase]), ("one in ear".to_string(), true));
        assert_eq!(ear_summary(&[InCase, InCase]), ("in case".to_string(), false));
        assert_eq!(ear_summary(&[OutOfEar, InCase]), ("out of ear".to_string(), false));
        assert_eq!(ear_summary(&[]), (String::new(), false));
    }
}
