#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use anyhow::Result;
use board_revision::{
    config::{Config, Mode, Target},
    model, workflow,
};
use eframe::egui::{self, FontData, FontDefinitions, FontFamily, RichText};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

#[path = "desktop/review.rs"]
mod review;
#[path = "desktop/theme.rs"]
mod theme;
use theme::{ACCENT, ERROR, INFO, MUTED, WARNING};

fn main() -> eframe::Result {
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1380.0, 850.0])
            .with_min_inner_size([940.0, 650.0]),
        ..Default::default()
    };
    eframe::run_native(
        "板卡改版 Agent",
        native,
        Box::new(|context| {
            theme::install(&context.egui_ctx);
            load_fonts(&context.egui_ctx);
            let mut desktop = Desktop::default();
            desktop.refresh();
            Ok(Box::new(desktop))
        }),
    )
}

fn load_fonts(ctx: &egui::Context) {
    let windows = std::env::var_os("WINDIR").map(PathBuf::from);
    let font = windows
        .into_iter()
        .flat_map(|folder| ["msyh.ttc", "simsun.ttc"].map(|name| folder.join("Fonts").join(name)))
        .find_map(|path| fs::read(path).ok());
    if let Some(font) = font {
        let mut fonts = FontDefinitions::default();
        fonts
            .font_data
            .insert("cjk".into(), Arc::new(FontData::from_owned(font)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push("cjk".into());
        }
        ctx.set_fonts(fonts);
    }
}

enum Event {
    Note(String),
    Finished(Result<Done>),
}

enum Done {
    Status(String),
    Draft(model::Draft),
    Plan(PathBuf),
    Update,
}

struct RunView {
    path: PathBuf,
    report: workflow::Report,
    plan: Option<workflow::Plan>,
    changes: Option<Vec<workflow::Change>>,
    eda_path: Option<PathBuf>,
}

impl RunView {
    fn load(path: &Path) -> Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            report: workflow::report(path)?,
            plan: workflow::read_plan(path).ok(),
            changes: workflow::read_changes(path).ok(),
            eda_path: board_revision::io::read_json(&path.join("eda-working.json")).ok(),
        })
    }
}

#[derive(Default)]
struct Desktop {
    config: Config,
    key: String,
    original: String,
    request: String,
    draft: Option<model::Draft>,
    notes: Vec<String>,
    running: Option<mpsc::Receiver<Event>>,
    action: &'static str,
    history: Vec<(PathBuf, workflow::Report)>,
    selected: Option<Arc<RunView>>,
    board: String,
    port: String,
    review: review::Review,
    focus_request: bool,
    full_review: bool,
    config_open: bool,
    last_error: Option<String>,
}

impl Desktop {
    fn start(
        &mut self,
        ctx: &egui::Context,
        action: &'static str,
        f: impl FnOnce(mpsc::Sender<Event>, egui::Context) -> Result<Done> + Send + 'static,
    ) {
        if self.running.is_some() {
            return;
        }
        self.last_error = None;
        self.action = action;
        self.notes.push(action.into());
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = f(send.clone(), ctx.clone());
            let _ = send.send(Event::Finished(result));
            ctx.request_repaint();
        });
        self.running = Some(receive);
    }

    fn receive(&mut self) {
        let Some(rx) = &self.running else { return };
        let messages: Vec<_> = rx.try_iter().collect();
        for event in messages {
            match event {
                Event::Note(s) => self.notes.push(s),
                Event::Finished(result) => {
                    self.running = None;
                    match result {
                        Ok(Done::Draft(draft)) => self.draft = Some(draft),
                        Ok(Done::Plan(path)) => {
                            self.select_run(&path);
                            self.notes.push("计划已生成，请核对变更范围。".into());
                        }
                        Ok(Done::Status(status)) => self.notes.push(status),
                        Ok(Done::Update) => {
                            self.notes.push("本阶段已执行，详见变更和产物。".into())
                        }
                        Err(err) => self.last_error = Some(format!("{err:#}")),
                    }
                    self.refresh();
                }
            }
        }
    }

    fn refresh(&mut self) {
        self.history = fs::read_dir(&self.config.runs)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                workflow::report(&e.path())
                    .ok()
                    .map(|report| (e.path(), report))
            })
            .collect();
        self.history.sort_by_key(|(path, _)| {
            std::cmp::Reverse(
                fs::metadata(path.join("manifest.json"))
                    .and_then(|m| m.modified())
                    .ok(),
            )
        });
        if let Some(run) = &self.selected
            && let Ok(updated) = RunView::load(&run.path)
        {
            self.selected = Some(Arc::new(updated));
        }
    }

    fn select_run(&mut self, path: &Path) {
        match RunView::load(path) {
            Ok(run) => {
                self.selected = Some(Arc::new(run));
                self.review = review::Review::default();
            }
            Err(error) => self.last_error = Some(format!("{error:#}")),
        }
    }

    fn load_config(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("TOML", &["toml"])
            .pick_file()
        {
            match Config::load(&path) {
                Ok(config) => {
                    self.config = config;
                    self.selected = None;
                    self.full_review = false;
                    self.refresh();
                }
                Err(error) => self.last_error = Some(format!("{error:#}")),
            }
        }
    }

    fn workspace(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "工作区");
        ui.add_enabled_ui(self.running.is_none(), |ui| {
            if ui
                .add_sized(
                    [ui.available_width(), 36.0],
                    egui::Button::new("＋ 新建任务"),
                )
                .clicked()
            {
                self.selected = None;
                self.full_review = false;
                self.review = review::Review::default();
                self.request.clear();
                self.original.clear();
                self.notes.clear();
                self.draft = None;
                self.last_error = None;
                self.focus_request = true;
            }
            let eda = self.config.mode.eda();
            let input = if eda {
                &mut self.config.eda.project
            } else {
                &mut self.config.input.netlist
            };
            if picker(
                ui,
                if eda { "EDA 工程" } else { "输入网表" },
                input.as_deref(),
            ) {
                let dialog = rfd::FileDialog::new();
                let path = if eda {
                    dialog.add_filter("嘉立创 EDA", &["eprj3"])
                } else {
                    dialog.add_filter("JSON 网表", &["json", "enet"])
                }
                .pick_file();
                if path.is_some() {
                    *input = path;
                }
            }

            if self.config.mode.firmware() {
                let chosen = self
                    .config
                    .firmware
                    .target
                    .as_ref()
                    .map(|target| target.repo.as_path());
                if picker(ui, "目标固件仓库", chosen)
                    && let Some(path) = rfd::FileDialog::new().pick_folder()
                {
                    self.config
                        .firmware
                        .target
                        .get_or_insert_with(empty_target)
                        .repo = path;
                    self.config_open = true;
                }
            }
            ui.horizontal(|ui| {
                let count = self.config.sources.local_dirs.len();
                let label = if count == 0 {
                    "器件资料".into()
                } else {
                    format!("器件资料 ({count})")
                };
                ui.collapsing(label, |ui| {
                    if self.config.sources.local_dirs.is_empty() {
                        ui.weak("尚未添加资料目录");
                    }
                    for item in &self.config.sources.local_dirs {
                        path_label(ui, Some(item));
                    }
                });
                if ui.small_button("添加").clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_folder()
                    && !self.config.sources.local_dirs.contains(&path)
                {
                    self.config.sources.local_dirs.push(path);
                }
            });
        });
        ui.add_space(6.0);
        ui.separator();
        ui.horizontal(|ui| {
            theme::section(ui, "最近运行");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("刷新").clicked() {
                    self.refresh();
                }
            });
        });
        let mut next = None;
        egui::ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.history.is_empty() {
                    ui.weak("暂无运行记录");
                }
                for (path, report) in &self.history {
                    let selected = self.selected.as_ref().is_some_and(|run| run.path == *path);
                    let status = if report.error.is_some() {
                        "需处理"
                    } else {
                        stage(&report.stage)
                    };
                    if ui
                        .add_sized(
                            [ui.available_width(), 44.0],
                            egui::Button::new(format!("{}   ·   {status}", short_id(&report.id)))
                                .selected(selected)
                                .truncate(),
                        )
                        .on_hover_text(&report.id)
                        .clicked()
                    {
                        next = Some(path.clone());
                    }
                }
            });
        if let Some(path) = next {
            self.select_run(&path);
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            theme::chip_mark(ui, 36.0);
            ui.label(RichText::new("板卡改版 Agent").strong().size(20.0));
            ui.separator();
            if ui
                .add_enabled(
                    self.running.is_none(),
                    egui::Button::new(mode(self.config.mode)),
                )
                .on_hover_text("更改任务模式")
                .clicked()
            {
                self.config_open = true;
            }
            if let Some(run) = &self.selected {
                theme::status(ui, stage(&run.report.stage), INFO);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(self.running.is_none(), |ui| {
                    if ui.button("项目设置").clicked() {
                        self.config_open = true;
                    }
                    if ui.button("加载配置").clicked() {
                        self.load_config();
                    }
                    if ui.button("环境检查").clicked() {
                        let config = self.config.clone();
                        self.start(ui.ctx(), "检查 EDA 与 Git 环境", move |_, _| {
                            Ok(Done::Status(serde_json::to_string_pretty(
                                &workflow::doctor(&config)?,
                            )?))
                        });
                    }
                });
            });
        });
    }

    fn settings(&mut self, ctx: &egui::Context) {
        let mut open = self.config_open;
        egui::Window::new("项目设置")
            .open(&mut open)
            .default_width(520.0)
            .default_pos(ctx.content_rect().center() - egui::vec2(260.0, 250.0))
            .collapsible(false)
            .fade_in(false)
            .frame(egui::Frame::window(&ctx.style()).inner_margin(16))
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 115.0).clamp(240.0, 640.0))
                    .show(ui, |ui| {
                        theme::section(ui, "任务与模型");
                        egui::ComboBox::from_label("任务模式")
                            .selected_text(mode(self.config.mode))
                            .show_ui(ui, |ui| {
                                for m in [Mode::Combined, Mode::Eda, Mode::Firmware] {
                                    ui.selectable_value(&mut self.config.mode, m, mode(m));
                                }
                            });
                        field(ui, "模型 API 地址", &mut self.config.model.base_url);
                        field(ui, "模型名称", &mut self.config.model.name);
                        ui.label("本次会话 API 密钥");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.key)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        );
                        ui.checkbox(&mut self.config.sources.web_search, "检索在线资料");
                        if self.config.mode.eda() {
                            ui.separator();
                            theme::section(ui, "嘉立创 EDA");
                            let mut board = self.config.eda.board.clone().unwrap_or_default();
                            field(ui, "EDA 板卡名称", &mut board);
                            self.config.eda.board = (!board.trim().is_empty()).then_some(board);
                            path_field(ui, "EDA CLI", &mut self.config.eda.executable);
                        }
                        if self.config.mode.firmware() {
                            ui.separator();
                            theme::section(ui, "目标固件工作区");
                            let target =
                                self.config.firmware.target.get_or_insert_with(empty_target);
                            target_fields(ui, target);
                            ui.collapsing("源固件工作区", |ui| {
                                if self.config.firmware.source.is_none() {
                                    if ui.button("配置源仓库").clicked() {
                                        self.config.firmware.source = Some(empty_target());
                                    }
                                } else if let Some(source) = self.config.firmware.source.as_mut() {
                                    target_fields(ui, source);
                                    if ui.button("移除源配置").clicked() {
                                        self.config.firmware.source = None;
                                    }
                                }
                            });
                            if ui.button("选择实板验证配置").clicked()
                                && let Some(path) = rfd::FileDialog::new()
                                    .add_filter("TOML", &["toml"])
                                    .pick_file()
                            {
                                self.config.test.profile = Some(path);
                            }
                            path_label(ui, self.config.test.profile.as_deref());
                        }
                    });
            });
        self.config_open = open;
    }

    fn conversation(&mut self, ui: &mut egui::Ui, run: Option<&RunView>) {
        if let Some(run) = run {
            self.task(ui, run);
        } else {
            ui.add_space(12.0);
            ui.label(RichText::new("发起板卡改版").strong().size(32.0));
            ui.weak("选择工程和固件工作区，描述目标后生成可审阅的改版计划。");
        }
        ui.add_space(7.0);
        theme::card().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new("改版需求").strong());
            let editor = ui.add(
                egui::TextEdit::multiline(&mut self.request)
                    .desired_width(f32::INFINITY)
                    .desired_rows(6)
                    .margin(egui::Margin::symmetric(12, 10))
                    .hint_text("填写要调整的器件或接口、必须保留的约束，以及期望产物。"),
            );
            if std::mem::take(&mut self.focus_request) {
                editor.request_focus();
            }
            ui.horizontal_wrapped(|ui| {
                let ready = self.running.is_none() && !self.request.trim().is_empty();
                if ui.add_enabled(ready, theme::primary("生成计划")).clicked() {
                    let adopted = self.request.clone();
                    let original = if self.original.is_empty() {
                        adopted.clone()
                    } else {
                        self.original.clone()
                    };
                    let config = self.config.clone();
                    let key = key(&self.key);
                    self.start(ui.ctx(), "生成改版计划", move |sender, ctx| {
                        Ok(Done::Plan(workflow::plan(
                            config,
                            &original,
                            &adopted,
                            key.as_deref(),
                            &progress(sender, ctx),
                        )?))
                    });
                }
                if ui
                    .add_enabled(ready, egui::Button::new("按模板润色"))
                    .clicked()
                {
                    let config = self.config.clone();
                    let request = self.request.clone();
                    let key = key(&self.key);
                    self.start(ui.ctx(), "润色改版需求", move |_, _| {
                        Ok(Done::Draft(model::draft(
                            &config,
                            &request,
                            key.as_deref(),
                        )?))
                    });
                }
                if !self.original.is_empty() && ui.small_button("恢复原文").clicked() {
                    self.request = std::mem::take(&mut self.original);
                }
            });
            if self.config.mode.eda() {
                ui.collapsing("自动注入 EDA 规范", |ui| {
                    ui.label(model::CLI_RULES);
                });
            }
        });

        if let Some(draft) = self.draft.as_mut() {
            theme::card().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("润色草稿").color(ACCENT).strong());
                ui.collapsing("查看原文", |ui| {
                    ui.label(&draft.original);
                });
                ui.add(
                    egui::TextEdit::multiline(&mut draft.proposed)
                        .desired_width(f32::INFINITY)
                        .desired_rows(6),
                );
                for missing in &draft.missing {
                    ui.colored_label(WARNING, missing);
                }
            });
            ui.horizontal(|ui| {
                if ui.add(theme::primary("采用草稿")).clicked()
                    && let Some(draft) = self.draft.take()
                {
                    self.original = draft.original;
                    self.request = draft.proposed;
                }
                if ui.button("关闭草稿").clicked() {
                    self.draft = None;
                }
            });
        }
        self.activity(ui);
    }

    fn activity(&self, ui: &mut egui::Ui) {
        if self.notes.is_empty() && self.last_error.is_none() {
            return;
        }
        ui.add_space(5.0);
        theme::card().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("执行活动").strong());
                if self.running.is_some() {
                    ui.spinner();
                    ui.weak(self.action);
                }
            });
            if let Some(error) = &self.last_error {
                theme::status(ui, "需要处理", ERROR);
                ui.colored_label(ERROR, error);
            }
            for note in self.notes.iter().rev().take(24).rev() {
                if note.starts_with("{\n") {
                    ui.collapsing("环境检查详情", |ui| {
                        ui.monospace(note);
                    });
                } else {
                    ui.horizontal_top(|ui| {
                        ui.colored_label(ACCENT, "•");
                        ui.label(note);
                    });
                }
            }
        });
    }

    fn task(&mut self, ui: &mut egui::Ui, run: &RunView) {
        let report = &run.report;
        theme::card().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                theme::status(
                    ui,
                    stage(&report.stage),
                    if report.error.is_some() {
                        WARNING
                    } else {
                        ACCENT
                    },
                );
                ui.label(RichText::new(short_id(&report.id)).monospace().color(MUTED))
                    .on_hover_text(&report.id);
            });
            if let Some(error) = &report.error {
                ui.colored_label(ERROR, error);
            }
            if let Some(plan) = &run.plan {
                ui.heading(&plan.summary);
                if !plan.constraints.is_empty() {
                    theme::section(ui, "保留约束");
                    for item in &plan.constraints {
                        ui.label(item);
                    }
                }
                for missing in &plan.missing {
                    ui.colored_label(WARNING, format!("待补 · {missing}"));
                }
                ui.collapsing("计划细节与依据", |ui| {
                    for item in plan.evidence.iter().chain(&plan.firmware_requirements) {
                        ui.label(item);
                    }
                    if !plan.edits.is_empty() {
                        ui.monospace(serde_json::to_string_pretty(&plan.edits).unwrap_or_default());
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            self.running.is_none()
                                && plan.missing.is_empty()
                                && matches!(report.stage.as_str(), "planned" | "eda_verified")
                                && (report.stage != "eda_verified" || report.error.is_some()),
                            theme::primary("执行已审阅计划"),
                        )
                        .clicked()
                    {
                        let path = run.path.clone();
                        let key = key(&self.key);
                        self.start(ui.ctx(), "执行已审阅计划", move |sender, ctx| {
                            workflow::apply(&path, key.as_deref(), &progress(sender, ctx))?;
                            Ok(Done::Update)
                        });
                    }
                    if run
                        .changes
                        .as_ref()
                        .is_some_and(|changes| !changes.is_empty())
                        && ui.button("查看变更 →").clicked()
                    {
                        self.full_review = true;
                    }
                });
            } else {
                ui.heading("运行详情");
            }
            if matches!(
                report.stage.as_str(),
                "firmware_built" | "hardware_verified"
            ) {
                ui.separator();
                theme::section(ui, "实板验证");
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.board)
                            .hint_text("样板编号")
                            .desired_width(120.0)
                            .id_salt("board-id"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.port)
                            .hint_text("串口")
                            .desired_width(88.0)
                            .id_salt("board-port"),
                    );
                    if ui.small_button("列出串口").clicked() {
                        match serialport::available_ports() {
                            Ok(ports) if ports.len() == 1 => self.port = ports[0].port_name.clone(),
                            Ok(ports) if !ports.is_empty() => self.notes.push(format!(
                                "可用串口 · {}",
                                ports
                                    .iter()
                                    .map(|port| port.port_name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )),
                            Ok(_) => self.notes.push("未发现可用串口。".into()),
                            Err(error) => {
                                self.last_error = Some(format!("读取串口列表失败 · {error}"))
                            }
                        }
                    }
                    if ui
                        .add_enabled(
                            self.running.is_none()
                                && !self.port.trim().is_empty()
                                && !self.board.trim().is_empty(),
                            egui::Button::new("烧录并验证"),
                        )
                        .clicked()
                    {
                        let path = run.path.clone();
                        let (board, port) =
                            (self.board.trim().to_owned(), self.port.trim().to_owned());
                        self.start(ui.ctx(), "烧录并验证目标板", move |sender, ctx| {
                            workflow::verify(&path, &board, &port, &progress(sender, ctx))?;
                            Ok(Done::Update)
                        });
                    }
                });
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let eco = run.path.join("eco.md");
                if ui
                    .add_enabled(eco.is_file(), egui::Button::new("查看 ECO"))
                    .clicked()
                {
                    open(&eco);
                }
                if ui.button("打开产物目录").clicked() {
                    open(&run.path);
                }
                if let Some(eda_path) = &run.eda_path
                    && ui.button("打开新版工程").clicked()
                {
                    open(eda_path);
                }
            });
        });
    }
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.receive();
        egui::TopBottomPanel::top("header")
            .frame(theme::panel(theme::PANEL, 12))
            .show(ctx, |ui| self.header(ui));
        if !self.full_review || ctx.content_rect().width() >= 1160.0 {
            egui::SidePanel::left("workspace")
                .frame(theme::panel(theme::PANEL, 15))
                .default_width(232.0)
                .width_range(188.0..=285.0)
                .show(ctx, |ui| self.workspace(ui));
        }
        let selected = self.selected.clone();
        if !self.full_review {
            egui::SidePanel::right("changes")
                .frame(theme::panel(theme::PANEL, 16))
                .default_width(300.0)
                .width_range(244.0..=365.0)
                .show(ctx, |ui| {
                    self.full_review = self.review.sidebar(ui, selected.as_deref());
                });
        }
        egui::CentralPanel::default()
            .frame(theme::panel(theme::CANVAS, 23))
            .show(ctx, |ui| {
                if self.full_review
                    && let Some(run) = &selected
                {
                    if ui.button("← 返回任务").clicked() {
                        self.full_review = false;
                    }
                    if self.full_review {
                        if let Some(followup) = self.review.full(ui, run) {
                            if !self.request.trim().is_empty() {
                                self.request.push_str("\n\n");
                            }
                            self.request.push_str(&followup);
                            self.full_review = false;
                            self.focus_request = true;
                        }
                    } else {
                        ctx.request_repaint();
                    }
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("main")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.conversation(ui, selected.as_deref()));
                }
            });
        if self.config_open {
            self.settings(ctx);
        }
    }
}

fn picker(ui: &mut egui::Ui, label: &str, path: Option<&Path>) -> bool {
    theme::card()
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            theme::section(ui, label);
            if let Some(path) = path.filter(|path| !path.as_os_str().is_empty()) {
                theme::line(
                    ui,
                    &path
                        .file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy(),
                )
                .on_hover_text(path.display().to_string());
            }
            let action = if path.is_some_and(|path| !path.as_os_str().is_empty()) {
                "更换"
            } else {
                "选择"
            };
            ui.small_button(action).clicked()
        })
        .inner
}

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

fn mode(mode: Mode) -> &'static str {
    match mode {
        Mode::Combined => "工程与固件联动",
        Mode::Eda => "EDA 工程改版",
        Mode::Firmware => "网表到固件",
    }
}

fn stage(stage: &str) -> &str {
    match stage {
        "planning" => "规划中",
        "planned" => "待审阅",
        "eda_verified" => "EDA 已验证",
        "firmware_built" => "构建通过 · 待实测",
        "hardware_verified" => "实板通过",
        other => other,
    }
}

fn key(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

fn progress(sender: mpsc::Sender<Event>, ctx: egui::Context) -> impl Fn(&str) {
    move |message| {
        let _ = sender.send(Event::Note(message.into()));
        ctx.request_repaint();
    }
}

fn empty_target() -> Target {
    Target {
        repo: PathBuf::new(),
        baseline_ref: "HEAD".into(),
        project_dir: ".".into(),
        target: String::new(),
        sdk_ref: String::new(),
        build: Vec::new(),
        flash: Vec::new(),
        test: Vec::new(),
        image: None,
    }
}

fn field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.label(label);
    ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
}

fn path_field(ui: &mut egui::Ui, label: &str, path: &mut PathBuf) {
    let mut value = path.to_string_lossy().into_owned();
    field(ui, label, &mut value);
    if value != path.to_string_lossy() {
        *path = value.into();
    }
}

fn path_label(ui: &mut egui::Ui, path: Option<&Path>) {
    if let Some(path) = path {
        ui.weak(path.display().to_string());
    }
}

fn target_fields(ui: &mut egui::Ui, target: &mut Target) {
    path_field(ui, "Git 仓库路径", &mut target.repo);
    field(ui, "基线分支、标签或提交", &mut target.baseline_ref);
    path_field(ui, "仓库内构建目录", &mut target.project_dir);
    field(ui, "板卡目标", &mut target.target);
    field(ui, "SDK 版本", &mut target.sdk_ref);
    command_field(ui, "构建命令", &mut target.build);
    command_field(ui, "烧录命令", &mut target.flash);
    command_field(ui, "主机测试命令", &mut target.test);
    let mut image = target.image.clone().unwrap_or_default();
    path_field(ui, "构建目录内的镜像路径", &mut image);
    target.image = (!image.as_os_str().is_empty()).then_some(image);
}

fn command_field(ui: &mut egui::Ui, title: &str, args: &mut Vec<String>) {
    ui.collapsing(title, |ui| {
        for (i, arg) in args.iter_mut().enumerate() {
            field(ui, if i == 0 { "程序" } else { "参数" }, arg);
        }
        ui.horizontal(|ui| {
            if ui.small_button("添加参数").clicked() {
                args.push(String::new());
            }
            if ui.small_button("删除末项").clicked() {
                args.pop();
            }
        });
    });
}

fn open(path: &Path) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer.exe")
        .arg(board_revision::io::external_path(path))
        .spawn();
    #[cfg(not(target_os = "windows"))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}
