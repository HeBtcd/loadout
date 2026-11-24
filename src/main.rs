use std::env;
use std::io;
use std::path::{Path, PathBuf};

mod config;
mod engine;
mod fs_ops;
mod git;
mod ops;
mod planio;

use engine::Level;

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Common {
    repo: PathBuf,
    decl: Option<PathBuf>,
}

enum Cmd {
    Version,
    Fetch(Common),
    Catalog(Common),
    Plan(Common),
    Apply {
        common: Common,
        dry: bool,
    },
    ApplyPlan {
        common: Common,
        file: PathBuf,
        dry: bool,
    },
    Observe(Common),
}

fn main() {
    let code = match parse(env::args().skip(1)) {
        Ok(cmd) => run(cmd).unwrap_or_else(|e| {
            eprintln!("{e}");
            1
        }),
        Err(e) => {
            eprintln!("{e}");
            2
        }
    };
    std::process::exit(code);
}

fn run(cmd: Cmd) -> io::Result<i32> {
    match cmd {
        Cmd::Version => {
            println!("skill-loadout {VERSION}");
            Ok(0)
        }
        Cmd::Apply { common, dry } => {
            let report = ops::run_session(&common.repo, dry, common.decl.as_deref())?;
            println!("{}", ops::report_json(&report));
            Ok(report.exit_code())
        }
        Cmd::Catalog(common) => {
            let doc = planio::catalog(&common.repo, common.decl.as_deref())?;
            println!("{}", doc.text);
            Ok(doc.exit_code())
        }
        Cmd::Plan(common) => {
            let doc = planio::plan_doc(&common.repo, common.decl.as_deref())?;
            println!("{}", doc.text);
            Ok(doc.exit_code())
        }
        Cmd::Observe(common) => {
            let doc = planio::observe_json(&common.repo, common.decl.as_deref())?;
            println!("{}", doc.text);
            Ok(doc.exit_code())
        }
        Cmd::ApplyPlan { common, file, dry } => {
            let report = planio::apply_plan(&common.repo, &file, dry, common.decl.as_deref())?;
            println!("{}", ops::report_json(&report));
            Ok(report.exit_code())
        }
        Cmd::Fetch(common) => {
            let diagnostics = planio::fetch(&common.repo, common.decl.as_deref())?;
            let fatal = diagnostics.iter().any(|d| d.level == Level::Fatal);
            println!("{}", serde_json::json!({ "diagnostics": diagnostics }));
            Ok(i32::from(fatal))
        }
    }
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Cmd, String> {
    let (mut repo, mut decl) = (None, None);
    while let Some(arg) = args.next() {
        let token = arg.as_str();
        match token {
            "-V" | "--version" => {
                if repo.is_some() || decl.is_some() {
                    return Err(format!("{token} does not combine with other options"));
                }
                if let Some(extra) = args.next() {
                    return Err(format!("Unexpected argument after {token}: {extra}"));
                }
                return Ok(Cmd::Version);
            }
            "--repo" => repo = Some(PathBuf::from(value(&mut args, token)?)),
            "--decl" => decl = Some(PathBuf::from(value(&mut args, token)?)),
            "fetch" => return Ok(Cmd::Fetch(parse_common(token, args, repo, decl)?)),
            "catalog" => return Ok(Cmd::Catalog(parse_common(token, args, repo, decl)?)),
            "plan" => return Ok(Cmd::Plan(parse_common(token, args, repo, decl)?)),
            "observe" => return Ok(Cmd::Observe(parse_common(token, args, repo, decl)?)),
            "apply" => return parse_apply(args, repo, decl),
            "apply-plan" => return parse_apply_plan(args, repo, decl),
            other => return Err(format!("Unknown argument: {other}")),
        }
    }
    Err("Missing subcommand (expected: fetch, catalog, plan, apply, apply-plan, observe)".into())
}

fn parse_common(
    verb: &str,
    mut args: impl Iterator<Item = String>,
    mut repo: Option<PathBuf>,
    mut decl: Option<PathBuf>,
) -> Result<Common, String> {
    while let Some(arg) = args.next() {
        let token = arg.as_str();
        match token {
            "--repo" => repo = Some(PathBuf::from(value(&mut args, token)?)),
            "--decl" => decl = Some(PathBuf::from(value(&mut args, token)?)),
            other => return Err(format!("Unexpected argument for {verb}: {other}")),
        }
    }
    build_common(repo, decl)
}

fn parse_apply(
    mut args: impl Iterator<Item = String>,
    mut repo: Option<PathBuf>,
    mut decl: Option<PathBuf>,
) -> Result<Cmd, String> {
    let mut dry = false;
    while let Some(arg) = args.next() {
        let token = arg.as_str();
        match token {
            "--repo" => repo = Some(PathBuf::from(value(&mut args, token)?)),
            "--decl" => decl = Some(PathBuf::from(value(&mut args, token)?)),
            "--dry-run" => dry = true,
            other => return Err(format!("Unexpected argument for apply: {other}")),
        }
    }
    Ok(Cmd::Apply {
        common: build_common(repo, decl)?,
        dry,
    })
}

fn parse_apply_plan(
    mut args: impl Iterator<Item = String>,
    mut repo: Option<PathBuf>,
    mut decl: Option<PathBuf>,
) -> Result<Cmd, String> {
    let mut dry = false;
    let mut file: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        let token = arg.as_str();
        match token {
            "--repo" => repo = Some(PathBuf::from(value(&mut args, token)?)),
            "--decl" => decl = Some(PathBuf::from(value(&mut args, token)?)),
            "--dry-run" => dry = true,
            other if other != "-" && other.starts_with('-') => {
                return Err(format!("Unexpected argument for apply-plan: {other}"));
            }
            other => {
                if file.is_some() {
                    return Err(format!("Unexpected argument for apply-plan: {other}"));
                }
                file = Some(PathBuf::from(other));
            }
        }
    }
    let file = file.ok_or_else(|| "apply-plan needs a plan file".to_owned())?;
    let common = build_common(repo, decl)?;
    if file.as_os_str() == "-" && common.decl.as_deref() == Some(Path::new("-")) {
        return Err("apply-plan - and --decl - cannot both read stdin".to_owned());
    }
    Ok(Cmd::ApplyPlan { common, file, dry })
}

fn build_common(repo: Option<PathBuf>, decl: Option<PathBuf>) -> Result<Common, String> {
    let repo = resolve(&repo.unwrap_or_else(|| PathBuf::from("."))).map_err(|e| e.to_string())?;
    Ok(Common { repo, decl })
}

fn value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{flag} needs a value"))
}

fn resolve(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(fs_ops::normalize(path))
    } else {
        Ok(fs_ops::normalize(&env::current_dir()?.join(path)))
    }
}
