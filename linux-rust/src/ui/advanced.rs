//! Per-ear editors for the two independent Bluetooth settings records.
use crate::bluetooth::advanced::{Changes, Profile, Snapshot, float_at, valid_field};
use crate::ui::components::{muted_text, section, segmented, setting_row, stacked_row};
use crate::ui::window::Message;
use iced::widget::{
    button, checkbox, column, container, progress_bar, row, rule, slider, space, stack, text,
    text_input, toggler, tooltip, vertical_slider,
};
use iced::{Border, Center, Element, Fill, Theme};
use std::collections::BTreeMap;

const BANDS: [&str; 8] = ["250", "500", "1k", "2k", "3k", "4k", "6k", "8k"];
const EAR_BYTES: usize = 48;
const RAIL_HEIGHT: f32 = 144.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ear {
    Left,
    Right,
}

impl Ear {
    fn start(self) -> usize {
        match self {
            Self::Left => 4,
            Self::Right => 4 + EAR_BYTES,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Edit {
    Select(Ear),
    Link(bool),
    Value(usize, String),
    Revert,
}

#[derive(Debug)]
pub struct AdvancedUi {
    pub mac: String,
    pub pending: bool,
    pub reconnecting: bool,
    pub loud: Option<Result<bool, String>>,
    pub error: Option<String>,
    profiles: Vec<(Profile, Result<Editor, String>)>,
}

impl AdvancedUi {
    pub fn new(mac: String) -> Self {
        Self { mac, pending: true, reconnecting: false, loud: None, error: None, profiles: vec![] }
    }

    pub fn can_reconnect(&self) -> bool {
        !self.pending
            && !self.has_edits()
            && (self.error.is_some()
                || (!self.profiles.is_empty()
                    && self.profiles.iter().all(|(_, result)| result.is_err())))
    }

    pub fn loaded(&mut self, snapshot: Snapshot) {
        self.pending = false;
        self.reconnecting = false;
        self.error = None;
        self.loud = Some(snapshot.loud);
        self.profiles =
            [(Profile::Transparency, snapshot.transparency), (Profile::Hearing, snapshot.hearing)]
                .into_iter()
                .map(|(profile, data)| {
                    (
                        profile,
                        data.map(|data| {
                            let mut editor = Editor::new(profile, data);
                            if let Some(previous) = self.editor_mut(profile) {
                                editor.ear = previous.ear;
                                editor.linked = previous.linked;
                            }
                            editor
                        }),
                    )
                })
                .collect();
    }

    pub fn has_edits(&self) -> bool {
        self.profiles.iter().any(|(_, result)| {
            result
                .as_ref()
                .is_ok_and(|editor| editor.drafts.keys().any(|&offset| editor.changed(offset)))
        })
    }

    fn editor_mut(&mut self, profile: Profile) -> Option<&mut Editor> {
        self.profiles.iter_mut().find(|(p, _)| *p == profile)?.1.as_mut().ok()
    }

    pub fn edit(&mut self, profile: Profile, edit: Edit) {
        if !self.pending
            && let Some(editor) = self.editor_mut(profile)
        {
            editor.edit(edit);
        }
    }

    pub fn begin_apply(&mut self, profile: Profile) -> Option<Changes> {
        if self.pending {
            return None;
        }
        let editor = self.editor_mut(profile)?;
        let changes = editor.changes().ok()?;
        if changes.is_empty() {
            return None;
        }
        editor.status = SaveStatus::Applying;
        self.pending = true;
        Some(changes)
    }

    pub fn finish_apply(&mut self, profile: Profile, result: Result<Vec<u8>, String>) {
        self.pending = false;
        if let Some(editor) = self.editor_mut(profile) {
            editor.status = match result {
                Ok(data) => {
                    editor.data = data;
                    editor.drafts.clear();
                    SaveStatus::Saved
                }
                Err(message) => SaveStatus::Failed(message),
            };
        }
    }
}

#[derive(Debug, Default)]
enum SaveStatus {
    #[default]
    Idle,
    Applying,
    Saved,
    Failed(String),
}

#[derive(Debug)]
struct Editor {
    profile: Profile,
    data: Vec<u8>,
    ear: Ear,
    linked: bool,
    // Keep the input string so partial decimal edits don't move the cursor.
    drafts: BTreeMap<usize, String>,
    status: SaveStatus,
}

fn scale(offset: usize) -> f32 {
    // Only the horizontal controls display percentages.
    match offset {
        36 | 40 | 48 | 84 | 88 | 96 | 100 => 100.0,
        _ => 1.0,
    }
}

fn display_number(value: f32) -> String {
    let s = format!("{value:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Editor {
    fn new(profile: Profile, data: Vec<u8>) -> Self {
        Self {
            profile,
            data,
            ear: Ear::Left,
            linked: false,
            drafts: BTreeMap::new(),
            status: SaveStatus::Idle,
        }
    }

    fn original(&self, offset: usize) -> Option<f32> {
        float_at(&self.data, offset).filter(|&value| valid_field(self.profile, offset, value))
    }

    fn value(&self, offset: usize) -> Option<f32> {
        let Some(raw) = self.drafts.get(&offset) else {
            return self.original(offset);
        };
        let value = raw.trim().parse::<f32>().ok()? / scale(offset);
        valid_field(self.profile, offset, value).then_some(value)
    }

    fn changed(&self, offset: usize) -> bool {
        self.drafts.contains_key(&offset)
            && !self
                .value(offset)
                .zip(self.original(offset))
                .is_some_and(|(a, b)| (a - b).abs() <= 0.0001)
    }

    fn changes(&self) -> Result<Changes, usize> {
        self.drafts
            .keys()
            .filter(|&&offset| self.changed(offset))
            .map(|&offset| Ok((offset, self.value(offset).ok_or(offset)?)))
            .collect()
    }

    fn edit(&mut self, edit: Edit) {
        match edit {
            Edit::Select(ear) => self.ear = ear,
            _ if !self.profile.editable(&self.data) => {}
            Edit::Link(enabled) => self.linked = enabled,
            Edit::Value(offset, raw) => {
                if self.original(offset).is_none() {
                    return;
                }
                // The enable flag and own voice are shared, outside the ear blocks.
                if self.linked && (4..100).contains(&offset) {
                    let other = if offset < 52 { offset + EAR_BYTES } else { offset - EAR_BYTES };
                    if self.original(other).is_some() {
                        self.drafts.insert(other, raw.clone());
                    }
                }
                self.drafts.insert(offset, raw);
                self.status = SaveStatus::Idle;
            }
            Edit::Revert => {
                self.drafts.clear();
                self.status = SaveStatus::Idle;
            }
        }
    }

    fn message(&self, edit: Edit) -> Message {
        Message::AdvancedEdit(self.profile, edit)
    }
}

// A single compact numeric readout doubles as an exact-value editor.
fn readout<'a>(editor: &'a Editor, offset: usize, enabled: bool, compact: bool) -> Element<'a, Message> {
    let original = editor.original(offset);
    let value = editor
        .drafts
        .get(&offset)
        .cloned()
        .unwrap_or_else(|| original.map(|v| display_number(v * scale(offset))).unwrap_or_default());
    let changed = editor.changed(offset);
    let invalid = changed && editor.value(offset).is_none();
    let field = text_input("–", &value)
        .size(if compact { 11 } else { 13 })
        .padding([4, if compact { 1 } else { 3 }])
        .align_x(Center)
        .style(move |theme: &Theme, status| {
            let p = theme.extended_palette();
            let mut style = text_input::default(theme, status);
            let active =
                matches!(status, text_input::Status::Focused { .. } | text_input::Status::Hovered);
            let accent = if invalid { p.danger.base.color } else { p.primary.base.color };
            style.border = Border::default().rounded(6).color(accent).width(if invalid || active {
                1.0
            } else {
                0.0
            });
            if changed {
                style.background = accent.scale_alpha(0.17).into();
                style.border.width = 1.0;
            }
            style
        });
    if enabled && original.is_some() {
        field.on_input(move |value| editor.message(Edit::Value(offset, value))).into()
    } else {
        field.into()
    }
}

fn fader(theme: &Theme, status: slider::Status) -> slider::Style {
    let p = theme.extended_palette();
    let mut style = slider::default(theme, status);
    let accent = if p.is_dark { p.primary.strong.color } else { p.primary.base.color };
    style.rail.width = 6.0;
    style.rail.backgrounds = (accent.into(), p.background.base.text.scale_alpha(0.19).into());
    style.rail.border = Border::default().rounded(3);
    style.handle.background =
        if status == slider::Status::Active { iced::Color::WHITE } else { accent }.into();
    style.handle.border_color = accent;
    style.handle.border_width = 3.0;
    style.with_circular_handle(8)
}

fn equalizer<'a>(editor: &'a Editor, enabled: bool, compact: bool) -> Element<'a, Message> {
    let max = editor.profile.band_max();
    let width = if compact { 22 } else { 30 };
    let gap = if compact { 2 } else { 6 };
    let font_size = if compact { 11 } else { 12 };
    // Align the grid endpoints with the centers of the 16 px slider handles.
    let mut ticks = column![].height(RAIL_HEIGHT);
    for tick in (0..=4).rev() {
        if tick != 4 {
            ticks = ticks.push(space::vertical());
        }
        ticks = ticks.push(
            row![
                text(format!("{:.0}", max * tick as f32 / 4.0))
                    .size(11)
                    .style(muted_text)
                    .width(22)
                    .align_x(iced::Right),
                rule::horizontal(1).style(|theme: &Theme| rule::Style {
                    color: theme.extended_palette().background.base.text.scale_alpha(0.10),
                    radius: 0.0.into(),
                    fill_mode: rule::FillMode::Full,
                    snap: true,
                }),
            ]
            .height(16)
            .align_y(Center)
            .spacing(gap),
        );
    }
    let mut values = row![space::horizontal().width(22)].spacing(gap);
    let mut rails = row![space::horizontal().width(22)].spacing(gap);
    let (axis_label, band_labels) = match editor.profile {
        Profile::Transparency => ("Band", ["1", "2", "3", "4", "5", "6", "7", "8"]),
        Profile::Hearing => ("Hz", BANDS),
    };
    let mut labels =
        row![text(axis_label).size(font_size).width(22).align_x(iced::Right).style(muted_text)]
            .spacing(gap);
    for (i, label) in band_labels.iter().enumerate() {
        let offset = editor.ear.start() + i * 4;
        let original = editor.original(offset);
        let level = editor.value(offset).or(original).unwrap_or_default();
        let control: Element<'_, Message> = match original {
            Some(saved) if enabled => vertical_slider(0.0..=max, level, move |v| {
                editor.message(Edit::Value(offset, display_number(v)))
            })
            .width(width)
            .height(RAIL_HEIGHT)
            .step(1.0)
            .shift_step(0.1_f32)
            .default(saved)
            .style(fader)
            .into(),
            _ => progress_bar(0.0..=max, level)
                .vertical()
                .length(RAIL_HEIGHT)
                .girth(6)
                .style(progress_bar::secondary)
                .into(),
        };
        values = values
            .push(container(readout(editor, offset, enabled, compact)).max_width(56).center_x(Fill));
        rails = rails.push(container(control).center_x(Fill));
        labels = labels.push(text(*label).width(Fill).align_x(Center).size(font_size));
    }
    column![values, stack![ticks, rails], labels]
        .spacing(7)
        .padding([0, if compact { 9 } else { 16 }])
        .into()
}

fn adjustments<'a>(editor: &'a Editor, enabled: bool, compact: bool) -> Element<'a, Message> {
    let start = editor.ear.start();
    let mut rows = column![].spacing(if compact { 9 } else { 7 });
    for (name, offset, min) in [
        ("Amplification", start + 32, -100.0),
        ("Tone", start + 36, -100.0),
        ("Ambient noise reduction", start + 44, 0.0),
        ("Own voice (both ears)", 100, 0.0),
    ] {
        if offset == 100 && editor.data.len() < 104 {
            continue;
        }
        let original = editor.original(offset);
        let percent = editor.value(offset).or(original).unwrap_or_default() * 100.0;
        let control: Element<'_, Message> = match original {
            Some(saved) if enabled => slider(min..=100.0, percent, move |v| {
                editor.message(Edit::Value(offset, display_number(v)))
            })
            .step(1.0_f32)
            .default(saved * 100.0)
            .height(22)
            .style(fader)
            .into(),
            _ => container(progress_bar(min..=100.0, percent).girth(6).style(progress_bar::secondary))
                .center_y(22)
                .width(Fill)
                .into(),
        };
        let value = row![
            container(readout(editor, offset, enabled, false)).width(60),
            text("%").size(12).style(muted_text),
        ]
        .align_y(Center)
        .spacing(3);
        let label = text(name).size(13);
        if compact {
            rows = rows.push(
                column![row![label.width(Fill), value].align_y(Center).spacing(6), control,].spacing(1),
            );
        } else {
            rows = rows.push(row![label.width(166), control, value].align_y(Center).spacing(12));
        }
    }
    rows.padding([12, 16]).into()
}

fn toggle<'a>(
    editor: &'a Editor,
    enabled: bool,
    offset: usize,
    title: &'static str,
) -> Element<'a, Message> {
    let current = editor.value(offset);
    let mut switch = toggler(current == Some(1.0)).size(22);
    if enabled && current.is_some() {
        switch =
            switch.on_toggle(move |on| editor.message(Edit::Value(offset, u8::from(on).to_string())));
    }
    let detail = (offset == 0 && current == Some(0.0))
        .then(|| "Turn this on and select Apply to use the equalizer in Transparency mode.".into());
    setting_row(title, detail, switch)
}

fn channel_picker<'a>(editor: &'a Editor, enabled: bool, compact: bool) -> Element<'a, Message> {
    let label = |ear: Ear, name: &str| {
        let start = ear.start();
        let dirty = editor.drafts.range(start..start + EAR_BYTES).any(|(&off, _)| editor.changed(off));
        if dirty { format!("{name} •") } else { name.to_string() }
    };
    let selector = segmented(
        vec![(Ear::Left, label(Ear::Left, "Left")), (Ear::Right, label(Ear::Right, "Right"))],
        Some(editor.ear),
        |ear| editor.message(Edit::Select(ear)),
    );
    let title = if editor.profile == Profile::Hearing { "Audiogram" } else { "Equalizer" };
    let mut link = checkbox(editor.linked).label("Link ears").size(16).text_size(13).spacing(6);
    if enabled {
        link = link.on_toggle(move |on| editor.message(Edit::Link(on)));
    }
    let link = tooltip(
        link,
        text("New edits change the same control in both ears.").size(12),
        tooltip::Position::Top,
    )
    .gap(6)
    .padding(8)
    .style(container::rounded_box);
    if compact {
        column![row![text(title).size(15), space::horizontal(), link].align_y(Center), selector,]
            .spacing(8)
            .padding([12, 12])
            .into()
    } else {
        row![text(title).size(15), space::horizontal(), container(selector).width(176), link,]
            .spacing(14)
            .padding([12, 16])
            .align_y(Center)
            .into()
    }
}

fn footer<'a>(editor: &'a Editor, pending: bool, compact: bool) -> Element<'a, Message> {
    let changes = editor.changes();
    let can_apply = changes.as_ref().is_ok_and(|changes| !changes.is_empty());
    let invalid = changes.is_err();
    let label = match &editor.status {
        SaveStatus::Applying => "Saving…".to_string(),
        SaveStatus::Saved => "Saved to AirPods".to_string(),
        SaveStatus::Failed(error) => error.clone(),
        SaveStatus::Idle if let Err(offset) = changes => match offset {
            36 | 40 | 84 | 88 => "Enter a value from −100% to 100%.".into(),
            48 | 96 | 100 => "Enter a value from 0% to 100%.".into(),
            _ => format!("Enter band levels from 0 to {}.", editor.profile.band_max()),
        },
        SaveStatus::Idle => match changes.as_ref().map_or(0, Changes::len) {
            0 => "Drag or type a value, then select Apply.".to_string(),
            1 => "1 unsaved change".to_string(),
            n => format!("{n} unsaved changes"),
        },
    };
    let error = invalid || matches!(editor.status, SaveStatus::Failed(_));
    let hint = text(label).size(12).width(Fill).style(move |theme: &Theme| {
        if error {
            text::Style { color: Some(theme.extended_palette().danger.strong.color) }
        } else {
            muted_text(theme)
        }
    });
    let actions = row![
        button(text("Revert").size(13)).padding([7, 14]).style(button::secondary).on_press_maybe(
            (!pending && !editor.drafts.is_empty()).then(|| editor.message(Edit::Revert))
        ),
        button(text("Apply").size(13))
            .padding([7, 18])
            .on_press_maybe((!pending && can_apply).then_some(Message::AdvancedApply(editor.profile))),
    ]
    .spacing(8);
    if compact {
        column![hint, container(actions).align_right(Fill)].spacing(8).padding([12, 16]).into()
    } else {
        row![hint, actions].spacing(10).align_y(Center).padding([12, 16]).into()
    }
}

fn unavailable(message: &str) -> Element<'_, Message> {
    container(text(format!("Unavailable — {message}")).size(13).style(muted_text)).padding(16).into()
}

fn profile_rows<'a>(editor: &'a Editor, pending: bool, compact: bool) -> Vec<Element<'a, Message>> {
    let editable = editor.profile.editable(&editor.data);
    let enabled = editable && !pending;
    let header = if editor.profile == Profile::Transparency {
        toggle(editor, enabled, 0, "Use custom settings")
    } else {
        let help = if editable {
            "Use values from your existing audiogram. These controls do not perform a hearing test."
        } else {
            "Read only. Adjustments require a hearing aid profile on your AirPods."
        };
        container(text(help).size(13).style(muted_text)).padding([12, 16]).into()
    };
    let mut rows = vec![
        header,
        column![channel_picker(editor, enabled, compact), equalizer(editor, enabled, compact)]
            .padding(iced::Padding::default().bottom(14))
            .into(),
        adjustments(editor, enabled, compact),
        toggle(editor, enabled, editor.ear.start() + 40, "Conversation boost"),
    ];
    if editable {
        rows.push(footer(editor, pending, compact));
    }
    rows
}

pub fn view<'a>(mac: &'a str, state: Option<&'a AdvancedUi>, compact: bool) -> Element<'a, Message> {
    let ui = state.filter(|s| s.mac == mac);
    let pending = ui.is_some_and(|ui| ui.pending);
    let loaded = ui.is_some_and(|ui| ui.loud.is_some());
    let action = if ui.is_some_and(|ui| ui.reconnecting) {
        "Reconnecting…"
    } else if pending && !loaded {
        "Loading…"
    } else if ui.is_some() {
        "Reload"
    } else {
        "Load"
    };
    let dirty = ui.is_some_and(AdvancedUi::has_edits);
    let reload = button(action)
        .on_press_maybe((!pending && !dirty).then(|| Message::AdvancedLoad(mac.to_string())));
    let reload: Element<'_, Message> = if dirty {
        tooltip(
            reload,
            text("Apply or revert your edits before reloading.").size(12),
            tooltip::Position::Bottom,
        )
        .padding(8)
        .style(container::rounded_box)
        .into()
    } else {
        reload.into()
    };
    let title = "AirPods settings";
    let detail = (!loaded)
        .then(|| "Load the equalizers and hearing protection settings from your AirPods.".into());
    let mut rows = vec![if compact && !loaded {
        stacked_row(title, detail, reload)
    } else {
        setting_row(title, detail, reload)
    }];
    if let Some(ui) = ui {
        if ui.can_reconnect() {
            let error = ui.error.as_deref().unwrap_or("The AirPods declined both settings requests.");
            let warning = Some("Reconnecting briefly interrupts AirPods audio.".into());
            let reconnect = button("Reconnect & load")
                .style(button::secondary)
                .on_press(Message::AdvancedReconnect(mac.to_string()));
            rows.push(if compact {
                stacked_row(error, warning, reconnect)
            } else {
                setting_row(error, warning, reconnect)
            });
        } else if let Some(error) = &ui.error {
            rows.push(container(text(error).size(13)).padding(16).into());
        }
        if let Some(loud) = &ui.loud {
            rows.push(match loud {
                Ok(value) => {
                    let control = toggler(*value).style(crate::ui::components::switch).size(22);
                    let control =
                        if pending { control } else { control.on_toggle(Message::AdvancedLoud) };
                    setting_row("Loud sound reduction", None, control)
                }
                Err(error) => unavailable(error),
            });
        }
    }
    let mut content = column![section("Hearing and Transparency", rows)].spacing(16);
    if let Some(ui) = ui {
        for (profile, result) in &ui.profiles {
            let title = match profile {
                Profile::Transparency => "Customize transparency",
                Profile::Hearing => "Hearing aid adjustments",
            };
            let rows = match result {
                Ok(editor) => profile_rows(editor, pending, compact),
                Err(error) => vec![unavailable(error)],
            };
            content = content.push(section(title, rows));
        }
    }
    content.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Profile::{Hearing, Transparency};

    fn snapshot(enrolled: bool) -> Snapshot {
        let mut hearing = vec![0; 104];
        hearing[..4].copy_from_slice(&[2, if enrolled { 2 } else { 0 }, 0x60, 0]);
        let mut transparency = vec![0; 104];
        transparency[52..56].copy_from_slice(&15.0f32.to_le_bytes());
        Snapshot { loud: Ok(true), transparency: Ok(transparency), hearing: Ok(hearing) }
    }

    fn loaded() -> AdvancedUi {
        let mut ui = AdvancedUi::new("00:11:22:33:44:55".into());
        ui.loaded(snapshot(true));
        ui
    }

    #[test]
    fn per_ear_drafts_link_only_new_edits_and_never_cross_profiles() {
        let mut ui = loaded();
        ui.edit(Transparency, Edit::Value(4, "10".into()));
        ui.edit(Transparency, Edit::Select(Ear::Right));
        let editor = ui.editor_mut(Transparency).unwrap();
        assert_eq!(editor.value(editor.ear.start()), Some(15.0));
        ui.edit(Transparency, Edit::Link(true));
        ui.edit(Transparency, Edit::Value(80, "62.5".into()));
        ui.edit(Transparency, Edit::Value(88, "-35".into()));
        ui.edit(Transparency, Edit::Value(100, "25".into()));
        ui.edit(Hearing, Edit::Value(52, "120".into()));
        assert_eq!(
            ui.begin_apply(Transparency),
            Some(Changes::from([
                (4, 10.0),
                (32, 62.5),
                (40, -0.35),
                (80, 62.5),
                (88, -0.35),
                (100, 0.25),
            ]))
        );
        assert!(ui.begin_apply(Hearing).is_none());
        ui.edit(Transparency, Edit::Revert);
        ui.finish_apply(Transparency, Err("Connection closed".into()));
        assert!(ui.has_edits());
        assert_eq!(ui.editor_mut(Transparency).unwrap().value(4), Some(10.0));
        ui.edit(Transparency, Edit::Revert);
        assert_eq!(ui.begin_apply(Transparency), None);
        assert_eq!(ui.begin_apply(Hearing), Some(Changes::from([(52, 120.0)])));
    }

    #[test]
    fn invalid_or_incomplete_entries_block_the_whole_batch_even_on_the_other_ear() {
        let mut ui = loaded();
        ui.edit(Transparency, Edit::Value(8, "50".into()));
        for value in ["", "-", "NaN", "inf", "101", "-1"] {
            ui.edit(Transparency, Edit::Value(4, value.into()));
            ui.edit(Transparency, Edit::Select(Ear::Right));
            assert!(ui.begin_apply(Transparency).is_none());
            assert!(!ui.pending);
        }
        ui.edit(Transparency, Edit::Value(4, "0".into()));
        assert_eq!(ui.begin_apply(Transparency), Some(Changes::from([(8, 50.0)])));
    }

    #[test]
    fn confirmed_values_become_the_revert_target_and_reload_keeps_the_selected_ear() {
        let mut ui = loaded();
        ui.edit(Transparency, Edit::Select(Ear::Right));
        ui.edit(Transparency, Edit::Value(52, "24".into()));
        assert!(ui.begin_apply(Transparency).is_some());
        let mut data = vec![0; 100];
        data[52..56].copy_from_slice(&24f32.to_le_bytes());
        ui.finish_apply(Transparency, Ok(data));
        assert!(!ui.has_edits());
        ui.edit(Transparency, Edit::Value(52, "95".into()));
        ui.edit(Transparency, Edit::Revert);
        assert_eq!(ui.editor_mut(Transparency).unwrap().value(52), Some(24.0));
        ui.loaded(snapshot(true));
        assert_eq!(ui.editor_mut(Transparency).unwrap().ear, Ear::Right);
        assert_eq!(ui.editor_mut(Transparency).unwrap().value(52), Some(15.0));
    }

    #[test]
    fn reconnect_is_explicit_and_never_discards_an_edit() {
        let mut ui = AdvancedUi::new("00:11:22:33:44:55".into());
        assert!(!ui.can_reconnect());
        ui.pending = false;
        ui.error = Some("Settings connection unavailable".into());
        assert!(ui.can_reconnect());
        for compact in [true, false] {
            let _ = view(&ui.mac, Some(&ui), compact);
        }
        ui.pending = true;
        ui.reconnecting = true;
        assert!(!ui.can_reconnect());
        ui.loaded(snapshot(true));
        assert!(!ui.reconnecting);
        assert!(!ui.can_reconnect());
        ui.edit(Transparency, Edit::Value(4, "10".into()));
        ui.error = Some("Failed to read".into());
        assert!(!ui.can_reconnect());
        ui.edit(Transparency, Edit::Revert);
        assert!(ui.can_reconnect());
        let mut data = snapshot(true);
        data.hearing = Err("Not supported".into());
        ui.loaded(data.clone());
        assert!(!ui.can_reconnect());
        data.transparency = Err("Unavailable".into());
        ui.loaded(data);
        assert!(ui.can_reconnect());
    }

    #[test]
    fn unavailable_locked_and_short_profiles_are_read_only_where_required() {
        let mut ui = loaded();
        let mut data = snapshot(false);
        data.transparency = Ok(vec![0; 100]);
        ui.loaded(data);
        ui.edit(Hearing, Edit::Value(4, "35".into()));
        ui.edit(Transparency, Edit::Value(100, "20".into()));
        assert!(!ui.has_edits());
        assert!(ui.begin_apply(Hearing).is_none());
        for compact in [true, false] {
            let _ = view(&ui.mac, Some(&ui), compact);
        }
        let mut data = snapshot(true);
        data.hearing = Err("Not supported".into());
        ui.loaded(data);
        assert!(ui.begin_apply(Hearing).is_none());
        let _ = view(&ui.mac, Some(&ui), false);
        let _ = view(&ui.mac, None, true);
    }
}
