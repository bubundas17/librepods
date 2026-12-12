//! Reusable UI building blocks: cards, setting rows, segmented buttons, chips,
//! battery rings, page headers and sidebar items.
//!
//! The layout (sidebar with app header and status footer, overview "hero" card
//! with battery rings, grouped settings cards, segmented controls) is inspired by
//! the MousePods desktop app by Matteo Gaudioso (https://github.com/starman-tech/mousepods).
//! No MousePods code is used.

use crate::bluetooth::aacp::{BatteryInfo, BatteryStatus};
use iced::font::Weight;
use iced::widget::{Space, button, canvas, column, container, row, rule, stack, text};
use iced::{
    Alignment, Background, Border, Color, Element, Font, Length, Point, Radians, Rectangle, Renderer,
    Theme, mouse,
};

pub const RADIUS: f32 = 16.0;

pub fn appearance(dark: bool) -> Theme {
    let mut palette = if dark { Theme::Dark } else { Theme::Light }.palette();
    palette.background = if dark { iced::color!(0x141416) } else { iced::color!(0xf3f4f8) };
    palette.text = if dark { iced::color!(0xf5f5f7) } else { iced::color!(0x1d1d1f) };
    palette.primary = if dark { iced::color!(0x399aff) } else { iced::color!(0x006de3) };
    palette.success = iced::color!(0x30c65e);
    Theme::custom(if dark { "Graphite" } else { "Cloud" }, palette)
}

pub fn switch(theme: &Theme, status: iced::widget::toggler::Status) -> iced::widget::toggler::Style {
    use iced::widget::toggler::{self, Status};
    let mut style = toggler::default(theme, status);
    let (on, alpha) = match status {
        Status::Disabled { is_toggled } => (is_toggled, 0.48),
        Status::Active { is_toggled } | Status::Hovered { is_toggled } => (is_toggled, 1.0),
    };
    let track = if on {
        iced::color!(0x30c65e)
    } else if theme.extended_palette().is_dark {
        iced::color!(0x55555a)
    } else {
        iced::color!(0xcccdd3)
    };
    style.background = track.scale_alpha(alpha).into();
    style.foreground = Color::WHITE.scale_alpha(alpha).into();
    style.padding_ratio = 0.09;
    style
}

fn surface(theme: &Theme) -> Color {
    match theme.to_string().as_str() {
        "Cloud" => Color::WHITE,
        "Graphite" => iced::color!(0x242426),
        _ => theme.extended_palette().background.weak.color,
    }
}

/// Monochrome SVGs use the current theme and need no symbol font.
pub mod glyph {
    use iced::{
        Theme,
        widget::{Svg, svg},
    };

    pub type Symbol = &'static [u8];
    pub const AIRPODS: Symbol = include_bytes!("../../assets/icons/earbuds.svg");
    pub const HEADPHONES: Symbol = include_bytes!("../../assets/icons/headphones.svg");
    pub const GEAR: Symbol = include_bytes!("../../assets/icons/settings.svg");
    pub const BOLT: Symbol = include_bytes!("../../assets/icons/charge.svg");
    pub const PAIR: Symbol = include_bytes!("../../assets/icons/pair.svg");
    pub const WARNING: Symbol = include_bytes!("../../assets/icons/warning.svg");

    pub fn icon<'a>(source: Symbol, size: u32) -> Svg<'a> {
        svg(svg::Handle::from_memory(source)).width(size).height(size).style(move |theme: &Theme, _| {
            let palette = theme.extended_palette();
            let color = match source {
                WARNING => palette.warning.strong.color,
                BOLT => palette.success.strong.color,
                AIRPODS if size > 24 => palette.primary.base.color,
                _ => palette.background.base.text,
            };
            svg::Style { color: Some(color) }
        })
    }
}

pub fn font(weight: Weight) -> Font {
    Font { weight, ..Font::with_name("SF Pro Text") }
}

/// Emphasis font. The bundled SF Pro is a single static Regular (400) face, so
/// asking for Semibold/Bold makes the text engine substitute another family
/// (wrong-looking digits in the battery rings). Stay on the shipped weight and
/// get emphasis from size and color instead.
pub fn bold() -> Font {
    font(Weight::Normal)
}

/// Secondary text color.
pub fn muted(theme: &Theme) -> Color {
    theme.extended_palette().background.base.text.scale_alpha(0.62)
}

pub fn muted_text(theme: &Theme) -> text::Style {
    text::Style { color: Some(muted(theme)) }
}

pub fn card_style(theme: &Theme) -> container::Style {
    let p = theme.extended_palette();
    container::Style::default()
        .background(surface(theme))
        .border(
            Border::default().rounded(RADIUS).width(1).color(p.background.base.text.scale_alpha(0.055)),
        )
        .color(p.background.weak.text)
}

pub fn card<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> container::Container<'a, M> {
    container(content).style(card_style).width(Length::Fill)
}

fn divider<'a, M: 'a>() -> Element<'a, M> {
    rule::horizontal(1)
        .style(|theme: &Theme| rule::Style {
            color: theme.extended_palette().background.base.text.scale_alpha(0.08),
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        })
        .into()
}

/// A titled group of rows inside one card, separated by thin dividers.
pub fn section<'a, M: 'a>(title: &'a str, rows: Vec<Element<'a, M>>) -> Element<'a, M> {
    let mut body = column![];
    let count = rows.len();
    for (i, r) in rows.into_iter().enumerate() {
        body = body.push(r);
        if i + 1 < count {
            body = body.push(divider());
        }
    }
    column![container(text(title).size(14).style(muted_text)).padding([0, 10]), card(body)]
        .spacing(8)
        .into()
}

/// Title + optional subtitle on the left, a control on the right.
pub fn setting_row<'a, M: 'a>(
    title: impl text::IntoFragment<'a>,
    subtitle: Option<String>,
    control: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    let mut labels = column![text(title).size(15)].spacing(2).width(Length::Fill);
    if let Some(sub) = subtitle {
        labels = labels.push(text(sub).size(12).style(muted_text));
    }
    row![labels, control.into()].spacing(16).align_y(Alignment::Center).padding([12, 16]).into()
}

/// Like [`setting_row`], but with the control under the labels; used for wide
/// controls in narrow windows.
pub fn stacked_row<'a, M: 'a>(
    title: impl text::IntoFragment<'a>,
    subtitle: Option<String>,
    control: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    let mut col = column![text(title).size(15)].spacing(2).width(Length::Fill);
    if let Some(sub) = subtitle {
        col = col.push(text(sub).size(12).style(muted_text));
    }
    col.push(Space::new().height(6)).push(control.into()).padding([12, 16]).into()
}

/// A row of mutually exclusive buttons, like a GNOME/COSMIC "linked" control.
pub fn segmented<'a, T, M>(
    options: Vec<(T, String)>,
    selected: Option<T>,
    on_select: impl Fn(T) -> M,
) -> Element<'a, M>
where
    T: Copy + PartialEq + 'a,
    M: Clone + 'a,
{
    let buttons = options.into_iter().map(|(value, label)| {
        let is_selected = selected == Some(value);
        button(text(label).size(13).align_x(Alignment::Center).width(Length::Fill))
            .width(Length::Fill)
            .padding([7, 3])
            .style(move |theme: &Theme, status| {
                let p = theme.extended_palette();
                let (bg, fg) = if is_selected {
                    (
                        Some(if p.is_dark { iced::color!(0x56565b) } else { surface(theme) }),
                        p.background.base.text,
                    )
                } else if matches!(status, button::Status::Hovered) {
                    (Some(p.background.strong.color), p.background.base.text)
                } else {
                    (None, p.background.base.text)
                };
                button::Style {
                    background: bg.map(Background::Color),
                    text_color: fg,
                    border: Border::default().rounded(RADIUS - 5.0),
                    ..Default::default()
                }
            })
            .on_press(on_select(value))
            .into()
    });
    container(row(buttons).spacing(2))
        .padding(3)
        .style(|theme: &Theme| {
            container::Style::default()
                .background(theme.palette().text.scale_alpha(0.085))
                .border(Border::default().rounded(12))
        })
        .into()
}

/// A small rounded label, optionally with a colored status dot.
pub fn chip<'a, M: 'a>(label: String, dot: Option<Color>) -> Element<'a, M> {
    let mut content = row![].spacing(6).align_y(Alignment::Center);
    if let Some(color) = dot {
        content = content.push(container(Space::new().width(8).height(8)).style(move |_: &Theme| {
            container::Style::default().background(color).border(Border::default().rounded(4))
        }));
    }
    content = content.push(text(label).size(12));
    container(content)
        .padding([4, 10])
        .style(|theme: &Theme| {
            container::Style::default()
                .background(theme.palette().text.scale_alpha(0.075))
                .border(Border::default().rounded(999))
        })
        .into()
}

/// Ring gauge for one battery component.
struct Ring {
    fraction: f32,
    color_kind: RingColor,
    dimmed: bool,
}

#[derive(Clone, Copy)]
enum RingColor {
    Good,
    Low,
    Critical,
    Unknown,
}

impl<M> canvas::Program<M> for Ring {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let p = theme.extended_palette();
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let stroke_width = 4.5;
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let radius = bounds.width.min(bounds.height) / 2.0 - stroke_width / 2.0;

        let track = canvas::Path::circle(center, radius);
        frame.stroke(
            &track,
            canvas::Stroke::default()
                .with_width(stroke_width)
                .with_color(theme.palette().text.scale_alpha(0.12)),
        );

        if self.fraction > 0.0 {
            let mut color = match self.color_kind {
                RingColor::Good => p.success.base.color,
                RingColor::Low => p.warning.base.color,
                RingColor::Critical => p.danger.base.color,
                RingColor::Unknown => p.background.strong.color,
            };
            if self.dimmed {
                color = color.scale_alpha(0.45);
            }
            let start = -std::f32::consts::FRAC_PI_2;
            let arc = canvas::path::Arc {
                center,
                radius,
                start_angle: Radians(start),
                end_angle: Radians(start + self.fraction * std::f32::consts::TAU),
            };
            frame.stroke(
                &canvas::Path::new(|b| b.arc(arc)),
                canvas::Stroke::default()
                    .with_width(stroke_width)
                    .with_color(color)
                    .with_line_cap(canvas::LineCap::Round),
            );
        }
        vec![frame.into_geometry()]
    }
}

/// Battery ring with the percentage inside and a label underneath. `None` shows
/// an empty ring with "–" (unknown). A bud resting in the case is dimmed, and so
/// is a remembered value: `last_seen` is its age, e.g. "2 h ago" (the case
/// while its lid is closed).
pub fn battery_ring<'a, M: 'a>(
    label: &'a str,
    battery: Option<&BatteryInfo>,
    last_seen: Option<&str>,
) -> Element<'a, M> {
    let last_known = last_seen.is_some();
    const SIZE: f32 = 64.0;
    let (fraction, color_kind, dimmed, center_label) = match battery {
        Some(b) => {
            let kind = match b.level {
                0..=10 => RingColor::Critical,
                11..=20 => RingColor::Low,
                _ => RingColor::Good,
            };
            (
                b.level as f32 / 100.0,
                kind,
                last_known || (b.status == BatteryStatus::Disconnected && label != "Case"),
                format!("{}%", b.level),
            )
        }
        None => (0.0, RingColor::Unknown, false, "–".to_string()),
    };
    let mut center = row![text(center_label).size(13).font(bold())].align_y(Alignment::Center);
    if !last_known && battery.is_some_and(|b| b.status == BatteryStatus::Charging) {
        center = center.push(glyph::icon(glyph::BOLT, 13));
    }
    let caption = match battery {
        Some(_) if last_known => format!("{label} · {}", last_seen.unwrap_or_default()),
        Some(b) if b.status == BatteryStatus::Disconnected && label != "Case" => {
            format!("{label} · in case")
        }
        _ => label.to_string(),
    };
    column![
        stack![
            canvas(Ring { fraction, color_kind, dimmed }).width(SIZE).height(SIZE),
            container(center).center_x(SIZE).center_y(SIZE),
        ],
        text(caption).size(12).width(72).align_x(Alignment::Center).style(muted_text),
    ]
    .spacing(6)
    .align_x(Alignment::Center)
    .into()
}

/// Page title bar with an optional element on the right.
pub fn page_header<'a, M: 'a>(title: String, right: Option<Element<'a, M>>) -> Element<'a, M> {
    let mut bar = row![text(title).size(20).font(bold()), Space::new().width(Length::Fill)]
        .align_y(Alignment::Center)
        .padding([14, 24]);
    if let Some(r) = right {
        bar = bar.push(r);
    }
    column![bar, divider()].into()
}

/// Sidebar navigation item. `compact` shows only the icon (narrow windows).
pub fn nav_item<'a, M: Clone + 'a>(
    icon: glyph::Symbol,
    label: String,
    sublabel: Option<String>,
    selected: bool,
    on_press: M,
    compact: bool,
) -> Element<'a, M> {
    let hint = label.clone();
    let content: Element<'a, M> = if compact {
        container(glyph::icon(icon, 22)).center_x(Length::Fill).into()
    } else {
        let mut labels = column![text(label).size(14)].spacing(1);
        if let Some(sub) = sublabel {
            labels = labels.push(text(sub).size(11).style(muted_text));
        }
        row![glyph::icon(icon, 20), labels].spacing(8).align_y(Alignment::Center).into()
    };
    let item = button(content)
        .width(Length::Fill)
        .padding([8, 10])
        .style(move |theme: &Theme, status| {
            let p = theme.extended_palette();
            let bg = if selected {
                Some(p.primary.base.color.scale_alpha(0.18))
            } else if matches!(status, button::Status::Hovered) {
                Some(p.background.weak.color)
            } else {
                None
            };
            button::Style {
                background: bg.map(Background::Color),
                text_color: p.background.base.text,
                border: Border::default().rounded(10),
                ..Default::default()
            }
        })
        .on_press(on_press);
    if compact {
        iced::widget::tooltip(item, text(hint).size(13), iced::widget::tooltip::Position::Right)
            .padding(8)
            .style(container::rounded_box)
            .into()
    } else {
        item.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bluetooth::aacp::BatteryComponent;

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Choice {
        A,
        B,
    }

    /// Building components with edge-case inputs must not panic.
    #[test]
    fn components_build() {
        let b = |level, status| BatteryInfo { component: BatteryComponent::Left, level, status };
        for battery in [
            None,
            Some(b(0, BatteryStatus::NotCharging)),
            Some(b(10, BatteryStatus::Charging)),
            Some(b(100, BatteryStatus::Disconnected)),
        ] {
            for last_seen in [None, Some("2 h ago")] {
                let _: Element<'_, ()> = battery_ring("Left", battery.as_ref(), last_seen);
                let _: Element<'_, ()> = battery_ring("Case", battery.as_ref(), last_seen);
            }
        }
        let _: Element<'_, Choice> =
            segmented(vec![(Choice::A, "A".into()), (Choice::B, "B".into())], Some(Choice::B), |c| c);
        let _: Element<'_, Choice> = segmented(vec![], None, |c| c);
        let _: Element<'_, ()> = section("Empty", vec![]);
        let _: Element<'_, ()> = section(
            "Rows",
            vec![setting_row("t", None, text("x")), setting_row("t", Some("s".into()), text("y"))],
        );
        let _: Element<'_, ()> = chip("Connected".into(), Some(Color::WHITE));
        let _: Element<'_, ()> = page_header("Title".into(), None);
        let _: Element<'_, ()> =
            nav_item(glyph::PAIR, "Item".into(), Some("sub".into()), true, (), false);
        let _: Element<'_, ()> = nav_item(glyph::PAIR, "Item".into(), None, false, (), true);
    }
}
