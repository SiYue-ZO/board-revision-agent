use anyhow::Result;
use board_revision::{config::Config, io, model, workflow};
use clap::{Parser, Subcommand};
use std::{fs, path::PathBuf};

#[derive(Parser)]
#[command(version, about = "嘉立创 EDA 与固件联动改版 Agent")]
struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    Doctor {
        #[arg(long)]
        config: PathBuf,
    },
    Inspect {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    PreparePrompt {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Plan {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        original: Option<PathBuf>,
    },
    Apply {
        #[arg(long)]
        run: String,
        #[arg(long, default_value = "runs")]
        runs: PathBuf,
    },
    Verify {
        #[arg(long)]
        run: String,
        #[arg(long)]
        board_id: String,
        #[arg(long)]
        port: String,
        #[arg(long, default_value = "runs")]
        runs: PathBuf,
    },
    Status {
        #[arg(long)]
        run: String,
        #[arg(long, default_value = "runs")]
        runs: PathBuf,
    },
}

fn main() -> Result<()> {
    let progress = |line: &str| eprintln!("{line}");
    match Args::parse().action {
        Action::Doctor { config } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&workflow::doctor(&Config::load(&config)?)?)?
            );
        }
        Action::Inspect { config, out } => {
            let config = Config::load(&config)?;
            let project = config
                .eda
                .project
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("缺少 EDA 工程路径"))?;
            let output_dir = out
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(std::path::Path::new("."));
            fs::create_dir_all(output_dir)?;
            let scratch = tempfile::tempdir_in(output_dir)?;
            let copied = board_revision::eda::stage(project, &scratch.path().join("project"))?;
            let session = board_revision::eda::Client::open(&config.eda, Some(&copied))?;
            let snapshot = session.inspect()?;
            session.finish()?;
            let topology = board_revision::eda::Netlist::parse(&snapshot.netlist)?;
            io::json(&out, &snapshot)?;
            println!(
                "{} · {} 元件 · {} 网络",
                out.display(),
                topology.parts.len(),
                topology.nets.len()
            );
        }
        Action::PreparePrompt {
            config,
            request,
            out,
        } => {
            let draft = model::draft(&Config::load(&config)?, &fs::read_to_string(request)?, None)?;
            io::atomic(&out, draft.proposed.as_bytes())?;
            if !draft.missing.is_empty() {
                eprintln!("待补信息 {}", draft.missing.join("；"));
            }
            println!("{}", out.display());
        }
        Action::Plan {
            config,
            request,
            original,
        } => {
            let request = fs::read_to_string(request)?;
            let original = original
                .map(fs::read_to_string)
                .transpose()?
                .unwrap_or_else(|| request.clone());
            println!(
                "{}",
                workflow::plan(Config::load(&config)?, &original, &request, None, &progress)?
                    .display()
            );
        }
        Action::Apply { run, runs } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&workflow::apply(
                    &workflow::resolve_run(&runs, &run)?,
                    None,
                    &progress
                )?)?
            );
        }
        Action::Verify {
            run,
            board_id,
            port,
            runs,
        } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&workflow::verify(
                    &workflow::resolve_run(&runs, &run)?,
                    &board_id,
                    &port,
                    &progress
                )?)?
            );
        }
        Action::Status { run, runs } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&workflow::report(&workflow::resolve_run(
                    &runs, &run
                )?)?)?
            );
        }
    }
    Ok(())
}
