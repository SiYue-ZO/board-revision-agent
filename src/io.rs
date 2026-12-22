use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;
use walkdir::WalkDir;

pub struct Output {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

pub fn external_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::{ffi::OsString, path::Prefix};

        // Some child tools cannot consume the verbatim paths returned by canonicalize.
        let mut components = path.components();
        if let Some(Component::Prefix(prefix)) = components.next() {
            let mut root = match prefix.kind() {
                Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:\\", char::from(drive))),
                Prefix::VerbatimUNC(server, share) => {
                    let mut root = OsString::from(r"\\");
                    root.push(server);
                    root.push(r"\");
                    root.push(share);
                    PathBuf::from(root)
                }
                _ => return path.to_owned(),
            };
            root.extend(components.filter(|component| *component != Component::RootDir));
            return root;
        }
    }
    path.to_owned()
}

pub fn run(command: &mut Command, seconds: u64) -> Result<Output> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .spawn()
        .with_context(|| format!("启动程序失败 {:?}", command.get_program()))?;
    fn read(mut pipe: impl Read) -> Result<String> {
        const MAX: usize = 64 * 1024 * 1024;
        let mut result = Vec::new();
        let mut chunk = [0; 8192];
        loop {
            let count = pipe.read(&mut chunk)?;
            if count == 0 {
                break;
            }
            result.extend_from_slice(&chunk[..count.min(MAX.saturating_sub(result.len()))]);
        }
        Ok(String::from_utf8_lossy(&result).into_owned())
    }
    let stdout = child.stdout.take().context("无法读取标准输出")?;
    let stderr = child.stderr.take().context("无法读取标准错误")?;
    let stdout = std::thread::spawn(move || read(stdout));
    let stderr = std::thread::spawn(move || read(stderr));
    let Some(status) = child.wait_timeout(Duration::from_secs(seconds))? else {
        let _ = child.kill();
        let _ = child.wait();
        bail!("外部命令超时 {:?}", command.get_program());
    };
    Ok(Output {
        ok: status.success(),
        stdout: stdout
            .join()
            .map_err(|_| anyhow::anyhow!("标准输出读取线程失败"))??,
        stderr: stderr
            .join()
            .map_err(|_| anyhow::anyhow!("标准错误读取线程失败"))??,
    })
}

pub fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

pub fn json(path: &Path, data: &impl Serialize) -> Result<()> {
    atomic(path, &serde_json::to_vec_pretty(data)?)
}

pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_slice(&fs::read(path)?).with_context(|| format!("读取 {}", path.display()))
}

pub fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub fn files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut result = Vec::new();
    for entry in WalkDir::new(root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.file_name() != ".git")
    {
        let entry = entry?;
        if entry.file_type().is_symlink() {
            bail!("快照中存在符号链接 {}", entry.path().display());
        }
        if entry.file_type().is_file() {
            result.push(entry.path().strip_prefix(root)?.to_owned());
        }
    }
    Ok(result)
}

pub fn tree_hash(root: &Path) -> Result<String> {
    let mut contents = Vec::new();
    for relative in files(root)? {
        contents.extend_from_slice(relative.to_string_lossy().as_bytes());
        contents.push(0);
        contents.extend_from_slice(sha(&fs::read(root.join(relative))?).as_bytes());
        contents.push(b'\n');
    }
    Ok(sha(&contents))
}

pub fn copy_tree(source: &Path, target: &Path) -> Result<()> {
    ensure!(!target.exists(), "副本目录已存在 {}", target.display());
    fs::create_dir_all(target)?;
    for relative in files(source)? {
        let output = target.join(&relative);
        fs::create_dir_all(output.parent().context("副本无父目录")?)?;
        fs::copy(source.join(relative), output)?;
    }
    Ok(())
}

pub fn scoped(root: &Path, relative: &Path) -> Result<PathBuf> {
    ensure!(
        !relative.as_os_str().is_empty()
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
            && relative
                .components()
                .all(|c| !c.as_os_str().eq_ignore_ascii_case(".git"))
            && relative
                .to_string_lossy()
                .chars()
                .all(|c| c != ':' && !c.is_control()),
        "不安全的工作区路径 {}",
        relative.display()
    );
    let root = root.canonicalize()?;
    let path = root.join(relative);
    let mut ancestor = path.as_path();
    loop {
        if ancestor.symlink_metadata().is_ok() {
            ensure!(
                ancestor.canonicalize()?.starts_with(&root),
                "路径越出工作区 {}",
                path.display()
            );
            break;
        }
        ancestor = ancestor.parent().context("路径无工作区祖先")?;
    }
    Ok(path)
}
