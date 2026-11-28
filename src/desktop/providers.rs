use std::time::Duration;

use iced::{
    widget::{column, container, pick_list, row, space, text, text_input},
    Alignment, Length, Task,
};

use crate::{
    codex_config::{ConnectionMode, ConnectionStatus, SwitchResult},
    codex_oauth::{DeviceCode, OAuthStatus, CODEX_BASE_URL},
    commands,
    models::{
        HeaderPair, ProviderInput, ProviderTestResult, ProviderView, AUTH_TYPE_API_KEY,
        AUTH_TYPE_CODEX_OAUTH,
    },
};

use super::{
    blocking, copy, open_url, reset_scroll,
    style::{
        action, badge, empty, field, heading, inset, label, mono, panel, section, ButtonKind, Ink,
        Tone, BOLD,
    },
    Backend, Element, Message as AppMessage,
};

#[derive(Clone)]
pub enum Message {
    Refresh,
    Loaded(Snapshot),
    Select(ConnectionMode, Option<String>),
    ActivateOnly(String),
    Changed(Result<Change, String>),
    Edit(Option<String>),
    Input(Field, String),
    Auth(Auth),
    Header(usize, bool, String),
    AddHeader,
    RemoveHeader(usize),
    FetchModels,
    Models(Result<Vec<String>, String>),
    Save,
    Delete(String),
    ConfirmDelete,
    Back,
    Test(String),
    Tested(Result<ProviderTestResult, String>),
    Login,
    Device(Result<DeviceCode, String>),
    Authorized(Result<OAuthStatus, String>),
    Logout,
    OpenVerification,
    CopyCode,
}

#[derive(Clone, Copy)]
pub enum Field {
    Name,
    BaseUrl,
    Key,
    Model,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    ApiKey,
    OAuth,
}

impl std::fmt::Display for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ApiKey => "API Key",
            Self::OAuth => "ChatGPT 官方订阅 OAuth",
        })
    }
}

#[derive(Clone)]
pub struct Snapshot {
    items: Result<Vec<ProviderView>, String>,
    connection: Result<ConnectionStatus, String>,
    oauth: OAuthStatus,
}

#[derive(Clone)]
pub enum Change {
    Saved,
    Deleted,
    Activated(Option<SwitchResult>),
}

#[derive(Default)]
pub struct State {
    pub items: Vec<ProviderView>,
    pub busy: bool,
    loaded: bool,
    connection: Option<ConnectionStatus>,
    connection_error: Option<String>,
    last_switch: Option<SwitchResult>,
    oauth: Option<OAuthStatus>,
    oauth_busy: bool,
    device: Option<DeviceCode>,
    editor: Option<Editor>,
    delete: Option<String>,
}

struct Editor {
    input: ProviderInput,
    saved_key: bool,
    models: Vec<String>,
}

impl Editor {
    fn new(existing: Option<&ProviderView>) -> Self {
        Self {
            input: match existing {
                Some(view) => ProviderInput {
                    id: Some(view.provider.id.clone()),
                    name: view.provider.name.clone(),
                    base_url: view.provider.base_url.clone(),
                    api_key: None,
                    test_model: view.provider.test_model.clone(),
                    extra_headers: view.provider.extra_headers.clone(),
                    auth_type: view.provider.auth_type.clone(),
                },
                None => ProviderInput {
                    id: None,
                    name: String::new(),
                    base_url: String::new(),
                    api_key: None,
                    test_model: String::new(),
                    extra_headers: Vec::new(),
                    auth_type: AUTH_TYPE_API_KEY.to_owned(),
                },
            },
            saved_key: existing.is_some_and(|view| view.has_api_key),
            models: Vec::new(),
        }
    }

    fn auth(&self) -> Auth {
        if self.input.auth_type == AUTH_TYPE_CODEX_OAUTH {
            Auth::OAuth
        } else {
            Auth::ApiKey
        }
    }

    fn valid(&self) -> bool {
        !self.input.name.trim().is_empty()
            && !self.input.base_url.trim().is_empty()
            && (self.auth() == Auth::OAuth
                || self.saved_key
                || self
                    .input
                    .api_key
                    .as_deref()
                    .is_some_and(|key| !key.trim().is_empty()))
    }
}

fn msg(message: Message) -> AppMessage {
    AppMessage::Providers(message)
}

impl State {
    pub fn available(&self, provider: &ProviderView) -> bool {
        if provider.provider.auth_type == AUTH_TYPE_CODEX_OAUTH {
            self.oauth.as_ref().is_some_and(|oauth| oauth.authenticated)
        } else {
            provider.has_api_key
        }
    }

    pub fn refresh(&mut self, backend: &Backend) -> Task<AppMessage> {
        if self.busy {
            return Task::none();
        }
        self.busy = true;
        let backend = backend.clone();
        Task::perform(
            async move {
                let work = backend.clone();
                let snapshot = blocking(move || {
                    Ok((
                        commands::list_providers(&work.state),
                        commands::get_codex_connection(&work.config),
                    ))
                })
                .await;
                let (items, connection) =
                    snapshot.unwrap_or_else(|error| (Err(error.clone()), Err(error)));
                Snapshot {
                    items,
                    connection,
                    oauth: backend.state.oauth.status().await,
                }
            },
            |snapshot| msg(Message::Loaded(snapshot)),
        )
    }

    pub fn update(
        &mut self,
        message: Message,
        backend: &Backend,
        notice: &mut Option<(String, bool)>,
    ) -> Task<AppMessage> {
        match message {
            Message::Refresh => return self.refresh(backend),
            Message::Loaded(snapshot) => {
                self.busy = false;
                self.loaded = true;
                match snapshot.items {
                    Ok(items) => self.items = items,
                    Err(error) => *notice = Some((error, true)),
                }
                (self.connection, self.connection_error) = match snapshot.connection {
                    Ok(connection) => (Some(connection), None),
                    Err(error) => (None, Some(error)),
                };
                if !self.oauth_busy {
                    self.oauth = Some(snapshot.oauth);
                }
            }
            Message::ActivateOnly(id) => {
                if !self.busy {
                    return self.change(backend, move |backend| {
                        commands::switch_provider(&backend.state, id)?;
                        Ok(Change::Activated(None))
                    });
                }
            }
            Message::Select(mode, id) => {
                if !self.busy {
                    self.last_switch = None;
                    return self.change(backend, move |backend| {
                        if let Some(id) = id {
                            commands::switch_provider(&backend.state, id)?;
                        }
                        if mode == ConnectionMode::Easyapi
                            && commands::get_codex_connection(&backend.config)?.provider
                                == "easyapi"
                        {
                            return Ok(Change::Activated(None));
                        }
                        let result = commands::switch_codex_connection(
                            &backend.state,
                            &backend.config,
                            mode,
                        )?;
                        Ok(Change::Activated(Some(result)))
                    });
                }
            }
            Message::Changed(result) => {
                self.busy = false;
                match result {
                    Ok(Change::Saved) => {
                        self.editor = None;
                        *notice = Some(("Provider 已保存".into(), false));
                    }
                    Ok(Change::Deleted) => {
                        self.delete = None;
                        *notice = Some(("Provider 已删除".into(), false));
                    }
                    Ok(Change::Activated(result)) => {
                        if let Some(result) = result {
                            let description = if result.changed {
                                "连接模式已切换，请完全退出并重新打开 Codex"
                            } else {
                                "Codex 已使用所选连接模式"
                            };
                            self.last_switch = Some(result);
                            *notice = Some((description.into(), false));
                        } else {
                            *notice = Some(("上游已切换，后续请求将使用新上游".into(), false));
                        }
                    }
                    Err(error) => *notice = Some((error, true)),
                }
                return self.refresh(backend);
            }
            Message::Edit(id) => {
                if !self.busy {
                    self.delete = None;
                    self.editor = Some(Editor::new(id.as_deref().and_then(|id| self.find(id))));
                    return reset_scroll().chain(iced::widget::operation::focus("provider-name"));
                }
            }
            Message::Back => {
                if !self.busy {
                    let closed = self.editor.take().is_some() | self.delete.take().is_some();
                    if closed {
                        *notice = None;
                        return reset_scroll();
                    }
                }
            }
            Message::Input(field, value) => {
                if let Some(editor) = self.editor.as_mut().filter(|_| !self.busy) {
                    match field {
                        Field::Name => editor.input.name = value,
                        Field::BaseUrl => editor.input.base_url = value,
                        Field::Key => editor.input.api_key = Some(value),
                        Field::Model => editor.input.test_model = value,
                    }
                }
            }
            Message::Auth(auth) => {
                if let Some(editor) = self.editor.as_mut().filter(|_| !self.busy) {
                    editor.input.auth_type = match auth {
                        Auth::ApiKey => AUTH_TYPE_API_KEY,
                        Auth::OAuth => {
                            editor.input.base_url = CODEX_BASE_URL.to_owned();
                            AUTH_TYPE_CODEX_OAUTH
                        }
                    }
                    .to_owned();
                }
            }
            Message::AddHeader => {
                if let Some(editor) = self.editor.as_mut().filter(|_| !self.busy) {
                    editor.input.extra_headers.push(HeaderPair {
                        name: String::new(),
                        value: String::new(),
                    });
                }
            }
            Message::Header(index, is_name, text) => {
                if let Some(header) = self
                    .editor
                    .as_mut()
                    .filter(|_| !self.busy)
                    .and_then(|editor| editor.input.extra_headers.get_mut(index))
                {
                    if is_name {
                        header.name = text;
                    } else {
                        header.value = text;
                    }
                }
            }
            Message::RemoveHeader(index) => {
                if let Some(editor) = self
                    .editor
                    .as_mut()
                    .filter(|editor| !self.busy && index < editor.input.extra_headers.len())
                {
                    editor.input.extra_headers.remove(index);
                }
            }
            Message::FetchModels => {
                if let Some(id) = self
                    .editor
                    .as_ref()
                    .filter(|_| !self.busy)
                    .and_then(|editor| editor.input.id.clone())
                {
                    self.busy = true;
                    let state = backend.state.clone();
                    return Task::perform(
                        async move { commands::list_provider_models(&state, id).await },
                        |result| msg(Message::Models(result)),
                    );
                }
            }
            Message::Models(result) => {
                self.busy = false;
                match result {
                    Ok(models) => {
                        if models.is_empty() {
                            *notice = Some(("上游没有返回可选模型".into(), false));
                        }
                        if let Some(editor) = &mut self.editor {
                            editor.models = models;
                        }
                    }
                    Err(error) => *notice = Some((error, true)),
                }
            }
            Message::Save => {
                if let Some(editor) = self
                    .editor
                    .as_ref()
                    .filter(|editor| !self.busy && editor.valid())
                {
                    let input = editor.input.clone();
                    return self.change(backend, move |backend| {
                        commands::save_provider(&backend.state, input)?;
                        Ok(Change::Saved)
                    });
                }
            }
            Message::Delete(id) => {
                if !self.busy {
                    self.delete = Some(id);
                    return reset_scroll();
                }
            }
            Message::ConfirmDelete => {
                if let Some(id) = self.delete.clone().filter(|_| !self.busy) {
                    return self.change(backend, move |backend| {
                        commands::delete_provider(&backend.state, id)?;
                        Ok(Change::Deleted)
                    });
                }
            }
            Message::Test(id) => {
                if !self.busy {
                    self.busy = true;
                    let state = backend.state.clone();
                    return Task::perform(
                        async move { commands::test_provider(&state, id).await },
                        |result| msg(Message::Tested(result)),
                    );
                }
            }
            Message::Tested(result) => {
                self.busy = false;
                *notice = Some(match result {
                    Ok(result) => {
                        let status = result
                            .status_code
                            .map(|code| format!("HTTP {code} · "))
                            .unwrap_or_default();
                        (
                            format!("{}（{status}{} ms）", result.message, result.latency_ms),
                            !result.ok,
                        )
                    }
                    Err(error) => (error, true),
                });
                return reset_scroll();
            }
            Message::Login => {
                if !self.oauth_busy {
                    self.oauth_busy = true;
                    let oauth = backend.state.oauth.clone();
                    return Task::perform(
                        async move { oauth.start_device_flow().await },
                        |result| msg(Message::Device(result)),
                    );
                }
            }
            Message::Device(Ok(device)) => {
                self.device = Some(device.clone());
                let oauth = backend.state.oauth.clone();
                let browser = open_url(device.verification_uri.clone());
                let poll = async move {
                    tokio::time::timeout(Duration::from_secs(device.expires_in), async {
                        loop {
                            tokio::time::sleep(Duration::from_secs(device.interval.max(1))).await;
                            if oauth
                                .poll_device_flow(&device.device_code, &device.user_code)
                                .await?
                            {
                                return Ok(oauth.status().await);
                            }
                        }
                    })
                    .await
                    .map_err(|_| "OAuth 登录已过期，请重新开始登录".to_owned())?
                };
                return Task::batch([
                    browser,
                    Task::perform(poll, |result| msg(Message::Authorized(result))),
                ]);
            }
            Message::Device(Err(error)) => {
                self.oauth_busy = false;
                *notice = Some((error, true));
            }
            Message::Authorized(result) => {
                self.oauth_busy = false;
                self.device = None;
                match result {
                    Ok(status) => {
                        let message = if status.authenticated {
                            "ChatGPT OAuth 登录成功"
                        } else {
                            "已退出 ChatGPT OAuth"
                        };
                        self.oauth = Some(status);
                        *notice = Some((message.into(), false));
                    }
                    Err(error) => *notice = Some((error, true)),
                }
            }
            Message::Logout => {
                if !self.oauth_busy {
                    self.oauth_busy = true;
                    let oauth = backend.state.oauth.clone();
                    return Task::perform(
                        async move {
                            oauth.logout().await?;
                            Ok(oauth.status().await)
                        },
                        |result| msg(Message::Authorized(result)),
                    );
                }
            }
            Message::OpenVerification => {
                if let Some(device) = &self.device {
                    return open_url(device.verification_uri.clone());
                }
            }
            Message::CopyCode => {
                if let Some(device) = &self.device {
                    return copy(device.user_code.clone(), "设备码已复制".into());
                }
            }
        }
        Task::none()
    }

    fn change(
        &mut self,
        backend: &Backend,
        change: impl FnOnce(Backend) -> Result<Change, String> + Send + 'static,
    ) -> Task<AppMessage> {
        self.busy = true;
        let backend = backend.clone();
        Task::perform(blocking(move || change(backend)), |result| {
            msg(Message::Changed(result))
        })
    }

    fn find(&self, id: &str) -> Option<&ProviderView> {
        self.items.iter().find(|view| view.provider.id == id)
    }

    pub fn view(&self, ink: Ink) -> Element<'_> {
        if let Some(editor) = &self.editor {
            return self.editor_view(editor, ink);
        }
        if let Some(provider) = self.delete.as_deref().and_then(|id| self.find(id)) {
            return column![
                heading(
                    "删除 Provider",
                    "此操作会一并删除系统凭据库中保存的 API Key。",
                    ink
                ),
                panel(
                    column![
                        label(provider.provider.name.as_str(), 20).font(BOLD),
                        mono(provider.provider.base_url.as_str(), 13).color(ink.secondary),
                        row![
                            action(
                                "取消",
                                (!self.busy).then_some(msg(Message::Back)),
                                ink,
                                ButtonKind::Plain
                            ),
                            action(
                                "删除 Provider",
                                (!self.busy).then_some(msg(Message::ConfirmDelete)),
                                ink,
                                ButtonKind::Danger
                            ),
                        ]
                        .spacing(8),
                    ]
                    .spacing(12),
                    ink
                ),
            ]
            .spacing(16)
            .into();
        }

        let mode = self
            .connection
            .as_ref()
            .map(|status| status.provider.as_str());
        let mut connection = column![
            row![
                badge(
                    match mode {
                        Some("easyapi") => "经 EasyAPI",
                        Some("openai") => "官方订阅直连",
                        Some(other) => other,
                        None if self.busy => "正在读取配置",
                        None => "无法读取配置",
                    },
                    if mode.is_some() {
                        Tone::Active
                    } else {
                        Tone::Neutral
                    },
                    ink
                ),
                space::horizontal(),
                action(
                    "刷新配置",
                    (!self.busy).then_some(msg(Message::Refresh)),
                    ink,
                    ButtonKind::Plain
                ),
            ]
            .align_y(Alignment::Center),
            label(
                "切换连接模式会备份配置并需要重启 Codex。在 EasyAPI 内切换上游即时生效。",
                13
            )
            .color(ink.secondary),
        ]
        .spacing(8);
        if let Some(status) = &self.connection {
            connection = connection.push(mono(status.config_path.as_str(), 12).color(ink.muted));
            if let Some(profile) = &status.profile {
                connection = connection
                    .push(label(format!("默认配置方案  {profile}"), 13).color(ink.secondary));
            }
        }
        if let Some(error) = &self.connection_error {
            connection = connection.push(label(error.as_str(), 13).color(ink.danger));
        }
        if let Some(result) = &self.last_switch {
            for path in &result.backup_paths {
                connection = connection.push(mono(format!("备份  {path}"), 12).color(ink.muted));
            }
        }
        let official = inset(
            row![
                column![
                    label("官方订阅直连", 15).font(BOLD),
                    label("Codex 使用自己的 ChatGPT 登录直接连接 OpenAI。", 13)
                        .color(ink.secondary),
                ]
                .spacing(4)
                .width(Length::Fill),
                if mode == Some("openai") {
                    badge("当前连接", Tone::Active, ink)
                } else {
                    action(
                        "使用官方订阅",
                        (!self.busy && mode.is_some())
                            .then_some(msg(Message::Select(ConnectionMode::Official, None))),
                        ink,
                        ButtonKind::Plain,
                    )
                    .into()
                },
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            ink,
        );
        let mut saved = column![official].spacing(8);
        for view in &self.items {
            let provider = &view.provider;
            let ready = self.available(view);
            let id = || provider.id.clone();
            let selected = view.active && mode == Some("easyapi");
            let state = if selected {
                ("使用中", Tone::Active)
            } else if view.active {
                ("代理已选上游", Tone::Active)
            } else if ready {
                ("已就绪", Tone::Neutral)
            } else {
                ("待认证", Tone::Warning)
            };
            let auth = if provider.auth_type == AUTH_TYPE_CODEX_OAUTH {
                "ChatGPT OAuth"
            } else {
                "API Key"
            };
            let description = format!(
                "{auth}  ·  {}  ·  {} 个额外请求头",
                if provider.test_model.is_empty() {
                    "无测试模型"
                } else {
                    &provider.test_model
                },
                provider.extra_headers.len()
            );
            saved = saved.push(inset(
                column![
                    row![
                        column![
                            label(provider.name.as_str(), 16).font(BOLD),
                            mono(provider.base_url.as_str(), 12).color(ink.secondary)
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                        badge(state.0, state.1, ink),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    label(description, 12).color(ink.muted),
                    row![
                        action(
                            "使用此上游",
                            (!self.busy && !selected && ready && mode.is_some())
                                .then(|| msg(Message::Select(ConnectionMode::Easyapi, Some(id())))),
                            ink,
                            ButtonKind::Primary
                        ),
                        action(
                            "测试连接",
                            (!self.busy && ready && !provider.test_model.is_empty())
                                .then(|| msg(Message::Test(id()))),
                            ink,
                            ButtonKind::Plain
                        ),
                        space::horizontal(),
                        action(
                            "编辑",
                            (!self.busy).then(|| msg(Message::Edit(Some(id())))),
                            ink,
                            ButtonKind::Plain
                        ),
                        action(
                            "删除",
                            (!self.busy).then(|| msg(Message::Delete(id()))),
                            ink,
                            ButtonKind::Danger
                        ),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
                ink,
            ));
        }
        if self.items.is_empty() {
            saved = saved.push(if self.loaded {
                empty(
                    "还没有 Provider",
                    "添加可转发请求的 API Key 或 ChatGPT OAuth 上游。",
                    ink,
                )
            } else {
                label("正在读取 Provider…", 13).color(ink.muted).into()
            });
        }
        column![
            row![
                heading("Provider", "管理上游服务与 Codex 的连接方式。", ink),
                space::horizontal(),
                action(
                    "添加 Provider",
                    (!self.busy).then_some(msg(Message::Edit(None))),
                    ink,
                    ButtonKind::Primary
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            section("Codex 当前连接", connection, ink),
            section("已保存的连接", saved, ink),
            self.oauth_view(ink),
        ]
        .spacing(16)
        .into()
    }

    fn oauth_view(&self, ink: Ink) -> Element<'_> {
        let account = self.oauth.as_ref().filter(|oauth| oauth.authenticated);
        let name = account
            .and_then(|oauth| oauth.email.as_deref().or(oauth.account_id.as_deref()))
            .unwrap_or(if account.is_some() {
                "ChatGPT 账号"
            } else {
                "尚未登录"
            });
        let mut controls = row![
            label(name, 14).font(BOLD).width(Length::Fill),
            action(
                if self.oauth_busy {
                    "等待授权…"
                } else if account.is_some() {
                    "重新登录"
                } else {
                    "登录 ChatGPT"
                },
                (!self.oauth_busy).then_some(msg(Message::Login)),
                ink,
                ButtonKind::Plain,
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if account.is_some() {
            controls = controls.push(action(
                "退出账号",
                (!self.oauth_busy).then_some(msg(Message::Logout)),
                ink,
                ButtonKind::Plain,
            ));
        }
        let mut body = column![
            label("登录后，EasyAPI 可作为上游转发 ChatGPT 订阅请求。", 13).color(ink.secondary),
            controls,
        ]
        .spacing(8);
        if let Some(device) = &self.device {
            body = body.push(inset(
                row![
                    label("设备码", 13).color(ink.secondary),
                    mono(device.user_code.as_str(), 18).width(Length::Fill),
                    action("复制设备码", msg(Message::CopyCode), ink, ButtonKind::Plain),
                    action(
                        "打开浏览器",
                        msg(Message::OpenVerification),
                        ink,
                        ButtonKind::Primary
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                ink,
            ));
        }
        section("ChatGPT OAuth", body, ink)
    }

    fn editor_view<'a>(&'a self, editor: &'a Editor, ink: Ink) -> Element<'a> {
        let input = &editor.input;
        let enabled = !self.busy;
        let input_control = |placeholder, value, field| {
            text_input(placeholder, value)
                .padding(10)
                .size(14)
                .on_input_maybe(enabled.then_some(move |value| msg(Message::Input(field, value))))
        };
        let mut form = column![
            field(
                "名称",
                input_control("例如 OpenAI", &input.name, Field::Name).id("provider-name")
            ),
            field(
                "认证方式",
                pick_list(
                    [Auth::ApiKey, Auth::OAuth],
                    Some(editor.auth()),
                    |auth| msg(Message::Auth(auth))
                )
                .text_shaping(text::Shaping::Advanced)
                .padding(10)
                .width(Length::Fill)
            ),
            field(
                "Base URL",
                input_control(
                    "https://api.example.com/v1",
                    &input.base_url,
                    Field::BaseUrl
                )
            ),
        ]
        .spacing(12);
        if editor.auth() == Auth::ApiKey {
            form = form.push(field(
                "API Key",
                input_control(
                    if editor.saved_key {
                        "留空保留原凭据"
                    } else {
                        "输入上游 API Key"
                    },
                    input.api_key.as_deref().unwrap_or_default(),
                    Field::Key,
                )
                .secure(true),
            ));
        }
        let mut model = row![input_control(
            "输入模型名称，可留空",
            &input.test_model,
            Field::Model
        ),]
        .spacing(8);
        if input.id.is_some() {
            model = model.push(action(
                "获取模型",
                enabled.then_some(msg(Message::FetchModels)),
                ink,
                ButtonKind::Plain,
            ));
        }
        form = form.push(field("测试模型", model));
        if !editor.models.is_empty() {
            form = form.push(
                pick_list(editor.models.as_slice(), None::<String>, |model| {
                    msg(Message::Input(Field::Model, model))
                })
                .placeholder("从上游模型列表选择")
                .text_shaping(text::Shaping::Advanced)
                .padding(10)
                .width(Length::Fill),
            );
        }
        let mut headers = column![].spacing(8);
        for (index, header) in input.extra_headers.iter().enumerate() {
            let header_field = |name, placeholder, value| {
                text_input(placeholder, value)
                    .padding(10)
                    .size(14)
                    .on_input_maybe(
                        enabled.then_some(move |value| msg(Message::Header(index, name, value))),
                    )
            };
            headers = headers.push(
                row![
                    header_field(true, "Header-Name", &header.name),
                    header_field(false, "Value", &header.value),
                    action(
                        "移除",
                        enabled.then_some(msg(Message::RemoveHeader(index))),
                        ink,
                        ButtonKind::Plain
                    ),
                ]
                .spacing(8),
            );
        }
        headers = headers.push(action(
            "添加请求头",
            enabled.then_some(msg(Message::AddHeader)),
            ink,
            ButtonKind::Plain,
        ));

        column![
            heading(
                if input.id.is_some() {
                    "编辑 Provider"
                } else {
                    "添加 Provider"
                },
                "API Key 会保存在系统凭据库中。",
                ink
            ),
            container(
                column![
                    panel(form, ink),
                    section("额外请求头", headers, ink),
                    row![
                        action(
                            "返回",
                            enabled.then_some(msg(Message::Back)),
                            ink,
                            ButtonKind::Plain
                        ),
                        action(
                            if self.busy {
                                "处理中…"
                            } else {
                                "保存 Provider"
                            },
                            (enabled && editor.valid()).then_some(msg(Message::Save)),
                            ink,
                            ButtonKind::Primary
                        ),
                    ]
                    .spacing(8),
                ]
                .spacing(12)
            )
            .width(Length::Fill)
            .max_width(760),
        ]
        .spacing(16)
        .into()
    }
}
