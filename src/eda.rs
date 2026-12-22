use crate::{config::Eda, io};
use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Part {
    pub reference: String,
    pub properties: BTreeMap<String, String>,
    pub pins: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Netlist {
    pub parts: Vec<Part>,
    pub nets: BTreeMap<String, BTreeSet<String>>,
}

impl Netlist {
    pub fn parse(raw: &str) -> Result<Self> {
        let parsed: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .context("需要嘉立创 EDA JSON 或本应用规范化的 JSON 网表")?;
        if parsed.get("parts").is_some() {
            return Ok(serde_json::from_value(parsed)?);
        }
        let components = parsed["components"]
            .as_object()
            .context("网表没有 components")?;
        let mut parts = BTreeMap::<String, Part>::new();
        for component in components.values() {
            let properties = component["props"]
                .as_object()
                .context("网表元件没有 props")?;
            let Some(reference) = properties
                .get("Designator")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let part = parts.entry(reference.to_owned()).or_insert_with(|| Part {
                reference: reference.into(),
                properties: properties
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.into())))
                    .collect(),
                pins: BTreeMap::new(),
            });
            if let Some(pins) = component["pinInfoMap"].as_object() {
                for (number, pin) in pins {
                    let net = pin["net"].as_str().unwrap_or_default().to_owned();
                    if let Some(old) = part.pins.insert(number.clone(), net.clone()) {
                        ensure!(old == net, "同一引脚候选网络冲突 {reference}.{number}");
                    }
                }
            }
        }
        ensure!(!parts.is_empty(), "网表未导出有位号的元件");
        let mut nets = BTreeMap::<String, BTreeSet<String>>::new();
        for part in parts.values() {
            for (number, net) in &part.pins {
                if !net.is_empty() {
                    nets.entry(net.clone())
                        .or_default()
                        .insert(format!("{}.{number}", part.reference));
                }
            }
        }
        Ok(Self {
            parts: parts.into_values().collect(),
            nets,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub page: String,
    pub action: Operation,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Wire {
        wire_id: Option<String>,
        points: Vec<[f64; 2]>,
        net: Option<String>,
    },
    RemoveWire {
        wire_id: String,
    },
    ReplacePart {
        reference: String,
        library_uuid: String,
        device_uuid: String,
        mpn: String,
    },
    PlacePcb {
        reference: String,
        x: f64,
        y: f64,
        #[serde(default)]
        rotation: Option<f64>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Snapshot {
    pub netlist: String,
    pub pages: Value,
    pub pcb: Value,
    pub drc: Option<bool>,
}

pub struct Client<'a> {
    settings: &'a Eda,
    session: String,
}

impl<'a> Client<'a> {
    pub fn command(settings: &Eda, args: &[&str], timeout: u64) -> Result<Value> {
        #[cfg(windows)]
        check_log_access(&settings.executable)?;
        let output = io::run(Command::new(&settings.executable).args(args), timeout)?;
        if !output.ok && output.stdout.trim().is_empty() && output.stderr.trim().is_empty() {
            anyhow::bail!(
                "EDA CLI {} 未返回诊断。请查看嘉立创 EDA 的错误窗口，并检查登录用户对 EDA 数据目录的访问权限。",
                args[0]
            );
        }
        ensure!(
            output.ok,
            "EDA CLI {} 失败：{} {}",
            args[0],
            output.stderr,
            output.stdout
        );
        let parsed: Value =
            serde_json::from_str(output.stdout.trim_start_matches('\u{feff}').trim())
                .with_context(|| format!("解析 EDA CLI {} 的返回值", args[0]))?;
        ensure!(
            parsed["ok"] == true,
            "EDA CLI {}：{}",
            args[0],
            parsed["error"]
        );
        Ok(parsed["value"].clone())
    }

    pub fn open(settings: &'a Eda, project: Option<&Path>) -> Result<Self> {
        let path = project.map(io::external_path);
        let mut args = vec!["open", "--headless"];
        let external;
        if let Some(path) = &path {
            external = path.to_string_lossy();
            args.extend(["--path", &external]);
        }
        let response = Self::command(settings, &args, 120)?;
        let session = response["sessionId"]
            .as_str()
            .context("EDA 未返回会话 ID")?
            .to_owned();
        Ok(Self { settings, session })
    }

    fn invoke(&self, body: &str, args: Value, timeout: u64) -> Result<Value> {
        let source = format!("{}\n{body}", include_str!("eda_helpers.js"));
        let args = serde_json::to_string(&args)?;
        let max = (timeout * 1000).to_string();
        Self::command(
            self.settings,
            &[
                "invoke",
                "--session",
                &self.session,
                "--ext-uuid",
                "eda",
                "--code",
                &source,
                "--args",
                &args,
                "--timeout",
                &max,
            ],
            timeout + 10,
        )
    }

    pub fn inspect(&self) -> Result<Snapshot> {
        Ok(serde_json::from_value(self.invoke(
            include_str!("eda_inspect.js"),
            json!({"board":self.settings.board}),
            150,
        )?)?)
    }

    pub fn library(&self, query: &str) -> Result<Value> {
        self.invoke(
            "const items = await eda.lib_Device.search(__CLI__.args.query); return (items || []).slice(0, 12);",
            json!({"query":query}), 40)
    }

    pub fn apply(&self, edits: &[Edit], routes: &[String]) -> Result<()> {
        let mut positioning = Vec::new();
        for edit in edits {
            if matches!(edit.action, Operation::PlacePcb { .. }) {
                positioning.push(edit);
                continue;
            }
            if let Operation::Wire { points, .. } = &edit.action {
                ensure!(
                    points.len() >= 2
                        && points.len() <= 100
                        && points
                            .windows(2)
                            .all(|p| p[0] != p[1] && (p[0][0] == p[1][0] || p[0][1] == p[1][1])),
                    "导线必须由非零正交线段组成"
                );
            }
            self.invoke(include_str!("eda_edit.js"), json!(edit), 110)?;
        }
        self.invoke(
            include_str!("eda_pcb.js"),
            json!({"board":self.settings.board,"routes":routes,"positioning":positioning}),
            390,
        )?;
        Ok(())
    }

    pub fn exports(&self, path: &Path) -> Result<()> {
        for kind in ["bom", "gerber", "pick_and_place"] {
            let result = self.invoke(
                include_str!("eda_export.js"),
                json!({"board":self.settings.board,"kind":kind}),
                150,
            )?;
            let bytes =
                STANDARD.decode(result["base64"].as_str().context("EDA 未返回文件内容")?)?;
            ensure!(!bytes.is_empty(), "EDA 导出空文件 {kind}");
            let name = match kind {
                "bom" => "bom.csv",
                "gerber" => "gerber.zip",
                _ => "pick-and-place.tsv",
            };
            io::atomic(&path.join(name), &bytes)?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        let result = Self::command(
            self.settings,
            &["session", "close", "--session", &self.session, "--destroy"],
            30,
        )?;
        ensure!(result["status"] == "closed", "EDA 会话关闭结果 {result}");
        self.session.clear();
        Ok(())
    }
}

#[cfg(windows)]
fn check_log_access(executable: &Path) -> Result<()> {
    use std::{ffi::OsString, fs::OpenOptions, io::ErrorKind, os::windows::ffi::OsStringExt, ptr};
    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath},
    };
    let data_dir = match executable.file_stem().and_then(|name| name.to_str()) {
        Some(name) if name.eq_ignore_ascii_case("lceda-pro") => "LCEDA-Pro",
        Some(name) if name.eq_ignore_ascii_case("easyeda-pro") => "EasyEDA-Pro",
        _ => return Ok(()),
    };
    let mut raw = ptr::null_mut();
    // The shell allocates a NUL-terminated path and transfers its ownership.
    let result = unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, 0, ptr::null_mut(), &mut raw) };
    if result < 0 || raw.is_null() {
        return Ok(());
    }
    let documents = unsafe {
        let len = (0..).take_while(|&index| *raw.add(index) != 0).count();
        let path = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len)));
        CoTaskMemFree(raw.cast());
        path
    };
    let log = documents.join(data_dir).join("logs").join("logs");
    match OpenOptions::new().write(true).open(&log) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) if error.kind() == ErrorKind::PermissionDenied => Err(error).with_context(|| {
            format!("当前进程无法写入嘉立创 EDA 日志 {}。请从本机普通用户应用目录启动 Board Revision Agent。", log.display())
        }),
        Err(error) => Err(error).with_context(|| format!("检查 EDA 日志访问权限 {}", log.display())),
    }
}

impl Drop for Client<'_> {
    fn drop(&mut self) {
        if !self.session.is_empty() {
            let _ = Self::command(
                self.settings,
                &["session", "close", "--session", &self.session, "--destroy"],
                20,
            );
        }
    }
}

pub fn stage(project: &Path, destination: &Path) -> Result<PathBuf> {
    let project = project.canonicalize()?;
    let parent = project.parent().context("缺少工程目录")?;
    ensure!(
        parent.join("sch").is_dir() && parent.join("pcb").is_dir(),
        "请选择包含 sch 和 pcb 目录的 .eprj3 文件夹工程"
    );
    ensure!(
        !destination.starts_with(parent),
        "运行目录须位于 EDA 源工程之外"
    );
    io::copy_tree(parent, destination)?;
    Ok(destination.join(
        project
            .file_name()
            .ok_or_else(|| anyhow!("工程缺少文件名"))?,
    ))
}
