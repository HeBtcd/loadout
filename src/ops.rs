use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::config::{self, Config};
use crate::engine::{self, Plan};
use crate::fs_ops;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    Planned,
    Refused,
}

pub struct Report {
    pub outcome: Outcome,
    pub plan: Plan,
}

impl Report {
    pub fn exit_code(&self) -> i32 {
        i32::from(self.outcome == Outcome::Refused)
    }
}

pub fn run_session(repo: &Path, dry: bool, decl: Option<&Path>) -> io::Result<Report> {
    let (config, declared, plan, prior_roots) = load(repo, decl)?;
    let outcome = match (dry, plan.has_fatal()) {
        (true, _) => Outcome::Planned,
        (false, true) => Outcome::Refused,
        (false, false) => Outcome::Applied,
    };
    if outcome == Outcome::Applied {
        engine::apply(engine::check(repo, &plan, &config, &prior_roots)?)?;
        save_state(repo, &declared, &roots(repo, &config))?;
    }
    Ok(Report { outcome, plan })
}

pub(crate) fn roots(repo: &Path, config: &Config) -> Vec<PathBuf> {
    engine::managed_roots(
        &fs_ops::normalize(&repo.join(".sources")),
        &fs_ops::normalize(&repo.join(".generated")),
        &config.sources,
    )
}

pub fn load(
    repo: &Path,
    decl: Option<&Path>,
) -> io::Result<(Config, Vec<engine::Window>, Plan, Vec<PathBuf>)> {
    let text = decl_text(repo, decl)?
        .ok_or_else(|| io::Error::other(format!("No setup.json in {}.", repo.display())))?;
    let config = Config::parse(&text, repo)?;
    let fetch_diagnostics = engine::fetch(&config)?;
    let (declared, _) = engine::observe_windows(&config, repo, &[]);
    let state = load_state(repo)?;
    let retired = retire(&declared, state.windows);
    let mut plan = engine::decide(
        &config,
        engine::observe(repo, &config, &retired, &state.roots)?,
    );
    plan.diagnostics.splice(0..0, fetch_diagnostics);
    Ok((config, declared, plan, state.roots))
}

fn state_path(repo: &Path) -> PathBuf {
    repo.join(".agents-state.json")
}

pub(crate) struct StateWindow {
    dir: PathBuf,
    commands_dir: Option<PathBuf>,
    copies: bool,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) windows: Vec<StateWindow>,
    pub(crate) roots: Vec<PathBuf>,
}

pub(crate) fn load_state(repo: &Path) -> io::Result<State> {
    let path = state_path(repo);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(State::default()),
        Err(e) => return Err(e),
    };
    let doc: Value = serde_json::from_str(&text)
        .map_err(|e| io::Error::other(format!("{} is not valid JSON: {e}", path.display())))?;
    match &doc["version"] {
        v if v.is_null() || *v == json!(1) => {}
        other => {
            return Err(io::Error::other(format!(
                "{} holds an unsupported state version: {other}",
                path.display()
            )))
        }
    }
    let windows = doc["windows"]
        .as_object()
        .ok_or_else(|| io::Error::other(format!("{} has no windows object", path.display())))?;
    let mut state = Vec::new();
    for (dir, value) in windows {
        let dir = fs_ops::normalize(&PathBuf::from(dir));
        if !dir.is_absolute() {
            return Err(io::Error::other(format!(
                "{} holds a relative window dir: {}",
                path.display(),
                dir.display()
            )));
        }
        let object = value.as_object().ok_or_else(|| {
            io::Error::other(format!(
                "{} holds a non-object window value for {}: {value}",
                path.display(),
                dir.display()
            ))
        })?;
        let commands = match object.get("commands") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if !text.is_empty() => {
                let dir = fs_ops::normalize(&PathBuf::from(text));
                if !dir.is_absolute() {
                    return Err(io::Error::other(format!(
                        "{} holds a relative commands dir: {text}",
                        path.display()
                    )));
                }
                Some(dir)
            }
            Some(other) => {
                return Err(io::Error::other(format!(
                    "{} holds a non-string commands: {other}",
                    path.display()
                )))
            }
        };
        state.push(StateWindow {
            dir,
            commands_dir: commands,
            copies: object.get("copies") == Some(&Value::Bool(true)),
        });
    }
    let mut roots = Vec::new();
    if let Some(list) = doc["roots"].as_array() {
        for value in list {
            let Some(text) = value.as_str() else {
                return Err(io::Error::other(format!(
                    "{} holds a non-string root: {value}",
                    path.display()
                )));
            };
            let root = fs_ops::normalize(&PathBuf::from(text));
            if !root.is_absolute() {
                return Err(io::Error::other(format!(
                    "{} holds a relative root: {text}",
                    path.display()
                )));
            }
            roots.push(root);
        }
    }
    Ok(State {
        windows: state,
        roots,
    })
}

pub(crate) fn save_state(
    repo: &Path,
    windows: &[engine::Window],
    roots: &[PathBuf],
) -> io::Result<()> {
    let windows: Map<String, Value> = windows
        .iter()
        .map(|w| {
            let mut object = Map::new();
            object.insert("commands".to_owned(), json!(w.commands_dir));
            if w.copies {
                object.insert("copies".to_owned(), json!(true));
            }
            (w.dir.to_string_lossy().into_owned(), Value::Object(object))
        })
        .collect();
    let roots: Vec<Value> = roots
        .iter()
        .map(|r| Value::String(r.to_string_lossy().into_owned()))
        .collect();
    fs_ops::write_text(
        &state_path(repo),
        &serde_json::to_string(&json!({ "version": 1, "windows": windows, "roots": roots }))
            .map_err(io::Error::other)?,
    )
}

pub(crate) fn retire(declared: &[engine::Window], state: Vec<StateWindow>) -> Vec<config::Retired> {
    let live = |dir: &PathBuf| {
        declared.iter().any(|d| {
            fs_ops::path_eq(&d.dir, dir)
                || d.commands_dir
                    .as_ref()
                    .is_some_and(|c| fs_ops::path_eq(c, dir))
        })
    };
    let mut retired = Vec::new();
    for w in state {
        match declared.iter().find(|d| fs_ops::path_eq(&d.dir, &w.dir)) {
            None if live(&w.dir) => {}
            None => retired.push(config::Retired::Window {
                dir: w.dir,
                commands_dir: w.commands_dir.filter(|c| !live(c)),
                copies: w.copies,
            }),
            Some(d) => {
                let stale = w.commands_dir.filter(|old| {
                    !live(old)
                        && d.commands_dir
                            .as_ref()
                            .is_none_or(|now| !fs_ops::path_eq(now, old))
                });
                if let Some(dir) = stale {
                    retired.push(config::Retired::CommandsDir { dir });
                }
            }
        }
    }
    retired
}

pub fn report_json(report: &Report) -> String {
    let applied = report.outcome == Outcome::Applied;
    let changes: Vec<Value> = (report.plan.reconciles.iter())
        .flat_map(|r| (r.changes.iter()).map(move |c| json!({ "dir": r.dir, "change": c })))
        .collect();
    json!({
        "outcome": match report.outcome {
            Outcome::Applied => "applied",
            Outcome::Planned => "planned",
            Outcome::Refused => "refused",
        },
        "changes": changes,
        "diagnostics": report.plan.diagnostics,
        "installed": if applied { report.plan.installs() } else { 0 },
    })
    .to_string()
}

fn read_setup(repo: &Path) -> io::Result<Option<String>> {
    match fs_ops::read_text(&repo.join("setup.json")) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn decl_text(repo: &Path, decl: Option<&Path>) -> io::Result<Option<String>> {
    match decl {
        None => read_setup(repo),
        Some(path) if path.as_os_str() == "-" => {
            let mut text = String::new();
            io::Read::read_to_string(&mut io::stdin(), &mut text)?;
            Ok(Some(text))
        }
        Some(path) => Ok(Some(fs_ops::read_text(path).map_err(|e| {
            io::Error::other(format!("Cannot read {}: {e}", path.display()))
        })?)),
    }
}
