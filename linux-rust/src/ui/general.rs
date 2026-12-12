use crate::bluetooth::aacp::ControlCommandIdentifiers as Id;
use crate::devices::enums::AirPodsState;
use crate::ui::components::{section, segmented, setting_row};
use crate::ui::window::Message;
use iced::Element;
use iced::widget::{button, container, row, text, toggler};

fn boolean<'a>(
    mac: &'a str,
    state: &AirPodsState,
    id: Id,
    label: &'static str,
) -> Option<Element<'a, Message>> {
    let raw = *state.control_values.get(&id)?.first()?;
    if raw != 1 && raw != 2 {
        return None;
    }
    let mac = mac.to_string();
    Some(setting_row(
        label,
        None,
        toggler(raw == 1)
            .style(crate::ui::components::switch)
            .size(22)
            .on_toggle(move |on| Message::GeneralSet(mac.clone(), id, if on { 1 } else { 2 })),
    ))
}

fn choice<'a>(
    mac: &'a str,
    state: &AirPodsState,
    id: Id,
    label: &'static str,
    options: Vec<(u8, String)>,
) -> Option<Element<'a, Message>> {
    let mut raw = *state.control_values.get(&id)?.first()?;
    if id == Id::VolumeSwipeInterval && raw == 0 {
        raw = 1;
    }
    if !options.iter().any(|(value, _)| *value == raw) {
        return None;
    }
    let mac = mac.to_string();
    Some(crate::ui::components::stacked_row(
        label,
        None,
        segmented(options, Some(raw), move |value| Message::GeneralSet(mac.clone(), id, value)),
    ))
}

fn number<'a>(
    mac: &'a str,
    state: &AirPodsState,
    id: Id,
    label: &'static str,
) -> Option<Element<'a, Message>> {
    let raw = *state.control_values.get(&id)?.first()?;
    if raw > 100 {
        return None;
    }
    // Android presents the inverse of the device's adaptive-strength byte.
    let value = if id == Id::AutoAncStrength { 100 - raw } else { raw };
    let encoded = |v| if id == Id::AutoAncStrength { 100 - v } else { v };
    let less = button("−").on_press_maybe(
        (value > 0).then(|| Message::GeneralSet(mac.to_string(), id, encoded(value.saturating_sub(5)))),
    );
    let more =
        button("+").on_press_maybe((value < 100).then(|| {
            Message::GeneralSet(mac.to_string(), id, encoded(value.saturating_add(5).min(100)))
        }));
    Some(setting_row(label, None, row![less, text(format!("{value}%")), more].spacing(10)))
}

fn hearing_state(aid: &[u8], assist: &[u8]) -> Option<(u8, bool)> {
    let enrolled = *aid.first()?;
    let assist_enabled = *assist.first()?;
    let aid_enabled = aid.get(1).copied().or_else(|| (enrolled == 2).then_some(2))?;
    if !matches!(aid_enabled, 1 | 2)
        || !(matches!(assist_enabled, 1 | 2) || (enrolled == 2 && assist_enabled == 0))
    {
        return None;
    }
    Some((enrolled, aid_enabled == 1 && assist_enabled == 1))
}

pub fn view<'a>(
    mac: &'a str,
    state: &AirPodsState,
    hearing_confirm: bool,
    hearing: bool,
) -> Option<Element<'a, Message>> {
    let mut rows = Vec::new();
    if !hearing {
        let speeds = vec![(0, "Default".into()), (1, "Slower".into()), (2, "Slowest".into())];
        let holds = vec![(0, "Default".into()), (1, "Shorter".into()), (2, "Shortest".into())];
        let swipes = vec![(1, "Default".into()), (2, "Longer".into()), (3, "Longest".into())];
        let microphones = vec![(0, "Automatic".into()), (2, "Left".into()), (1, "Right".into())];
        let mut groups = Vec::new();
        for item in [
            choice(mac, state, Id::DoubleClickInterval, "Press speed", speeds),
            choice(mac, state, Id::ClickHoldInterval, "Press and hold duration", holds),
            boolean(mac, state, Id::VolumeSwipeMode, "Swipe to control volume"),
            choice(mac, state, Id::VolumeSwipeInterval, "Volume swipe length", swipes),
        ]
        .into_iter()
        .flatten()
        {
            rows.push(item);
        }
        if !rows.is_empty() {
            groups.push(section("Press and Swipe", std::mem::take(&mut rows)));
        }
        for item in [
            boolean(mac, state, Id::OneBudAncMode, "Noise cancellation with one AirPod"),
            boolean(mac, state, Id::SleepDetectionConfig, "Pause when falling asleep"),
            boolean(mac, state, Id::HpsGainSwipe, "Swipe to adjust hearing amplification"),
            boolean(mac, state, Id::PpeToggleConfig, "Workplace use"),
            choice(mac, state, Id::MicMode, "Microphone (may disconnect other devices)", microphones),
            number(mac, state, Id::ChimeVolume, "Tone volume"),
            number(mac, state, Id::AutoAncStrength, "Adaptive audio strength"),
        ]
        .into_iter()
        .flatten()
        {
            rows.push(item);
        }
        let other = std::mem::take(&mut rows);
        if let Some(&modes) = state.control_values.get(&Id::ListeningModeConfigs).and_then(|v| v.first())
        {
            for (bit, label) in
                [(1, "Off"), (2, "Noise cancellation"), (4, "Transparency"), (8, "Adaptive")]
            {
                if bit == 1 && !state.allow_off_mode {
                    continue;
                }
                let selected = modes & bit != 0;
                let control = toggler(selected).style(crate::ui::components::switch).size(22);
                let control = if selected && (modes & 15).count_ones() <= 2 {
                    control
                } else {
                    let mac = mac.to_string();
                    control.on_toggle(move |on| {
                        Message::GeneralSet(
                            mac.clone(),
                            Id::ListeningModeConfigs,
                            if on { modes | bit } else { modes & !bit },
                        )
                    })
                };
                rows.push(setting_row(label, None, control));
            }
        }
        if !rows.is_empty() {
            groups.push(
                iced::widget::column![
                    section("Press and Hold", rows),
                    text("Choose at least two modes to cycle through when you hold the stem.")
                        .size(12)
                        .style(crate::ui::components::muted_text)
                ]
                .spacing(6)
                .into(),
            );
        }
        if !other.is_empty() {
            groups.push(section("Audio and Accessibility", other));
        }
        return (!groups.is_empty())
            .then(|| iced::widget::Column::with_children(groups).spacing(18).into());
    }
    if let (Some(aid), Some(assist)) =
        (state.control_values.get(&Id::HearingAid), state.control_values.get(&Id::HearingAssistConfig))
        && let Some((enrolled, active)) = hearing_state(aid, assist)
    {
        let action = if active {
            button("Disable").on_press(Message::HearingSet(mac.to_string(), false))
        } else {
            button("Enable…").on_press(Message::HearingPrompt(mac.to_string()))
        };
        rows.push(setting_row(
            "Hearing aid",
            Some(if active { "Enabled" } else { "Disabled" }.into()),
            action,
        ));
        if hearing_confirm && !active {
            let warning = if enrolled != 1 {
                "Enabling permanently enrolls the AirPods in hearing aid mode and disables customized transparency. Use an existing audiogram."
            } else {
                "Enabling hearing aid disables customized transparency and may disable Headphone Accommodations. Use an existing audiogram."
            };
            rows.push(
                container(
                    iced::widget::column![
                        text(warning).size(13).width(iced::Length::Fill),
                        row![
                            button("Cancel").on_press(Message::HearingCancel),
                            button("Enable").on_press(Message::HearingSet(mac.to_string(), true))
                        ]
                        .spacing(8)
                    ]
                    .spacing(10),
                )
                .padding(16)
                .into(),
            );
        }
    }
    (!rows.is_empty()).then(|| section("Hearing Assistance", rows))
}

pub fn command_value(id: Id, value: u8) -> Option<Vec<u8>> {
    match id {
        Id::DoubleClickInterval | Id::ClickHoldInterval if value <= 2 => Some(vec![value]),
        Id::VolumeSwipeInterval if (1..=3).contains(&value) => Some(vec![value]),
        Id::OneBudAncMode
        | Id::VolumeSwipeMode
        | Id::SleepDetectionConfig
        | Id::HpsGainSwipe
        | Id::PpeToggleConfig
            if value == 1 || value == 2 =>
        {
            Some(vec![value])
        }
        Id::MicMode if value <= 2 => Some(vec![value]),
        Id::ListeningModeConfigs if (value & 15).count_ones() >= 2 => Some(vec![value]),
        Id::ChimeVolume if value <= 100 => Some(vec![value, 0x50]),
        Id::AutoAncStrength if value <= 100 => Some(vec![value]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn control_values_reject_invalid_options_and_keep_two_hold_modes() {
        assert_eq!(command_value(Id::ChimeVolume, 75), Some(vec![75, 0x50]));
        assert_eq!(command_value(Id::VolumeSwipeInterval, 0), None);
        assert_eq!(command_value(Id::ListeningModeConfigs, 2), None);
        assert_eq!(command_value(Id::ListeningModeConfigs, 6), Some(vec![6]));
        assert_eq!(command_value(Id::AutoAncStrength, 101), None);
        assert_eq!(command_value(Id::HearingAid, 1), None);
    }

    #[test]
    fn hearing_status_handles_unenrolled_and_unknown_values() {
        assert_eq!(hearing_state(&[2], &[0]), Some((2, false)));
        assert_eq!(hearing_state(&[1, 1], &[1]), Some((1, true)));
        assert_eq!(hearing_state(&[1, 2], &[2]), Some((1, false)));
        assert_eq!(hearing_state(&[1], &[0]), None);
    }
}
