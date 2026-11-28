mod backend;
mod overview;
mod providers;
mod requests;
mod settings;
mod style;
mod tray;

use std::time::Duration;

use iced::{
    keyboard, time,
    widget::{column, container, row, scrollable, space},
    window, Alignment, Length, Size, Subscription, Task,
};

use crate::{commands, models::AppStatus};

use self::{
    backend::{blocking, Backend, ADDRESS},
    style::{
        action, badge, heading, label, mono, notice, rule, Appearance, ButtonKind, Tone, BOLD,
    },
};

type Element<'a> = iced::Element<'a, Message>;
const THEME_SETTING: &str = "desktop_theme";
const SCROLL_ID: &str = "desktop-page";

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Page {
    #[default]
    Overview,
    Providers,
    Requests,
    Statistics,
    Setup,
    Settings,
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "概览",
            Self::Providers => "Provider",
            Self::Requests => "请求记录",
            Self::Statistics => "Token 统计",
            Self::Setup => "Codex 配置",
            Self::Settings => "设置",
        }
    }
}

#[derive(Clone)]
enum Message {
    WindowOpened(window::Id),
    CloseRequested(window::Id),
    ShowWindow(window::Id),
    Started(Result<Backend, String>),
    Tick,
    Navigate(Page),
    Exit,
    Escape,
    Focus(bool),
    DismissNotice,
    Feedback(Result<String, String>),
    Appearance(Appearance),
    Providers(providers::Message),
    Requests(requests::Message),
    Settings(settings::Message),
}

#[derive(Default)]
struct App {
    backend: Option<Backend>,
    startup_error: Option<String>,
    status: Option<AppStatus>,
    page: Page,
    appearance: Appearance,
    notice: Option<(String, bool)>,
    tray: Option<tray::Tray>,
    providers: providers::State,
    requests: requests::State,
    settings: settings::State,
}

pub fn run() -> iced::Result {
    iced::daemon(App::boot, App::update, App::view)
        .subscription(App::subscription)
        .title("EasyAPI")
        .theme(|app: &App, _| app.appearance.theme())
        .default_font(system_font())
        .run()
}

fn system_font() -> iced::Font {
    #[cfg(target_os = "macos")]
    return iced::Font::with_name("Helvetica Neue");
    #[cfg(target_os = "windows")]
    return iced::Font::with_name("Segoe UI");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    iced::Font::with_name("Fira Sans")
}

impl App {
    fn boot() -> (Self, Task<Message>) {
        let (_, open) = window::open(window::Settings {
            size: Size::new(1120.0, 760.0),
            min_size: Some(Size::new(1000.0, 660.0)),
            position: window::Position::Centered,
            icon: tray::window_icon(),
            exit_on_close_request: false,
            ..window::Settings::default()
        });
        (
            Self::default(),
            Task::batch([
                open.map(Message::WindowOpened),
                Task::perform(Backend::start(), Message::Started),
            ]),
        )
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window::close_requests().map(Message::CloseRequested),
            time::every(Duration::from_secs(2)).map(|_| Message::Tick),
            iced::event::listen_with(|event, status, _| {
                use iced::event::Status;
                use keyboard::{key::Named, Event, Key};
                if let iced::Event::Keyboard(Event::KeyPressed { key, modifiers, .. }) = event {
                    if modifiers.command() && key.as_ref() == Key::Character("q") {
                        return Some(Message::Exit);
                    }
                    if status == Status::Ignored {
                        return match key.as_ref() {
                            Key::Named(Named::Escape) => Some(Message::Escape),
                            Key::Named(Named::Tab) => Some(Message::Focus(modifiers.shift())),
                            _ => None,
                        };
                    }
                }
                None
            }),
        ])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowOpened(id) => match tray::Tray::new() {
                Ok((tray, events)) => {
                    self.tray = Some(tray);
                    Task::run(events, move |action| match action {
                        tray::Action::Show => Message::ShowWindow(id),
                        tray::Action::Quit => Message::Exit,
                    })
                }
                Err(error) => {
                    tracing::warn!(%error, "could not create system tray");
                    Task::none()
                }
            },
            Message::CloseRequested(id) => {
                if self.tray.is_none() {
                    return iced::exit();
                }
                // Keep a minimized window in the Dock on macOS.
                if cfg!(target_os = "macos") {
                    window::minimize(id, true)
                } else {
                    window::set_mode(id, window::Mode::Hidden)
                }
            }
            Message::ShowWindow(id) => {
                if cfg!(target_os = "macos") {
                    window::minimize(id, false).chain(window::gain_focus(id))
                } else {
                    window::set_mode(id, window::Mode::Windowed).chain(window::gain_focus(id))
                }
            }
            Message::Exit => iced::exit(),
            Message::Started(Ok(backend)) => {
                self.status = Some(commands::get_status(&backend.state));
                self.appearance = if backend
                    .state
                    .db
                    .get_setting(THEME_SETTING)
                    .ok()
                    .flatten()
                    .as_deref()
                    == Some("dark")
                {
                    Appearance::Dark
                } else {
                    Appearance::Light
                };
                self.settings.load(&backend);
                let tasks = [
                    self.providers.refresh(&backend),
                    self.requests.refresh(&backend),
                ];
                self.backend = Some(backend);
                Task::batch(tasks)
            }
            Message::Started(Err(error)) => {
                self.startup_error = Some(error);
                Task::none()
            }
            Message::Tick => {
                if let Some(backend) = &self.backend {
                    self.status = Some(commands::get_status(&backend.state));
                }
                Task::none()
            }
            Message::Navigate(page) => {
                let changed = self.page != page;
                self.page = page;
                let reload = match (page, self.backend.as_ref()) {
                    (Page::Requests | Page::Statistics, Some(backend)) => {
                        self.requests.refresh(backend)
                    }
                    (Page::Providers, Some(backend)) => self.providers.refresh(backend),
                    _ => Task::none(),
                };
                if changed {
                    self.notice = None;
                    Task::batch([reset_scroll(), reload])
                } else {
                    reload
                }
            }
            Message::Escape => {
                if let Some(backend) = self.backend.as_ref() {
                    match self.page {
                        Page::Requests => {
                            return self.requests.update(
                                requests::Message::Back,
                                backend,
                                &mut self.notice,
                            )
                        }
                        Page::Providers => {
                            return self.providers.update(
                                providers::Message::Back,
                                backend,
                                &mut self.notice,
                            )
                        }
                        _ => {}
                    }
                }
                self.notice = None;
                Task::none()
            }
            Message::Focus(true) => iced::widget::operation::focus_previous(),
            Message::Focus(false) => iced::widget::operation::focus_next(),
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::Feedback(result) => {
                self.notice = Some(match result {
                    Ok(message) => (message, false),
                    Err(error) => (error, true),
                });
                Task::none()
            }
            Message::Appearance(appearance) => {
                self.appearance = appearance;
                if let Some(backend) = &self.backend {
                    if let Err(error) = backend
                        .state
                        .db
                        .set_setting(THEME_SETTING, appearance.stored())
                    {
                        self.notice = Some((error, true));
                    }
                }
                Task::none()
            }
            Message::Providers(message) => {
                if matches!(message, providers::Message::Edit(_)) {
                    self.page = Page::Providers;
                }
                let Some(backend) = &self.backend else {
                    return Task::none();
                };
                self.providers.update(message, backend, &mut self.notice)
            }
            Message::Requests(message) => {
                let Some(backend) = &self.backend else {
                    return Task::none();
                };
                self.requests.update(message, backend, &mut self.notice)
            }
            Message::Settings(message) => {
                let Some(backend) = &self.backend else {
                    return Task::none();
                };
                self.settings.update(message, backend, &mut self.notice)
            }
        }
    }

    fn view(&self, _window: window::Id) -> Element<'_> {
        let ink = self.appearance.ink();
        let running = self
            .status
            .as_ref()
            .is_some_and(|status| status.proxy_running);
        let menu = |page: Page| {
            action(
                page.label(),
                Message::Navigate(page),
                ink,
                ButtonKind::Navigation(self.page == page),
            )
            .width(Length::Fill)
        };
        let navigation = column![
            column![
                label("EasyAPI", 25).font(BOLD),
                mono("RESPONSES API", 11).color(ink.accent)
            ]
            .spacing(2),
            rule(ink),
            column![
                label("代理工作台", 12).color(ink.muted),
                menu(Page::Overview),
                menu(Page::Providers),
                menu(Page::Requests),
                menu(Page::Statistics),
            ]
            .spacing(4),
            column![
                label("本机配置", 12).color(ink.muted),
                menu(Page::Setup),
                menu(Page::Settings),
            ]
            .spacing(4),
            space::vertical(),
            column![
                rule(ink),
                badge(
                    if running {
                        "●  代理运行中"
                    } else {
                        "○  代理未运行"
                    },
                    if running { Tone::Active } else { Tone::Neutral },
                    ink
                ),
                mono(ADDRESS, 12).color(ink.secondary),
                action(
                    "退出 EasyAPI",
                    Message::Exit,
                    ink,
                    ButtonKind::Navigation(false)
                ),
            ]
            .spacing(8),
        ]
        .spacing(20)
        .padding(20)
        .width(192)
        .height(Length::Fill);
        let workspace = if let Some(error) = &self.startup_error {
            column![
                heading("启动失败", "本地代理无法启动。", ink),
                label(error.as_str(), 14).color(ink.danger),
            ]
            .spacing(16)
            .into()
        } else if self.backend.is_none() {
            heading("正在启动", "正在打开本地数据库并启动代理。", ink)
        } else {
            match self.page {
                Page::Overview => self.overview(ink),
                Page::Providers => self.providers.view(ink),
                Page::Requests => self.requests.view(ink),
                Page::Statistics => self.requests.statistics(ink),
                Page::Setup => self.settings.setup_view(ink),
                Page::Settings => self.settings.view(self.appearance, ink),
            }
        };
        let mut body = column![].spacing(16).width(Length::Fill).max_width(1300);
        if let Some((message, problem)) = &self.notice {
            body = body.push(notice(message, *problem, ink));
        }
        let content = scrollable(
            container(body.push(workspace))
                .width(Length::Fill)
                .padding([24, 28]),
        )
        .id(SCROLL_ID)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(8)
                .scroller_width(4)
                .margin(2),
        ))
        .width(Length::Fill)
        .height(Length::Fill);
        let divider = container(space().width(1).height(Length::Fill))
            .style(move |_| container::Style::default().background(ink.border));
        let bottom = row![
            mono(format!("http://{ADDRESS}/v1"), 12).color(ink.secondary),
            space::horizontal(),
            label(
                format!(
                    "{} 个进行中的请求",
                    self.status.as_ref().map_or(0, |s| s.in_flight_requests)
                ),
                12
            )
            .color(ink.secondary),
        ]
        .align_y(Alignment::Center)
        .padding([8, 28]);
        row![
            navigation,
            divider,
            column![content, rule(ink), bottom].width(Length::Fill)
        ]
        .height(Length::Fill)
        .into()
    }
}

fn reset_scroll() -> Task<Message> {
    iced::widget::operation::snap_to(SCROLL_ID, scrollable::RelativeOffset::START)
}

fn copy(content: String, confirmation: String) -> Task<Message> {
    iced::clipboard::write(content).chain(Task::done(Message::Feedback(Ok(confirmation))))
}

fn open_url(url: String) -> Task<Message> {
    Task::perform(
        blocking(move || open::that(url).map_err(|error| format!("无法打开浏览器：{error}"))),
        |result| result.err(),
    )
    .then(|error| {
        error.map_or_else(Task::none, |error| {
            Task::done(Message::Feedback(Err(error)))
        })
    })
}
