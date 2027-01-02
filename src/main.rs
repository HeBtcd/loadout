use std::env;
use std::io;
use std::path::{Path, PathBuf};

mod config;
mod engine;
mod fs_ops;
mod git;
mod ops;
mod planio;
mod tracking;

use engine::Level;

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Common {
    repo: PathBuf,
    decl: Option<PathBuf>,
    harnesses: Option<PathBuf>,
    env: config::HostEnv,
}

#[derive(Default)]
struct RawCommon {
    repo: Option<PathBuf>,
    decl: Option<PathBuf>,
    home: Option<PathBuf>,
    harnesses: Option<PathBuf>,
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
            println!("loadout {VERSION}");
            Ok(0)
        }
        Cmd::Apply { common, dry } => {
            let report = ops::run_session(
                &common.repo,
                dry,
                common.decl.as_deref(),
                common.harnesses.as_deref(),
                &common.env,
            )?;
            println!("{}", ops::report_json(&report));
            Ok(report.exit_code())
        }
        Cmd::Catalog(common) => {
            let doc = planio::catalog(&common.repo, common.decl.as_deref())?;
            println!("{}", doc.text);
            Ok(doc.exit_code())
        }
        Cmd::Plan(common) => {
            let doc = planio::plan_doc(
                &common.repo,
                common.decl.as_deref(),
                common.harnesses.as_deref(),
                &common.env,
            )?;
            println!("{}", doc.text);
            Ok(doc.exit_code())
        }
        Cmd::Observe(common) => {
            let doc = planio::observe_json(
                &common.repo,
                common.decl.as_deref(),
                common.harnesses.as_deref(),
                &common.env,
            )?;
            println!("{}", doc.text);
            Ok(doc.exit_code())
        }
        Cmd::ApplyPlan { common, file, dry } => {
            let report = planio::apply_plan(
                &common.repo,
                &file,
                dry,
                common.decl.as_deref(),
                common.harnesses.as_deref(),
                &common.env,
            )?;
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

fn parse_common_flag(
    token: &str,
    args: &mut impl Iterator<Item = String>,
    raw: &mut RawCommon,
) -> Result<bool, String> {
    match token {
        "--repo" => raw.repo = Some(PathBuf::from(value(args, token)?)),
        "--decl" => raw.decl = Some(PathBuf::from(value(args, token)?)),
        "--home" => raw.home = Some(PathBuf::from(value(args, token)?)),
        "--harnesses" => raw.harnesses = Some(PathBuf::from(value(args, token)?)),
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Cmd, String> {
    let mut raw = RawCommon::default();
    while let Some(arg) = args.next() {
        let token = arg.as_str();
        match token {
            "-V" | "--version" => {
                if raw.repo.is_some()
                    || raw.decl.is_some()
                    || raw.home.is_some()
                    || raw.harnesses.is_some()
                {
                    return Err(format!("{token} does not combine with other options"));
                }
                if let Some(extra) = args.next() {
                    return Err(format!("Unexpected argument after {token}: {extra}"));
                }
                return Ok(Cmd::Version);
            }
            _ if parse_common_flag(token, &mut args, &mut raw)? => {}
            "fetch" => return Ok(Cmd::Fetch(parse_common(token, args, raw)?)),
            "catalog" => return Ok(Cmd::Catalog(parse_common(token, args, raw)?)),
            "plan" => return Ok(Cmd::Plan(parse_common(token, args, raw)?)),
            "observe" => return Ok(Cmd::Observe(parse_common(token, args, raw)?)),
            "apply" => return parse_apply(args, raw),
            "apply-plan" => return parse_apply_plan(args, raw),
            other => return Err(format!("Unknown argument: {other}")),
        }
    }
    Err("Missing subcommand (expected: fetch, catalog, plan, apply, apply-plan, observe)".into())
}

fn parse_common(
    verb: &str,
    mut args: impl Iterator<Item = String>,
    mut raw: RawCommon,
) -> Result<Common, String> {
    while let Some(arg) = args.next() {
        let token = arg.as_str();
        if !parse_common_flag(token, &mut args, &mut raw)? {
            return Err(format!("Unexpected argument for {verb}: {token}"));
        }
    }
    build_common(raw)
}

fn parse_apply(mut args: impl Iterator<Item = String>, mut raw: RawCommon) -> Result<Cmd, String> {
    let mut dry = false;
    while let Some(arg) = args.next() {
        let token = arg.as_str();
        if parse_common_flag(token, &mut args, &mut raw)? {
            continue;
        }
        match token {
            "--dry-run" => dry = true,
            other => return Err(format!("Unexpected argument for apply: {other}")),
        }
    }
    Ok(Cmd::Apply {
        common: build_common(raw)?,
        dry,
    })
}

fn parse_apply_plan(
    mut args: impl Iterator<Item = String>,
    mut raw: RawCommon,
) -> Result<Cmd, String> {
    let mut dry = false;
    let mut file: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        let token = arg.as_str();
        if parse_common_flag(token, &mut args, &mut raw)? {
            continue;
        }
        match token {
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
    let common = build_common(raw)?;
    if file.as_os_str() == "-" && common.decl.as_deref() == Some(Path::new("-")) {
        return Err("apply-plan - and --decl - cannot both read stdin".to_owned());
    }
    Ok(Cmd::ApplyPlan { common, file, dry })
}

fn build_common(raw: RawCommon) -> Result<Common, String> {
    let repo = resolve(&raw.repo.unwrap_or_else(|| PathBuf::from("."))).map_err(|e| e.to_string())?;
    let harnesses = raw
        .harnesses
        .map(|p| resolve(&p))
        .transpose()
        .map_err(|e| e.to_string())?;
    let home = match raw.home {
        Some(p) => Some(resolve(&p).map_err(|e| e.to_string())?),
        None => {
            let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
            env::var_os(key)
                .filter(|v| !v.is_empty())
                .map(|v| fs_ops::normalize(&PathBuf::from(v)))
        }
    };
    let path_dirs = env::var_os("PATH")
        .map(|raw| env::split_paths(&raw).collect())
        .unwrap_or_default();
    let pathext = if cfg!(windows) {
        env::var("PATHEXT")
            .map(|raw| {
                raw.split(';')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_else(|_| vec![".EXE".to_owned(), ".BAT".to_owned(), ".CMD".to_owned()])
    } else {
        vec![String::new()]
    };
    Ok(Common {
        repo,
        decl: raw.decl,
        harnesses,
        env: config::HostEnv {
            home,
            path_dirs,
            pathext,
        },
    })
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
