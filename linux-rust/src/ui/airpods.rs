use crate::bluetooth::aacp::{
    AACPManager, BatteryComponent, BatteryInfo, BudSide, ControlCommandIdentifiers,
    EarDetectionStatus, HeartRateStatus,
};
use crate::bluetooth::heart_rate_store::{HeartRatePoint, HeartRateSession};
use crate::devices::enums::{AirPodsNoiseControlMode, AirPodsState, DeviceData, DeviceInformation};
use crate::ui::components::{self, battery_ring, card, chip, muted_text, section, setting_row};
use crate::ui::window::{AirPodsChange, Message};
use crate::utils::{format_local_clock, format_local_datetime, format_local_short_clock};
use iced::advanced::svg::{Handle as SvgHandle, Svg as SvgGraphic};
use iced::alignment::Vertical;
use iced::animation::Easing;
use iced::time::Instant;
use iced::widget::text::Alignment as TextAlignment;
use iced::widget::{
    Space, button, canvas, column, container, pick_list, row, text, text_input, toggler,
};
use iced::{
    Alignment, Animation, Background, Border, Color, Element, Length, Point, Rectangle, Renderer,
    Theme, mouse,
};
use log::error;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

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

/// Which physical earbuds are currently active (in the ear).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EarActivity {
    pub left: bool,
    pub right: bool,
}

impl Default for EarActivity {
    fn default() -> Self {
        Self {
            left: true,
            right: true,
        }
    }
}

/// Per-bud activity weight used when drawing the illustration: `1.0` is fully
/// active and `0.0` is the faded inactive state. Values in between are used
/// during the transition animation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EarbudVisual {
    pub left: f32,
    pub right: f32,
}

impl Default for EarbudVisual {
    fn default() -> Self {
        Self {
            left: 1.0,
            right: 1.0,
        }
    }
}

impl EarbudVisual {
    pub fn from_activity(activity: EarActivity) -> Self {
        Self {
            left: if activity.left { 1.0 } else { 0.0 },
            right: if activity.right { 1.0 } else { 0.0 },
        }
    }
}

const EARBUD_ANIMATION_DURATION: Duration = Duration::from_millis(420);

/// Tracks the fade/dip animation for both earbuds independently.
#[derive(Clone)]
pub struct EarbudAnimation {
    left: Animation<bool>,
    right: Animation<bool>,
}

impl EarbudAnimation {
    fn side(active: bool) -> Animation<bool> {
        Animation::new(active)
            .duration(EARBUD_ANIMATION_DURATION)
            .easing(Easing::EaseOutCubic)
    }

    pub fn settled(activity: EarActivity) -> Self {
        Self {
            left: Self::side(activity.left),
            right: Self::side(activity.right),
        }
    }

    pub fn retarget(&mut self, activity: EarActivity, at: Instant) {
        self.left.go_mut(activity.left, at);
        self.right.go_mut(activity.right, at);
    }

    pub fn visual(&self, at: Instant) -> EarbudVisual {
        EarbudVisual {
            left: self.left.interpolate(0.0, 1.0, at),
            right: self.right.interpolate(0.0, 1.0, at),
        }
    }

    pub fn is_animating(&self, at: Instant) -> bool {
        self.left.is_animating(at) || self.right.is_animating(at)
    }
}

fn ear_status_label(status: EarDetectionStatus) -> &'static str {
    match status {
        EarDetectionStatus::InEar => "in ear",
        EarDetectionStatus::OutOfEar => "out of ear",
        EarDetectionStatus::InCase => "in case",
        EarDetectionStatus::Disconnected => "disconnected",
    }
}

/// Resolves the primary-first ear status list into physical left and right buds.
fn split_ear_status(
    status: &[EarDetectionStatus],
    primary: Option<BudSide>,
) -> (Option<EarDetectionStatus>, Option<EarDetectionStatus>) {
    let primary_left = !matches!(primary, Some(BudSide::Right));
    let mut left = None;
    let mut right = None;
    if let Some(&first) = status.first() {
        if primary_left {
            left = Some(first);
        } else {
            right = Some(first);
        }
    }
    if let Some(&second) = status.get(1) {
        if primary_left {
            right = Some(second);
        } else {
            left = Some(second);
        }
    }
    (left, right)
}

fn activity_for_sides(
    left: Option<EarDetectionStatus>,
    right: Option<EarDetectionStatus>,
) -> EarActivity {
    if left.is_none() && right.is_none() {
        return EarActivity::default();
    }
    EarActivity {
        left: left == Some(EarDetectionStatus::InEar),
        right: right == Some(EarDetectionStatus::InEar),
    }
}

/// Physical left/right ear activity derived from the primary-first status list.
pub fn ear_activity(status: &[EarDetectionStatus], primary: Option<BudSide>) -> EarActivity {
    let (left, right) = split_ear_status(status, primary);
    activity_for_sides(left, right)
}

/// Describes the ear placement for the hero chip and the active-state target
/// for each earbud illustration.
fn ear_summary(status: &[EarDetectionStatus], primary: Option<BudSide>) -> (String, EarActivity) {
    let (left, right) = split_ear_status(status, primary);
    let activity = activity_for_sides(left, right);
    let summary = match (left, right) {
        (Some(EarDetectionStatus::InEar), Some(EarDetectionStatus::InEar)) => {
            "both in ear".to_string()
        }
        (Some(EarDetectionStatus::InEar), Some(other)) => {
            format!("left in ear, right {}", ear_status_label(other))
        }
        (Some(other), Some(EarDetectionStatus::InEar)) => {
            format!("right in ear, left {}", ear_status_label(other))
        }
        (Some(EarDetectionStatus::InCase), Some(EarDetectionStatus::InCase)) => {
            "in case".to_string()
        }
        (Some(a), Some(b)) if a == b => format!("both {}", ear_status_label(a)),
        (Some(a), Some(b)) => {
            format!("left {}, right {}", ear_status_label(a), ear_status_label(b))
        }
        (Some(a), None) => format!("left {}", ear_status_label(a)),
        (None, Some(b)) => format!("right {}", ear_status_label(b)),
        (None, None) => String::new(),
    };
    (summary, activity)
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

static LEFT_EARBUD: LazyLock<SvgHandle> = LazyLock::new(|| {
    SvgHandle::from_memory(include_bytes!("../../assets/earbud-left.svg").as_slice())
});

static RIGHT_EARBUD: LazyLock<SvgHandle> = LazyLock::new(|| {
    SvgHandle::from_memory(include_bytes!("../../assets/earbud-right.svg").as_slice())
});

const EARBUD_FADED_OPACITY: f32 = 0.22;

struct EarbudCanvas {
    visual: EarbudVisual,
}

fn draw_earbud(
    frame: &mut canvas::Frame,
    handle: &SvgHandle,
    weight: f32,
    left: bool,
    size: iced::Size,
) {
    let weight = weight.clamp(0.0, 1.0);
    let opacity = EARBUD_FADED_OPACITY + (1.0 - EARBUD_FADED_OPACITY) * weight;
    // The inactive bud sinks slightly and shrinks as it fades out of the
    // active state; the active bud remains in its original position.
    let scale = 0.95 + 0.05 * weight;
    let dip = (1.0 - weight) * size.height * 0.045;
    let (pivot_x, direction) = if left {
        (79.0 / 300.0, -1.0)
    } else {
        (221.0 / 300.0, 1.0)
    };
    let pivot = Point::new(size.width * pivot_x, size.height * 0.5);
    let rotation = (1.0 - weight) * direction * 0.045;

    frame.with_save(|frame| {
        frame.translate(iced::Vector::new(pivot.x, pivot.y + dip));
        frame.rotate(iced::Radians(rotation));
        frame.scale(scale);
        frame.translate(iced::Vector::new(-pivot.x, -pivot.y));
        frame.draw_svg(
            Rectangle::new(Point::ORIGIN, size),
            SvgGraphic::new(handle.clone()).opacity(opacity),
        );
    });
}

impl<M> canvas::Program<M> for EarbudCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let size = bounds.size();
        draw_earbud(
            &mut frame,
            &LEFT_EARBUD,
            self.visual.left,
            true,
            size,
        );
        draw_earbud(
            &mut frame,
            &RIGHT_EARBUD,
            self.visual.right,
            false,
            size,
        );
        vec![frame.into_geometry()]
    }
}

fn earbud_art<'a>(visual: EarbudVisual, width: u32) -> Element<'a, Message> {
    canvas(EarbudCanvas { visual })
        .width(Length::Fixed(width as f32))
        .height(Length::Fixed(width as f32 * 3.0 / 5.0))
        .into()
}

fn hero<'a>(
    state: &'a AirPodsState,
    last_case: Option<(BatteryInfo, String)>,
    compact: bool,
    earbuds: EarbudVisual,
) -> Element<'a, Message> {
    let (ear, _) = ear_summary(&state.ear_status, state.primary_bud);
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
            earbud_art(earbuds, if compact { 144 } else { 184 })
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

/// Which readings the heart-rate graph shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeartRateHistorySelection {
    #[default]
    Live,
    Session(i64),
}

/// One entry in the heart-rate history picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeartRateChoice {
    pub selection: HeartRateHistorySelection,
    pub label: String,
}

impl Display for HeartRateChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// State and result message for the CSV export controls.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeartRateExportView<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub pending: bool,
    pub status: Option<&'a Result<String, String>>,
}

/// The data the heart-rate card needs for its live and historical graphs.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeartRateView<'a> {
    pub live: &'a [HeartRatePoint],
    pub sessions: &'a [HeartRateSession],
    pub selection: HeartRateHistorySelection,
    pub history: &'a [HeartRatePoint],
    pub export: HeartRateExportView<'a>,
}

pub const MAX_LIVE_GRAPH_POINTS: usize = 60;
const MIN_GRAPH_BPM_SPAN: f32 = 20.0;

fn format_session_length(started_at_ms: i64, ended_at_ms: i64) -> String {
    let minutes = (((ended_at_ms - started_at_ms).max(0) as f64) / 60_000.0)
        .round()
        .max(1.0) as u64;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        let hours = minutes / 60;
        let mins = minutes % 60;
        if mins == 0 {
            format!("{hours} h")
        } else {
            format!("{hours} h {mins} min")
        }
    }
}

fn session_label(session: &HeartRateSession) -> String {
    format!(
        "{} · {} · avg {} bpm",
        format_local_datetime(session.started_at_ms),
        format_session_length(session.started_at_ms, session.ended_at_ms),
        session.avg_bpm
    )
}

/// Geometry shared by the graph's drawing and hover hit-testing.
struct GraphGeometry {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    lower: f32,
    span: f32,
    slots: usize,
}

impl GraphGeometry {
    fn new(width: f32, height: f32, points: &[HeartRatePoint], live: bool) -> Option<Self> {
        if points.is_empty() || width <= 0.0 || height <= 0.0 {
            return None;
        }
        let min = points.iter().map(|p| p.bpm).min()? as f32;
        let max = points.iter().map(|p| p.bpm).max()? as f32;
        let span = ((max - min).max(MIN_GRAPH_BPM_SPAN)).max(1.0);
        let lower = (min + max) / 2.0 - span / 2.0;
        let left = 34.0;
        let right = (width - 8.0).max(left + 1.0);
        let top = 8.0;
        let bottom = (height - 20.0).max(top + 1.0);
        Some(Self {
            left,
            right,
            top,
            bottom,
            lower,
            span,
            slots: if live { MAX_LIVE_GRAPH_POINTS } else { points.len() },
        })
    }

    fn step(&self) -> f32 {
        if self.slots > 1 {
            (self.right - self.left) / (self.slots.saturating_sub(1)) as f32
        } else {
            0.0
        }
    }

    fn x_for(&self, index: usize, count: usize, live: bool) -> f32 {
        if live {
            let step = self.step();
            self.right - step * (count.saturating_sub(1) as f32 - index as f32)
        } else if count <= 1 {
            (self.left + self.right) / 2.0
        } else {
            self.left + (self.right - self.left) * index as f32 / (count - 1) as f32
        }
    }

    fn y_for(&self, bpm: u16) -> f32 {
        let fraction = ((bpm as f32 - self.lower) / self.span).clamp(0.0, 1.0);
        self.bottom - fraction * (self.bottom - self.top)
    }

    fn point(&self, index: usize, count: usize, live: bool, bpm: u16) -> Point {
        Point::new(self.x_for(index, count, live), self.y_for(bpm))
    }

    fn nearest_index(&self, x: f32, count: usize, live: bool) -> Option<usize> {
        if count == 0 {
            return None;
        }
        let step = self.step();
        if step <= 0.0 {
            return Some(0);
        }
        let x0 = self.x_for(0, count, live);
        let index = ((x - x0) / step).round();
        if !index.is_finite() {
            return None;
        }
        Some((index as isize).clamp(0, count.saturating_sub(1) as isize) as usize)
    }
}

struct HeartRateGraph<'a> {
    points: &'a [HeartRatePoint],
    live: bool,
}

#[derive(Default)]
struct HeartRateGraphState {
    hover: Option<usize>,
}

impl<M> canvas::Program<M> for HeartRateGraph<'_> {
    type State = HeartRateGraphState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        match event {
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let hover = cursor.position_in(bounds).and_then(|position| {
                    let geometry =
                        GraphGeometry::new(bounds.width, bounds.height, self.points, self.live)?;
                    geometry.nearest_index(position.x, self.points.len(), self.live)
                });
                if hover != state.hover {
                    state.hover = hover;
                    Some(canvas::Action::request_redraw())
                } else {
                    None
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorLeft) => {
                if state.hover.take().is_some() {
                    Some(canvas::Action::request_redraw())
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let palette = theme.extended_palette();
        let accent = palette.primary.base.color;
        let text_color = palette.background.base.text;
        let guide = text_color.scale_alpha(0.24);
        let muted = text_color.scale_alpha(0.58);
        let font = components::bold();

        let Some(geometry) = GraphGeometry::new(bounds.width, bounds.height, self.points, self.live)
        else {
            frame.fill_text(canvas::Text {
                content: "No readings yet".to_string(),
                position: Point::new(bounds.width / 2.0, bounds.height / 2.0),
                max_width: bounds.width,
                color: muted,
                size: 13.0.into(),
                font,
                align_x: TextAlignment::Center,
                align_y: Vertical::Center,
                ..canvas::Text::default()
            });
            return vec![frame.into_geometry()];
        };

        for fraction in [0.0, 0.5, 1.0] {
            let y = geometry.bottom - fraction * (geometry.bottom - geometry.top);
            frame.stroke(
                &canvas::Path::line(
                    Point::new(geometry.left, y),
                    Point::new(geometry.right, y),
                ),
                canvas::Stroke::default()
                    .with_width(1.0)
                    .with_color(guide.scale_alpha(0.65)),
            );
            let value = geometry.lower + fraction * geometry.span;
            frame.fill_text(canvas::Text {
                content: format!("{:.0}", value.round()),
                position: Point::new(geometry.left - 6.0, y),
                max_width: 30.0,
                color: muted,
                size: 10.0.into(),
                font,
                align_x: TextAlignment::Right,
                align_y: Vertical::Center,
                ..canvas::Text::default()
            });
        }

        let count = self.points.len();
        let step = geometry.step();
        let draw_bars = step >= 3.0;
        for (index, point) in self.points.iter().enumerate() {
            let x = geometry.x_for(index, count, self.live);
            let y = geometry.y_for(point.bpm);
            if draw_bars {
                frame.stroke(
                    &canvas::Path::line(
                        Point::new(x, geometry.bottom),
                        Point::new(x, y),
                    ),
                    canvas::Stroke::default()
                        .with_width(1.0)
                        .with_color(accent.scale_alpha(0.18)),
                );
            }
        }

        if count > 1 {
            let line = canvas::Path::new(|builder| {
                for (index, point) in self.points.iter().enumerate() {
                    let p = geometry.point(index, count, self.live, point.bpm);
                    if index == 0 {
                        builder.move_to(p);
                    } else {
                        builder.line_to(p);
                    }
                }
            });
            frame.stroke(
                &line,
                canvas::Stroke::default()
                    .with_width(2.0)
                    .with_color(accent)
                    .with_line_join(canvas::LineJoin::Round)
                    .with_line_cap(canvas::LineCap::Round),
            );
        }

        let last_index = count - 1;
        let last = self.points[last_index];
        let last_point = geometry.point(last_index, count, self.live, last.bpm);
        frame.fill(
            &canvas::Path::circle(last_point, 4.5),
            accent,
        );

        // Time labels under the plot.
        let left_label = if self.live {
            "60 s ago".to_string()
        } else {
            format_local_short_clock(self.points[0].ts_ms)
        };
        let right_label = if self.live {
            "now".to_string()
        } else {
            format_local_short_clock(last.ts_ms)
        };
        frame.fill_text(canvas::Text {
            content: left_label,
            position: Point::new(geometry.left, geometry.bottom + 5.0),
            max_width: 100.0,
            color: muted,
            size: 10.0.into(),
            font,
            align_x: TextAlignment::Left,
            align_y: Vertical::Top,
            ..canvas::Text::default()
        });
        frame.fill_text(canvas::Text {
            content: right_label,
            position: Point::new(geometry.right, geometry.bottom + 5.0),
            max_width: 100.0,
            color: muted,
            size: 10.0.into(),
            font,
            align_x: TextAlignment::Right,
            align_y: Vertical::Top,
            ..canvas::Text::default()
        });

        if let Some(index) = state.hover
            && index < count
        {
            let point = self.points[index];
            let p = geometry.point(index, count, self.live, point.bpm);
            frame.stroke(
                &canvas::Path::line(
                    Point::new(p.x, geometry.top),
                    Point::new(p.x, geometry.bottom),
                ),
                canvas::Stroke::default()
                    .with_width(1.0)
                    .with_color(accent.scale_alpha(0.65)),
            );
            frame.fill(&canvas::Path::circle(p, 7.5), accent);
            frame.fill(&canvas::Path::circle(p, 4.0), palette.background.base.color);

            let label = format!("{} bpm · {}", point.bpm, format_local_clock(point.ts_ms));
            let label_width = label.chars().count() as f32 * 6.2 + 14.0;
            let label_height = 21.0;
            let label_x = (p.x - label_width / 2.0).clamp(2.0, (bounds.width - label_width - 2.0).max(2.0));
            let label_y = if p.y - geometry.top > 28.0 {
                p.y - 27.0
            } else {
                (p.y + 10.0).min(bounds.height - label_height - 2.0)
            };
            let card_bg = palette.background.weak.color;
            frame.fill_rectangle(
                Point::new(label_x, label_y),
                iced::Size::new(label_width, label_height),
                card_bg,
            );
            frame.stroke_rectangle(
                Point::new(label_x, label_y),
                iced::Size::new(label_width, label_height),
                canvas::Stroke::default().with_width(1.0).with_color(guide),
            );
            frame.fill_text(canvas::Text {
                content: label,
                position: Point::new(label_x + 7.0, label_y + label_height / 2.0),
                max_width: label_width,
                color: text_color,
                size: 11.0.into(),
                font,
                align_x: TextAlignment::Left,
                align_y: Vertical::Center,
                ..canvas::Text::default()
            });
        }

        vec![frame.into_geometry()]
    }
}

/// The AirPods overview page.
pub fn airpods_view<'a>(
    mac: &'a str,
    devices_list: &HashMap<String, DeviceData>,
    state: &'a AirPodsState,
    earbuds: EarbudVisual,
    pane: Pane,
    about_expanded: bool,
    last_case: Option<(BatteryInfo, String)>,
    compact: bool,
    advanced: Option<&'a crate::ui::advanced::AdvancedUi>,
    general_message: Option<&'a str>,
    hearing_confirm: bool,
    heart_rate: HeartRateView<'a>,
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

    let heart_rate_card = heart_rate_section(mac, state, &heart_rate, compact);
    let about = about_section(mac, devices_list, state, about_expanded);

    column![
        hero(state, last_case, compact, earbuds),
        noise_control,
        audio,
        heart_rate_card,
        about,
        Space::new().height(12)
    ]
    .spacing(18)
    .padding(padding)
    .into()
}

fn heart_rate_section<'a>(
    mac: &'a str,
    state: &AirPodsState,
    heart_rate: &HeartRateView<'a>,
    compact: bool,
) -> Element<'a, Message> {
    let enabled = !matches!(state.heart_rate, HeartRateStatus::Inactive);
    let subtitle = match state.heart_rate {
        HeartRateStatus::Inactive => "Off. Turn on to stream from supported AirPods.".to_string(),
        HeartRateStatus::Waiting => "Waiting for a reading…".to_string(),
        HeartRateStatus::Active(_) => "Live · recordings are saved automatically".to_string(),
    };
    let mut control = row![].spacing(12).align_y(Alignment::Center);
    if let HeartRateStatus::Active(bpm) = state.heart_rate {
        control = control.push(
            row![
                text(bpm.to_string()).size(24).font(components::bold()),
                text("BPM").size(12).style(muted_text),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    }
    control = control.push(
        toggler(enabled)
            .style(crate::ui::components::switch)
            .on_toggle(move |value| Message::HeartRateSet(mac.to_string(), value))
            .size(22),
    );

    let selected_session = match heart_rate.selection {
        HeartRateHistorySelection::Session(id) => {
            heart_rate.sessions.iter().find(|session| session.id == id)
        }
        HeartRateHistorySelection::Live => None,
    };
    let live = matches!(heart_rate.selection, HeartRateHistorySelection::Live);
    let points = if live {
        heart_rate.live
    } else {
        heart_rate.history
    };

    let caption = if live {
        if let Some((min, avg, max)) = bpm_stats(points) {
            format!(
                "Last {} readings · min {} · avg {} · max {} bpm",
                points.len(),
                min,
                avg,
                max
            )
        } else {
            "No readings yet".to_string()
        }
    } else if let Some(session) = selected_session {
        format!(
            "{} readings · min {} · avg {} · max {} bpm",
            session.count, session.min_bpm, session.avg_bpm, session.max_bpm
        )
    } else if let Some((min, avg, max)) = bpm_stats(points) {
        format!(
            "{} readings · min {} · avg {} · max {} bpm",
            points.len(),
            min,
            avg,
            max
        )
    } else {
        "No readings yet".to_string()
    };

    let mut choices = vec![HeartRateChoice {
        selection: HeartRateHistorySelection::Live,
        label: "Live — last minute".to_string(),
    }];
    choices.extend(heart_rate.sessions.iter().map(|session| HeartRateChoice {
        selection: HeartRateHistorySelection::Session(session.id),
        label: session_label(session),
    }));
    let selected = choices
        .iter()
        .find(|choice| choice.selection == heart_rate.selection)
        .cloned()
        .or_else(|| choices.first().cloned());
    let picker = pick_list(choices, selected, |choice: HeartRateChoice| {
            Message::HeartRateHistorySelected(choice.selection)
        })
        .on_open(Message::HeartRateHistoryRefresh)
        .width(Length::Fill)
        .text_size(13)
        .padding([7, 10])
        .style(|theme: &Theme, status| {
            let palette = theme.extended_palette();
            let is_dark = palette.is_dark;
            let border_color = if matches!(status, pick_list::Status::Opened { .. }) {
                palette.primary.base.color
            } else {
                palette.background.base.text.scale_alpha(0.14)
            };
            pick_list::Style {
                text_color: palette.background.base.text,
                placeholder_color: components::muted(theme),
                handle_color: components::muted(theme),
                background: Background::Color(if is_dark {
                    iced::color!(0x2c2c2f)
                } else {
                    Color::WHITE
                }),
                border: Border::default().rounded(8).width(1).color(border_color),
            }
        });

    let graph = canvas(HeartRateGraph { points, live })
        .width(Length::Fill)
        .height(Length::Fixed(150.0));

    let graph_panel = container(
        column![
            picker,
            text(caption).size(12).style(muted_text),
            graph,
        ]
        .spacing(8),
    )
    .padding([12, 16]);

    let export_field = |label: &'a str,
                        placeholder: &'a str,
                        value: &'a str,
                        on_input: fn(String) -> Message|
     -> Element<'a, Message> {
        column![
            text(label).size(12).style(muted_text),
            text_input(placeholder, value)
                .on_input(on_input)
                .padding([8, 10])
                .size(13)
                .width(Length::Fill)
                .style(|theme: &Theme, status| {
                    let p = theme.extended_palette();
                    let mut style = text_input::default(theme, status);
                    style.background = Background::Color(if p.is_dark {
                        iced::color!(0x2c2c2f)
                    } else {
                        Color::WHITE
                    });
                    style.border = Border::default()
                        .rounded(8)
                        .width(1)
                        .color(if matches!(status, text_input::Status::Focused { .. }) {
                            p.primary.base.color
                        } else {
                            p.background.base.text.scale_alpha(0.14)
                        });
                    style
                }),
        ]
        .spacing(4)
        .width(Length::Fill)
        .into()
    };
    let from_field = export_field(
        "From (local)",
        "Earliest",
        heart_rate.export.from,
        Message::HeartRateExportFromChanged,
    );
    let to_field = export_field(
        "To (local)",
        "Latest",
        heart_rate.export.to,
        Message::HeartRateExportToChanged,
    );
    let fields: Element<'a, Message> = if compact {
        column![from_field, to_field].spacing(8).into()
    } else {
        row![from_field, to_field].spacing(10).into()
    };
    let export_button = button(
        text(if heart_rate.export.pending {
            "Exporting…"
        } else {
            "Export CSV"
        })
        .size(13)
        .align_x(TextAlignment::Center),
    )
    .padding([8, 16])
    .style(|theme: &Theme, status| {
        let p = theme.extended_palette();
        button::Style {
            background: Some(Background::Color(match status {
                button::Status::Hovered => p.primary.strong.color,
                button::Status::Disabled => p.primary.weak.color,
                _ => p.primary.base.color,
            })),
            text_color: p.primary.base.text,
            border: Border::default().rounded(10),
            ..Default::default()
        }
    })
    .on_press_maybe((!heart_rate.export.pending).then_some(Message::HeartRateExport));

    let mut export_content = column![
        text("Export CSV").size(15),
        text(
            "Choose a local time range in YYYY-MM-DD HH:MM format. Leave a field blank for no limit; the end minute is included. Files are saved to Downloads."
        )
        .size(12)
        .style(muted_text)
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        fields,
        export_button,
    ]
    .spacing(8);
    if let Some(status) = heart_rate.export.status {
        let (message, success) = match status {
            Ok(message) => (message.as_str(), true),
            Err(message) => (message.as_str(), false),
        };
        export_content = export_content.push(
            text(message.to_string())
                .size(12)
                .width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                .style(move |theme: &Theme| iced::widget::text::Style {
                    color: Some(if success {
                        theme.extended_palette().success.base.color
                    } else {
                        theme.extended_palette().danger.base.color
                    }),
                }),
        );
    }
    let export_panel = container(export_content).padding([12, 16]);

    section(
        "Heart rate",
        vec![
            setting_row("Heart rate monitoring", Some(subtitle), control),
            graph_panel.into(),
            export_panel.into(),
        ],
    )
}

fn bpm_stats(points: &[HeartRatePoint]) -> Option<(u16, u16, u16)> {
    if points.is_empty() {
        return None;
    }
    let min = points.iter().map(|p| p.bpm).min()?;
    let max = points.iter().map(|p| p.bpm).max()?;
    let sum: u32 = points.iter().map(|p| p.bpm as u32).sum();
    let avg = (sum as f64 / points.len() as f64).round() as u16;
    Some((min, avg, max))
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
            primary_bud: None,
            heart_rate: HeartRateStatus::Inactive,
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

    #[test]
    fn graph_geometry_handles_single_and_many_points() {
        let points = [
            HeartRatePoint { ts_ms: 1_000, bpm: 70 },
            HeartRatePoint { ts_ms: 2_000, bpm: 80 },
        ];
        let geometry = GraphGeometry::new(400.0, 150.0, &points, true).unwrap();
        assert_eq!(geometry.nearest_index(geometry.right, 2, true), Some(1));
        assert_eq!(geometry.nearest_index(geometry.left, 2, true), Some(0));
        assert!(GraphGeometry::new(400.0, 150.0, &[], true).is_none());
        let one = GraphGeometry::new(400.0, 150.0, &points[..1], false).unwrap();
        assert_eq!(one.nearest_index(200.0, 1, false), Some(0));
    }

    #[test]
    fn session_label_formats_duration() {
        let session = HeartRateSession {
            id: 1,
            device: "AA:BB:CC:DD:EE:FF".into(),
            started_at_ms: 1_700_000_000_000,
            ended_at_ms: 1_700_000_000_000 + 65 * 60_000,
            count: 100,
            min_bpm: 60,
            avg_bpm: 72,
            max_bpm: 90,
        };
        let label = session_label(&session);
        assert!(label.contains("1 h 5 min"));
        assert!(label.contains("avg 72 bpm"));
    }

    #[test]
    fn graph_view_builds_for_history_and_live() {
        let devices = HashMap::new();
        let points = [
            HeartRatePoint { ts_ms: 1_000, bpm: 70 },
            HeartRatePoint { ts_ms: 2_000, bpm: 80 },
        ];
        let session = HeartRateSession {
            id: 7,
            device: "AA:BB:CC:DD:EE:FF".into(),
            started_at_ms: 1_000,
            ended_at_ms: 2_000,
            count: 2,
            min_bpm: 70,
            avg_bpm: 75,
            max_bpm: 80,
        };
        let st = state(vec![], vec![]);
        let export_ok: Result<String, String> = Ok("Exported 2 readings".into());
        let export_err: Result<String, String> = Err("Invalid From time".into());
        for selection in [HeartRateHistorySelection::Live, HeartRateHistorySelection::Session(7)] {
            for status in [None, Some(&export_ok), Some(&export_err)] {
                let view = HeartRateView {
                    live: &points,
                    sessions: &[session.clone()],
                    selection,
                    history: &points,
                    export: HeartRateExportView {
                        from: "2026-12-16 07:00",
                        to: "2026-12-16 08:00",
                        pending: false,
                        status,
                    },
                };
                let _: Element<'_, Message> = airpods_view(
                    "AA:BB:CC:DD:EE:FF",
                    &devices,
                    &st,
                    EarbudVisual { left: 1.0, right: 0.4 },
                    Pane::Audio,
                    false,
                    None,
                    false,
                    None,
                    None,
                    false,
                    view,
                );
            }
        }
    }

    /// Building every variant of the page must not panic (release builds abort).
    #[test]
    fn view_builds_for_all_kinds_of_state() {
        use crate::bluetooth::aacp::BatteryStatus::*;
        let devices = HashMap::new();
        let last_case = bat(BatteryComponent::Case, 40, Disconnected);
        let mut waiting = state(vec![], vec![]);
        waiting.heart_rate = HeartRateStatus::Waiting;
        let mut active = state(vec![], vec![]);
        active.heart_rate = HeartRateStatus::Active(72);
        active.primary_bud = Some(BudSide::Right);
        let states = [
            state(vec![], vec![]),
            waiting,
            active,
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
                        EarbudVisual::default(),
                        Pane::Audio,
                        about,
                        Some((last_case.clone(), "2 h ago".into())),
                        compact,
                        None,
                        None,
                        false,
                        HeartRateView::default(),
                    );
                    for pane in [Pane::Audio, Pane::Controls, Pane::Hearing] {
                        let _ = airpods_view(
                            "AA:BB:CC:DD:EE:FF",
                            &devices,
                            st,
                            EarbudVisual::default(),
                            pane,
                            about,
                            None,
                            compact,
                            None,
                            None,
                            false,
                            HeartRateView::default(),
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
    fn summarizes_ear_status_and_activity() {
        let both = EarActivity { left: true, right: true };
        let left_only = EarActivity { left: true, right: false };
        let right_only = EarActivity { left: false, right: true };
        let neither = EarActivity { left: false, right: false };
        assert_eq!(
            ear_summary(&[InEar, InEar], None),
            ("both in ear".to_string(), both)
        );
        assert_eq!(
            ear_summary(&[InEar, InCase], Some(BudSide::Left)),
            ("left in ear, right in case".to_string(), left_only)
        );
        assert_eq!(
            ear_summary(&[InEar, InCase], Some(BudSide::Right)),
            ("right in ear, left in case".to_string(), right_only)
        );
        assert_eq!(
            ear_summary(&[OutOfEar, InEar], None),
            ("right in ear, left out of ear".to_string(), right_only)
        );
        assert_eq!(
            ear_summary(&[InCase, InCase], None),
            ("in case".to_string(), neither)
        );
        assert_eq!(
            ear_summary(&[OutOfEar, InCase], None),
            ("left out of ear, right in case".to_string(), neither)
        );
        assert_eq!(
            ear_summary(&[OutOfEar, OutOfEar], None),
            ("both out of ear".to_string(), neither)
        );
        assert_eq!(ear_summary(&[], None), (String::new(), both));
        assert_eq!(ear_activity(&[InEar, InCase], Some(BudSide::Left)), left_only);
    }

    #[test]
    fn earbud_art_assets_are_valid_svgs() {
        for bytes in [
            include_bytes!("../../assets/earbuds.svg").as_slice(),
            include_bytes!("../../assets/earbud-left.svg").as_slice(),
            include_bytes!("../../assets/earbud-right.svg").as_slice(),
        ] {
            assert!(std::str::from_utf8(bytes).unwrap().contains("<svg"));
        }
        let left = std::str::from_utf8(include_bytes!("../../assets/earbud-left.svg")).unwrap();
        let right = std::str::from_utf8(include_bytes!("../../assets/earbud-right.svg")).unwrap();
        assert_eq!(left.matches("<use ").count(), 1);
        assert_eq!(right.matches("<use ").count(), 1);
        assert!(right.contains("scale(-1 1)"));
    }

    #[test]
    fn earbud_animation_eases_between_active_states() {
        let start = Instant::now();
        let both = EarActivity { left: true, right: true };
        let left_only = EarActivity { left: true, right: false };
        let mut animation = EarbudAnimation::settled(both);
        let initial = animation.visual(start);
        assert!((initial.left - 1.0).abs() < 0.001);
        assert!((initial.right - 1.0).abs() < 0.001);
        assert!(!animation.is_animating(start));

        animation.retarget(left_only, start);
        assert!(animation.is_animating(start));
        let mid_time = start + EARBUD_ANIMATION_DURATION / 2;
        let mid = animation.visual(mid_time);
        assert!((mid.left - 1.0).abs() < 0.001);
        assert!(mid.right > 0.0 && mid.right < 1.0);

        let end_time = start + EARBUD_ANIMATION_DURATION;
        let end = animation.visual(end_time);
        assert!((end.left - 1.0).abs() < 0.001);
        assert!(end.right.abs() < 0.001);
        assert!(!animation.is_animating(end_time));

        // Re-entering mid-transition continues from the current fade value.
        animation.retarget(both, mid_time);
        let resumed = animation.visual(mid_time);
        assert!((resumed.right - mid.right).abs() < 0.05);
        let back = animation.visual(mid_time + EARBUD_ANIMATION_DURATION);
        assert!((back.right - 1.0).abs() < 0.001);
    }
}
