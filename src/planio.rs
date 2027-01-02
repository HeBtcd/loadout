use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::config::{self, Config};
use crate::engine::{self, Diagnostic, Level, Plan};
use crate::fs_ops;
use crate::ops::{self, decl_text, load_state, retire, Outcome, Report, Session};
use crate::tracking::{self, Pins, Resolve};

pub struct Doc {
    pub text: String,
    pub fatal: bool,
}

impl Doc {
    pub fn exit_code(&self) -> i32 {
        i32::from(self.fatal)
    }
}

pub fn catalog(repo: &Path, decl: Option<&Path>) -> io::Result<Doc> {
    let text = decl_text(repo, decl)?
        .ok_or_else(|| io::Error::other(format!("No setup.json in {}.", repo.display())))?;
    let mut config = Config::parse(&text, repo)?;
    tracking::resolve(repo, &mut config, Resolve::Latest)?;
    let (scans, diagnostics) = engine::scan_sources(&config)?;
    let sources: Vec<Value> = config
        .sources
        .iter()
        .zip(&scans)
        .map(|(spec, (_, scan))| offerings(spec, scan))
        .collect();
    let fatal = diagnostics.iter().any(|d| d.level == Level::Fatal);
    Ok(Doc {
        text: json!({ "version": 1, "sources": sources, "diagnostics": diagnostics }).to_string(),
        fatal,
    })
}

fn offerings(spec: &config::Source, scan: &engine::SourceScan) -> Value {
    let channel_paths = |ch: engine::DirChannel| -> Vec<&String> {
        scan.copy_channels
            .get(&ch)
            .into_iter()
            .flatten()
            .map(|(path, _)| path)
            .collect()
    };
    json!({
        "name": spec.name,
        "kind": match &spec.origin {
            config::Origin::Git { .. } => "git",
            config::Origin::Local => "local",
        },
        "url": match &spec.origin {
            config::Origin::Git { url, .. } => json!(url),
            config::Origin::Local => Value::Null,
        },
        "track": match &spec.origin {
            config::Origin::Git { track: Some(branch), .. } => json!(branch),
            config::Origin::Git { .. } => json!(false),
            config::Origin::Local => Value::Null,
        },
        "revision": match &spec.origin {
            config::Origin::Git { revision, .. } => json!(revision),
            config::Origin::Local => Value::Null,
        },
        "path": spec.path,
        "manifests": manifests(spec),
        "skills": scan.skills.iter().map(|(path, body)| json!({
            "path": path,
            "name": config::skill_name(body, path).ok(),
            })).collect::<Vec<_>>(),
        "commands": channel_paths(engine::DirChannel::Commands),
        "rules": channel_paths(engine::DirChannel::Rules),
        "agents": channel_paths(engine::DirChannel::Agents),
        "instructions": scan.instructions.iter().map(|(path, _)| path).collect::<Vec<_>>(),
    })
}

fn manifests(spec: &config::Source) -> Vec<Value> {
    let mut out = Vec::new();
    for rel in [
        ".claude-plugin/marketplace.json",
        ".claude-plugin/plugin.json",
        "plugin.json",
    ] {
        let Ok(text) = fs::read_to_string(spec.path.join(rel)) else {
            continue;
        };
        let Ok(doc) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let plugins = doc["plugins"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|entry| entry["name"].as_str().map(String::from))
                    .collect::<Vec<_>>()
            })
            .or_else(|| doc["name"].as_str().map(|n| vec![n.to_owned()]));
        if let Some(plugins) = plugins {
            out.push(json!({ "path": rel, "plugins": plugins }));
        }
    }
    out
}

pub fn plan_doc(
    repo: &Path,
    decl: Option<&Path>,
    harnesses_path: Option<&Path>,
    env: &config::HostEnv,
) -> io::Result<Doc> {
    let Session {
        declared,
        plan,
        pins,
        ..
    } = ops::load(repo, decl, harnesses_path, env)?;
    let fatal = plan.has_fatal();
    let text = serde_json::to_string(&json!({
        "version": 1,
        "repo": repo,
        "windows": declared,
        "tracked": pins,
        "plan": plan,
    }))
    .map_err(io::Error::other)?;
    Ok(Doc { text, fatal })
}

pub fn apply_plan(
    repo: &Path,
    path: &Path,
    dry: bool,
    decl: Option<&Path>,
    harnesses_path: Option<&Path>,
    env: &config::HostEnv,
) -> io::Result<Report> {
    let text = if path.as_os_str() == "-" {
        let mut text = String::new();
        io::Read::read_to_string(&mut io::stdin(), &mut text)?;
        text
    } else {
        fs::read_to_string(path)
            .map_err(|e| io::Error::other(format!("Cannot read {}: {e}", path.display())))?
    };
    let doc: Value = serde_json::from_str(&text)
        .map_err(|e| io::Error::other(format!("{} is not a plan document: {e}", path.display())))?;
    if doc.get("version").is_some_and(|v| v != &Value::from(1)) {
        return Err(io::Error::other("Plan document version is not supported"));
    }
    let field = |key: &str| -> io::Result<Value> {
        doc.get(key)
            .cloned()
            .ok_or_else(|| io::Error::other(format!("Plan document has no {key}")))
    };
    let doc_repo = field("repo")?
        .as_str()
        .ok_or_else(|| io::Error::other("Plan document has no repo"))?
        .to_owned();
    if !fs_ops::path_eq(Path::new(&doc_repo), repo) {
        return Err(io::Error::other(format!(
            "Plan document was generated for {doc_repo}, not {}",
            repo.display()
        )));
    }
    let mut plan: Plan = serde_json::from_value(field("plan")?)
        .map_err(|e| io::Error::other(format!("plan does not decode: {e}")))?;
    let windows: Vec<engine::Window> = serde_json::from_value(field("windows")?)
        .map_err(|e| io::Error::other(format!("windows do not decode: {e}")))?;
    for w in &windows {
        let mut paths = Vec::new();
        if let Some(dir) = &w.dir {
            paths.push(dir.clone());
        }
        paths.extend(w.copy_dirs());
        paths.extend(w.instructions.iter().cloned());
        if let Some(bad) = paths.iter().find(|path| !path.is_absolute()) {
            return Err(io::Error::other(format!(
                "Plan document holds a relative window dir: {}",
                bad.display()
            )));
        }
        if !matches!(w.kind, engine::WindowKind::Declared { .. }) {
            return Err(io::Error::other(
                "Plan document holds a non-declared window",
            ));
        }
    }
    let text = decl_text(repo, decl)?
        .ok_or_else(|| io::Error::other(format!("No setup.json in {}.", repo.display())))?;
    let mut config = Config::parse(&text, repo)?;
    let planned: Pins = doc
        .get("tracked")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    let pins = tracking::resolve(repo, &mut config, Resolve::Planned(&planned))?;
    let harnesses = config::load_harnesses(repo, harnesses_path, config.needs_harnesses());
    if let config::Harnesses::Error(msg) = &harnesses {
        plan.diagnostics.push(Diagnostic::fatal(msg.clone()));
        return Ok(Report {
            outcome: Outcome::Refused,
            pins,
            plan,
        });
    }
    engine::validate_plan_windows(&config, repo, &harnesses, env, &windows)
        .map_err(io::Error::other)?;
    let state = load_state(repo)?;
    let retired = retire(&windows, &state);
    let mut expect_diags = Vec::new();
    let all_windows = engine::append_retired_windows(windows.clone(), &retired, &mut expect_diags);
    let mut allowed: BTreeMap<PathBuf, (engine::ReconcileKind, bool)> = BTreeMap::new();
    for w in &all_windows {
        let stale = !matches!(w.kind, engine::WindowKind::Declared { .. });
        if let Some(dir) = &w.dir {
            let skills_kind = match w.kind {
                engine::WindowKind::RetiredCopies => engine::ReconcileKind::Copies,
                _ => w.skills_kind(),
            };
            allowed
                .entry(fs_ops::normalize(dir))
                .or_insert((skills_kind, stale));
        }
        if !stale {
            for dir in w.copy_dirs() {
                allowed
                    .entry(fs_ops::normalize(&dir))
                    .or_insert((engine::ReconcileKind::Copies, stale));
            }
        }
    }
    for reconcile in &plan.reconciles {
        match allowed.get(&fs_ops::normalize(&reconcile.dir)) {
            Some((kind, _)) if *kind != reconcile.kind => {
                return Err(io::Error::other(format!(
                    "Plan reconciles {} as the wrong kind of window",
                    reconcile.dir.display()
                )));
            }
            Some((_, true))
                if !reconcile.marker.is_empty()
                    || reconcile
                        .changes
                        .iter()
                        .any(|c| !matches!(c, engine::Change::Remove { .. })) =>
            {
                return Err(io::Error::other(format!(
                    "Plan installs into a retired window: {}",
                    reconcile.dir.display()
                )));
            }
            Some(_) => {}
            None => {
                return Err(io::Error::other(format!(
                    "Plan targets a window the declaration does not declare: {}",
                    reconcile.dir.display()
                )));
            }
        }
    }
    if !pins.is_empty() && !plan.has_fatal() {
        let current = engine::decide(
            &config,
            engine::observe(repo, &config, all_windows, expect_diags, &state.roots)?,
        );
        if current.has_fatal()
            || serde_json::to_value(&current.reconciles)? != serde_json::to_value(&plan.reconciles)?
        {
            return Err(io::Error::other(
                "Tracked install changed since planning. Run plan again.",
            ));
        }
    }
    let session = Session {
        config,
        declared: windows,
        plan,
        prior_roots: state.roots,
        text,
        pins,
    };
    let outcome = match (dry, session.plan.has_fatal()) {
        (true, _) => {
            engine::check(repo, &session.plan, &session.config, &session.prior_roots)?;
            Outcome::Planned
        }
        (false, true) => Outcome::Refused,
        (false, false) => {
            session.install(repo, decl)?;
            Outcome::Applied
        }
    };
    Ok(Report {
        outcome,
        pins: session.pins,
        plan: session.plan,
    })
}

pub fn fetch(repo: &Path, decl: Option<&Path>) -> io::Result<Vec<Diagnostic>> {
    let text = decl_text(repo, decl)?
        .ok_or_else(|| io::Error::other(format!("No setup.json in {}.", repo.display())))?;
    let mut config = Config::parse(&text, repo)?;
    tracking::resolve(repo, &mut config, Resolve::Latest)?;
    engine::fetch(&config)
}

pub fn observe_json(
    repo: &Path,
    decl: Option<&Path>,
    harnesses_path: Option<&Path>,
    env: &config::HostEnv,
) -> io::Result<Doc> {
    let text = decl_text(repo, decl)?
        .ok_or_else(|| io::Error::other(format!("No setup.json in {}.", repo.display())))?;
    let mut config = Config::parse(&text, repo)?;
    tracking::resolve(repo, &mut config, Resolve::Installed)?;
    let harnesses = config::load_harnesses(repo, harnesses_path, config.needs_harnesses());
    let (declared, mut declared_diags) =
        engine::observe_declared_windows(&config, repo, &harnesses, env);
    if harnesses_path.is_some() {
        if let config::Harnesses::Error(msg) = &harnesses {
            if !declared_diags.iter().any(|d| d.msg == *msg) {
                declared_diags.push(Diagnostic::fatal(msg.clone()));
            }
        }
    }
    let state = load_state(repo)?;
    let retired = retire(&declared, &state);
    let all_windows = engine::append_retired_windows(declared, &retired, &mut declared_diags);
    let observed = engine::observe(repo, &config, all_windows, declared_diags, &state.roots)?;
    let diagnostics: Vec<&Diagnostic> = observed
        .scans
        .iter()
        .flat_map(|scan| scan.diagnostics.iter())
        .chain(&observed.diagnostics)
        .collect();
    let fatal = diagnostics.iter().any(|d| d.level == Level::Fatal);
    Ok(Doc {
        text: json!({
            "version": 1,
            "windows": observed.windows,
            "dirs": observed.dirs,
            "diagnostics": diagnostics,
        })
        .to_string(),
        fatal,
    })
}
