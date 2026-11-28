use iced::{
    widget::{column, container, row, space},
    Alignment, Length,
};

use super::{
    providers, requests,
    style::{
        action, badge, empty, heading, label, metric, mono, panel, rule, section, ButtonKind, Ink,
        Tone, BOLD,
    },
    App, Element, Message, Page,
};

impl App {
    pub fn overview(&self, ink: Ink) -> Element<'_> {
        let active = self.providers.items.iter().find(|provider| provider.active);
        let status = self.status.as_ref();
        let upstream = active
            .map(|p| p.provider.name.as_str())
            .unwrap_or("尚未配置");
        let upstream_address = active
            .map(|p| p.provider.base_url.as_str())
            .unwrap_or("添加并激活 Provider");
        let arrow = || label("→", 20).color(ink.muted);
        let path = row![
            station("客户端", "Codex", "Responses API", false, ink),
            arrow(),
            station("本地代理", "EasyAPI", super::backend::ADDRESS, true, ink),
            arrow(),
            station(
                "当前上游",
                upstream,
                upstream_address,
                active.is_some(),
                ink
            ),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let route = panel(
            column![
                row![
                    label("本地代理路由", 18).font(BOLD),
                    space::horizontal(),
                    badge(
                        if status.is_some_and(|s| s.proxy_running) {
                            "监听中"
                        } else {
                            "未运行"
                        },
                        if status.is_some_and(|s| s.proxy_running) {
                            Tone::Active
                        } else {
                            Tone::Neutral
                        },
                        ink
                    ),
                ]
                .align_y(Alignment::Center),
                path,
            ]
            .spacing(16),
            ink,
        );

        let latest_error = status.and_then(|s| s.last_error.as_deref());
        let activity = panel(
            row![
                metric(
                    "进行中",
                    status.map_or(0, |s| s.in_flight_requests).to_string(),
                    "当前请求".into(),
                    ink
                ),
                metric(
                    "累计请求",
                    status.map_or(0, |s| s.total_requests).to_string(),
                    "本次运行".into(),
                    ink
                ),
                metric(
                    "上游",
                    self.providers.items.len().to_string(),
                    "已保存 Provider".into(),
                    ink
                ),
                metric(
                    "最近错误",
                    if latest_error.is_some() { "有" } else { "—" }.into(),
                    "本次运行".into(),
                    ink
                ),
            ]
            .spacing(4),
            ink,
        )
        .padding(4);
        let mut content = column![
            row![
                heading("代理概览", "查看本地代理的请求路由和运行状态。", ink),
                space::horizontal(),
                action(
                    "管理 Provider",
                    Message::Navigate(Page::Providers),
                    ink,
                    ButtonKind::Primary
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            route,
            activity,
        ]
        .spacing(16);
        if let Some(error) = latest_error {
            content = content.push(label(error, 13).color(ink.danger));
        }
        let mut upstreams = column![].spacing(8);
        for provider in &self.providers.items {
            let available = self.providers.available(provider);
            upstreams = upstreams
                .push(
                    row![
                        column![
                            label(provider.provider.name.as_str(), 14).font(BOLD),
                            mono(provider.provider.base_url.as_str(), 11).color(ink.muted),
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                        if provider.active {
                            badge("当前上游", Tone::Active, ink)
                        } else {
                            action(
                                "切换",
                                (available && !self.providers.busy).then(|| {
                                    Message::Providers(providers::Message::ActivateOnly(
                                        provider.provider.id.clone(),
                                    ))
                                }),
                                ink,
                                ButtonKind::Plain,
                            )
                            .into()
                        },
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .push(rule(ink));
        }
        if self.providers.items.is_empty() {
            upstreams = upstreams
                .push(empty(
                    "添加第一个上游",
                    "支持 API Key 和 ChatGPT OAuth。",
                    ink,
                ))
                .push(action(
                    "添加 Provider",
                    Message::Providers(providers::Message::Edit(None)),
                    ink,
                    ButtonKind::Plain,
                ));
        }

        let mut recent = column![].spacing(8);
        for log in self.requests.logs.iter().take(5) {
            recent = recent
                .push(
                    row![
                        requests::http_status(log.status_code, ink),
                        column![
                            label(log.provider_name.as_deref().unwrap_or("未选择上游"), 14)
                                .font(BOLD),
                            mono(requests::time(&log.started_at), 11).color(ink.muted),
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                        mono(format!("{} ms", log.duration_ms), 12).color(ink.secondary),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .push(rule(ink));
        }
        if self.requests.logs.is_empty() {
            recent = recent.push(empty(
                "等待第一条请求",
                "收到请求后会在这里显示状态与耗时。",
                ink,
            ));
        } else {
            recent = recent.push(action(
                "查看全部请求",
                Message::Navigate(Page::Requests),
                ink,
                ButtonKind::Plain,
            ));
        }

        content
            .push(
                row![
                    section("切换上游", upstreams, ink),
                    section("最近请求", recent, ink),
                ]
                .spacing(12),
            )
            .into()
    }
}

fn station<'a>(
    kind: &'static str,
    name: &'a str,
    address: &'a str,
    active: bool,
    ink: Ink,
) -> Element<'a> {
    container(
        column![
            label(kind, 12).color(if active { ink.accent } else { ink.muted }),
            label(name, 20).font(BOLD),
            mono(address, 12).color(ink.secondary),
        ]
        .spacing(4),
    )
    .padding(12)
    .width(Length::Fill)
    .center_y(104)
    .clip(true)
    .style(move |_| {
        container::Style::default()
            .background(if active { ink.accent_bg } else { ink.inset })
            .border(iced::border::rounded(8))
    })
    .into()
}
