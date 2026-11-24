use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{self, Config};
use crate::fs_ops;
use crate::git;
mod u64_str {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(value: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(value)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Str(String),
            Num(u64),
        }
        match Repr::deserialize(d)? {
            Repr::Str(text) => text.parse().map_err(serde::de::Error::custom),
            Repr::Num(n) => Ok(n),
        }
    }
}

mod u64_map {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;
    pub fn serialize<S: Serializer>(map: &BTreeMap<String, u64>, s: S) -> Result<S::Ok, S::Error> {
        map.iter()
            .map(|(k, v)| (k.clone(), v.to_string()))
            .collect::<BTreeMap<_, _>>()
            .serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, u64>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Str(String),
            Num(u64),
        }
        BTreeMap::<String, Repr>::deserialize(d)?
            .into_iter()
            .map(|(k, v)| {
                Ok((
                    k,
                    match v {
                        Repr::Str(text) => text.parse().map_err(serde::de::Error::custom)?,
                        Repr::Num(n) => n,
                    },
                ))
            })
            .collect()
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Fatal,
    Warn,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub level: Level,
    pub msg: String,
}

impl Diagnostic {
    pub fn fatal(msg: impl Into<String>) -> Diagnostic {
        Diagnostic {
            level: Level::Fatal,
            msg: msg.into(),
        }
    }
    pub fn warn(msg: impl Into<String>) -> Diagnostic {
        Diagnostic {
            level: Level::Warn,
            msg: msg.into(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Entry {
    Link(PathBuf),
    File(#[serde(with = "u64_str")] u64),
    Dir(#[serde(with = "u64_str")] u64),
    Other,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Wanted {
    pub target: PathBuf,
    pub source: String,
    #[serde(default)]
    pub hash: Option<u64>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Install { name: String, to: PathBuf },
    Replace { name: String, to: PathBuf },
    Remove { name: String },
}

impl Change {
    pub fn name(&self) -> &str {
        match self {
            Change::Install { name, .. }
            | Change::Replace { name, .. }
            | Change::Remove { name } => name,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReconcileKind {
    #[serde(rename = "links")]
    Links,
    #[serde(rename = "copies")]
    Copies,
}

#[derive(Serialize, Deserialize)]
pub struct Reconcile {
    pub dir: PathBuf,
    pub kind: ReconcileKind,
    #[serde(default)]
    pub wanted: BTreeMap<String, Wanted>,
    #[serde(default)]
    pub entries: BTreeMap<String, Entry>,
    #[serde(default)]
    pub foreign: Vec<String>,
    #[serde(default)]
    pub shadowed: Vec<String>,
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default, with = "u64_map")]
    pub marker: BTreeMap<String, u64>,
}

#[derive(Serialize, Deserialize)]
pub struct Plan {
    #[serde(default)]
    pub wanted: BTreeMap<String, Wanted>,
    #[serde(default)]
    pub reconciles: Vec<Reconcile>,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
    #[serde(default)]
    pub disabled_found: BTreeSet<String>,
}

impl Plan {
    pub fn has_fatal(&self) -> bool {
        self.diagnostics.iter().any(|d| d.level == Level::Fatal)
    }

    pub fn installs(&self) -> usize {
        self.reconciles
            .iter()
            .flat_map(|r| &r.changes)
            .filter(|c| matches!(c, Change::Install { .. } | Change::Replace { .. }))
            .count()
    }
}

pub fn content_hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub const MANAGED: &str = ".agents-managed.json";

pub(crate) fn read_managed(text: &str) -> Result<BTreeMap<String, u64>, String> {
    let raw: BTreeMap<String, String> =
        serde_json::from_str(text).map_err(|e| format!("{MANAGED} is not valid JSON: {e}"))?;
    raw.into_iter()
        .map(|(name, hash)| {
            u64::from_str_radix(&hash, 16)
                .map_err(|e| format!("{MANAGED} holds a non-hex hash for {name}: {e}"))
                .map(|h| (name, h))
        })
        .collect()
}

pub(crate) fn write_managed(managed: &BTreeMap<String, u64>) -> String {
    let hex: BTreeMap<&String, String> = managed
        .iter()
        .map(|(n, h)| (n, format!("{h:016x}")))
        .collect();
    serde_json::to_string_pretty(&hex).expect("a string map serialises") + "\n"
}

pub(crate) fn managed_roots(
    sources_root: &Path,
    generated_root: &Path,
    sources: &[config::Source],
) -> Vec<PathBuf> {
    [sources_root, generated_root]
        .into_iter()
        .map(Path::to_path_buf)
        .chain(sources.iter().map(|s| s.path.clone()))
        .collect()
}

fn in_roots(target: &Path, roots: &[PathBuf]) -> bool {
    roots
        .iter()
        .any(|root| fs_ops::path_eq(target, root) || fs_ops::starts_with_dir(target, root))
}

pub fn skill_file(dir: &str) -> String {
    match dir.trim_end_matches('/') {
        "." => "SKILL.md".to_owned(),
        dir => format!("{dir}/SKILL.md"),
    }
}

pub fn skill_dir(file: &str) -> Option<String> {
    match file {
        "SKILL.md" => Some(".".to_owned()),
        _ => file.strip_suffix("/SKILL.md").map(str::to_owned),
    }
}

pub struct SourceScan {
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) skills: Vec<(String, String)>,
    pub(crate) commands: Vec<(String, u64)>,
    pub(crate) skill_hashes: BTreeMap<String, u64>,
}
pub(crate) enum Scopes {
    All,
    Only(BTreeSet<String>),
}

pub(crate) struct Selection {
    pub skill_dirs: BTreeSet<String>,
    pub scopes: Scopes,
    pub unmatched: Vec<String>,
}

pub(crate) fn resolve_select(
    name: &str,
    select: &[config::Select],
    tree: &[String],
) -> io::Result<Selection> {
    let skill_dirs_under = |prefix: &str| {
        tree.iter()
            .filter(|path| path.starts_with(prefix))
            .filter_map(|path| skill_dir(path))
            .collect::<Vec<_>>()
    };
    if select.iter().any(|s| matches!(s, config::Select::All)) {
        if select.len() != 1 {
            return Err(io::Error::other(format!(
                "Use either all owned Skills or explicit paths: {name}"
            )));
        }
        return Ok(Selection {
            skill_dirs: skill_dirs_under("").into_iter().collect(),
            scopes: Scopes::All,
            unmatched: Vec::new(),
        });
    }
    let mut selection = Selection {
        skill_dirs: BTreeSet::new(),
        scopes: Scopes::Only(BTreeSet::new()),
        unmatched: Vec::new(),
    };
    for sel in select {
        let path = sel.path().trim_end_matches('/');
        if tree.contains(&skill_file(path)) {
            selection.skill_dirs.insert(path.to_owned());
            continue;
        }
        let (scope, prefix) = match path {
            "." => (String::new(), String::new()),
            "commands" => (String::new(), "commands/".to_owned()),
            _ => (path.to_owned(), format!("{path}/")),
        };
        if prefix.is_empty() || tree.iter().any(|entry| entry.starts_with(&prefix)) {
            let found = skill_dirs_under(&prefix);
            let carries_commands = tree
                .iter()
                .any(|entry| command_scope(entry) == Some(scope.as_str()));
            if found.is_empty() && !carries_commands {
                selection.unmatched.push(sel.raw());
            } else {
                selection.skill_dirs.extend(found);
                if let Scopes::Only(scopes) = &mut selection.scopes {
                    scopes.insert(scope);
                }
            }
        } else {
            selection.unmatched.push(sel.raw());
        }
    }
    Ok(selection)
}

pub(crate) fn command_scope(path: &str) -> Option<&str> {
    if !path.ends_with(".md") {
        return None;
    }
    match path.find("/commands/") {
        Some(i) => Some(&path[..i]),
        None => path.starts_with("commands/").then_some(""),
    }
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    Declared {
        only: BTreeSet<String>,
        exclude: BTreeSet<String>,
    },
    Retired,
    RetiredCommands,
}

#[derive(Serialize, Deserialize)]
pub struct Window {
    pub dir: PathBuf,
    #[serde(default)]
    pub commands_dir: Option<PathBuf>,
    pub kind: WindowKind,
    #[serde(default)]
    pub copies: bool,
}

impl Window {
    pub fn skills_kind(&self) -> ReconcileKind {
        if self.copies {
            ReconcileKind::Copies
        } else {
            ReconcileKind::Links
        }
    }

    fn admits(&self, name: &str) -> bool {
        match &self.kind {
            WindowKind::Retired | WindowKind::RetiredCommands => false,
            WindowKind::Declared { only, exclude } => {
                (only.is_empty() || config::name_matches(only, name))
                    && !config::name_matches(exclude, name)
            }
        }
    }
}

#[derive(Clone, Default, Serialize)]
pub struct Observed {
    pub entries: BTreeMap<String, Entry>,
    #[serde(with = "u64_map")]
    pub managed: BTreeMap<String, u64>,
}

pub struct Observations {
    pub sources_root: PathBuf,
    pub generated_root: PathBuf,
    pub prior_roots: Vec<PathBuf>,
    pub scans: Vec<SourceScan>,
    pub windows: Vec<Window>,
    pub dirs: BTreeMap<PathBuf, Observed>,
    pub diagnostics: Vec<Diagnostic>,
}
struct CommandSpec {
    path: PathBuf,
    hash: u64,
    source: String,
}

pub fn decide(config: &Config, observed: Observations) -> Plan {
    let mut diagnostics = Vec::new();
    let mut wanted: BTreeMap<String, Wanted> = BTreeMap::new();
    let mut commands: BTreeMap<String, CommandSpec> = BTreeMap::new();
    let mut disabled_found = BTreeSet::new();
    for (spec, scan) in config.sources.iter().zip(observed.scans) {
        diagnostics.extend(scan.diagnostics);
        for (path, hash) in scan.commands {
            let name = path
                .rsplit('/')
                .next()
                .expect("rsplit always yields an item")
                .to_owned();
            if name.starts_with('.') || config::name_matches(&config.disabled, &name) {
                continue;
            }
            if commands.contains_key(&name) {
                diagnostics.push(Diagnostic::fatal(format!(
                    "Selected commands have the same entry name: {name}"
                )));
                continue;
            }
            commands.insert(
                name,
                CommandSpec {
                    path: fs_ops::normalize(&spec.path.join(&path)),
                    hash,
                    source: spec.name.clone(),
                },
            );
        }
        let rows = scan.skills.iter().map(|(p, b)| (p, b, &spec.path));
        for (path, body, root) in rows {
            let name = match config::skill_name(body, path) {
                Ok(found) => found,
                Err(e) => {
                    diagnostics.push(Diagnostic::warn(e.to_string()));
                    continue;
                }
            };
            if config::name_matches(&config.disabled, &name) {
                disabled_found.insert(name);
                continue;
            }
            if wanted.contains_key(&name) {
                diagnostics.push(Diagnostic::fatal(format!(
                    "Selected Skills have the same entry name: {name}"
                )));
                continue;
            }
            wanted.insert(
                name,
                Wanted {
                    target: fs_ops::normalize(&root.join(path)),
                    source: spec.name.clone(),
                    hash: scan.skill_hashes.get(path.as_str()).copied(),
                },
            );
        }
    }
    diagnostics.extend(observed.diagnostics);
    let known = |name: &String| {
        wanted
            .keys()
            .chain(commands.keys())
            .any(|k| config::name_matches([name], k))
    };
    for window in &observed.windows {
        let WindowKind::Declared { only, exclude } = &window.kind else {
            continue;
        };
        let unknown: Vec<&str> = (only.iter().chain(exclude))
            .filter(|name| !known(name))
            .map(String::as_str)
            .collect();
        if !unknown.is_empty() {
            diagnostics.push(Diagnostic::warn(format!(
                "Filter names no installed Skill or command in {}: {}",
                window.dir.display(),
                unknown.join(", ")
            )));
        }
    }

    let mut roots = managed_roots(
        &observed.sources_root,
        &observed.generated_root,
        &config.sources,
    );
    roots.extend(observed.prior_roots.iter().cloned());
    let owns = move |target: &Path| in_roots(target, &roots);
    let mut reconciles = Vec::new();
    for window in &observed.windows {
        let links: BTreeMap<String, Wanted> = wanted
            .iter()
            .filter(|(name, _)| window.admits(name))
            .map(|(name, w)| {
                (
                    name.clone(),
                    Wanted {
                        target: w.target.clone(),
                        source: w.source.clone(),
                        hash: w.hash,
                    },
                )
            })
            .collect();
        let files: BTreeMap<String, Wanted> = commands
            .iter()
            .filter(|(name, _)| window.admits(name))
            .map(|(name, cmd)| {
                (
                    name.clone(),
                    Wanted {
                        target: cmd.path.clone(),
                        source: cmd.source.clone(),
                        hash: None,
                    },
                )
            })
            .collect();
        let mut jobs = Vec::new();
        if window.kind == WindowKind::RetiredCommands {
            jobs.push((window.dir.clone(), files, ReconcileKind::Copies, "command"));
        } else {
            jobs.push((window.dir.clone(), links, window.skills_kind(), "Skill"));
            match &window.commands_dir {
                Some(cdir) => jobs.push((cdir.clone(), files, ReconcileKind::Copies, "command")),
                None if !files.is_empty() => diagnostics.push(Diagnostic::warn(format!(
                    "Selected commands have no commands directory in {}",
                    window.dir.display()
                ))),
                None => {}
            }
        }
        for (dir, want, kind, noun) in jobs {
            let seen = observed
                .dirs
                .get(&dir)
                .expect("decide jobs are drawn from observed dirs");
            if kind == ReconcileKind::Copies
                && want.is_empty()
                && seen.managed.is_empty()
                && !seen
                    .entries
                    .values()
                    .any(|e| matches!(e, Entry::Link(t) if owns(t)))
            {
                continue;
            }
            let owned = |name: &str, entry: &Entry| match entry {
                Entry::Link(target) => owns(target),
                Entry::File(hash) | Entry::Dir(hash) => seen.managed.get(name) == Some(hash),
                Entry::Other => false,
            };
            let satisfied = |name: &str, entry: &Entry| match entry {
                Entry::Link(target) => {
                    kind == ReconcileKind::Links
                        && want
                            .get(name)
                            .is_some_and(|w| fs_ops::path_eq(target, &w.target))
                }
                Entry::File(hash) => {
                    kind == ReconcileKind::Copies
                        && commands.get(name).is_some_and(|c| c.hash == *hash)
                }
                Entry::Dir(hash) => {
                    kind == ReconcileKind::Copies
                        && want.get(name).is_some_and(|w| w.hash == Some(*hash))
                }
                Entry::Other => false,
            };
            let (changes, foreign, shadowed) = reconcile(&seen.entries, &want, owned, satisfied);
            for name in &shadowed {
                diagnostics.push(Diagnostic::fatal(format!(
                    "Foreign entry blocks a declared {noun}: {}/{name}",
                    dir.display()
                )));
            }
            let marker = (want.keys())
                .filter(|name| kind == ReconcileKind::Copies && !shadowed.contains(name))
                .map(|name| {
                    let hash = want
                        .get(name)
                        .and_then(|w| w.hash)
                        .or_else(|| commands.get(name).map(|c| c.hash))
                        .unwrap_or_default();
                    (name.clone(), hash)
                })
                .collect();
            reconciles.push(Reconcile {
                dir,
                kind,
                wanted: want,
                entries: seen.entries.clone(),
                foreign,
                shadowed,
                changes,
                marker,
            });
        }
    }
    Plan {
        wanted,
        reconciles,
        diagnostics,
        disabled_found,
    }
}

fn reconcile(
    entries: &BTreeMap<String, Entry>,
    wanted: &BTreeMap<String, Wanted>,
    owned: impl Fn(&str, &Entry) -> bool,
    satisfied: impl Fn(&str, &Entry) -> bool,
) -> (Vec<Change>, Vec<String>, Vec<String>) {
    let (mut changes, mut foreign, mut shadowed) = (Vec::new(), Vec::new(), Vec::new());
    let names: BTreeSet<&String> = wanted.keys().chain(entries.keys()).collect();
    for name in names {
        let after = wanted.get(name);
        match entries.get(name) {
            None => changes.push(match after {
                Some(w) => Change::Install {
                    name: name.clone(),
                    to: w.target.clone(),
                },
                None => continue,
            }),
            Some(entry) if !owned(name, entry) => {
                if after.is_some() {
                    shadowed.push(name.clone());
                }
                foreign.push(name.clone());
            }
            Some(entry) if after.is_some() && satisfied(name, entry) => {}
            Some(_) => changes.push(match after {
                Some(w) => Change::Replace {
                    name: name.clone(),
                    to: w.target.clone(),
                },
                None => Change::Remove { name: name.clone() },
            }),
        }
    }
    (changes, foreign, shadowed)
}

pub fn commands_dir(skills_dir: &Path) -> PathBuf {
    named_commands_dir(skills_dir, "commands")
}

pub(crate) fn named_commands_dir(skills_dir: &Path, name: &str) -> PathBuf {
    match (skills_dir.file_name(), skills_dir.parent()) {
        (Some(n), Some(parent)) if n == "skills" => parent.join(name),
        _ => skills_dir.join(name),
    }
}

pub(crate) fn leaf(name: &str) -> bool {
    Path::new(name).file_name().and_then(|f| f.to_str()) == Some(name)
}

pub(crate) struct TargetFact {
    pub to: PathBuf,
    pub inside_roots: bool,
    pub exists: bool,
    pub is_file: bool,
    pub is_dir: bool,
    pub content_hash: Option<u64>,
    pub subtree_escape: Option<PathBuf>,
}

pub(crate) struct ChangeFacts {
    pub entry: Option<Entry>,
    pub target: Option<TargetFact>,
}

pub(crate) struct ReconcileFacts {
    pub dir_is_link: bool,
    pub dir_is_file: bool,
    pub ledger: BTreeMap<String, u64>,
    pub ledger_live: BTreeMap<String, Option<u64>>,
    pub changes: Vec<ChangeFacts>,
}

pub(crate) struct PlanFacts {
    pub roots: Vec<PathBuf>,
    pub reconciles: Vec<ReconcileFacts>,
}

pub(crate) fn validate(plan: &Plan, facts: &PlanFacts) -> Result<(), String> {
    if plan.has_fatal() {
        return Err("Refusing to apply a plan with fatal diagnostics".into());
    }
    let covered = facts.reconciles.len() == plan.reconciles.len()
        && facts
            .reconciles
            .iter()
            .zip(&plan.reconciles)
            .all(|(f, r)| f.changes.len() == r.changes.len());
    if !covered {
        return Err("Plan facts do not cover the plan".into());
    }
    let into_roots = |target: &PathBuf| in_roots(target, &facts.roots);
    let mut seen_dirs = BTreeSet::new();
    for (reconcile, rfacts) in plan.reconciles.iter().zip(&facts.reconciles) {
        if !seen_dirs.insert(fs_ops::normalize(&reconcile.dir)) {
            return Err(format!(
                "Plan reconciles a directory twice: {}",
                reconcile.dir.display()
            ));
        }
        if !reconcile.dir.is_absolute() {
            return Err(format!(
                "Plan targets a relative directory: {}",
                reconcile.dir.display()
            ));
        }
        if rfacts.dir_is_link {
            return Err(format!(
                "Plan targets a directory that is a link: {}",
                reconcile.dir.display()
            ));
        }
        if rfacts.dir_is_file {
            return Err(format!(
                "Plan targets a file, not a directory: {}",
                reconcile.dir.display()
            ));
        }
        let mut seen_names = BTreeSet::new();
        for change in &reconcile.changes {
            if !seen_names.insert(change.name()) {
                return Err(format!(
                    "Plan carries two changes for one name: {}",
                    change.name()
                ));
            }
        }
        let names = reconcile
            .changes
            .iter()
            .map(Change::name)
            .chain(reconcile.marker.keys().map(String::as_str));
        for name in names {
            if !leaf(name) || (reconcile.kind == ReconcileKind::Copies && name.starts_with('.')) {
                return Err(format!("Plan carries an invalid entry name: {name}"));
            }
        }
        if reconcile.kind == ReconcileKind::Links && !reconcile.marker.is_empty() {
            return Err(format!(
                "Plan marker is invalid for links reconcile: {}",
                reconcile.dir.display()
            ));
        }
        if reconcile.kind == ReconcileKind::Copies {
            let removed: BTreeSet<&str> = reconcile
                .changes
                .iter()
                .filter_map(|c| match c {
                    Change::Remove { name } => Some(name.as_str()),
                    _ => None,
                })
                .collect();
            let installed: BTreeSet<&str> = reconcile
                .changes
                .iter()
                .filter_map(|c| match c {
                    Change::Install { name, .. } | Change::Replace { name, .. } => {
                        Some(name.as_str())
                    }
                    _ => None,
                })
                .collect();
            let expected_marker: BTreeSet<&str> = installed
                .iter()
                .copied()
                .chain(rfacts.ledger.iter().filter_map(|(n, hash)| {
                    let live = !removed.contains(n.as_str())
                        && rfacts.ledger_live.get(n) == Some(&Some(*hash));
                    live.then_some(n.as_str())
                }))
                .collect();
            let claimed: BTreeSet<&str> = reconcile.marker.keys().map(String::as_str).collect();
            if claimed != expected_marker {
                let extra: Vec<_> = claimed.difference(&expected_marker).collect();
                let missing: Vec<_> = expected_marker.difference(&claimed).collect();
                return Err(format!(
                    "Plan marker does not cover the reconcile's ledger: {} (extra: {extra:?}, missing: {missing:?})",
                    reconcile.dir.display()
                ));
            }
            for (name, hash) in &reconcile.marker {
                let change = reconcile
                    .changes
                    .iter()
                    .zip(&rfacts.changes)
                    .find(|(c, _)| c.name() == name.as_str());
                match change {
                    Some((Change::Install { .. } | Change::Replace { .. }, cfacts)) => {
                        let actual = cfacts.target.as_ref().and_then(|t| t.content_hash);
                        if actual.as_ref() != Some(hash) {
                            return Err(format!(
                                "Plan marker does not match the content it installs: {name}"
                            ));
                        }
                    }
                    Some((Change::Remove { .. }, _)) => {
                        return Err(format!("Plan marker holds a name the plan removes: {name}"));
                    }
                    _ => {
                        if rfacts.ledger.get(name) != Some(hash) {
                            return Err(format!(
                                "Plan marker claims an entry it cannot prove: {name}"
                            ));
                        }
                    }
                }
            }
        }
        for (change, cfacts) in reconcile.changes.iter().zip(&rfacts.changes) {
            if let Some(entry) = &cfacts.entry {
                let owned = match entry {
                    Entry::Link(target) => into_roots(target),
                    Entry::File(hash) | Entry::Dir(hash) => {
                        rfacts.ledger.get(change.name()) == Some(hash)
                    }
                    Entry::Other => false,
                };
                if !owned {
                    return Err(format!(
                        "Plan touches a foreign entry: {}",
                        reconcile.dir.join(change.name()).display()
                    ));
                }
            }
            if let (Change::Install { .. } | Change::Replace { .. }, Some(target)) =
                (change, &cfacts.target)
            {
                if target.inside_roots {
                    if !target.exists {
                        return Err(format!("Plan target is gone: {}", target.to.display()));
                    }
                    let typed = match reconcile.kind {
                        ReconcileKind::Copies => target.is_file || target.is_dir,
                        ReconcileKind::Links => target.is_dir,
                    };
                    if !typed {
                        return Err(format!(
                            "Plan target has the wrong type: {}",
                            target.to.display()
                        ));
                    }
                    if let Some(link) = &target.subtree_escape {
                        return Err(format!(
                            "Plan target subtree holds a link that leaves the source: {}",
                            link.display()
                        ));
                    }
                } else {
                    return Err(format!(
                        "Plan target leaves the managed roots: {}",
                        target.to.display()
                    ));
                }
            }
        }
    }
    Ok(())
}
pub(crate) fn fetch_source(
    spec: &config::Source,
    diagnostics: &mut Vec<Diagnostic>,
) -> io::Result<()> {
    prepare_source(spec, diagnostics)?;
    Ok(())
}

pub fn fetch(config: &Config) -> io::Result<Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    for spec in &config.sources {
        fetch_source(spec, &mut diagnostics)?;
    }
    Ok(diagnostics)
}

pub(crate) fn scan_source(spec: &config::Source) -> io::Result<SourceScan> {
    let mut diagnostics = Vec::new();
    let (missing, why) = match &spec.origin {
        config::Origin::Git { .. } => (
            !spec.path.join(".git").exists(),
            format!("Source has not been fetched: {}", spec.name),
        ),
        config::Origin::Local => (
            !spec.path.is_dir(),
            format!("Source path does not exist: {}", spec.name),
        ),
    };
    if missing {
        diagnostics.push(Diagnostic::warn(why));
        return Ok(SourceScan {
            diagnostics,
            skills: Vec::new(),
            commands: Vec::new(),
            skill_hashes: BTreeMap::new(),
        });
    }
    let mut tree = match &spec.origin {
        config::Origin::Git { revision, .. } => git::ls_tree(&spec.path, revision)?,
        config::Origin::Local => walk_source(&spec.path)?,
    };
    let mut nested_roots: Vec<String> = Vec::new();
    if let config::Origin::Git { revision, .. } = &spec.origin {
        for link in git::ls_tree_gitlinks(&spec.path, revision)? {
            let dir = spec.path.join(&link);
            let initialized = fs::read_dir(&dir)
                .map(|mut entries| entries.next().is_some())
                .unwrap_or(false);
            if initialized {
                for path in walk_source(&dir)? {
                    tree.push(format!("{link}/{path}"));
                }
                nested_roots.push(format!("{link}/"));
            }
        }
    }
    if let Some(path) = tree.iter().find(|p| p.contains('\n')) {
        diagnostics.push(Diagnostic::fatal(format!(
            "Source holds a path with a newline: {} at {path:?}",
            spec.name
        )));
    }
    let selection = resolve_select(&spec.name, &spec.select, &tree)?;
    for path in &selection.unmatched {
        diagnostics.push(Diagnostic::fatal(format!(
            "Select resolves to no Skills or commands: {} at {path}",
            spec.name
        )));
    }
    let command_paths: Vec<&String> = tree
        .iter()
        .filter(|path| {
            command_scope(path).is_some_and(|scope| match &selection.scopes {
                Scopes::All => true,
                Scopes::Only(scopes) => scopes.contains(scope),
            })
        })
        .collect();
    let command_dirs: BTreeSet<PathBuf> = command_paths
        .iter()
        .filter_map(|path| Path::new(path).parent().map(|dir| spec.path.join(dir)))
        .collect();
    for dir in command_dirs {
        for link in fs_ops::escaping_links(&spec.path, &dir)? {
            diagnostics.push(Diagnostic::fatal(format!(
                "Symlink leaves the source: {} at {}",
                spec.name,
                link.strip_prefix(&spec.path).unwrap_or(&link).display()
            )));
        }
    }
    let commands = command_paths
        .into_iter()
        .map(|path| {
            let bytes = fs::read(spec.path.join(path))?;
            Ok((path.clone(), content_hash(&bytes)))
        })
        .collect::<io::Result<Vec<(String, u64)>>>()?;
    let main_dirs: Vec<String> = selection.skill_dirs.into_iter().collect();
    for (dir, root) in main_dirs.iter().map(|d| (d, spec.path.as_path())) {
        for link in fs_ops::escaping_links(root, &root.join(dir))? {
            diagnostics.push(Diagnostic::fatal(format!(
                "Symlink leaves the source: {} at {}",
                spec.name,
                link.strip_prefix(root).unwrap_or(&link).display()
            )));
        }
    }
    let skills = match &spec.origin {
        config::Origin::Git { revision, .. } => {
            let nested = |dir: &String| nested_roots.iter().any(|root| dir.starts_with(root));
            let specs: Vec<String> = main_dirs
                .iter()
                .filter(|dir| !nested(dir))
                .map(|dir| format!("{revision}:{}", skill_file(dir)))
                .collect();
            let mut bodies = git::show_many(&spec.path, &specs)?.into_iter();
            main_dirs
                .iter()
                .map(|dir| {
                    if nested(dir) {
                        let body = fs::read_to_string(spec.path.join(skill_file(dir)))?;
                        return Ok((dir.clone(), body));
                    }
                    let body = bodies.next().flatten().ok_or_else(|| {
                        io::Error::other(format!(
                            "Git cat-file missed {} in {}",
                            skill_file(dir),
                            spec.path.display()
                        ))
                    })?;
                    Ok((dir.clone(), body))
                })
                .collect::<io::Result<Vec<_>>>()?
        }
        config::Origin::Local => main_dirs
            .iter()
            .map(|dir| {
                Ok((
                    dir.clone(),
                    fs::read_to_string(spec.path.join(skill_file(dir)))?,
                ))
            })
            .collect::<io::Result<Vec<_>>>()?,
    };
    let skill_hashes = main_dirs
        .iter()
        .map(|dir| fs_ops::tree_hash(&spec.path.join(dir)).map(|hash| (dir.clone(), hash)))
        .collect::<io::Result<BTreeMap<_, _>>>()?;
    Ok(SourceScan {
        diagnostics,
        skills,
        commands,
        skill_hashes,
    })
}

pub type Scans = (Vec<(String, SourceScan)>, Vec<Diagnostic>);

pub fn scan_sources(config: &Config) -> io::Result<Scans> {
    let mut diagnostics = Vec::new();
    let scans = config
        .sources
        .iter()
        .map(|spec| {
            let everything = config::Source {
                select: vec![config::Select::All],
                ..spec.clone()
            };
            fetch_source(&everything, &mut diagnostics)?;
            let scan = scan_source(&everything)?;
            diagnostics.extend(scan.diagnostics.iter().cloned());
            Ok((spec.name.clone(), scan))
        })
        .collect::<io::Result<_>>()?;
    Ok((scans, diagnostics))
}

fn walk_source(root: &Path) -> io::Result<Vec<String>> {
    let mut tree = Vec::new();
    let mut seen = BTreeSet::new();
    seen.insert(fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()));
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_name() == ".git" || fs_ops::is_reparse(&path) {
                continue;
            }
            if entry.file_type()?.is_dir() {
                let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if seen.insert(canon) {
                    stack.push(path);
                }
            } else {
                tree.push(
                    path.strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    tree.sort();
    Ok(tree)
}

fn observe_sources(config: &Config) -> io::Result<Vec<SourceScan>> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = config
            .sources
            .iter()
            .map(|spec| scope.spawn(move || scan_source(spec)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("source scan thread"))
            .collect()
    })
}

fn read_dir(dir: &Path, kind: ReconcileKind) -> io::Result<Observed> {
    let mut observed = Observed::default();
    if !dir.is_dir() {
        return Ok(observed);
    }
    observed.managed = managed_at(&dir.join(MANAGED))?;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !fs_ops::is_reparse(&path)
            && ((kind == ReconcileKind::Copies && name.starts_with('.')) || name == MANAGED)
        {
            continue;
        }
        let inspect_copy = kind == ReconcileKind::Copies || observed.managed.contains_key(&name);
        let found = match fs_ops::link_target(&path) {
            Some(target) => Entry::Link(target),
            None if fs_ops::is_reparse(&path) => Entry::Other,
            None if inspect_copy && path.is_dir() => {
                fs_ops::tree_hash(&path).map_or(Entry::Other, Entry::Dir)
            }
            None if inspect_copy && path.is_file() => {
                fs::read(&path).map_or(Entry::Other, |bytes| Entry::File(content_hash(&bytes)))
            }
            None => Entry::Other,
        };
        observed.entries.insert(name, found);
    }
    Ok(observed)
}

fn managed_at(path: &Path) -> io::Result<BTreeMap<String, u64>> {
    if fs_ops::is_reparse(path) {
        return Ok(BTreeMap::new());
    }
    match fs::read_to_string(path) {
        Ok(text) => read_managed(&text).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e),
    }
}

pub fn observe_windows(
    config: &Config,
    repo: &Path,
    retired: &[config::Retired],
) -> (Vec<Window>, Vec<Diagnostic>) {
    let mut diagnostics = Vec::new();
    let set = |names: &[String]| names.iter().cloned().collect::<BTreeSet<String>>();
    let mut out = Vec::new();
    if config.fanout.is_empty() {
        out.push(Window {
            dir: fs_ops::normalize(&repo.join(config::DEFAULT_WINDOW)),
            commands_dir: Some(commands_dir(&repo.join(config::DEFAULT_WINDOW))),
            kind: WindowKind::Declared {
                only: BTreeSet::new(),
                exclude: BTreeSet::new(),
            },
            copies: false,
        });
    }
    let mut declared = Vec::new();
    for entry in &config.fanout {
        match expand(&entry.path, repo) {
            Ok(path) => {
                let path = fs_ops::normalize(&path);
                if [".sources", ".generated"].iter().any(|zone| {
                    let zone = repo.join(zone);
                    fs_ops::path_eq(&path, &zone) || fs_ops::starts_with_dir(&path, &zone)
                }) {
                    diagnostics.push(Diagnostic::fatal(format!(
                        "Fanout directory is inside a managed area: {}",
                        path.display()
                    )));
                    continue;
                }
                let commands = match &entry.commands {
                    config::CommandsDir::Name(name) => {
                        Some(fs_ops::normalize(&named_commands_dir(&path, name)))
                    }
                    config::CommandsDir::Off => None,
                };
                declared.push((
                    path,
                    set(&entry.only),
                    set(&entry.exclude),
                    commands,
                    entry.copies,
                ))
            }
            Err(e) => diagnostics.push(Diagnostic::fatal(e.to_string())),
        }
    }
    for (dir, only, exclude, commands_dir, copies) in declared {
        if out.iter().any(|w| {
            fs_ops::path_eq(&w.dir, &dir)
                || w.commands_dir
                    .as_ref()
                    .is_some_and(|c| fs_ops::path_eq(c, &dir))
        }) {
            diagnostics.push(Diagnostic::fatal(format!(
                "Two declarations target the same directory: {}",
                dir.display()
            )));
            continue;
        }
        if dir.is_file() || fs_ops::is_reparse(&dir) {
            diagnostics.push(Diagnostic::fatal(format!(
                "Declared window is not a real directory: {}",
                dir.display()
            )));
            continue;
        }
        if let Some(cdir) = &commands_dir {
            if cdir.is_file() || fs_ops::is_reparse(cdir) {
                diagnostics.push(Diagnostic::fatal(format!(
                    "Declared commands directory is not a real directory: {}",
                    cdir.display()
                )));
                continue;
            }
            let bad = fs_ops::path_eq(cdir, &dir)
                || fs_ops::starts_with_dir(cdir, &dir)
                || fs_ops::starts_with_dir(&dir, cdir)
                || dir
                    .parent()
                    .is_some_and(|p| !fs_ops::starts_with_dir(cdir, p))
                || out.iter().any(|w| {
                    fs_ops::path_eq(&w.dir, cdir)
                        || w.commands_dir
                            .as_ref()
                            .is_some_and(|c| fs_ops::path_eq(c, cdir))
                });
            if bad {
                diagnostics.push(Diagnostic::fatal(format!(
                    "Commands directory overlaps a declared window: {}",
                    cdir.display()
                )));
                continue;
            }
        }
        if dir.parent().is_some_and(|p| !p.exists()) {
            diagnostics.push(Diagnostic::warn(format!(
                "Creating a directory whose parent does not exist (harness may not be installed): {}",
                dir.display()
            )));
        }
        out.push(Window {
            dir,
            commands_dir,
            kind: WindowKind::Declared { only, exclude },
            copies,
        });
    }
    for w in retired {
        let (dir, commands_dir, kind, copies) = match w {
            config::Retired::Window {
                dir,
                commands_dir,
                copies,
            } => (dir, commands_dir.clone(), WindowKind::Retired, *copies),
            config::Retired::CommandsDir { dir } => (dir, None, WindowKind::RetiredCommands, true),
        };
        if out.iter().any(|w| fs_ops::path_eq(&w.dir, dir)) {
            continue;
        }
        if fs_ops::is_reparse(dir) || dir.is_file() {
            diagnostics.push(Diagnostic::fatal(format!(
                "Retired window is not a real directory: {}",
                dir.display()
            )));
            continue;
        }
        if !dir.exists() {
            continue;
        }
        if let Some(cdir) = &commands_dir {
            if fs_ops::is_reparse(cdir) || cdir.is_file() {
                diagnostics.push(Diagnostic::fatal(format!(
                    "Retired commands directory is not a real directory: {}",
                    cdir.display()
                )));
                continue;
            }
        }
        out.push(Window {
            dir: dir.clone(),
            commands_dir,
            kind,
            copies,
        });
    }
    (out, diagnostics)
}
pub fn observe(
    repo: &Path,
    config: &Config,
    retired: &[config::Retired],
    prior_roots: &[PathBuf],
) -> io::Result<Observations> {
    let scans = observe_sources(config)?;
    let (windows, diagnostics) = observe_windows(config, repo, retired);
    let mut dirs = BTreeMap::new();
    for window in &windows {
        let dir_kind = match window.kind {
            WindowKind::RetiredCommands => ReconcileKind::Copies,
            _ => window.skills_kind(),
        };
        dirs.insert(window.dir.clone(), read_dir(&window.dir, dir_kind)?);
        if let Some(declared) = &window.commands_dir {
            dirs.insert(declared.clone(), read_dir(declared, ReconcileKind::Copies)?);
        }
    }
    Ok(Observations {
        sources_root: fs_ops::normalize(&repo.join(".sources")),
        generated_root: fs_ops::normalize(&repo.join(".generated")),
        prior_roots: prior_roots.to_vec(),
        scans,
        windows,
        dirs,
        diagnostics,
    })
}
fn init_partial_clone(path: &Path, url: &str) -> io::Result<()> {
    if fs_ops::is_reparse(path) {
        return Err(io::Error::other(format!(
            "Refusing to run git inside a link: {}",
            path.display()
        )));
    }
    fs::create_dir_all(path)?;
    git::run(path, &["init", "--quiet"])?;
    git::check_url(url)?;
    git::run(path, &["remote", "add", "origin", url])?;
    git::run(path, &["config", "remote.origin.promisor", "true"])?;
    git::run(
        path,
        &["config", "remote.origin.partialclonefilter", "blob:none"],
    )?;
    Ok(())
}

pub fn prepare_source_fetch(path: &Path, revision: &str) -> io::Result<()> {
    let commit = format!("{}^{{commit}}", revision);
    if git::try_run(path, &["rev-parse", "--verify", "--quiet", commit.as_str()])?.is_none() {
        git::run(
            path,
            &[
                "fetch",
                "--quiet",
                "--no-tags",
                "--depth=1",
                "--filter=blob:none",
                "origin",
                revision,
            ],
        )?;
    }
    Ok(())
}

pub(crate) fn prepare_source(
    spec: &config::Source,
    diagnostics: &mut Vec<Diagnostic>,
) -> io::Result<()> {
    let config::Origin::Git { url, revision } = &spec.origin else {
        return Ok(());
    };
    if fs_ops::is_reparse(&spec.path) {
        return Err(io::Error::other(format!(
            "Refusing to run git inside a link: {}",
            spec.path.display()
        )));
    }
    if !spec.path.join(".git").exists() {
        if spec.path.is_dir() && fs::read_dir(&spec.path)?.next().is_some() {
            return Err(io::Error::other(format!(
                "Source directory has other content: {}",
                spec.name
            )));
        }
        init_partial_clone(&spec.path, url)?;
    }
    prepare_source_fetch(&spec.path, revision)?;
    if !git::lines(&spec.path, &["status", "--porcelain"])?.is_empty() {
        diagnostics.push(Diagnostic::fatal(format!(
            "Preserve local source edits before installing: {}",
            spec.name
        )));
        return Ok(());
    }

    let sparse = fs::read_to_string(spec.path.join(".git/config"))
        .map(|c| {
            c.to_ascii_lowercase()
                .replace(' ', "")
                .contains("sparsecheckout=true")
        })
        .unwrap_or(true);
    if sparse {
        git::try_run(&spec.path, &["sparse-checkout", "disable"])?;
    }
    let head = match fs::read_to_string(spec.path.join(".git/HEAD")) {
        Ok(text) if !text.trim().starts_with("ref:") => text.trim().to_owned(),
        _ => git::try_run(&spec.path, &["rev-parse", "--verify", "--quiet", "HEAD"])?
            .unwrap_or_default(),
    };
    if head != *revision {
        git::run(
            &spec.path,
            &["checkout", "--quiet", "--detach", revision.as_str()],
        )?;
    }
    if spec.path.join(".gitmodules").exists() {
        git::run(
            &spec.path,
            &["submodule", "update", "--init", "--recursive", "--quiet"],
        )?;
    }
    Ok(())
}
pub struct CheckedPlan<'a> {
    plan: &'a Plan,
}

pub fn check<'a>(
    repo: &Path,
    plan: &'a Plan,
    config: &Config,
    prior_roots: &[PathBuf],
) -> io::Result<CheckedPlan<'a>> {
    let generated = fs_ops::normalize(&repo.join(".generated"));
    let sources = fs_ops::normalize(&repo.join(".sources"));
    let mut roots = managed_roots(&sources, &generated, &config.sources);
    roots.extend(prior_roots.iter().cloned());
    let install_roots: Vec<PathBuf> = std::iter::once(sources.clone())
        .chain(config.sources.iter().map(|s| s.path.clone()))
        .collect();
    let mut reconciles = Vec::with_capacity(plan.reconciles.len());
    for reconcile in &plan.reconciles {
        let ledger_path = reconcile.dir.join(MANAGED);
        let ledger = if fs_ops::is_reparse(&ledger_path) {
            BTreeMap::new()
        } else {
            managed_at(&ledger_path)?
        };
        let ledger_live = ledger
            .keys()
            .map(|name| {
                let path = reconcile.dir.join(name);
                let hash = if fs_ops::is_reparse(&path) {
                    None
                } else if path.is_dir() {
                    fs_ops::tree_hash(&path).ok()
                } else {
                    fs::read(&path).ok().map(|bytes| content_hash(&bytes))
                };
                (name.clone(), hash)
            })
            .collect();
        let changes = reconcile
            .changes
            .iter()
            .map(|change| {
                let path = reconcile.dir.join(change.name());
                let entry = if fs::symlink_metadata(&path).is_err() {
                    None
                } else {
                    Some(match fs_ops::link_target(&path) {
                        Some(target) => Entry::Link(target),
                        None if fs_ops::is_reparse(&path) => Entry::Other,
                        None if path.is_dir() => {
                            fs_ops::tree_hash(&path).map_or(Entry::Other, Entry::Dir)
                        }
                        None => match fs::read(&path) {
                            Ok(bytes) => Entry::File(content_hash(&bytes)),
                            Err(_) => Entry::Other,
                        },
                    })
                };
                let target = match change {
                    Change::Install { to, .. } | Change::Replace { to, .. } => {
                        let to = fs_ops::normalize(to);
                        let container = install_roots
                            .iter()
                            .find(|root| fs_ops::resolves_within(&to, root));
                        let inside_roots = container.is_some();
                        let subtree_escape = container
                            .map(|root| fs_ops::escaping_links(root, &to))
                            .transpose()?
                            .and_then(|mut links| links.drain(..).next());
                        let content_hash = (reconcile.kind == ReconcileKind::Copies)
                            .then(|| {
                                if to.is_dir() {
                                    fs_ops::tree_hash(&to).ok()
                                } else {
                                    fs::read(&to).ok().map(|b| content_hash(&b))
                                }
                            })
                            .flatten();
                        Some(TargetFact {
                            inside_roots,
                            exists: to.exists(),
                            is_file: to.is_file(),
                            is_dir: to.is_dir(),
                            content_hash,
                            subtree_escape,
                            to,
                        })
                    }
                    _ => None,
                };
                Ok(ChangeFacts { entry, target })
            })
            .collect::<io::Result<Vec<_>>>()?;
        reconciles.push(ReconcileFacts {
            dir_is_link: fs_ops::is_reparse(&reconcile.dir),
            dir_is_file: reconcile.dir.is_file(),
            ledger,
            ledger_live,
            changes,
        });
    }
    let facts = PlanFacts { roots, reconciles };
    validate(plan, &facts).map_err(io::Error::other)?;
    Ok(CheckedPlan { plan })
}

pub fn apply(checked: CheckedPlan<'_>) -> io::Result<()> {
    let plan = checked.plan;
    for reconcile in &plan.reconciles {
        if fs_ops::is_reparse(&reconcile.dir) {
            return Err(io::Error::other(format!(
                "Refusing to write through a link: {}",
                reconcile.dir.display()
            )));
        }
        fs::create_dir_all(&reconcile.dir)?;
        for change in &reconcile.changes {
            let (name, to) = match change {
                Change::Install { name, to } | Change::Replace { name, to } => (name, Some(to)),
                Change::Remove { name } => (name, None),
            };
            let path = reconcile.dir.join(name);
            let satisfied = match to {
                Some(target) if reconcile.kind == ReconcileKind::Copies => {
                    if fs_ops::is_reparse(&path) {
                        false
                    } else if target.is_dir() {
                        fs_ops::tree_hash(&path)
                            .ok()
                            .zip(fs_ops::tree_hash(target).ok())
                            .is_some_and(|(have, want)| have == want)
                    } else {
                        fs::read(&path).ok().zip(fs::read(target).ok()).is_some_and(
                            |(have, want)| content_hash(&have) == content_hash(&want),
                        )
                    }
                }
                Some(target) => fs_ops::link_target(&path)
                    .is_some_and(|found| fs_ops::path_eq(&found, target)),
                None => false,
            };
            if !satisfied {
                if fs::symlink_metadata(&path).is_ok() {
                    fs_ops::remove_tree(&path)?;
                }
                match to {
                    Some(target) if reconcile.kind == ReconcileKind::Copies => {
                        let result = if target.is_dir() {
                            fs_ops::copy_tree(target, &path)
                        } else {
                            fs_ops::copy_atomic(target, &path)
                        };
                        result.map_err(|e| {
                            io::Error::other(format!("Cannot install copy {}: {e}", path.display()))
                        })?;
                    }
                    Some(target) => fs_ops::create_link(target, &path)?,
                    None => {}
                }
            }
        }
        let marker = reconcile.dir.join(MANAGED);
        if reconcile.kind == ReconcileKind::Copies && !reconcile.marker.is_empty() {
            fs_ops::write_text(&marker, &write_managed(&reconcile.marker))?;
        } else if !fs_ops::is_reparse(&marker) {
            if let Err(e) = fs::remove_file(&marker) {
                if e.kind() != io::ErrorKind::NotFound {
                    return Err(e);
                }
            }
        }
    }
    Ok(())
}

pub fn expand(entry: &str, repo: &Path) -> io::Result<PathBuf> {
    let expanded = entry.replace("{repo}", &repo.to_string_lossy());
    if let Some(rest) = expanded
        .strip_prefix("~/")
        .or_else(|| expanded.strip_prefix("~\\"))
    {
        let home = if cfg!(windows) {
            std::env::var("USERPROFILE")
        } else {
            std::env::var("HOME")
        }
        .map_err(|_| io::Error::other("Cannot resolve the home directory"))?;
        return Ok(fs_ops::normalize(&Path::new(&home).join(rest)));
    }
    let path = Path::new(&expanded);
    Ok(if path.is_absolute() {
        fs_ops::normalize(path)
    } else {
        fs_ops::normalize(&repo.join(path))
    })
}
