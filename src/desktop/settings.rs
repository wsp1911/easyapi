use iced::{
    widget::{column, container, pick_list, row, scrollable, space, text, text_input},
    Alignment, Length, Task,
};

use crate::{
    codex_oauth::CODEX_OAUTH_CLIENT_VERSION,
    commands,
    models::{CodexSetup, ProxyMode, ProxySettings},
};

use super::{
    blocking, copy, open_url,
    style::{action, field, heading, inset, label, mono, section, Appearance, ButtonKind, Ink},
    Backend, Element, Message as AppMessage,
};

const MAC_BYPASS: &str = r#"export NO_PROXY="${NO_PROXY:+$NO_PROXY,}127.0.0.1,localhost,::1"
export no_proxy="$NO_PROXY"
launchctl setenv NO_PROXY "$NO_PROXY"
launchctl setenv no_proxy "$NO_PROXY""#;
const WINDOWS_BYPASS: &str = r#"$easyapiNoProxy = @(
  $env:NO_PROXY
  [Environment]::GetEnvironmentVariable('NO_PROXY', 'User')
  [Environment]::GetEnvironmentVariable('NO_PROXY', 'Machine')
  '127.0.0.1,localhost,::1'
) -join ','
$easyapiNoProxy = ($easyapiNoProxy -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ } | Select-Object -Unique) -join ','
[Environment]::SetEnvironmentVariable('NO_PROXY', $easyapiNoProxy, 'User')
$env:NO_PROXY = $easyapiNoProxy"#;

#[derive(Clone)]
pub enum Message {
    Step(Step),
    Copy(Code),
    UpstreamMode(ProxyMode),
    Value(Value, String),
    Save,
    Saved(Result<ProxySettings, String>),
    Releases,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Auth,
    Provider,
    Check,
}

#[derive(Clone, Copy)]
pub enum Code {
    Environment,
    Toml,
    Bypass,
}

#[derive(Clone, Copy)]
pub enum Value {
    ProxyUrl,
    Timeout,
    Retries,
    ClientVersion,
}

#[derive(Default)]
pub struct State {
    settings: Option<Draft>,
    setup: Option<CodexSetup>,
    step: Step,
    saving: bool,
}

struct Draft {
    mode: ProxyMode,
    url: String,
    timeout: String,
    retries: String,
    version: String,
}

impl From<ProxySettings> for Draft {
    fn from(settings: ProxySettings) -> Self {
        Self {
            mode: settings.proxy_mode,
            url: settings.proxy_url,
            timeout: settings.upstream_connect_timeout_seconds.to_string(),
            retries: settings.capacity_retry_count.to_string(),
            version: settings.codex_oauth_client_version,
        }
    }
}

impl Draft {
    fn settings(&self) -> Result<ProxySettings, String> {
        let timeout = self
            .timeout
            .trim()
            .parse()
            .ok()
            .filter(|value| (1..=300).contains(value))
            .ok_or("连接超时须为 1 至 300 秒之间的整数")?;
        let retries = self
            .retries
            .trim()
            .parse()
            .ok()
            .filter(|value| (0..=10).contains(value))
            .ok_or("容量重试须为 0 至 10 次之间的整数")?;
        Ok(ProxySettings {
            proxy_mode: self.mode,
            proxy_url: self.url.trim().to_owned(),
            upstream_connect_timeout_seconds: timeout,
            capacity_retry_count: retries,
            codex_oauth_client_version: self.version.trim().to_owned(),
        })
    }
}

impl std::fmt::Display for ProxyMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::System => "跟随系统代理",
            Self::Direct => "直连",
            Self::Manual => "手动指定",
        })
    }
}

fn msg(message: Message) -> AppMessage {
    AppMessage::Settings(message)
}

impl State {
    pub fn load(&mut self, backend: &Backend) {
        self.settings = Some(commands::get_proxy_settings(&backend.state).into());
        self.setup = Some(commands::get_codex_setup(&backend.state));
    }

    pub fn update(
        &mut self,
        message: Message,
        backend: &Backend,
        notice: &mut Option<(String, bool)>,
    ) -> Task<AppMessage> {
        match message {
            Message::Step(step) => self.step = step,
            Message::Value(field, value) => {
                if let Some(draft) = self.settings.as_mut().filter(|_| !self.saving) {
                    match field {
                        Value::ProxyUrl => draft.url = value,
                        Value::Timeout => draft.timeout = value,
                        Value::Retries => draft.retries = value,
                        Value::ClientVersion => draft.version = value,
                    }
                }
            }
            Message::UpstreamMode(mode) => {
                if let Some(draft) = self.settings.as_mut().filter(|_| !self.saving) {
                    draft.mode = mode;
                }
            }
            Message::Save => {
                if let Some(draft) = self.settings.as_ref().filter(|_| !self.saving) {
                    match draft.settings() {
                        Ok(settings) => {
                            self.saving = true;
                            let state = backend.state.clone();
                            return Task::perform(
                                blocking(move || commands::set_proxy_settings(&state, settings)),
                                |result| msg(Message::Saved(result)),
                            );
                        }
                        Err(error) => *notice = Some((error, true)),
                    }
                    return super::reset_scroll();
                }
            }
            Message::Saved(result) => {
                self.saving = false;
                match result {
                    Ok(settings) => {
                        self.settings = Some(settings.into());
                        *notice = Some((
                            "设置已保存，将应用到后续代理、模型列表和 OAuth 请求".into(),
                            false,
                        ));
                    }
                    Err(error) => *notice = Some((error, true)),
                }
                return super::reset_scroll();
            }
            Message::Copy(code) => {
                if let Some(setup) = &self.setup {
                    let content = match code {
                        Code::Environment => &setup.environment_command,
                        Code::Toml => &setup.config_toml,
                        Code::Bypass => bypass(&setup.platform),
                    };
                    return copy(content.to_owned(), "已复制到剪贴板".into());
                }
            }
            Message::Releases => {
                return open_url("https://github.com/openai/codex/releases/latest".into())
            }
        }
        Task::none()
    }

    pub fn view(&self, appearance: Appearance, ink: Ink) -> Element<'_> {
        let Some(draft) = &self.settings else {
            return heading("设置", "正在加载设置…", ink);
        };
        let enabled = !self.saving;
        let input = |placeholder, value, field| {
            text_input(placeholder, value)
                .size(14)
                .padding(10)
                .on_input_maybe(enabled.then_some(move |value| msg(Message::Value(field, value))))
        };
        let mut upstream = column![
            field(
                "代理方式",
                pick_list(
                    [ProxyMode::System, ProxyMode::Direct, ProxyMode::Manual],
                    Some(draft.mode),
                    |mode| msg(Message::UpstreamMode(mode))
                )
                .text_shaping(text::Shaping::Advanced)
                .padding(10)
                .width(Length::Fill)
            ),
            label(
                match draft.mode {
                    ProxyMode::System => "系统代理变更后，重新保存或重启 EasyAPI 以应用。",
                    ProxyMode::Direct => "直接连接上游服务。",
                    ProxyMode::Manual => "支持 HTTP、HTTPS 和 SOCKS5 代理。",
                },
                13
            )
            .color(ink.secondary),
        ]
        .spacing(8);

        if draft.mode == ProxyMode::Manual {
            upstream = upstream.push(field(
                "代理地址",
                input("http://127.0.0.1:7897", &draft.url, Value::ProxyUrl),
            ));
        }

        upstream = upstream
            .push(
                row![
                    field(
                        "连接超时（秒）",
                        input("1–300", &draft.timeout, Value::Timeout)
                    ),
                    field(
                        "容量限制重试次数",
                        input("0–10", &draft.retries, Value::Retries)
                    ),
                ]
                .spacing(12),
            )
            .push(
                label(
                    "回环地址始终直连。连接超时只限制建连，重试次数为 0 时关闭容量重试。",
                    13,
                )
                .color(ink.secondary),
            );

        let oauth = column![
            field(
                "客户端版本号",
                input("x.y.z", &draft.version, Value::ClientVersion)
            ),
            row![
                label(
                    format!("留空使用内置版本 {CODEX_OAUTH_CLIENT_VERSION}。填写稳定版号 x.y.z。"),
                    13
                )
                .color(ink.secondary)
                .width(Length::Fill),
                action(
                    "查看官方版本",
                    msg(Message::Releases),
                    ink,
                    ButtonKind::Plain
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(8);

        column![
            heading("设置", "调整 EasyAPI 外观、上游网络和 Codex OAuth。", ink),
            container(
                column![
                    section(
                        "外观",
                        row![
                            action(
                                "浅色",
                                AppMessage::Appearance(Appearance::Light),
                                ink,
                                ButtonKind::Navigation(appearance == Appearance::Light)
                            ),
                            action(
                                "深色",
                                AppMessage::Appearance(Appearance::Dark),
                                ink,
                                ButtonKind::Navigation(appearance == Appearance::Dark)
                            ),
                        ]
                        .spacing(8),
                        ink
                    ),
                    section("上游网络", upstream, ink),
                    section("Codex OAuth", oauth, ink),
                    row![
                        space::horizontal(),
                        action(
                            if self.saving {
                                "正在保存…"
                            } else {
                                "保存设置"
                            },
                            enabled.then_some(msg(Message::Save)),
                            ink,
                            ButtonKind::Primary
                        ),
                    ],
                ]
                .spacing(16)
            )
            .width(Length::Fill)
            .max_width(840),
        ]
        .spacing(16)
        .into()
    }

    pub fn setup_view(&self, ink: Ink) -> Element<'_> {
        let Some(setup) = &self.setup else {
            return heading("Codex 配置", "正在加载配置…", ink);
        };
        let step = |title, step| {
            action(
                title,
                msg(Message::Step(step)),
                ink,
                ButtonKind::Navigation(step == self.step),
            )
        };
        let navigation = row![
            step("本地认证", Step::Auth),
            step("Provider 配置", Step::Provider),
            step("运行与检查", Step::Check),
        ]
        .spacing(8);

        let details = match self.step {
            Step::Auth => section("设置本地认证 Token", column![
                label(match setup.platform.as_str() {
                    "macos" => "在 zsh 中执行。命令会更新 .zshrc，并设置当前桌面会话的环境变量。重新登录 macOS 后，从 Dock 启动 Codex 前请再执行一次；使用其他 Shell 时，将 export 行加入它的启动配置。",
                    "windows" => "在 PowerShell 中执行，然后完全退出并重新打开 Codex 以应用用户环境变量。",
                    _ => "在终端中执行，再从同一终端启动 Codex。",
                }, 14).color(ink.secondary),
                code(&setup.environment_command, Code::Environment, ink),
            ].spacing(12), ink),
            Step::Provider => section("修改用户级 config.toml", column![
                label("将 model_provider 写在配置文件顶层，更新已有的 EasyAPI 表。默认路径为 ~/.codex/config.toml，设置 CODEX_HOME 时使用该目录。", 14).color(ink.secondary),
                code(&setup.config_toml, Code::Toml, ink),
            ].spacing(12), ink),
            Step::Check => section("重新启动 Codex 并验证连接", column![
                label("发起一次请求，然后打开 EasyAPI 的「请求记录」。无记录时，检查 Codex 是否指向 http://127.0.0.1:8787/v1，并确认本机地址绕过代理。401 通常表示本地 Token 缺失。", 14).color(ink.secondary),
                label("关闭窗口后本地代理会继续运行。可通过系统托盘或 macOS 菜单栏重新打开窗口，也可以从这里完全退出。", 14).color(ink.secondary),
            ].spacing(8), ink),
        };
        let mut contents = column![
            heading("Codex 配置", "手动接入本地代理，或排查 Codex 连接。", ink),
            navigation,
            details,
        ]
        .spacing(16);
        let no_proxy = bypass(&setup.platform);
        if !no_proxy.is_empty() {
            contents = contents.push(section("绕过本机代理", column![
                label(match setup.platform.as_str() {
                    "windows" => "在 PowerShell 中执行，保留已有 NO_PROXY 地址并添加回环地址。然后完全退出并重启 Codex。",
                    _ => "在终端中执行以更新当前登录会话，再完全退出并重启 Codex。",
                }, 14).color(ink.secondary),
                label("使用 TUN 或透明代理时，还需在代理软件中将回环地址设为直连。", 13).color(ink.muted),
                code(no_proxy, Code::Bypass, ink),
            ].spacing(12), ink));
        }
        contents.into()
    }
}

fn bypass(platform: &str) -> &'static str {
    match platform {
        "windows" => WINDOWS_BYPASS,
        "macos" => MAC_BYPASS,
        _ => "",
    }
}

fn code<'a>(value: &'a str, kind: Code, ink: Ink) -> Element<'a> {
    inset(
        column![
            row![
                space::horizontal(),
                action("复制", msg(Message::Copy(kind)), ink, ButtonKind::Plain)
            ],
            scrollable(mono(value, 12).wrapping(text::Wrapping::None))
                .horizontal()
                .width(Length::Fill),
        ]
        .spacing(8),
        ink,
    )
    .into()
}
