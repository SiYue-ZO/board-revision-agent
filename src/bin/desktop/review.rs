use super::{RunView, open, theme};
use board_revision::workflow::Change;
use eframe::egui::{self, Color32, RichText, vec2};

#[derive(Default)]
pub struct Review {
    query: String,
    domain: String,
    issues_only: bool,
    focused: Option<usize>,
}

impl Review {
    pub fn sidebar(&mut self, ui: &mut egui::Ui, run: Option<&RunView>) -> bool {
        ui.heading("变更审阅");
        let Some(run) = run else {
            theme::empty(
                ui,
                "暂无变更",
                "生成计划或选择历史运行后，可在这里查看差异。",
            );
            return false;
        };
        let Some(changes) = &run.changes else {
            ui.weak("此运行暂无变更记录。");
            return false;
        };
        summary(ui, changes);
        if changes.is_empty() {
            ui.weak("此运行没有逐项变更。");
            return false;
        }
        if ui
            .add_sized(
                [ui.available_width(), 34.0],
                egui::Button::new("打开完整对比 →"),
            )
            .clicked()
        {
            return true;
        }
        ui.separator();
        self.filters(ui, changes);
        self.list(ui, changes, ui.available_height())
    }

    pub fn full(&mut self, ui: &mut egui::Ui, run: &RunView) -> Option<String> {
        let changes = run.changes.as_deref().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.heading("变更审阅");
            summary(ui, changes);
        });
        versions(ui, &run.report);
        ui.separator();
        self.filters(ui, changes);
        if changes.is_empty() {
            theme::empty(ui, "暂无逐项变更", "运行状态和产物可在任务页查看。");
            return None;
        }
        let mut followup = None;
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                vec2((width * 0.24).clamp(176.0, 254.0), height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_max_width(ui.available_width());
                    self.list(ui, changes, height);
                },
            );
            ui.separator();
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    if let Some(change) = self.focused.and_then(|index| changes.get(index)) {
                        followup = self.detail(ui, run, change);
                    } else {
                        theme::empty(ui, "选择变更对象", "查看改版前、计划值、实际结果及证据。");
                    }
                },
            );
        });
        followup
    }

    fn filters(&mut self, ui: &mut egui::Ui, changes: &[Change]) {
        let domains: std::collections::BTreeSet<_> = changes
            .iter()
            .map(|change| change.domain.as_str())
            .collect();
        let render = |ui: &mut egui::Ui| {
            let mut changed = ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .desired_width(ui.available_width().min(310.0) - 16.0)
                        .margin(egui::Margin::symmetric(8, 6))
                        .hint_text("搜索位号、网络、文件或状态"),
                )
                .changed();
            ui.horizontal(|ui| {
                let before = self.domain.clone();
                egui::ComboBox::from_id_salt("change-domain")
                    .selected_text(if self.domain.is_empty() {
                        "全部类别"
                    } else {
                        &self.domain
                    })
                    .width(88.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.domain, String::new(), "全部类别");
                        for domain in domains {
                            ui.selectable_value(&mut self.domain, domain.into(), domain);
                        }
                    });
                changed |= before != self.domain;
                changed |= ui.checkbox(&mut self.issues_only, "仅需核对").changed();
            });
            if changed {
                self.focused = None;
            }
        };
        if ui.available_width() >= 520.0 {
            ui.horizontal(render);
        } else {
            render(ui);
        }
    }

    fn list(&mut self, ui: &mut egui::Ui, changes: &[Change], height: f32) -> bool {
        let filter = self.query.trim().to_lowercase();
        let shown: Vec<_> = changes
            .iter()
            .enumerate()
            .filter(|(_, change)| {
                (self.domain.is_empty() || self.domain == change.domain)
                    && (!self.issues_only || issue(&change.status))
                    && (filter.is_empty()
                        || [&change.domain, &change.object, &change.status]
                            .iter()
                            .any(|value| value.to_lowercase().contains(&filter)))
            })
            .collect();
        if shown.is_empty() {
            ui.weak("没有符合筛选条件的变更。");
            return false;
        }
        if self
            .focused
            .is_none_or(|focused| !shown.iter().any(|(index, _)| *index == focused))
        {
            self.focused = Some(shown[0].0);
        }
        let mut clicked = false;
        egui::ScrollArea::vertical()
            .id_salt("change-list")
            .max_height(height)
            .auto_shrink([false, true])
            .show_rows(ui, 55.0, shown.len(), |ui, range| {
                for &(index, change) in &shown[range] {
                    if change_row(ui, change, self.focused == Some(index)).clicked() {
                        self.focused = Some(index);
                        clicked = true;
                    }
                }
            });
        clicked
    }

    fn detail(&self, ui: &mut egui::Ui, run: &RunView, change: &Change) -> Option<String> {
        egui::ScrollArea::vertical()
            .id_salt(("change-detail", self.focused))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut followup = None;
                ui.horizontal_wrapped(|ui| {
                    theme::status(ui, &change.domain, theme::INFO);
                    theme::status(ui, &change.status, status_color(&change.status));
                });
                ui.heading(&change.object);
                let artifact = run.path.join(&change.evidence);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(artifact.is_file(), egui::Button::new("打开证据"))
                        .clicked()
                    {
                        open(&artifact);
                    }
                    if ui.button("针对这项继续").clicked() {
                        followup = Some(format!(
                            "请核对运行 {} 中 {} 的变更，证据见 {}。",
                            run.report.id, change.object, change.evidence
                        ));
                    }
                });
                if !change.evidence.is_empty() {
                    theme::line(ui, &change.evidence);
                }
                let values = [
                    ("改版前", theme::MUTED, &change.before),
                    ("计划改后", theme::INFO, &change.planned),
                    ("实际改后", theme::ACCENT, &change.actual),
                ];
                if ui.available_width() >= 565.0 {
                    ui.columns(3, |columns| {
                        for (column, value) in columns.iter_mut().zip(values) {
                            comparison(column, value, &change.status);
                        }
                    });
                } else {
                    for value in values {
                        comparison(ui, value, &change.status);
                    }
                }
                followup
            })
            .inner
    }
}

fn versions(ui: &mut egui::Ui, report: &board_revision::workflow::Report) {
    ui.collapsing("版本与产物", |ui| {
        egui::ScrollArea::vertical()
            .max_height(160.0)
            .show(ui, |ui| {
                for (label, value) in [
                    ("运行 ID", Some(report.id.as_str())),
                    ("计划 SHA-256", Some(report.plan_sha256.as_str())),
                    ("基线 SHA-256", Some(report.baseline_sha256.as_str())),
                    ("EDA 快照 SHA-256", report.eda_sha256.as_deref()),
                    ("固件提交", report.firmware_commit.as_deref()),
                    ("固件镜像 SHA-256", report.image_sha256.as_deref()),
                    ("生产包 SHA-256", report.production_sha256.as_deref()),
                    ("已验证样板", report.board_id.as_deref()),
                ] {
                    if let Some(value) = value.filter(|value| !value.is_empty()) {
                        theme::section(ui, label);
                        ui.monospace(value);
                    }
                }
            });
    });
}

fn change_row(ui: &mut egui::Ui, change: &Change, selected: bool) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 55.0), egui::Sense::click());
    let status = format!("{}  ·  {}", change.domain, change.status);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            format!("{}  {status}", change.object),
        )
    });
    let painter = ui.painter();
    let style = ui.style().interact_selectable(&response, selected);
    painter.rect(
        rect,
        7,
        style.weak_bg_fill,
        style.bg_stroke,
        egui::StrokeKind::Inside,
    );
    for (text, top, size, color) in [
        (change.object.as_str(), 8.0, 15.0, theme::TEXT),
        (status.as_str(), 30.0, 12.0, status_color(&change.status)),
    ] {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            egui::FontId::proportional(size),
            color,
        );
        job.wrap.max_width = (rect.width() - 20.0).max(1.0);
        job.wrap.max_rows = 1;
        painter.galley(
            rect.left_top() + vec2(10.0, top),
            painter.layout_job(job),
            color,
        );
    }
    response.on_hover_text(&change.object)
}

fn summary(ui: &mut egui::Ui, changes: &[Change]) {
    let issues = changes
        .iter()
        .filter(|change| issue(&change.status))
        .count();
    ui.horizontal_wrapped(|ui| {
        theme::status(ui, &format!("{} 项变更", changes.len()), theme::INFO);
        if issues > 0 {
            theme::status(ui, &format!("{issues} 项需核对"), theme::WARNING);
        }
    });
}

fn issue(status: &str) -> bool {
    matches!(
        status,
        "需核对" | "失败" | "疑似超范围" | "与计划不符" | "超范围"
    )
}

fn status_color(status: &str) -> Color32 {
    if issue(status) {
        theme::ERROR
    } else if status == "待执行" {
        theme::WARNING
    } else {
        theme::ACCENT
    }
}

fn comparison(
    ui: &mut egui::Ui,
    (label, color, value): (&str, Color32, &serde_json::Value),
    status: &str,
) {
    theme::card().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).strong().color(color));
            if !value.is_null() && ui.small_button("复制").clicked() {
                ui.ctx().copy_text(display_value(value));
            }
        });
        if value.is_null() {
            ui.weak(if label == "实际改后" && status == "待执行" {
                "待执行"
            } else {
                "暂无数据"
            });
        } else {
            ui.add(egui::Label::new(RichText::new(display_value(value)).monospace()).wrap());
        }
    });
}

fn display_value(value: &serde_json::Value) -> String {
    if let Some(text) = value.as_str() {
        text.to_owned()
    } else {
        serde_json::to_string_pretty(value).unwrap_or_default()
    }
}
