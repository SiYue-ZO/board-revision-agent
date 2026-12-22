use crate::{
    config::Config,
    eda::{self, Edit, Netlist, Operation, Snapshot},
    firmware::{self, Baseline, FileEdit, TestProfile},
    io, model,
};
use anyhow::{Context, Result, bail, ensure};
use fs4::fs_std::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub summary: String,
    pub constraints: Vec<String>,
    pub missing: Vec<String>,
    pub evidence: Vec<String>,
    #[serde(default)]
    pub edits: Vec<Edit>,
    #[serde(default)]
    pub routes: Vec<String>,
    #[serde(default)]
    pub expected_nets: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    pub firmware_paths: Vec<PathBuf>,
    #[serde(default)]
    pub firmware_requirements: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Report {
    pub id: String,
    pub stage: String,
    pub error: Option<String>,
    pub plan_sha256: String,
    pub baseline_sha256: String,
    pub eda_sha256: Option<String>,
    pub firmware_commit: Option<String>,
    pub image_sha256: Option<String>,
    pub production_sha256: Option<String>,
    pub board_id: Option<String>,
    #[serde(default)]
    pub verified_boards: Vec<String>,
    pub schema_version: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Change {
    pub domain: String,
    pub object: String,
    pub before: Value,
    pub planned: Value,
    pub actual: Value,
    pub status: String,
    pub evidence: String,
}

#[derive(Deserialize, Serialize)]
struct Frozen {
    config: Config,
    source: Option<Baseline>,
    target: Option<Baseline>,
    input_sha256: String,
    reference: Option<PathBuf>,
}

const PLAN_INSTRUCTIONS: &str = r#"
Respond in the user's language. Return JSON: summary:string, constraints:string[], missing:string[],
evidence:string[], edits:array, routes:string[], expected_nets:{net:[ref.pin,...]},
firmware_paths:string[], firmware_requirements:string[].
Choose components only from observed library entries. Verify exact manufacturer part, package,
pin functions and constraints using supplied references. List unresolved facts in missing.
EDA edits are {page: page UUID, action: {...}}, using the current schematic evidence:
{kind:"wire",wire_id?:string,points:[[x,y],...],net?:string};
{kind:"remove_wire",wire_id:string};
{kind:"replace_part",reference,library_uuid,device_uuid,mpn};
{kind:"place_pcb",reference,x,y,rotation?}.
Coordinates are orthogonal and use raw editor units. Screens are read separately. Include all
allowed net differences and reroutes in expected_nets, with the complete endpoint sets expected
afterwards. Use [] for removal. Paths are target repository-relative and should include every
file that may be changed, including any BSP, source, build and configuration files. Include
the intended pin mux, clock, DMA and IRQ effects with citations when they are applicable.
The host executes only these supported operations.
"#;

fn lock(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.join(".lock"))?;
    ensure!(
        FileExt::try_lock_exclusive(&file)?,
        "该运行正在被 GUI 或 CLI 使用"
    );
    Ok(file)
}

fn save(path: &Path, report: &Report) -> Result<()> {
    io::json(&path.join("manifest.json"), report)?;
    let mut eco = format!("# 工程变更记录 {}\n\n阶段 {}\n\n", report.id, report.stage);
    if let Ok(plan) = read_plan(path) {
        eco.push_str(&format!("## 计划\n\n{}\n\n", plan.summary));
        for line in plan.constraints.iter().chain(&plan.evidence) {
            eco.push_str(&format!("- {line}\n"));
        }
    }
    for (label, value) in [
        ("输入快照", Some(&report.baseline_sha256)),
        ("计划", Some(&report.plan_sha256)),
        ("EDA 工程", report.eda_sha256.as_ref()),
        ("固件提交", report.firmware_commit.as_ref()),
        ("固件镜像", report.image_sha256.as_ref()),
        ("生产包", report.production_sha256.as_ref()),
        ("最后验证的板卡", report.board_id.as_ref()),
        ("诊断", report.error.as_ref()),
    ] {
        if let Some(value) = value {
            eco.push_str(&format!("\n- {label} `{value}`\n"));
        }
    }
    if let Ok(changes) = read_changes(path) {
        eco.push_str("\n## 变更明细\n");
        for change in changes {
            eco.push_str(&format!(
                "\n- {} · {} · {} · [证据]({})\n",
                change.domain, change.object, change.status, change.evidence
            ));
        }
    }
    io::atomic(&path.join("eco.md"), eco.as_bytes())
}

pub fn report(path: &Path) -> Result<Report> {
    io::read_json(&path.join("manifest.json"))
}

pub fn read_plan(path: &Path) -> Result<Plan> {
    io::read_json(&path.join("plan.json"))
}

pub fn read_changes(path: &Path) -> Result<Vec<Change>> {
    io::read_json(&path.join("changes.json"))
}

pub fn doctor(config: &Config) -> Result<Value> {
    let (mut eda, mut source, mut target) = (None, None, None);
    if config.mode.eda() {
        let mut status = eda::Client::command(&config.eda, &["doctor"], 30)?;
        if !status["connected"].as_bool().unwrap_or(false) {
            let session = eda::Client::open(&config.eda, None)?;
            status = eda::Client::command(&config.eda, &["doctor"], 30)?;
            session.finish()?;
        }
        eda = Some(status);
    }
    if let Some(cfg) = &config.firmware.source {
        source = Some(firmware::baseline(cfg)?);
    }
    if let Some(cfg) = &config.firmware.target {
        target = Some(firmware::baseline(cfg)?);
    }
    Ok(json!({"eda":eda, "source":source, "target":target, "mode": config.mode}))
}

fn validate_plan(plan: &Plan, before: &Netlist, baseline: &Frozen) -> Result<()> {
    ensure!(!plan.summary.trim().is_empty(), "变更计划缺少摘要");
    for route in &plan.routes {
        ensure!(
            plan.expected_nets.contains_key(route) && !plan.expected_nets[route].is_empty(),
            "待布线路径未列入连接预期 {route}"
        );
    }
    if !plan.edits.is_empty() {
        ensure!(baseline.config.mode.eda(), "固件模式无 EDA 写入");
    }
    for edit in &plan.edits {
        match &edit.action {
            Operation::ReplacePart {
                reference,
                library_uuid,
                device_uuid,
                mpn,
            } => {
                ensure!(
                    before.parts.iter().any(|p| &p.reference == reference),
                    "原网表不存在 {reference}"
                );
                ensure!(
                    !mpn.trim().is_empty()
                        && !library_uuid.trim().is_empty()
                        && !device_uuid.trim().is_empty(),
                    "目标器件缺少库标识"
                );
            }
            Operation::PlacePcb { .. } => {}
            _ => ensure!(!edit.page.is_empty(), "原理图变更缺少页面 UUID"),
        }
    }
    if let Some(target) = &baseline.target {
        for relative in &plan.firmware_paths {
            io::scoped(&target.repo, relative)?;
            ensure!(
                target.project_dir == Path::new(".") || relative.starts_with(&target.project_dir),
                "文件不在目标构建目录 {}",
                relative.display()
            );
        }
    }
    Ok(())
}

pub fn plan(
    config: Config,
    original: &str,
    request: &str,
    key: Option<&str>,
    emit: &dyn Fn(&str),
) -> Result<PathBuf> {
    config.validate()?;
    ensure!(!request.trim().is_empty(), "请输入改版需求");
    let client = model::Client::new(&config.model, key)?;
    fs::create_dir_all(&config.runs)?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let root = config.runs.canonicalize()?.join(&id);
    fs::create_dir(&root)?;
    let _lock = lock(&root)?;
    let mut summary = Report {
        id,
        stage: "planning".into(),
        error: None,
        plan_sha256: String::new(),
        baseline_sha256: String::new(),
        eda_sha256: None,
        firmware_commit: None,
        image_sha256: None,
        production_sha256: None,
        board_id: None,
        verified_boards: Vec::new(),
        schema_version: 1,
    };
    save(&root, &summary)?;
    emit(&format!("运行目录 {}", root.display()));
    let result = (|| -> Result<()> {
        let source = config
            .firmware
            .source
            .as_ref()
            .map(firmware::baseline)
            .transpose()?;
        let target = config
            .firmware
            .target
            .as_ref()
            .map(firmware::baseline)
            .transpose()?;
        emit("读取 Git 基线与 EDA 拓扑");
        let (original_tree, reference, snapshot, raw) = if let Some(project) = &config.eda.project
            && config.mode.eda()
        {
            let original_tree =
                io::tree_hash(project.canonicalize()?.parent().context("缺少工程目录")?)?;
            let reference = eda::stage(project, &root.join("eda-input"))?;
            ensure!(
                io::tree_hash(reference.parent().unwrap())? == original_tree,
                "复制时源工程发生变化"
            );
            let session = eda::Client::open(&config.eda, Some(&reference))?;
            let snapshot = session.inspect()?;
            session.finish()?;
            let text = snapshot.netlist.clone();
            (original_tree, Some(reference), Some(snapshot), text)
        } else {
            let path = config.input.netlist.as_ref().context("缺少输入网表")?;
            let text = fs::read_to_string(path)?;
            (io::sha(text.as_bytes()), None, None, text)
        };
        io::atomic(&root.join("before-netlist.json"), raw.as_bytes())?;
        if let Some(snapshot) = &snapshot {
            io::json(&root.join("before-eda.json"), snapshot)?;
        }
        let before = Netlist::parse(&raw)?;
        let resolved = Frozen {
            config,
            source,
            target,
            input_sha256: original_tree,
            reference,
        };
        if resolved.config.mode.eda() {
            io::atomic(
                &root.join("cli-conventions.md"),
                model::CLI_RULES.as_bytes(),
            )?;
        }
        let rules = model::verified_rules(&root)?;
        let mut documents = model::local(&resolved.config)?;
        let mut warnings = Vec::new();
        let mut catalog = Vec::new();
        if resolved.config.mode.eda() || resolved.config.sources.web_search {
            emit("从需求提取资料和器件查询");
            #[derive(Deserialize)]
            struct Queries {
                web: Vec<String>,
                parts: Vec<String>,
            }
            let queries: Queries = client.ask(
                "提取查询技术资料所需的关键词。以完整器件料号、厂家、芯片手册和 SDK 为主，避免传用户代码、工程名和文件路径。返回 {web:string[],parts:string[]}。",
                &json!({"request":request,"mode":resolved.config.mode}))?;
            let searches = if resolved.config.sources.web_search {
                queries.web
            } else {
                Vec::new()
            };
            documents.extend(model::online(
                &resolved.config.sources.urls,
                &searches,
                &mut warnings,
            )?);
            if let Some(path) = &resolved.reference
                && !queries.parts.is_empty()
            {
                let session = eda::Client::open(&resolved.config.eda, Some(path))?;
                for part in queries.parts.iter().take(5) {
                    match session.library(part) {
                        Ok(entries) => catalog.push(json!({"query":part,"entries":entries})),
                        Err(err) => warnings.push(format!("器件库查询失败 {part} · {err:#}")),
                    }
                }
                session.finish()?;
            }
        } else if !resolved.config.sources.urls.is_empty() {
            documents.extend(model::online(
                &resolved.config.sources.urls,
                &[],
                &mut warnings,
            )?);
        }
        for warning in &warnings {
            emit(warning);
        }
        io::json(&root.join("sources.json"), &documents)?;
        let target_files = resolved
            .target
            .as_ref()
            .map(|b| firmware::read_code(b, &[]))
            .transpose()?;
        let instructions = format!("{PLAN_INSTRUCTIONS}\n{rules}");
        let prompt = json!({
            "request":request,"mode":resolved.config.mode,"network":before,
            "pages":snapshot.as_ref().map(|s| &s.pages),
            "pcb":snapshot.as_ref().map(|s| &s.pcb),
            "target":resolved.target,"source":resolved.source,
            "target_files":target_files,"reference_docs":documents,"library":catalog,"lookup_notes":warnings,
            "official_skill_excerpts": resolved.config.mode.eda().then(|| [
                model::limit(model::INCREMENTAL, 1700), model::limit(model::FORMAT, 1600), model::limit(model::API, 1400)
            ]),
        });
        io::json(
            &root.join("prompt.json"),
            &json!({"original":original,"adopted":request,"template_version":1,
            "model":resolved.config.model.name,"rules_sha256":io::sha(rules.as_bytes()),"request_sha256":io::sha(&serde_json::to_vec(&prompt)?)}),
        )?;
        emit("生成并校验变更计划");
        let plan: Plan = client.ask(&instructions, &prompt)?;
        validate_plan(&plan, &before, &resolved)?;
        io::json(&root.join("plan.json"), &plan)?;
        let planned: Vec<_> = plan
            .expected_nets
            .iter()
            .map(|(net, ends)| Change {
                domain: "网表".into(),
                object: net.clone(),
                before: json!(before.nets.get(net)),
                planned: json!(ends),
                actual: Value::Null,
                status: "待执行".into(),
                evidence: "before-netlist.json".into(),
            })
            .chain(plan.firmware_paths.iter().map(|file| {
                Change {
                    domain: "固件".into(),
                    object: file.display().to_string(),
                    before: resolved
                        .target
                        .as_ref()
                        .map(|b| json!(b.commit))
                        .unwrap_or_default(),
                    planned: json!("更新"),
                    actual: Value::Null,
                    status: "待执行".into(),
                    evidence: "plan.json".into(),
                }
            }))
            .collect();
        io::json(&root.join("changes.json"), &planned)?;
        io::json(&root.join("baseline.json"), &resolved)?;
        summary.plan_sha256 = io::sha(&fs::read(root.join("plan.json"))?);
        summary.baseline_sha256 = io::sha(&fs::read(root.join("baseline.json"))?);
        summary.stage = "planned".into();
        Ok(())
    })();
    if let Err(error) = &result {
        summary.error = Some(format!("{error:#}"));
    }
    save(&root, &summary)?;
    result.map(|_| root)
}

fn checked(path: &Path, report: &Report) -> Result<(Frozen, Plan)> {
    let baseline = fs::read(path.join("baseline.json"))?;
    let plan = fs::read(path.join("plan.json"))?;
    ensure!(
        io::sha(&baseline) == report.baseline_sha256 && io::sha(&plan) == report.plan_sha256,
        "计划或基线文件已变化，请重新规划"
    );
    Ok((
        serde_json::from_slice(&baseline)?,
        serde_json::from_slice(&plan)?,
    ))
}

fn compare_eda(before: &Snapshot, after: &Snapshot, plan: &Plan) -> Result<(Vec<Change>, bool)> {
    let old = Netlist::parse(&before.netlist)?;
    let new = Netlist::parse(&after.netlist)?;
    let names: BTreeSet<_> = old
        .nets
        .keys()
        .chain(new.nets.keys())
        .chain(plan.expected_nets.keys())
        .collect();
    let mut changes = Vec::new();
    let mut matches = true;
    let empty = BTreeSet::new();
    for name in names {
        let a = old.nets.get(name).unwrap_or(&empty);
        let b = plan.expected_nets.get(name).unwrap_or(a);
        let c = new.nets.get(name).unwrap_or(&empty);
        if a == b && b == c {
            continue;
        }
        let status = if b == c {
            "一致"
        } else if plan.expected_nets.contains_key(name) {
            "与计划不符"
        } else {
            "超范围"
        };
        matches &= b == c;
        changes.push(Change {
            domain: "网表".into(),
            object: name.clone(),
            before: json!(a),
            planned: json!(b),
            actual: json!(c),
            status: status.into(),
            evidence: "after-netlist.json".into(),
        });
    }
    let replaced: BTreeMap<_, _> = plan
        .edits
        .iter()
        .filter_map(|edit| {
            if let Operation::ReplacePart { reference, mpn, .. } = &edit.action {
                Some((reference, mpn))
            } else {
                None
            }
        })
        .collect();
    let positioned: BTreeSet<_> = plan
        .edits
        .iter()
        .filter_map(|edit| {
            if let Operation::PlacePcb { reference, .. } = &edit.action {
                Some(reference.as_str())
            } else {
                None
            }
        })
        .collect();
    let parts: BTreeSet<_> = old
        .parts
        .iter()
        .chain(new.parts.iter())
        .map(|p| &p.reference)
        .collect();
    for reference in parts {
        let a = old
            .parts
            .iter()
            .find(|p| &p.reference == reference)
            .map(|p| &p.properties);
        let b = new
            .parts
            .iter()
            .find(|p| &p.reference == reference)
            .map(|p| &p.properties);
        if a == b && !replaced.contains_key(reference) {
            continue;
        }
        let expected = replaced.get(reference);
        let good = expected
            .is_some_and(|mpn| b.is_some_and(|p| p.values().any(|v| v.eq_ignore_ascii_case(mpn))));
        matches &= good;
        changes.push(Change {
            domain: "器件 / BOM".into(),
            object: reference.clone(),
            before: json!(a),
            planned: json!(expected),
            actual: json!(b),
            status: if good { "一致" } else { "需核对" }.into(),
            evidence: "after-netlist.json".into(),
        });
    }
    if let (Some(old), Some(new)) = (before.pcb.as_object(), after.pcb.as_object()) {
        for (kind, baseline) in old {
            let previous = baseline.as_array().context("基线 PCB 对象格式错误")?;
            let current = new
                .get(kind)
                .and_then(Value::as_array)
                .context("缺少实际 PCB 对象")?;
            let allowed = |v: &Value| {
                v["Net"]
                    .as_str()
                    .is_some_and(|net| plan.expected_nets.contains_key(net))
                    || v["Designator"].as_str().is_some_and(|r| {
                        positioned.contains(r) || replaced.contains_key(&r.to_owned())
                    })
            };
            let key = |v: &Value| {
                let mut v = v.clone();
                if let Some(fields) = v.as_object_mut() {
                    fields.remove("PrimitiveId");
                }
                v.to_string()
            };
            let sorted = |items: &[Value], restricted: bool| -> Vec<String> {
                let mut list = items
                    .iter()
                    .filter(|v| !restricted || !allowed(v))
                    .map(key)
                    .collect::<Vec<_>>();
                list.sort();
                list
            };
            if sorted(previous, false) == sorted(current, false) {
                continue;
            }
            let protected_changed = sorted(previous, true) != sorted(current, true);
            matches &= !protected_changed;
            changes.push(Change {
                domain: "PCB".into(),
                object: kind.clone(),
                before: json!(baseline),
                planned: json!(plan.routes),
                actual: json!(current),
                status: if protected_changed {
                    "疑似超范围"
                } else {
                    "已核对"
                }
                .into(),
                evidence: "after-eda.json".into(),
            });
        }
    }
    let passed_drc = after.drc == Some(true);
    matches &= passed_drc;
    changes.push(Change {
        domain: "验证".into(),
        object: "PCB DRC".into(),
        before: json!(before.drc),
        planned: json!(true),
        actual: json!(after.drc),
        status: if passed_drc { "通过" } else { "失败" }.into(),
        evidence: "after-eda.json".into(),
    });
    Ok((changes, matches))
}

fn apply_firmware(
    path: &Path,
    frozen: &Frozen,
    plan: &Plan,
    netlist: &Netlist,
    key: Option<&str>,
    report: &mut Report,
    emit: &dyn Fn(&str),
) -> Result<()> {
    let config = frozen
        .config
        .firmware
        .target
        .as_ref()
        .context("缺少目标固件参数")?;
    let target = frozen.target.as_ref().context("缺少目标基线")?;
    let worktree = path.join("firmware-worktree");
    let worktree = if worktree.exists() {
        path.join(format!(
            "firmware-worktree-{}",
            uuid::Uuid::new_v4().simple()
        ))
    } else {
        worktree
    };
    let worktree_suffix = worktree.file_name().unwrap().to_string_lossy();
    let branch = format!("codex/board-revision-{}-{worktree_suffix}", report.id);
    firmware::create_worktree(target, &worktree, &branch)?;
    let build = io::scoped(&worktree, &target.project_dir)?;
    let records = path.join("firmware");
    fs::create_dir_all(&records)?;
    let client = model::Client::new(&frozen.config.model, key)?;
    let docs: Value = io::read_json(&path.join("sources.json"))?;
    let context = json!({"plan":plan,"netlist":netlist,"target":target,"source":frozen.source,"docs":docs,
        "files":firmware::read_code(target,&plan.firmware_paths)?,
        "source_files":frozen.source.as_ref().map(|b|firmware::read_code(b,&[])).transpose()?});
    const EDITS: &str = "Return {edits:[{path,old,new}],mapping:[{resource,before,after,evidence}],missing:string[]}. Generate pin mux, BSP or drivers from the actual netlist and SDK. Include clocks, DMA and IRQ mappings when applicable. For edits old is an exact existing unique excerpt, or null for a new file. Paths may only be approved firmware_paths, repository-relative. JSON only.";
    #[derive(Deserialize, Serialize)]
    struct FirmwarePlan {
        edits: Vec<FileEdit>,
        mapping: Vec<Value>,
        missing: Vec<String>,
    }
    let mut repair = Value::Null;
    let mut changed = Vec::<PathBuf>::new();
    let mut finished = false;
    for attempt in 0..3 {
        emit(if attempt == 0 {
            "根据实际网表生成固件修改"
        } else {
            "根据构建诊断修订固件"
        });
        let fix: FirmwarePlan =
            client.ask(EDITS, &json!({"context":context,"last_attempt":repair}))?;
        io::json(&records.join(format!("plan-{attempt}.json")), &fix)?;
        ensure!(
            fix.missing.is_empty(),
            "固件阶段缺少依据 {}",
            fix.missing.join("；")
        );
        changed.extend(firmware::patch(
            &worktree,
            &plan.firmware_paths,
            &fix.edits,
        )?);
        let output = firmware::invoke(&config.build, &build, 600, &[])?;
        let log = format!("{}\n{}", output.stdout, output.stderr);
        io::atomic(
            &records.join(format!("build-{attempt}.log")),
            log.as_bytes(),
        )?;
        if output.ok {
            finished = true;
            break;
        }
        let now: Vec<_> = plan
            .firmware_paths
            .iter()
            .filter_map(|relative| {
                let data = fs::read_to_string(worktree.join(relative)).ok()?;
                Some(json!({"path":relative,"text":model::limit(&data,8000)}))
            })
            .collect();
        repair = json!({"error_log":model::limit(&log,18000),"current_files":now});
    }
    ensure!(finished, "目标固件构建失败，见 firmware/build-2.log");
    if !config.test.is_empty() {
        let test = firmware::invoke(&config.test, &build, 300, &[])?;
        io::atomic(
            &records.join("host-tests.log"),
            format!("{}\n{}", test.stdout, test.stderr).as_bytes(),
        )?;
        ensure!(test.ok, "固件主机测试失败");
    }
    changed.sort();
    changed.dedup();
    let commit = firmware::commit(
        &worktree,
        &changed,
        &format!("Apply board revision {}", report.id),
    )?;
    let diff = firmware::git(&worktree, &["diff", "--binary", &target.commit, &commit])?;
    io::atomic(&records.join("change.patch"), diff.as_bytes())?;
    let image = io::scoped(&build, config.image.as_ref().context("缺少镜像位置")?)?;
    let bytes =
        fs::read(&image).with_context(|| format!("读取目标构建镜像 {}", image.display()))?;
    ensure!(!bytes.is_empty(), "固件镜像为空");
    io::atomic(&records.join("image.bin"), &bytes)?;
    io::json(
        &records.join("build-info.json"),
        &json!({"worktree":worktree,"commit":commit,"board":target.target,"sdk":target.sdk_ref}),
    )?;
    report.firmware_commit = Some(commit.clone());
    report.image_sha256 = Some(io::sha(&bytes));
    let mut changes = read_changes(path).unwrap_or_default();
    changes.retain(|c| c.domain != "固件");
    for file in changed {
        changes.push(Change {
            domain: "固件".into(),
            object: file.display().to_string(),
            before: json!(target.commit),
            planned: json!("按固件计划更新"),
            actual: json!(commit),
            status: "已构建".into(),
            evidence: "firmware/change.patch".into(),
        });
    }
    io::json(&path.join("changes.json"), &changes)?;
    Ok(())
}

pub fn apply(path: &Path, key: Option<&str>, emit: &dyn Fn(&str)) -> Result<Report> {
    let path = path.canonicalize()?;
    let _lock = lock(&path)?;
    let mut state = report(&path)?;
    let (frozen, plan) = checked(&path, &state)?;
    ensure!(
        matches!(state.stage.as_str(), "planned" | "eda_verified"),
        "当前阶段不能重复应用 {}",
        state.stage
    );
    ensure!(
        plan.missing.is_empty(),
        "计划仍需补充 {}",
        plan.missing.join("；")
    );
    let result = (|| -> Result<()> {
        let raw = fs::read_to_string(path.join("before-netlist.json"))?;
        let mut netlist = Netlist::parse(&raw)?;
        if let Some(reference) = &frozen.reference {
            let project = frozen
                .config
                .eda
                .project
                .as_ref()
                .context("源项目配置缺失")?;
            ensure!(
                io::tree_hash(project.canonicalize()?.parent().context("工程无目录")?)?
                    == frozen.input_sha256,
                "原始 EDA 工程发生变化，请重新规划"
            );
            if state.eda_sha256.is_none() {
                emit("在隔离工程中写入并复查 EDA 改版");
                let before: Snapshot = io::read_json(&path.join("before-eda.json"))?;
                let working = eda::stage(
                    reference,
                    &path.join(format!("eda-{}", uuid::Uuid::new_v4().simple())),
                )?;
                io::json(&path.join("eda-working.json"), &working)?;
                let editor = eda::Client::open(&frozen.config.eda, Some(&working))?;
                if !plan.edits.is_empty() || !plan.routes.is_empty() {
                    editor.apply(&plan.edits, &plan.routes)?;
                }
                editor.finish()?;
                let editor = eda::Client::open(&frozen.config.eda, Some(&working))?;
                let after = editor.inspect()?;
                io::json(&path.join("after-eda.json"), &after)?;
                io::atomic(&path.join("after-netlist.json"), after.netlist.as_bytes())?;
                let (changes, acceptable) = compare_eda(&before, &after, &plan)?;
                io::json(&path.join("changes.json"), &changes)?;
                ensure!(
                    acceptable,
                    "EDA 实际变更与计划或 DRC 不一致，请查看变更明细"
                );
                editor.exports(&path.join("production"))?;
                editor.finish()?;
                state.eda_sha256 =
                    Some(io::tree_hash(working.parent().context("改版工程无目录")?)?);
                state.production_sha256 = Some(io::tree_hash(&path.join("production"))?);
                state.stage = "eda_verified".into();
                save(&path, &state)?;
            }
            let working: PathBuf = io::read_json(&path.join("eda-working.json"))?;
            ensure!(
                Some(io::tree_hash(working.parent().context("改版工程无目录")?)?)
                    == state.eda_sha256,
                "已验证 EDA 副本发生变化"
            );
            netlist = Netlist::parse(&fs::read_to_string(path.join("after-netlist.json"))?)?;
        } else {
            ensure!(
                io::sha(raw.as_bytes()) == frozen.input_sha256,
                "输入网表快照已经变更"
            );
        }
        if frozen.config.mode.firmware() {
            apply_firmware(&path, &frozen, &plan, &netlist, key, &mut state, emit)?;
            state.stage = "firmware_built".into();
        }
        Ok(())
    })();
    state.error = result.as_ref().err().map(|error| format!("{error:#}"));
    save(&path, &state)?;
    result.map(|_| state)
}

pub fn verify(path: &Path, board: &str, port: &str, emit: &dyn Fn(&str)) -> Result<Report> {
    let path = path.canonicalize()?;
    let _lock = lock(&path)?;
    let mut state = report(&path)?;
    let (frozen, _) = checked(&path, &state)?;
    ensure!(
        matches!(state.stage.as_str(), "firmware_built" | "hardware_verified"),
        "请先完成构建"
    );
    ensure!(
        !board.trim().is_empty() && !port.trim().is_empty(),
        "需要样板标识及串口"
    );
    let target = frozen
        .config
        .firmware
        .target
        .as_ref()
        .context("缺少目标固件配置")?;
    let input = frozen
        .config
        .test
        .profile
        .as_ref()
        .context("请提供用户设计的实板测试配置")?;
    let profile: TestProfile = toml::from_str(&fs::read_to_string(input)?)?;
    let worktree: Value = io::read_json(&path.join("firmware/build-info.json"))?;
    let worktree = PathBuf::from(worktree["worktree"].as_str().context("缺少构建工作树")?);
    let build = io::scoped(&worktree, &target.project_dir)?;
    let image = path.join("firmware/image.bin");
    let digest = io::sha(&fs::read(&image)?);
    ensure!(
        state.image_sha256.as_ref() == Some(&digest)
            && state.firmware_commit.as_deref()
                == Some(&firmware::git(&worktree, &["rev-parse", "HEAD"])?),
        "镜像与构建提交不一致"
    );
    if let Some(digest) = &state.production_sha256 {
        ensure!(
            &io::tree_hash(&path.join("production"))? == digest,
            "生产文件发生变化"
        );
    }
    let records = path
        .join("verify")
        .join(uuid::Uuid::new_v4().simple().to_string());
    fs::create_dir_all(&records)?;
    emit("执行目标板烧录与串口验证");
    let result = (|| -> Result<()> {
        let image = io::external_path(&image);
        let flash = firmware::invoke(
            &target.flash,
            &build,
            300,
            &[("{port}", port), ("{image}", &image.to_string_lossy())],
        )?;
        io::atomic(
            &records.join("flash.log"),
            format!("{}\n{}", flash.stdout, flash.stderr).as_bytes(),
        )?;
        ensure!(flash.ok, "目标板烧录失败");
        firmware::monitor(port, &profile, &records.join("serial.log"))
    })();
    io::json(
        &records.join("result.json"),
        &json!({"board":board,"target":target.target,"port":port,
        "image_sha256":digest,"production_sha256":state.production_sha256,"profile":profile,"passed":result.is_ok(),
        "error":result.as_ref().err().map(|e| format!("{e:#}"))}),
    )?;
    if result.is_ok() {
        state.stage = "hardware_verified".into();
        state.board_id = Some(board.into());
        if !state.verified_boards.iter().any(|b| b == board) {
            state.verified_boards.push(board.into());
        }
    }
    state.error = result.as_ref().err().map(|e| format!("{e:#}"));
    save(&path, &state)?;
    result.map(|_| state)
}

pub fn resolve_run(root: &Path, id: &str) -> Result<PathBuf> {
    if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        bail!("运行 ID 应为 32 位十六进制");
    }
    Ok(root.join(id))
}
