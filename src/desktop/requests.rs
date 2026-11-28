use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
};

use chrono::{DateTime, Days, Local, NaiveDate};
use iced::{
    widget::{checkbox, column, container, pick_list, row, scrollable, space, text, text_input},
    window, Alignment, Length, Task,
};

use crate::{
    commands,
    models::{RequestCapture, RequestLog},
    request_export::{self, ExportFormat},
};

use super::{
    blocking, copy, reset_scroll,
    style::{
        action, badge, empty, field, heading, inset, label, metric, mono, panel, rule, section,
        ButtonKind, Ink, Tone, BOLD,
    },
    Backend, Element, Message as AppMessage,
};

const PAGE_SIZE: usize = 20;
const PREVIEW_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy)]
pub enum Transfer {
    Copy,
    Json,
    Csv,
}

#[derive(Clone, Copy)]
pub enum Clear {
    Contents,
    Logs,
}

#[derive(Clone, Copy)]
pub enum Body {
    Request,
    Response,
}

impl Body {
    fn scroll_id(self) -> &'static str {
        match self {
            Self::Request => "request-body",
            Self::Response => "response-body",
        }
    }
}

#[derive(Clone)]
pub enum Message {
    Refresh,
    Loaded(Result<Vec<RequestLog>, String>),
    CaptureEnabled(bool),
    IncludeContent(bool),
    Mutated(Result<String, String>),
    Toggle(String, bool),
    SelectAll,
    Invert,
    SelectNone,
    Prompt(Clear),
    ConfirmClear,
    Back,
    Open(String),
    DetailLoaded(String, Result<Arc<RequestCapture>, String>),
    Transfer(Transfer),
    Prepared(Result<Export, String>),
    Body(Body, bool),
    BodyPage(Body, usize),
    Saved(Result<Option<String>, String>),
    LogPage(usize),
    StatsPage(usize),
    Date(bool, String),
    Provider(Choice),
    Model(Choice),
    ResetDates,
}

#[derive(Clone)]
pub struct Export {
    content: String,
    format: Option<ExportFormat>,
    feedback: String,
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct Choice {
    id: String,
    title: String,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.title)
    }
}

struct Stats {
    from: String,
    to: String,
    provider: Choice,
    model: Choice,
    page: usize,
}

impl Default for Stats {
    fn default() -> Self {
        let today = Local::now().date_naive();
        Self {
            from: (today - Days::new(6)).to_string(),
            to: today.to_string(),
            provider: Choice {
                id: String::new(),
                title: "全部 Provider".into(),
            },
            model: all_models(),
            page: 0,
        }
    }
}

struct Detail {
    id: String,
    capture: Option<Result<Arc<RequestCapture>, String>>,
    pages: [usize; 2],
}

pub struct State {
    pub logs: Vec<RequestLog>,
    logs_loaded: bool,
    capture_enabled: bool,
    include_content: bool,
    selected: HashSet<String>,
    detail: Option<Detail>,
    confirm: Option<Clear>,
    busy: bool,
    page: usize,
    stats: Stats,
}

impl Default for State {
    fn default() -> Self {
        Self {
            logs: Vec::new(),
            logs_loaded: false,
            capture_enabled: false,
            include_content: true,
            selected: HashSet::new(),
            detail: None,
            confirm: None,
            busy: false,
            page: 0,
            stats: Stats::default(),
        }
    }
}

fn msg(message: Message) -> AppMessage {
    AppMessage::Requests(message)
}

impl State {
    pub fn refresh(&mut self, backend: &Backend) -> Task<AppMessage> {
        if self.busy {
            return Task::none();
        }
        self.capture_enabled = commands::get_content_capture_status(&backend.state).enabled;
        self.busy = true;
        self.load(backend)
    }

    fn load(&self, backend: &Backend) -> Task<AppMessage> {
        let state = backend.state.clone();
        Task::perform(
            blocking(move || commands::list_request_logs(&state, None)),
            |result| msg(Message::Loaded(result)),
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
            Message::Loaded(result) => {
                self.busy = false;
                self.logs_loaded = true;
                match result {
                    Ok(logs) => {
                        let ids: HashSet<&str> = logs.iter().map(|log| log.id.as_str()).collect();
                        self.selected.retain(|id| ids.contains(id.as_str()));
                        if self
                            .detail
                            .as_ref()
                            .is_some_and(|detail| !ids.contains(detail.id.as_str()))
                        {
                            self.detail = None;
                        }
                        self.page = self.page.min(last_page(logs.len()));
                        self.logs = logs;
                    }
                    Err(error) => *notice = Some((error, true)),
                }
            }
            Message::CaptureEnabled(enabled) => {
                if !self.busy {
                    return self.mutate(backend, move |backend| {
                        commands::set_content_capture_enabled(&backend.state, enabled)?;
                        Ok(if enabled {
                            "已开始记录请求与响应内容"
                        } else {
                            "已停止记录新的请求与响应内容"
                        }
                        .into())
                    });
                }
            }
            Message::Mutated(result) => {
                match result {
                    Ok(message) => *notice = Some((message, false)),
                    Err(error) => *notice = Some((error, true)),
                }
                self.capture_enabled = commands::get_content_capture_status(&backend.state).enabled;
                self.confirm = None;
                self.detail = None;
                return self.load(backend);
            }
            Message::Toggle(id, checked) if !self.busy => {
                if checked {
                    self.selected.insert(id);
                } else {
                    self.selected.remove(&id);
                }
            }
            Message::IncludeContent(enabled) => self.include_content = enabled,
            Message::SelectAll if !self.busy => {
                self.selected = self.logs.iter().map(|log| log.id.clone()).collect();
            }
            Message::Invert if !self.busy => {
                self.selected = self
                    .logs
                    .iter()
                    .filter(|log| !self.selected.contains(&log.id))
                    .map(|log| log.id.clone())
                    .collect();
            }
            Message::SelectNone if !self.busy => self.selected.clear(),
            Message::Prompt(clear) if !self.busy => {
                self.confirm = Some(clear);
                return reset_scroll();
            }
            Message::ConfirmClear => {
                if let Some(clear) = self.confirm.filter(|_| !self.busy) {
                    return self.mutate(backend, move |backend| match clear {
                        Clear::Contents => {
                            commands::clear_request_captures(&backend.state)?;
                            Ok("已清空请求与响应正文".into())
                        }
                        Clear::Logs => {
                            commands::clear_request_logs(&backend.state)?;
                            Ok("已清空请求记录".into())
                        }
                    });
                }
            }
            Message::Back => {
                if !self.busy {
                    let closed = self.detail.take().is_some() | self.confirm.take().is_some();
                    if closed {
                        *notice = None;
                        return reset_scroll();
                    }
                }
            }
            Message::Open(id) => {
                if let Some(log) = self.logs.iter().find(|log| log.id == id) {
                    let mut task = reset_scroll();
                    if log.content_captured {
                        let state = backend.state.clone();
                        let id = id.clone();
                        task = task.chain(Task::perform(
                            blocking({
                                let id = id.clone();
                                move || commands::get_request_capture(&state, id).map(Arc::new)
                            }),
                            move |result| msg(Message::DetailLoaded(id.clone(), result)),
                        ));
                    }
                    self.detail = Some(Detail {
                        id,
                        capture: None,
                        pages: [0; 2],
                    });
                    *notice = None;
                    return task;
                }
            }
            Message::DetailLoaded(id, result) => {
                if let Some(detail) = self.detail.as_mut().filter(|detail| detail.id == id) {
                    detail.capture = Some(result);
                }
            }
            Message::Transfer(transfer) if !self.busy => {
                let logs: Vec<_> = self
                    .logs
                    .iter()
                    .filter(|log| {
                        (self.selected.is_empty() && !matches!(transfer, Transfer::Copy))
                            || self.selected.contains(&log.id)
                    })
                    .cloned()
                    .collect();
                if !logs.is_empty() {
                    self.busy = true;
                    let state = backend.state.clone();
                    let include_content = self.include_content;
                    return Task::perform(
                        blocking(move || {
                            let (content, failures, format) = match transfer {
                                Transfer::Csv => {
                                    (request_export::csv(&logs)?, 0, Some(ExportFormat::Csv))
                                }
                                Transfer::Copy | Transfer::Json => {
                                    let (content, failures) =
                                        request_export::json(&logs, include_content, |id| {
                                            state.db.get_request_capture(id)
                                        })?;
                                    (
                                        content,
                                        failures,
                                        matches!(transfer, Transfer::Json)
                                            .then_some(ExportFormat::Json),
                                    )
                                }
                            };
                            let count = logs.len();
                            let mut feedback = if format.is_some() {
                                format!("已导出 {count} 条记录")
                            } else {
                                format!("已复制 {count} 条记录")
                            };
                            if failures > 0 {
                                feedback.push_str(&format!(
                                    "，{failures} 条正文读取失败（见 captureReadError）"
                                ));
                            }
                            Ok(Export {
                                content,
                                format,
                                feedback,
                            })
                        }),
                        |result| msg(Message::Prepared(result)),
                    );
                }
            }
            Message::Prepared(result) => match result {
                Ok(export) => return self.transfer(export),
                Err(error) => {
                    self.busy = false;
                    *notice = Some((error, true));
                }
            },
            Message::Body(body, save) => {
                if !self.busy {
                    if let Some(Ok(capture)) = self
                        .detail
                        .as_ref()
                        .and_then(|detail| detail.capture.as_ref())
                    {
                        let (name, content) = match body {
                            Body::Request => ("请求", &capture.request_content),
                            Body::Response => ("响应", &capture.response_content),
                        };
                        if let Some(content) = content {
                            let export = Export {
                                content: content.clone(),
                                format: save.then_some(ExportFormat::Txt),
                                feedback: if save {
                                    format!("已保存{name}原文")
                                } else {
                                    format!("已复制{name}原文")
                                },
                            };
                            return self.transfer(export);
                        }
                    }
                }
            }
            Message::BodyPage(body, page) => {
                if let Some(detail) = &mut self.detail {
                    detail.pages[body as usize] = page;
                    return iced::widget::operation::snap_to(
                        body.scroll_id(),
                        scrollable::RelativeOffset::START,
                    );
                }
            }
            Message::Saved(result) => {
                self.busy = false;
                match result {
                    Ok(Some(message)) => *notice = Some((message, false)),
                    Ok(None) => {}
                    Err(error) => *notice = Some((error, true)),
                }
                return reset_scroll();
            }
            Message::LogPage(page) => {
                self.page = page.min(last_page(self.logs.len()));
                return reset_scroll();
            }
            Message::StatsPage(page) => {
                self.stats.page = page;
                return reset_scroll();
            }
            Message::Date(from, date) => {
                if from {
                    self.stats.from = date;
                } else {
                    self.stats.to = date;
                }
                self.stats.page = 0;
            }
            Message::Provider(provider) => {
                self.stats.provider = provider;
                self.stats.model = all_models();
                self.stats.page = 0;
            }
            Message::Model(model) => {
                self.stats.model = model;
                self.stats.page = 0;
            }
            Message::ResetDates => self.stats = Stats::default(),
            _ => {}
        }
        Task::none()
    }

    fn mutate(
        &mut self,
        backend: &Backend,
        f: impl FnOnce(Backend) -> Result<String, String> + Send + 'static,
    ) -> Task<AppMessage> {
        self.busy = true;
        let backend = backend.clone();
        Task::perform(blocking(move || f(backend)), |result| {
            msg(Message::Mutated(result))
        })
    }

    fn transfer(&mut self, export: Export) -> Task<AppMessage> {
        let Export {
            content,
            format,
            feedback,
        } = export;
        if let Some(format) = format {
            self.busy = true;
            save_file(content, format, feedback)
        } else {
            self.busy = false;
            copy(content, feedback).chain(reset_scroll())
        }
    }

    pub fn view(&self, ink: Ink) -> Element<'_> {
        if let Some(clear) = self.confirm {
            let (title, description) = match clear {
                Clear::Contents => (
                    "清空已记录的正文？",
                    "请求元数据将保留。已写入的请求和响应正文将永久删除。",
                ),
                Clear::Logs => (
                    "清空全部请求记录？",
                    "请求元数据、Token 用量和对应正文将永久删除。",
                ),
            };
            return column![
                heading(title, description, ink),
                row![
                    action(
                        "取消",
                        (!self.busy).then_some(msg(Message::Back)),
                        ink,
                        ButtonKind::Plain
                    ),
                    action(
                        "确认清空",
                        (!self.busy).then_some(msg(Message::ConfirmClear)),
                        ink,
                        ButtonKind::Danger
                    ),
                ]
                .spacing(8),
            ]
            .spacing(16)
            .into();
        }
        if let Some(detail) = &self.detail {
            if let Some(log) = self.logs.iter().find(|log| log.id == detail.id) {
                return self.detail_view(log, detail, ink);
            }
        }

        let can_select = !self.busy && !self.logs.is_empty();
        let can_copy = can_select && !self.selected.is_empty();
        let all = self.selected.len() == self.logs.len();
        let scope = if self.selected.is_empty() {
            "全部"
        } else {
            "所选"
        };
        let bar = panel(
            column![
                row![
                    checkbox(self.capture_enabled)
                        .label("记录请求与响应正文")
                        .text_shaping(text::Shaping::Advanced)
                        .on_toggle_maybe(
                            (!self.busy).then_some(|enabled| msg(Message::CaptureEnabled(enabled)))
                        ),
                    space::horizontal(),
                    action(
                        "清空正文",
                        (!self.busy
                            && (self.capture_enabled
                                || self.logs.iter().any(|log| log.content_captured)))
                        .then_some(msg(Message::Prompt(Clear::Contents))),
                        ink,
                        ButtonKind::Plain
                    ),
                    action(
                        "清空记录",
                        can_select.then_some(msg(Message::Prompt(Clear::Logs))),
                        ink,
                        ButtonKind::Danger
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                rule(ink),
                row![
                    label(
                        format!("已选 {} / {}", self.selected.len(), self.logs.len()),
                        13
                    )
                    .font(BOLD),
                    action(
                        if all && can_select {
                            "取消全选"
                        } else {
                            "全选"
                        },
                        can_select.then_some(msg(if all {
                            Message::SelectNone
                        } else {
                            Message::SelectAll
                        })),
                        ink,
                        ButtonKind::Plain
                    ),
                    action(
                        "反选",
                        can_select.then_some(msg(Message::Invert)),
                        ink,
                        ButtonKind::Plain
                    ),
                    action(
                        "取消选择",
                        can_copy.then_some(msg(Message::SelectNone)),
                        ink,
                        ButtonKind::Plain
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                row![
                    checkbox(self.include_content)
                        .label("JSON 与复制含正文")
                        .text_shaping(text::Shaping::Advanced)
                        .on_toggle_maybe(
                            (!self.busy).then_some(|enabled| msg(Message::IncludeContent(enabled)))
                        ),
                    space::horizontal(),
                    action(
                        "复制所选",
                        can_copy.then_some(msg(Message::Transfer(Transfer::Copy))),
                        ink,
                        ButtonKind::Plain
                    ),
                    action(
                        format!("导出{scope} JSON"),
                        can_select.then_some(msg(Message::Transfer(Transfer::Json))),
                        ink,
                        ButtonKind::Primary
                    ),
                    action(
                        format!("导出{scope} CSV"),
                        can_select.then_some(msg(Message::Transfer(Transfer::Csv))),
                        ink,
                        ButtonKind::Plain
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(8),
            ink,
        );

        let mut table = column![].spacing(8);
        if self.logs.is_empty() {
            table = table.push(if self.logs_loaded {
                empty("暂无请求记录", "请求经过本地代理后会显示在这里。", ink)
            } else {
                label("正在读取请求记录…", 13).color(ink.muted).into()
            });
        } else {
            table = table.push(inset(
                row![
                    container(space()).width(22),
                    col("开始时间", 2, ink),
                    col("Provider / 模型", 3, ink),
                    col("状态 / 结果", 2, ink),
                    col("耗时 / 重试", 2, ink),
                    col("详情", 1, ink),
                ]
                .spacing(8),
                ink,
            ));
            for log in self.logs.iter().skip(self.page * PAGE_SIZE).take(PAGE_SIZE) {
                table = table
                    .push(container(self.log_row(log, ink)).padding([0, 12]))
                    .push(rule(ink));
            }
            table = table.push(pager(self.page, self.logs.len(), Message::LogPage, ink));
        }
        column![
            row![
                heading(
                    "请求记录",
                    "查看本地代理的请求状态、耗时和已记录的正文。",
                    ink
                ),
                space::horizontal(),
                action(
                    if self.busy { "处理中…" } else { "刷新" },
                    (!self.busy).then_some(msg(Message::Refresh)),
                    ink,
                    ButtonKind::Plain
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            bar,
            panel(table, ink),
        ]
        .spacing(16)
        .into()
    }

    fn log_row<'a>(&self, log: &'a RequestLog, ink: Ink) -> Element<'a> {
        let id = log.id.clone();
        row![
            container(
                checkbox(self.selected.contains(&log.id))
                    .size(16)
                    .on_toggle_maybe(
                        (!self.busy)
                            .then_some(move |checked| msg(Message::Toggle(id.clone(), checked)))
                    )
            )
            .width(22),
            mono(time(&log.started_at), 12)
                .width(Length::FillPortion(2))
                .color(ink.secondary),
            column![
                label(log.provider_name.as_deref().unwrap_or("—"), 13).font(BOLD),
                label(log.model.as_deref().unwrap_or("—"), 12).color(ink.muted),
            ]
            .spacing(2)
            .width(Length::FillPortion(3)),
            column![
                http_status(log.status_code, ink),
                label(outcome(&log.outcome), 12).color(ink.secondary),
            ]
            .spacing(2)
            .width(Length::FillPortion(2)),
            column![
                mono(format!("{} ms", log.duration_ms), 13),
                label(format!("重试 {}", log.retry_count), 12).color(ink.muted),
            ]
            .spacing(2)
            .width(Length::FillPortion(2)),
            container(action(
                if log.content_captured {
                    "正文"
                } else {
                    "详情"
                },
                msg(Message::Open(log.id.clone())),
                ink,
                ButtonKind::Plain
            ))
            .width(Length::FillPortion(1)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    fn detail_view<'a>(&'a self, log: &'a RequestLog, detail: &'a Detail, ink: Ink) -> Element<'a> {
        let mut content = column![
            row![
                heading("请求详情", "查看请求元数据与捕获的原文。", ink),
                space::horizontal(),
                action(
                    "返回记录",
                    (!self.busy).then_some(msg(Message::Back)),
                    ink,
                    ButtonKind::Plain
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            panel(
                column![
                    mono(log.id.as_str(), 12).color(ink.muted),
                    row![
                        http_status(log.status_code, ink),
                        label(outcome(&log.outcome), 13)
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    mono(
                        format!(
                            "{}   ·   {} ms   ·   重试 {}   ·   {}",
                            time(&log.started_at),
                            log.duration_ms,
                            log.retry_count,
                            log.request_bytes
                                .map(|bytes| format!("{bytes} B"))
                                .unwrap_or_else(|| "未知请求大小".into())
                        ),
                        13
                    )
                    .color(ink.secondary),
                    label(
                        format!(
                            "{}  /  {}",
                            log.provider_name.as_deref().unwrap_or("—"),
                            log.model.as_deref().unwrap_or("—")
                        ),
                        14
                    )
                    .font(BOLD),
                ]
                .spacing(8),
                ink
            ),
        ]
        .spacing(16);
        if let Some(error) = &log.error {
            content = content.push(label(error.as_str(), 13).color(ink.danger));
        }
        match &detail.capture {
            Some(Ok(capture)) => {
                if let Some(error) = &capture.capture_error {
                    content = content.push(label(error.as_str(), 13).color(ink.danger));
                }
                content = content
                    .push(self.body(
                        capture,
                        Body::Request,
                        detail.pages[Body::Request as usize],
                        ink,
                    ))
                    .push(self.body(
                        capture,
                        Body::Response,
                        detail.pages[Body::Response as usize],
                        ink,
                    ));
            }
            Some(Err(error)) => content = content.push(label(error.as_str(), 13).color(ink.danger)),
            None if log.content_captured => {
                content = content.push(label("正在读取正文…", 13).color(ink.muted))
            }
            None => content = content.push(label("此请求没有记录正文。", 13).color(ink.muted)),
        }
        content.into()
    }

    fn body<'a>(
        &self,
        capture: &'a RequestCapture,
        body: Body,
        page: usize,
        ink: Ink,
    ) -> Element<'a> {
        let (title, kind, bytes, complete, content) = match body {
            Body::Request => (
                "请求原文",
                &capture.request_content_type,
                capture.request_captured_bytes,
                capture.request_complete,
                &capture.request_content,
            ),
            Body::Response => (
                "响应原文",
                &capture.response_content_type,
                capture.response_captured_bytes,
                capture.response_complete,
                &capture.response_content,
            ),
        };
        let enabled = !self.busy && content.is_some();
        let mut section_body = column![row![
            mono(
                format!(
                    "{}  ·  {bytes} B  ·  {}",
                    kind.as_deref().unwrap_or("未知类型"),
                    if complete { "完整" } else { "未完整" }
                ),
                12
            )
            .color(ink.secondary)
            .width(Length::Fill),
            action(
                "复制原文",
                enabled.then_some(msg(Message::Body(body, false))),
                ink,
                ButtonKind::Plain
            ),
            action(
                "保存原文",
                enabled.then_some(msg(Message::Body(body, true))),
                ink,
                ButtonKind::Plain
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),]
        .spacing(8);
        if let Some(content) = content {
            let last = content.len().saturating_sub(1) / PREVIEW_BYTES;
            let page = page.min(last);
            let start = content.floor_char_boundary(page * PREVIEW_BYTES);
            let end = content.floor_char_boundary(((page + 1) * PREVIEW_BYTES).min(content.len()));
            section_body = section_body.push(inset(
                scrollable(mono(&content[start..end], 12))
                    .id(body.scroll_id())
                    .height(160)
                    .width(Length::Fill),
                ink,
            ));
            if last > 0 {
                section_body = section_body.push(
                    row![
                        label(format!("第 {} / {} 段", page + 1, last + 1), 12).color(ink.muted),
                        space::horizontal(),
                        action(
                            "上一段",
                            (page > 0).then(|| msg(Message::BodyPage(body, page - 1))),
                            ink,
                            ButtonKind::Plain
                        ),
                        action(
                            "下一段",
                            (page < last).then(|| msg(Message::BodyPage(body, page + 1))),
                            ink,
                            ButtonKind::Plain
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
        } else {
            section_body = section_body.push(label("内容文件不可用。", 13).color(ink.muted));
        }
        section(title, section_body, ink)
    }

    pub fn statistics(&self, ink: Ink) -> Element<'_> {
        let mut providers = BTreeMap::new();
        let mut models = BTreeSet::new();
        for log in &self.logs {
            let id = provider_id(log);
            providers.entry(id.clone()).or_insert_with(|| Choice {
                id: id.clone(),
                title: log.provider_name.clone().unwrap_or_else(|| "未选择".into()),
            });
            if let Some(model) = &log.model {
                if self.stats.provider.id.is_empty() || self.stats.provider.id == id {
                    models.insert(model.clone());
                }
            }
        }

        let mut provider_choices: Vec<_> = providers.into_values().collect();
        provider_choices.sort_by(|a, b| a.title.cmp(&b.title));
        provider_choices.insert(
            0,
            Choice {
                id: String::new(),
                title: "全部 Provider".into(),
            },
        );
        let mut model_choices = vec![all_models()];
        model_choices.extend(models.into_iter().map(|title| Choice {
            id: title.clone(),
            title,
        }));
        let filters = panel(
            row![
                field(
                    "开始日期",
                    text_input("YYYY-MM-DD", &self.stats.from)
                        .size(14)
                        .padding(10)
                        .on_input(|date| msg(Message::Date(true, date)))
                ),
                field(
                    "结束日期",
                    text_input("YYYY-MM-DD", &self.stats.to)
                        .size(14)
                        .padding(10)
                        .on_input(|date| msg(Message::Date(false, date)))
                ),
                field(
                    "Provider",
                    pick_list(
                        provider_choices,
                        Some(self.stats.provider.clone()),
                        |choice| msg(Message::Provider(choice))
                    )
                    .text_shaping(text::Shaping::Advanced)
                    .padding(10)
                    .width(Length::Fill)
                ),
                field(
                    "模型",
                    pick_list(model_choices, Some(self.stats.model.clone()), |model| msg(
                        Message::Model(model)
                    ))
                    .text_shaping(text::Shaping::Advanced)
                    .padding(10)
                    .width(Length::Fill)
                ),
                action("重置", msg(Message::ResetDates), ink, ButtonKind::Plain),
            ]
            .spacing(8)
            .align_y(Alignment::End),
            ink,
        );
        let mut content = column![
            row![
                heading("Token 统计", "按日期、Provider 和模型查看请求用量。", ink),
                space::horizontal(),
                action(
                    if self.busy { "处理中…" } else { "刷新" },
                    (!self.busy).then_some(msg(Message::Refresh)),
                    ink,
                    ButtonKind::Plain
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            filters,
        ]
        .spacing(16);

        let (Ok(from), Ok(to)) = (parse_date(&self.stats.from), parse_date(&self.stats.to)) else {
            return content
                .push(label("日期格式为 YYYY-MM-DD，可留空。", 13).color(ink.danger))
                .into();
        };
        if matches!((from, to), (Some(from), Some(to)) if from > to) {
            return content
                .push(label("开始日期应早于或等于结束日期。", 13).color(ink.danger))
                .into();
        }
        let mut rows = Vec::new();
        let (mut used, mut input, mut output, mut cached, mut reasoning) =
            (0, 0i64, 0i64, 0i64, 0i64);
        for log in &self.logs {
            if (!self.stats.provider.id.is_empty() && self.stats.provider.id != provider_id(log))
                || (!self.stats.model.id.is_empty()
                    && log.model.as_deref() != Some(self.stats.model.id.as_str()))
            {
                continue;
            }
            if from.is_some() || to.is_some() {
                let Some(date) = local_time(&log.started_at).map(|t| t.date_naive()) else {
                    continue;
                };
                if from.is_some_and(|from| date < from) || to.is_some_and(|to| date > to) {
                    continue;
                }
            }
            rows.push(log);
            used += usize::from(
                log.input_tokens.is_some()
                    || log.output_tokens.is_some()
                    || log.total_tokens.is_some(),
            );
            input = input.saturating_add(log.input_tokens.unwrap_or(0));
            output = output.saturating_add(log.output_tokens.unwrap_or(0));
            cached = cached.saturating_add(log.cached_input_tokens.unwrap_or(0));
            reasoning = reasoning.saturating_add(log.reasoning_tokens.unwrap_or(0));
        }
        let page = self.stats.page.min(last_page(rows.len()));
        content = content.push(
            panel(
                row![
                    metric(
                        "请求数",
                        rows.len().to_string(),
                        format!("{used} 条包含用量"),
                        ink
                    ),
                    metric(
                        "输入 Token",
                        input.to_string(),
                        format!("缓存输入 {cached}"),
                        ink
                    ),
                    metric(
                        "输出 Token",
                        output.to_string(),
                        format!("推理输出 {reasoning}"),
                        ink
                    ),
                    metric(
                        "缓存命中率",
                        percentage(Some(input), Some(cached)),
                        format!("{cached} 个缓存 Token"),
                        ink
                    ),
                ]
                .spacing(4),
                ink,
            )
            .padding(4),
        );

        if rows.is_empty() {
            let text = if self.logs_loaded {
                "当前筛选没有匹配记录"
            } else {
                "正在读取请求记录…"
            };
            return content
                .push(panel(
                    empty(text, "可按日期、Provider 或模型调整范围。", ink),
                    ink,
                ))
                .into();
        }
        let mut table = column![inset(
            row![
                col("时间", 2, ink),
                col("Provider / 模型", 3, ink),
                col("输入", 1, ink),
                col("输出", 1, ink),
                col("缓存", 1, ink),
                col("命中率", 1, ink),
                col("推理", 1, ink),
                col("状态", 1, ink),
            ]
            .spacing(8),
            ink
        )]
        .spacing(8);
        let count = rows.len();
        for log in rows.into_iter().skip(page * PAGE_SIZE).take(PAGE_SIZE) {
            let value = |n: Option<i64>| {
                mono(n.map_or_else(|| "—".into(), |v| v.to_string()), 12)
                    .width(Length::FillPortion(1))
            };
            table = table
                .push(
                    container(
                        row![
                            mono(time(&log.started_at), 12).width(Length::FillPortion(2)),
                            column![
                                label(log.provider_name.as_deref().unwrap_or("—"), 13).font(BOLD),
                                label(log.model.as_deref().unwrap_or("—"), 12).color(ink.secondary),
                            ]
                            .width(Length::FillPortion(3)),
                            value(log.input_tokens),
                            value(log.output_tokens),
                            value(log.cached_input_tokens),
                            mono(percentage(log.input_tokens, log.cached_input_tokens), 12)
                                .width(Length::FillPortion(1)),
                            value(log.reasoning_tokens),
                            container(http_status(log.status_code, ink))
                                .width(Length::FillPortion(1)),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .padding([0, 12]),
                )
                .push(rule(ink));
        }
        table = table.push(pager(page, count, Message::StatsPage, ink));
        content.push(panel(table, ink)).into()
    }
}

fn save_file(content: String, format: ExportFormat, feedback: String) -> Task<AppMessage> {
    let mut pending = Some((content, feedback));
    window::latest()
        .then(move |id| match id {
            Some(id) => window::run(id, move |window| {
                format.dialog().set_parent(window).save_file()
            })
            .map(Some),
            None => Task::done(None),
        })
        .then(move |dialog| {
            let Some((content, feedback)) = pending.take() else {
                return Task::none();
            };
            Task::perform(
                async move {
                    let dialog = dialog.ok_or("无法打开保存对话框")?;
                    let Some(file) = dialog.await else {
                        return Ok(None);
                    };
                    let path = file.path().to_owned();
                    blocking(move || {
                        std::fs::write(&path, content)
                            .map_err(|error| format!("无法保存导出文件：{error}"))?;
                        Ok(Some(format!("{feedback} · {}", path.display())))
                    })
                    .await
                },
                |result| msg(Message::Saved(result)),
            )
        })
}

fn all_models() -> Choice {
    Choice {
        id: String::new(),
        title: "全部模型".into(),
    }
}

fn col<'a>(label_text: &'static str, width: u16, ink: Ink) -> Element<'a> {
    label(label_text, 12)
        .font(BOLD)
        .color(ink.secondary)
        .width(Length::FillPortion(width))
        .into()
}

fn last_page(count: usize) -> usize {
    count.saturating_sub(1) / PAGE_SIZE
}

fn pager<'a>(page: usize, count: usize, message: fn(usize) -> Message, ink: Ink) -> Element<'a> {
    let last = last_page(count);
    row![
        label(
            format!("第 {} / {} 页 · {count} 条", page + 1, last + 1),
            13
        )
        .color(ink.muted),
        space::horizontal(),
        action(
            "上一页",
            (page > 0).then(|| msg(message(page - 1))),
            ink,
            ButtonKind::Plain
        ),
        action(
            "下一页",
            (page < last).then(|| msg(message(page + 1))),
            ink,
            ButtonKind::Plain
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

fn provider_id(log: &RequestLog) -> String {
    log.provider_id
        .clone()
        .unwrap_or_else(|| format!("name:{}", log.provider_name.as_deref().unwrap_or("unknown")))
}

fn local_time(value: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|time| time.with_timezone(&Local))
}

pub fn time(value: &str) -> String {
    local_time(value)
        .map(|time| time.format("%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| value.to_owned())
}

fn parse_date(value: &str) -> Result<Option<NaiveDate>, chrono::ParseError> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map(Some)
}

fn percentage(input: Option<i64>, cached: Option<i64>) -> String {
    match (input, cached) {
        (Some(input), Some(cached)) if input > 0 => {
            format!("{:.1}%", cached as f64 * 100.0 / input as f64)
        }
        _ => "—".into(),
    }
}

pub fn http_status<'a>(code: Option<u16>, ink: Ink) -> Element<'a> {
    badge(
        code.map_or_else(|| "ERR".into(), |code| code.to_string()),
        match code {
            Some(100..=399) => Tone::Active,
            _ => Tone::Danger,
        },
        ink,
    )
}

fn outcome(value: &str) -> &str {
    match value {
        "completed" => "完成",
        "completed_client_disconnect" => "完成后客户端断开",
        "cancelled" => "请求未完成",
        "client_disconnected" => "客户端断开（响应未完成）",
        "client_cancelled" => "客户端断开（历史记录）",
        "proxy_error" => "代理错误",
        "upstream_http_error" => "上游错误",
        "stream_error" => "流中断",
        "streaming" => "传输中",
        other => other,
    }
}
