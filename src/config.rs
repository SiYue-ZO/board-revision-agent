use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Eda,
    Firmware,
    #[default]
    Combined,
}

impl Mode {
    pub fn eda(self) -> bool {
        self != Self::Firmware
    }
    pub fn firmware(self) -> bool {
        self != Self::Eda
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Config {
    pub mode: Mode,
    #[serde(default)]
    pub input: Input,
    #[serde(default)]
    pub eda: Eda,
    #[serde(default)]
    pub model: Model,
    #[serde(default)]
    pub sources: Sources,
    #[serde(default)]
    pub firmware: Firmware,
    #[serde(default)]
    pub test: Test,
    #[serde(default = "run_root")]
    pub runs: PathBuf,
}

fn run_root() -> PathBuf {
    "runs".into()
}
fn default_cli() -> PathBuf {
    "lceda-pro".into()
}
fn credential() -> String {
    "BOARD_REVISION_MODEL_KEY".into()
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Input {
    pub netlist: Option<PathBuf>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Eda {
    #[serde(default = "default_cli")]
    pub executable: PathBuf,
    pub project: Option<PathBuf>,
    pub board: Option<String>,
}

impl Default for Eda {
    fn default() -> Self {
        Self {
            executable: default_cli(),
            project: None,
            board: None,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Model {
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "credential")]
    pub api_key_env: String,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            name: String::new(),
            api_key_env: credential(),
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Sources {
    #[serde(default)]
    pub local_dirs: Vec<PathBuf>,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub web_search: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Firmware {
    pub source: Option<Target>,
    pub target: Option<Target>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Target {
    pub repo: PathBuf,
    pub baseline_ref: String,
    pub project_dir: PathBuf,
    pub target: String,
    pub sdk_ref: String,
    #[serde(default)]
    pub build: Vec<String>,
    #[serde(default)]
    pub flash: Vec<String>,
    #[serde(default)]
    pub test: Vec<String>,
    pub image: Option<PathBuf>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Test {
    pub profile: Option<PathBuf>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let path = path
            .canonicalize()
            .with_context(|| format!("打开配置 {}", path.display()))?;
        let mut result: Self = toml::from_str(&fs::read_to_string(&path)?)?;
        let base = path.parent().context("配置无父目录")?;
        fn resolve(path: &mut PathBuf, base: &Path) {
            if path.is_relative() {
                *path = base.join(&*path);
            }
        }
        resolve(&mut result.runs, base);
        if result.eda.executable.components().count() > 1 {
            resolve(&mut result.eda.executable, base);
        }
        for path in [
            &mut result.eda.project,
            &mut result.input.netlist,
            &mut result.test.profile,
        ]
        .into_iter()
        .flatten()
        {
            resolve(path, base);
        }
        for path in &mut result.sources.local_dirs {
            resolve(path, base);
        }
        for target in [&mut result.firmware.source, &mut result.firmware.target]
            .into_iter()
            .flatten()
        {
            resolve(&mut target.repo, base);
        }
        Ok(result)
    }

    pub fn validate(&self) -> Result<()> {
        if self.mode.eda() {
            let project = self.eda.project.as_ref().context("请选择 .eprj3 工程")?;
            ensure!(
                project.is_file()
                    && project
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("eprj3")),
                "请选择有效 .eprj3 文件"
            );
        }
        if !self.mode.eda() {
            ensure!(
                self.input.netlist.as_ref().is_some_and(|p| p.is_file()),
                "请选择网表文件"
            );
        }
        if self.mode.firmware() {
            let target = self
                .firmware
                .target
                .as_ref()
                .context("请配置目标固件仓库")?;
            ensure!(
                !target.target.is_empty() && !target.sdk_ref.is_empty(),
                "请填写目标板和 SDK 版本"
            );
            ensure!(
                !target.build.is_empty() && target.image.is_some(),
                "请配置固件构建命令及镜像位置"
            );
        }
        Ok(())
    }
}
