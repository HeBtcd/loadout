use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::config::{self, Config};
use crate::engine::{self, Plan};
use crate::fs_ops;
use crate::tracking::{self, Pins, Resolve};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    Planned,
    Refused,
}

pub struct Report {
    pub pins: Pins,
    pub outcome: Outcome,
    pub plan: Plan,
}

impl Report {
    pub fn exit_code(&self) -> i32 {
        i32::from(self.outcome == Outcome::Refused)
    }
}

pub struct Session {
    pub config: Config,
    pub declared: Vec<engine::Window>,
    pub plan: Plan,
    pub prior_roots: Vec<PathBuf>,
    pub text: String,
    pub pins: Pins,
}

impl Session {
    pub fn install(&self, repo: &Path, decl: Option<&Path>) -> io::Result<()> {
        let checked = engine::check(repo, &self.plan, &self.config, &self.prior_roots)?;
        let pending = tracking::Pending::stage(repo, decl, &self.text, &self.pins)?;
        engine::apply(checked)?;
        save_state(repo, &self.declared, &roots(repo, &self.config))?;
        if let Some(pending) = pending {
            pending.commit()?;
        }
        Ok(())
    }
}

pub fn run_session(
    repo: &Path,
    dry: bool,
    decl: Option<&Path>,
    harnesses_path: Option<&Path>,
    env: &config::HostEnv,
) -> io::Result<Report> {
    let session = load(repo, decl, harnesses_path, env)?;
    let outcome = match (dry, session.plan.has_fatal()) {
        (true, _) => Outcome::Planned,
        (false, true) => Outcome::Refused,
        (false, false) => Outcome::Applied,
    };
    if outcome == Outcome::Applied {
        session.install(repo, decl)?;
    }
    Ok(Report {
        outcome,
        pins: session.pins,
        plan: session.plan,
    })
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
    harnesses_path: Option<&Path>,
    env: &config::HostEnv,
) -> io::Result<Session> {
    let text = decl_text(repo, decl)?
        .ok_or_else(|| io::Error::other(format!("No setup.json in {}.", repo.display())))?;
    let mut config = Config::parse(&text, repo)?;
    let pins = tracking::resolve(repo, &mut config, Resolve::Latest)?;
    let harnesses = config::load_harnesses(repo, harnesses_path, config.needs_harnesses());
    let fetch_diagnostics = engine::fetch(&config)?;
    let (declared, mut declared_diags) =
        engine::observe_declared_windows(&config, repo, &harnesses, env);
    if harnesses_path.is_some() {
        if let config::Harnesses::Error(msg) = &harnesses {
            if !declared_diags.iter().any(|d| d.msg == *msg) {
                declared_diags.push(engine::Diagnostic::fatal(msg.clone()));
            }
        }
    }
    let state = load_state(repo)?;
    let retired = retire(&declared, &state);
    let all_windows =
        engine::append_retired_windows(declared.clone(), &retired, &mut declared_diags);
    let mut plan = engine::decide(
        &config,
        engine::observe(repo, &config, all_windows, declared_diags, &state.roots)?,
    );
    plan.diagnostics.splice(0..0, fetch_diagnostics);
    Ok(Session {
        config,
        declared,
        plan,
        prior_roots: state.roots,
        text,
        pins,
    })
}

fn state_path(repo: &Path) -> PathBuf {
    repo.join(".agents-state.json")
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) links: Vec<PathBuf>,
    pub(crate) copies: Vec<PathBuf>,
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
    let version = match &doc["version"] {
        v if v.is_null() => 1,
        v if *v == json!(1) => 1,
        v if *v == json!(2) => 2,
        other => {
            return Err(io::Error::other(format!(
                "{} holds an unsupported state version: {other}",
                path.display()
            )))
        }
    };
    let absolute = |text: &str, what: &str| -> io::Result<PathBuf> {
        let dir = fs_ops::normalize(&PathBuf::from(text));
        if !dir.is_absolute() {
            return Err(io::Error::other(format!(
                "{} holds a relative {what}: {text}",
                path.display()
            )));
        }
        Ok(dir)
    };
    let list = |key: &str| -> io::Result<Vec<PathBuf>> {
        let mut out = Vec::new();
        if let Some(items) = doc[key].as_array() {
            for value in items {
                let Some(text) = value.as_str() else {
                    return Err(io::Error::other(format!(
                        "{} holds a non-string {key}: {value}",
                        path.display()
                    )));
                };
                out.push(absolute(text, key)?);
            }
        }
        Ok(out)
    };
    let mut state = State {
        links: Vec::new(),
        copies: Vec::new(),
        roots: list("roots")?,
    };
    if version == 1 {
        let windows = doc["windows"]
            .as_object()
            .ok_or_else(|| io::Error::other(format!("{} has no windows object", path.display())))?;
        for (dir, value) in windows {
            let dir = absolute(dir, "window dir")?;
            let object = value.as_object().ok_or_else(|| {
                io::Error::other(format!(
                    "{} holds a non-object window value for {}: {value}",
                    path.display(),
                    dir.display()
                ))
            })?;
            if object.get("copies") == Some(&Value::Bool(true)) {
                state.copies.push(dir);
            } else {
                state.links.push(dir);
            }
            match object.get("commands") {
                None | Some(Value::Null) => {}
                Some(Value::String(text)) if !text.is_empty() => {
                    state.copies.push(absolute(text, "commands dir")?);
                }
                Some(other) => {
                    return Err(io::Error::other(format!(
                        "{} holds a non-string commands: {other}",
                        path.display()
                    )))
                }
            }
        }
    } else {
        state.links = list("links")?;
        state.copies = list("copies")?;
    }
    Ok(state)
}

pub(crate) fn save_state(
    repo: &Path,
    windows: &[engine::Window],
    roots: &[PathBuf],
) -> io::Result<()> {
    let mut links = Vec::new();
    let mut copies = Vec::new();
    for window in windows {
        if let Some(dir) = &window.dir {
            if window.copies {
                copies.push(dir.clone());
            } else {
                links.push(dir.clone());
            }
        }
        copies.extend(window.copy_dirs());
    }
    links.sort();
    links.dedup();
    copies.sort();
    copies.dedup();
    let links: Vec<Value> = links
        .iter()
        .map(|dir| Value::String(dir.to_string_lossy().into_owned()))
        .collect();
    let copies: Vec<Value> = copies
        .iter()
        .map(|dir| Value::String(dir.to_string_lossy().into_owned()))
        .collect();
    let roots: Vec<Value> = roots
        .iter()
        .map(|r| Value::String(r.to_string_lossy().into_owned()))
        .collect();
    fs_ops::write_text(
        &state_path(repo),
        &serde_json::to_string(&json!({
            "version": 2,
            "links": links,
            "copies": copies,
            "roots": roots
        }))
        .map_err(io::Error::other)?,
    )
}

pub(crate) fn retire(declared: &[engine::Window], state: &State) -> Vec<config::Retired> {
    let live_link = |dir: &Path| {
        declared.iter().any(|w| {
            !w.copies
                && w.dir
                    .as_ref()
                    .is_some_and(|live| fs_ops::path_eq(live, dir))
        })
    };
    let live_copy = |dir: &Path| {
        declared.iter().any(|w| {
            w.copy_dirs_with_skills()
                .iter()
                .any(|live| fs_ops::path_eq(live, dir))
        })
    };
    let mut retired: Vec<config::Retired> = Vec::new();
    for dir in &state.links {
        if !live_link(dir)
            && !retired
                .iter()
                .any(|r| !r.copies && fs_ops::path_eq(&r.dir, dir))
        {
            retired.push(config::Retired {
                dir: dir.clone(),
                copies: false,
            });
        }
    }
    for dir in &state.copies {
        if !live_copy(dir)
            && !retired
                .iter()
                .any(|r| r.copies && fs_ops::path_eq(&r.dir, dir))
        {
            retired.push(config::Retired {
                dir: dir.clone(),
                copies: true,
            });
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
        "tracked": report.pins,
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
