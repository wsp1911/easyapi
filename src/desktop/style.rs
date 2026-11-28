use iced::{
    border, color,
    font::Weight,
    widget::{button, column, container, row, text},
    Background, Color, Font, Length, Theme,
};

use super::{Element, Message};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    Light,
    Dark,
}

impl Appearance {
    pub fn stored(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn theme(self) -> Theme {
        let ink = self.ink();
        Theme::custom(
            "EasyAPI",
            iced::theme::Palette {
                background: ink.canvas,
                text: ink.text,
                primary: ink.accent,
                success: ink.accent,
                danger: ink.danger,
                warning: ink.warning,
            },
        )
    }

    pub const fn ink(self) -> Ink {
        match self {
            Self::Light => Ink {
                canvas: color!(0xf5f6f2),
                panel: color!(0xfffefa),
                inset: color!(0xeaf0e9),
                border: color!(0xdce3db),
                text: color!(0x182721),
                secondary: color!(0x4a5d54),
                muted: color!(0x61746b),
                accent: color!(0x087862),
                accent_bg: color!(0xdaf1e7),
                on_accent: Color::WHITE,
                warning: color!(0x8a531c),
                warning_bg: color!(0xf7ead6),
                danger: color!(0xa43d33),
                danger_bg: color!(0xfae6e0),
            },
            Self::Dark => Ink {
                canvas: color!(0x151d1a),
                panel: color!(0x1d2723),
                inset: color!(0x26332d),
                border: color!(0x34443c),
                text: color!(0xecf3ee),
                secondary: color!(0xb5c8bc),
                muted: color!(0x9aafa2),
                accent: color!(0x83dac2),
                accent_bg: color!(0x233f35),
                on_accent: color!(0x10241c),
                warning: color!(0xe8b475),
                warning_bg: color!(0x453524),
                danger: color!(0xf5a398),
                danger_bg: color!(0x482e2a),
            },
        }
    }
}

#[derive(Clone, Copy)]
pub struct Ink {
    pub canvas: Color,
    pub panel: Color,
    pub inset: Color,
    pub border: Color,
    pub text: Color,
    pub secondary: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_bg: Color,
    pub on_accent: Color,
    pub warning: Color,
    pub warning_bg: Color,
    pub danger: Color,
    pub danger_bg: Color,
}

#[derive(Clone, Copy)]
pub enum Tone {
    Neutral,
    Active,
    Warning,
    Danger,
}

#[derive(Clone, Copy)]
pub enum ButtonKind {
    Plain,
    Primary,
    Danger,
    Navigation(bool),
}

pub const BOLD: Font = Font {
    weight: Weight::Semibold,
    ..Font::DEFAULT
};

pub fn label<'a>(content: impl text::IntoFragment<'a>, size: u32) -> text::Text<'a> {
    text(content).size(size).shaping(text::Shaping::Advanced)
}

pub fn mono<'a>(content: impl text::IntoFragment<'a>, size: u32) -> text::Text<'a> {
    let content = content.into_fragment();
    if content.is_ascii() || content == "—" {
        label(content, size).font(Font::MONOSPACE)
    } else {
        label(content, size)
    }
}

pub fn heading<'a>(title: &'static str, caption: &'static str, ink: Ink) -> Element<'a> {
    column![
        label(title, 32).font(BOLD),
        label(caption, 14).color(ink.secondary)
    ]
    .spacing(4)
    .into()
}

pub fn section<'a>(title: &'static str, body: impl Into<Element<'a>>, ink: Ink) -> Element<'a> {
    panel(
        column![label(title, 18).font(BOLD), body.into()].spacing(16),
        ink,
    )
    .into()
}

pub fn panel<'a>(body: impl Into<Element<'a>>, ink: Ink) -> container::Container<'a, Message> {
    container(body)
        .width(Length::Fill)
        .padding(16)
        .style(move |_| {
            container::Style::default()
                .background(ink.panel)
                .border(border::rounded(12).width(1).color(ink.border))
        })
}

pub fn inset<'a>(body: impl Into<Element<'a>>, ink: Ink) -> container::Container<'a, Message> {
    container(body)
        .width(Length::Fill)
        .padding(12)
        .style(move |_| {
            container::Style::default()
                .background(ink.inset)
                .border(border::rounded(6))
        })
}

pub fn rule<'a>(ink: Ink) -> iced::widget::Rule<'a, Theme> {
    iced::widget::rule::horizontal(1).style(move |_| iced::widget::rule::Style {
        color: ink.border,
        radius: 0.0.into(),
        fill_mode: iced::widget::rule::FillMode::Full,
        snap: true,
    })
}

pub fn badge<'a>(value: impl text::IntoFragment<'a>, tone: Tone, ink: Ink) -> Element<'a> {
    let (fg, bg) = match tone {
        Tone::Neutral => (ink.secondary, ink.inset),
        Tone::Active => (ink.accent, ink.accent_bg),
        Tone::Warning => (ink.warning, ink.warning_bg),
        Tone::Danger => (ink.danger, ink.danger_bg),
    };
    container(label(value, 12).font(BOLD).color(fg))
        .padding([4, 8])
        .style(move |_| {
            container::Style::default()
                .background(bg)
                .border(border::rounded(4))
        })
        .into()
}

pub fn action<'a>(
    title: impl text::IntoFragment<'a>,
    message: impl Into<Option<Message>>,
    ink: Ink,
    kind: ButtonKind,
) -> button::Button<'a, Message> {
    button(label(title, 14).font(BOLD))
        .padding([11, 12])
        .on_press_maybe(message.into())
        .style(move |_, status| button_style(ink, kind, status))
}

fn button_style(ink: Ink, kind: ButtonKind, status: button::Status) -> button::Style {
    let (base, hover, foreground, outline) = match kind {
        ButtonKind::Plain => (ink.panel, ink.inset, ink.text, ink.border),
        ButtonKind::Primary => (ink.accent, ink.accent, ink.on_accent, ink.accent),
        ButtonKind::Danger => (ink.danger_bg, ink.danger_bg, ink.danger, ink.danger_bg),
        ButtonKind::Navigation(true) => (ink.accent_bg, ink.accent_bg, ink.accent, ink.accent_bg),
        ButtonKind::Navigation(false) => (ink.canvas, ink.inset, ink.secondary, ink.canvas),
    };
    let (background, text_color, outline) = match status {
        button::Status::Active => (base, foreground, outline),
        button::Status::Hovered => (hover, foreground, ink.accent),
        button::Status::Pressed => (hover.scale_alpha(0.78), foreground, ink.accent),
        button::Status::Disabled => (ink.inset, ink.muted, ink.inset),
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color,
        border: border::rounded(6).width(1).color(outline),
        ..button::Style::default()
    }
}

pub fn metric<'a>(title: &'static str, value: String, detail: String, ink: Ink) -> Element<'a> {
    let font = if value.is_ascii() || value == "—" {
        Font {
            family: Font::MONOSPACE.family,
            ..BOLD
        }
    } else {
        BOLD
    };
    container(
        column![
            label(title, 13).color(ink.secondary),
            label(value, 26).font(font),
            label(detail, 12).color(ink.muted),
        ]
        .spacing(4),
    )
    .width(Length::Fill)
    .padding([12, 16])
    .into()
}

pub fn field<'a>(title: &'static str, widget: impl Into<Element<'a>>) -> Element<'a> {
    column![label(title, 13).font(BOLD), widget.into()]
        .spacing(4)
        .width(Length::Fill)
        .into()
}

pub fn empty<'a>(title: &'static str, guidance: &'static str, ink: Ink) -> Element<'a> {
    container(
        column![
            label(title, 17).font(BOLD),
            label(guidance, 13).color(ink.secondary),
        ]
        .spacing(4),
    )
    .padding([24, 0])
    .width(Length::Fill)
    .into()
}

pub fn notice<'a>(message: &'a str, problem: bool, ink: Ink) -> Element<'a> {
    let (foreground, background) = if problem {
        (ink.danger, ink.danger_bg)
    } else {
        (ink.accent, ink.accent_bg)
    };
    container(
        row![
            label(message, 13).color(foreground).width(Length::Fill),
            action("关闭", Message::DismissNotice, ink, ButtonKind::Plain),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center),
    )
    .padding([8, 12])
    .width(Length::Fill)
    .style(move |_| {
        container::Style::default()
            .background(background)
            .border(border::rounded(8))
    })
    .into()
}
