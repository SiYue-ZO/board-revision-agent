use crate::{config::Target, io, model};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Baseline {
    pub repo: PathBuf,
    pub commit: String,
    pub project_dir: PathBuf,
    pub target: String,
    pub sdk_ref: String,
    pub dirty: String,
}

pub fn git(at: &Path, args: &[&str]) -> Result<String> {
    let output = io::run(
        Command::new("git")
            .arg("-C")
            .arg(io::external_path(at))
            .args(args),
        180,
    )?;
    ensure!(
        output.ok,
        "Git {} · {} {}",
        args.first().unwrap_or(&""),
        output.stderr,
        output.stdout
    );
    Ok(output.stdout.trim().to_owned())
}

pub fn baseline(cfg: &Target) -> Result<Baseline> {
    let root = PathBuf::from(git(&cfg.repo, &["rev-parse", "--show-toplevel"])?);
    let build = io::scoped(&root, &cfg.project_dir)?;
    let nested_root = PathBuf::from(git(&build, &["rev-parse", "--show-toplevel"])?);
    ensure!(
        nested_root.canonicalize()? == root.canonicalize()?,
        "构建目录属于另一个 Git 仓库"
    );
    let commit = git(
        &root,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{}^{{commit}}", cfg.baseline_ref),
        ],
    )?;
    Ok(Baseline {
        dirty: git(&root, &["status", "--short"])?,
        repo: root,
        commit,
        project_dir: cfg.project_dir.clone(),
        target: cfg.target.clone(),
        sdk_ref: cfg.sdk_ref.clone(),
    })
}

pub fn read_code(baseline: &Baseline, focus: &[PathBuf]) -> Result<Value> {
    let paths = git(
        &baseline.repo,
        &[
            "ls-tree",
            "-r",
            "--name-only",
            &baseline.commit,
            "--",
            &baseline.project_dir.to_string_lossy(),
        ],
    )?;
    let all: Vec<_> = paths.lines().collect();
    let mut chosen: Vec<String> = Vec::new();
    for requested in focus {
        io::scoped(&baseline.repo, requested)?;
        let normalized = requested.to_string_lossy().replace('\\', "/");
        if all.contains(&normalized.as_str()) && !chosen.contains(&normalized) {
            chosen.push(normalized);
        }
    }
    for file in &all {
        if chosen.len() >= 30 {
            break;
        }
        let ext = Path::new(file)
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("");
        if matches!(
            ext,
            "c" | "h"
                | "rs"
                | "cpp"
                | "hpp"
                | "dts"
                | "overlay"
                | "toml"
                | "ioc"
                | "conf"
                | "ld"
                | "s"
                | "S"
        ) && !chosen.iter().any(|p| p == file)
        {
            chosen.push((*file).into());
        }
    }
    let mut excerpts = Vec::new();
    for file in chosen {
        let data = git(
            &baseline.repo,
            &["show", &format!("{}:{file}", baseline.commit)],
        )?;
        excerpts.push(json!({"path":file,"text":model::limit(&data, 8000)}));
    }
    Ok(json!({"files": all.iter().take(1000).collect::<Vec<_>>(),"excerpts":excerpts}))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FileEdit {
    pub path: PathBuf,
    pub old: Option<String>,
    pub new: String,
}

pub fn create_worktree(baseline: &Baseline, path: &Path, branch: &str) -> Result<()> {
    ensure!(!path.exists(), "工作树已存在 {}", path.display());
    git(
        &baseline.repo,
        &[
            "worktree",
            "add",
            "-b",
            branch,
            &io::external_path(path).to_string_lossy(),
            &baseline.commit,
        ],
    )?;
    if path.join(".gitmodules").is_file() {
        git(path, &["submodule", "update", "--init", "--recursive"])?;
    }
    Ok(())
}

pub fn patch(path: &Path, allowed: &[PathBuf], edits: &[FileEdit]) -> Result<Vec<PathBuf>> {
    let mut changed = Vec::new();
    for edit in edits {
        ensure!(
            allowed.contains(&edit.path),
            "补丁越出已审阅的文件范围 {}",
            edit.path.display()
        );
        let dest = io::scoped(path, &edit.path)?;
        let new = if let Some(before) = &edit.old {
            let old = fs::read_to_string(&dest)
                .with_context(|| format!("读取补丁目标 {}", dest.display()))?;
            ensure!(
                !before.is_empty() && old.matches(before).count() == 1,
                "补丁锚点缺失或歧义 {}",
                edit.path.display()
            );
            old.replacen(before, &edit.new, 1)
        } else {
            ensure!(
                !dest.exists(),
                "生成文件与已有文件冲突 {}",
                edit.path.display()
            );
            edit.new.clone()
        };
        io::atomic(&dest, new.as_bytes())?;
        changed.push(edit.path.clone());
    }
    Ok(changed)
}

pub fn invoke(
    args: &[String],
    root: &Path,
    seconds: u64,
    replacements: &[(&str, &str)],
) -> Result<io::Output> {
    let (program, args) = args.split_first().context("缺少工具链命令")?;
    let args = args.iter().map(|s| {
        replacements
            .iter()
            .fold(s.clone(), |s, (from, to)| s.replace(from, to))
    });
    io::run(
        Command::new(program)
            .args(args)
            .current_dir(io::external_path(root)),
        seconds,
    )
}

pub fn commit(path: &Path, changed: &[PathBuf], message: &str) -> Result<String> {
    if !changed.is_empty() {
        let names: Vec<_> = changed.iter().map(|p| p.to_string_lossy()).collect();
        let mut add = vec!["--literal-pathspecs", "add", "--"];
        add.extend(names.iter().map(|s| s.as_ref()));
        git(path, &add)?;
        if !git(path, &["diff", "--cached", "--name-only"])?.is_empty() {
            git(
                path,
                &[
                    "-c",
                    "user.name=Board Revision Agent",
                    "-c",
                    "user.email=board-revision@localhost",
                    "-c",
                    "core.hooksPath=/dev/null",
                    "commit",
                    "-m",
                    message,
                ],
            )?;
        }
    }
    git(path, &["rev-parse", "HEAD"])
}

#[derive(Deserialize, Serialize)]
pub struct TestProfile {
    pub baud: u32,
    pub timeout_seconds: u64,
    pub build_marker: String,
    pub required: Vec<String>,
    #[serde(default)]
    pub forbidden: Vec<String>,
}

pub fn monitor(port: &str, profile: &TestProfile, log: &Path) -> Result<()> {
    ensure!(
        profile.timeout_seconds > 0 && profile.timeout_seconds <= 3600,
        "测试超时应在 1–3600 秒之间"
    );
    ensure!(
        !profile.required.is_empty() && !profile.build_marker.is_empty(),
        "请提供构建标识和至少一条预期输出"
    );
    ensure!(
        profile
            .required
            .iter()
            .chain(&profile.forbidden)
            .all(|s| !s.is_empty()),
        "实测匹配模式不能为空"
    );
    let mut stream = serialport::new(port, profile.baud)
        .timeout(Duration::from_millis(250))
        .open()?;
    let end = Instant::now() + Duration::from_secs(profile.timeout_seconds);
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let mut forbidden = None;
    while Instant::now() < end {
        match stream.read(&mut buffer) {
            Ok(n) => bytes.extend_from_slice(&buffer[..n]),
            Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {}
            Err(err) => {
                io::atomic(log, &bytes)?;
                return Err(err.into());
            }
        }
        let text = String::from_utf8_lossy(&bytes);
        if let Some(item) = profile.forbidden.iter().find(|v| text.contains(v.as_str())) {
            forbidden = Some(item);
            break;
        }
        if bytes.len() > 16 * 1024 * 1024 {
            break;
        }
    }
    io::atomic(log, &bytes)?;
    if let Some(item) = forbidden {
        bail!("实板日志包含失败标志 {item}");
    }
    let text = String::from_utf8_lossy(&bytes);
    let (_, observed) = text
        .split_once(&profile.build_marker)
        .context("未观察到目标固件构建标识")?;
    let missing: Vec<_> = profile
        .required
        .iter()
        .filter(|v| !observed.contains(v.as_str()))
        .collect();
    ensure!(missing.is_empty(), "未观察到实板测试证据 {missing:?}");
    Ok(())
}
