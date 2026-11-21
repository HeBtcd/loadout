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

enum Intent {
    Version,
    Run {
        repo: PathBuf,
        dry: bool,
        decl: Option<PathBuf>,
    },
    Catalog {
        repo: PathBuf,
        decl: Option<PathBuf>,
    },
    Observe {
        repo: PathBuf,
        decl: Option<PathBuf>,
    },
    PlanDoc {
        repo: PathBuf,
        decl: Option<PathBuf>,
    },
    ApplyPlan {
        repo: PathBuf,
        file: PathBuf,
        dry: bool,
        decl: Option<PathBuf>,
    },
    Fetch {
        repo: PathBuf,
        decl: Option<PathBuf>,
    },
}

fn main() {
    let code = match parse(env::args().skip(1)) {
        Ok(intent) => run(intent).unwrap_or_else(|e| {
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

fn run(intent: Intent) -> io::Result<i32> {
    match intent {
        Intent::Version => println!("skill-loadout {VERSION}"),
        Intent::Run { repo, dry, decl } => {
            let report = ops::run_session(&repo, dry, decl.as_deref())?;
            println!("{}", ops::report_json(&report));
            return Ok(report.exit_code());
        }
        Intent::Catalog { repo, decl } => {
            let doc = planio::catalog(&repo, decl.as_deref())?;
            println!("{}", doc.text);
            return Ok(doc.exit_code());
        }
        Intent::PlanDoc { repo, decl } => {
            let doc = planio::plan_doc(&repo, decl.as_deref())?;
            println!("{}", doc.text);
            return Ok(doc.exit_code());
        }
        Intent::Observe { repo, decl } => {
            let doc = planio::observe_json(&repo, decl.as_deref())?;
            println!("{}", doc.text);
            return Ok(doc.exit_code());
        }
        Intent::ApplyPlan {
            repo,
            file,
            dry,
            decl,
        } => {
            let report = planio::apply_plan(&repo, &file, dry, decl.as_deref())?;
            println!("{}", ops::report_json(&report));
            return Ok(report.exit_code());
        }
        Intent::Fetch { repo, decl } => {
            let diagnostics = planio::fetch(&repo, decl.as_deref())?;
            let fatal = diagnostics.iter().any(|d| d.level == Level::Fatal);
            println!("{}", serde_json::json!({ "diagnostics": diagnostics }));
            return Ok(i32::from(fatal));
        }
    }
    Ok(0)
}

fn parse(args: impl Iterator<Item = String>) -> Result<Intent, String> {
    let mut args = args;
    let (mut repo, mut decl, mut dry) = (None, None, false);
    let mut command: Option<(String, Option<String>)> = None;
    while let Some(arg) = args.next() {
        let flag = arg.as_str();
        match flag {
            "-V" | "--version" => return Ok(Intent::Version),
            "--repo" => {
                repo = Some(PathBuf::from(value(&mut args, flag)?));
            }
            "--dry-run" => dry = true,
            "--decl" => {
                decl = Some(PathBuf::from(value(&mut args, flag)?));
            }
            "--catalog" | "--plan" | "--fetch" | "--observe" | "--apply-plan" => {
                if let Some((first, _)) = &command {
                    return Err(format!("{first} does not combine with {flag}"));
                }
                let file = (flag == "--apply-plan")
                    .then(|| value(&mut args, flag))
                    .transpose()?;
                command = Some((arg, file));
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
    }
    if dry && command.as_ref().is_some_and(|(f, _)| f != "--apply-plan") {
        let flag = command.as_ref().map(|(f, _)| f.as_str()).unwrap_or("");
        return Err(format!("--dry-run does not combine with {flag}"));
    }
    let resolve_repo = |repo: Option<PathBuf>| {
        resolve(&repo.unwrap_or_else(|| PathBuf::from("."))).map_err(|e| e.to_string())
    };
    Ok(match command {
        None => Intent::Run {
            repo: resolve_repo(repo)?,
            dry,
            decl,
        },
        Some((flag, file)) => match flag.as_str() {
            "--catalog" => Intent::Catalog {
                repo: resolve_repo(repo)?,
                decl,
            },
            "--plan" => Intent::PlanDoc {
                repo: resolve_repo(repo)?,
                decl,
            },
            "--observe" => Intent::Observe {
                repo: resolve_repo(repo)?,
                decl,
            },
            "--fetch" => Intent::Fetch {
                repo: resolve_repo(repo)?,
                decl,
            },
            "--apply-plan" => {
                let file = file.unwrap();
                if file == "-" && decl.as_deref() == Some(Path::new("-")) {
                    return Err("--apply-plan - and --decl - cannot both read stdin".to_owned());
                }
                Intent::ApplyPlan {
                    repo: resolve_repo(repo)?,
                    file: PathBuf::from(file),
                    dry,
                    decl,
                }
            }
            _ => unreachable!("command flags are fixed"),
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
