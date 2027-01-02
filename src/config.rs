use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::fs_ops;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RelPath(PathBuf);

impl RelPath {
    fn parse(text: &str) -> io::Result<RelPath> {
        if text.is_empty() {
            return Err(io::Error::other("harness path is empty"));
        }
        let path = Path::new(text);
        if path.is_absolute()
            || path.components().any(|part| {
                matches!(
                    part,
                    Component::Prefix(_)
                        | Component::RootDir
                        | Component::CurDir
                        | Component::ParentDir
                )
            })
        {
            return Err(io::Error::other(format!(
                "harness path is not a normalized relative path: {text}"
            )));
        }
        Ok(RelPath(fs_ops::normalize(path)))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ext(String);

impl Ext {
    fn parse(text: &str) -> io::Result<Ext> {
        if text.starts_with('.') && text.len() > 1 {
            Ok(Ext(text.to_owned()))
        } else {
            Err(io::Error::other(format!(
                "harness extension must start with a dot: {text}"
            )))
        }
    }

    pub fn markdown() -> Ext {
        Ext(".md".to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for Ext {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Ext {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Ext, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ext::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone)]
pub struct CopyLayout {
    pub dir: RelPath,
    pub ext: Ext,
}

#[derive(Clone)]
pub struct Detect {
    pub paths: Vec<RelPath>,
    pub bins: Vec<String>,
}

#[derive(Clone)]
pub struct Slots {
    pub skills: Option<RelPath>,
    pub commands: Option<CopyLayout>,
    pub rules: Option<CopyLayout>,
    pub agents: Option<CopyLayout>,
    pub instructions: Vec<RelPath>,
}

#[derive(Clone)]
pub struct Harness {
    pub skills: Option<RelPath>,
    pub commands: Option<CopyLayout>,
    pub rules: Option<CopyLayout>,
    pub agents: Option<CopyLayout>,
    pub instructions: Vec<RelPath>,
    pub detect: Detect,
    pub project: Option<Slots>,
}

pub enum Harnesses {
    Unused,
    Ready(BTreeMap<String, Harness>),
    Error(String),
}

#[derive(Clone)]
pub enum Origin {
    Git {
        url: String,
        revision: String,
        track: Option<String>,
    },
    Local,
}

#[derive(Clone)]
pub struct Source {
    pub name: String,
    pub origin: Origin,

    pub select: Vec<Select>,
    pub path: PathBuf,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Select {
    All,
    Path(String),
}

impl Select {
    pub fn parse(raw: &str) -> Select {
        match raw {
            "*" => Select::All,
            _ => Select::Path(raw.to_owned()),
        }
    }

    pub fn path(&self) -> &str {
        match self {
            Select::All => "*",
            Select::Path(path) => path,
        }
    }
}

fn parse_select(raws: Vec<String>, name: &str) -> io::Result<Vec<Select>> {
    let select: Vec<Select> = raws.iter().map(|raw| Select::parse(raw)).collect();
    if select.iter().any(|s| matches!(s, Select::All)) && select.len() > 1 {
        return Err(io::Error::other(format!(
            "Use either all owned Skills or explicit paths: {name}"
        )));
    }
    Ok(select)
}

#[derive(Clone, Default)]
pub struct HostEnv {
    pub home: Option<PathBuf>,
    pub path_dirs: Vec<PathBuf>,
    pub pathext: Vec<String>,
}

#[derive(Clone)]
pub enum CommandsDir {
    Default,
    Name(String),
    Off,
}

#[derive(Clone)]
pub enum FanoutAddress {
    Path(String),
    Target { id: String, base: Base },
}

#[derive(Clone, PartialEq, Eq)]
pub enum Base {
    Home,
    Repo,
}

#[derive(Clone)]
pub struct Fanout {
    pub address: FanoutAddress,
    pub only: Vec<String>,
    pub exclude: Vec<String>,
    pub commands: CommandsDir,
    pub copies: Option<bool>,
}

impl Fanout {
    pub fn copies(&self) -> bool {
        self.copies.unwrap_or(matches!(
            self.address,
            FanoutAddress::Target {
                base: Base::Repo,
                ..
            }
        ))
    }

    pub fn needs_harnesses(&self) -> bool {
        matches!(self.address, FanoutAddress::Target { .. })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Discovery {
    Off,
    All,
    Only(Vec<String>),
}

pub struct Config {
    pub sources: Vec<Source>,
    pub disabled: Vec<String>,
    pub fanout: Vec<Fanout>,
    pub discover: Discovery,
}

impl Config {
    pub fn needs_harnesses(&self) -> bool {
        self.fanout.iter().any(Fanout::needs_harnesses) || self.discover != Discovery::Off
    }
}

pub struct Retired {
    pub dir: PathBuf,
    pub copies: bool,
}

fn check_keys(
    object: &serde_json::Map<String, Value>,
    allowed: &[&str],
    where_name: &str,
) -> io::Result<()> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(io::Error::other(format!(
                "Unknown key in {where_name}: {key}"
            )));
        }
    }
    Ok(())
}

impl Config {
    pub fn parse(text: &str, repo: &Path) -> io::Result<Config> {
        let root: Value = serde_json::from_str(text)
            .map_err(|e| io::Error::other(format!("setup.json is not valid JSON: {e}")))?;
        let object = root
            .as_object()
            .ok_or_else(|| io::Error::other("setup.json must hold a JSON object"))?;
        check_keys(
            object,
            &["sources", "disabled", "fanout", "discover"],
            "setup.json",
        )?;
        Ok(Config {
            sources: parse_sources(object.get("sources"), repo)?,
            disabled: string_list(object.get("disabled"))?,
            fanout: parse_fanout(object.get("fanout"))?,
            discover: parse_discovery(object.get("discover"))?,
        })
    }
}

pub fn string_list(value: Option<&Value>) -> io::Result<Vec<String>> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| io::Error::other(format!("Expected a string: {item}")))
            })
            .collect(),
        Some(Value::String(item)) => Ok(vec![item.clone()]),
        Some(other) => Err(io::Error::other(format!(
            "Expected a string or list of strings: {other}"
        ))),
        None => Ok(Vec::new()),
    }
}

fn parse_discovery(value: Option<&Value>) -> io::Result<Discovery> {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Ok(Discovery::Off),
        Some(Value::Bool(true)) => Ok(Discovery::All),
        Some(Value::Array(items)) => {
            let mut names = Vec::new();
            for item in items {
                let name = item.as_str().ok_or_else(|| {
                    io::Error::other(format!("discover entries must be target names: {item}"))
                })?;
                names.push(name.to_owned());
            }
            if names.is_empty() {
                return Ok(Discovery::Off);
            }
            Ok(Discovery::Only(names))
        }
        Some(Value::String(name)) => Ok(Discovery::Only(vec![name.clone()])),
        Some(other) => Err(io::Error::other(format!(
            "discover must be a boolean or a list of target names: {other}"
        ))),
    }
}

fn harness_path(value: Option<&Value>, slot: &str) -> io::Result<Option<RelPath>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => RelPath::parse(text)
            .map(Some)
            .map_err(|e| io::Error::other(format!("harnesses.json {slot}: {e}"))),
        Some(other) => Err(io::Error::other(format!(
            "harnesses.json {slot} must be a path string: {other}"
        ))),
    }
}

fn harness_copy_layout(value: Option<&Value>, slot: &str) -> io::Result<Option<CopyLayout>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(object)) => {
            check_keys(object, &["dir", "ext"], &format!("harnesses.json {slot}"))?;
            let dir = match object.get("dir") {
                Some(Value::String(text)) => RelPath::parse(text)
                    .map_err(|e| io::Error::other(format!("harnesses.json {slot}.dir: {e}")))?,
                other => {
                    return Err(io::Error::other(format!(
                        "harnesses.json {slot} needs a dir path string: {other:?}"
                    )))
                }
            };
            let ext = match object.get("ext") {
                Some(Value::String(text)) => Ext::parse(text)
                    .map_err(|e| io::Error::other(format!("harnesses.json {slot}.ext: {e}")))?,
                other => {
                    return Err(io::Error::other(format!(
                        "harnesses.json {slot} needs an ext string: {other:?}"
                    )))
                }
            };
            Ok(Some(CopyLayout { dir, ext }))
        }
        Some(other) => Err(io::Error::other(format!(
            "harnesses.json {slot} must be an object: {other}"
        ))),
    }
}

fn harness_instructions(value: Option<&Value>) -> io::Result<Vec<RelPath>> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut paths = items
                .iter()
                .map(|item| match item {
                    Value::String(text) => RelPath::parse(text)
                        .map_err(|e| io::Error::other(format!("harnesses.json instructions: {e}"))),
                    other => Err(io::Error::other(format!(
                        "harnesses.json instructions must hold path strings: {other}"
                    ))),
                })
                .collect::<io::Result<Vec<_>>>()?;
            paths.sort();
            paths.dedup();
            Ok(paths)
        }
        Some(other) => Err(io::Error::other(format!(
            "harnesses.json instructions must be a list: {other}"
        ))),
    }
}

fn parse_harness(name: &str, value: &Value) -> io::Result<Harness> {
    let object = value.as_object().ok_or_else(|| {
        io::Error::other(format!("harnesses.json harness {name} must be an object"))
    })?;
    check_keys(
        object,
        &[
            "skills",
            "commands",
            "rules",
            "agents",
            "instructions",
            "detect",
            "project",
        ],
        &format!("harnesses.json harness {name}"),
    )?;
    Ok(Harness {
        skills: harness_path(object.get("skills"), "skills")?,
        commands: harness_copy_layout(object.get("commands"), "commands")?,
        rules: harness_copy_layout(object.get("rules"), "rules")?,
        agents: harness_copy_layout(object.get("agents"), "agents")?,
        instructions: harness_instructions(object.get("instructions"))?,
        detect: harness_detect(object.get("detect"))?,
        project: harness_project(object.get("project"))?,
    })
}

fn harness_slots(object: &serde_json::Map<String, Value>) -> io::Result<Slots> {
    check_keys(
        object,
        &["skills", "commands", "rules", "agents", "instructions"],
        "harnesses.json project",
    )?;
    Ok(Slots {
        skills: harness_path(object.get("skills"), "skills")?,
        commands: harness_copy_layout(object.get("commands"), "commands")?,
        rules: harness_copy_layout(object.get("rules"), "rules")?,
        agents: harness_copy_layout(object.get("agents"), "agents")?,
        instructions: harness_instructions(object.get("instructions"))?,
    })
}

fn harness_project(value: Option<&Value>) -> io::Result<Option<Slots>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(object)) => Ok(Some(harness_slots(object)?)),
        Some(other) => Err(io::Error::other(format!(
            "harnesses.json project must be an object: {other}"
        ))),
    }
}

fn harness_detect(value: Option<&Value>) -> io::Result<Detect> {
    let mut detect = Detect {
        paths: Vec::new(),
        bins: Vec::new(),
    };
    let Some(value) = value else {
        return Ok(detect);
    };
    let object = value
        .as_object()
        .ok_or_else(|| io::Error::other("harnesses.json detect must be an object"))?;
    check_keys(object, &["paths", "bins"], "harnesses.json detect")?;
    for raw in string_list(object.get("paths"))? {
        detect.paths.push(
            RelPath::parse(&raw)
                .map_err(|e| io::Error::other(format!("harnesses.json detect paths: {e}")))?,
        );
    }
    for bin in string_list(object.get("bins"))? {
        if bin.is_empty() || bin.contains(['/', '\\', '.']) {
            return Err(io::Error::other(format!(
                "harnesses.json detect bins must be bare command names: {bin}"
            )));
        }
        detect.bins.push(bin);
    }
    Ok(detect)
}

fn parse_harnesses(text: &str) -> io::Result<BTreeMap<String, Harness>> {
    let root: Value = serde_json::from_str(text)
        .map_err(|e| io::Error::other(format!("harnesses.json is not valid JSON: {e}")))?;
    let object = root
        .as_object()
        .ok_or_else(|| io::Error::other("harnesses.json must hold a JSON object"))?;
    check_keys(object, &["version", "harnesses"], "harnesses.json")?;
    match object.get("version") {
        Some(Value::Number(n)) if n.as_u64() == Some(1) => {}
        other => {
            return Err(io::Error::other(format!(
                "harnesses.json holds an unsupported version: {other:?}"
            )))
        }
    }
    let harnesses = object
        .get("harnesses")
        .and_then(Value::as_object)
        .ok_or_else(|| io::Error::other("harnesses.json needs a harnesses object"))?;
    let mut out = BTreeMap::new();
    for (name, value) in harnesses {
        if name.is_empty() {
            return Err(io::Error::other(
                "harnesses.json holds an empty harness name",
            ));
        }
        out.insert(name.clone(), parse_harness(name, value)?);
    }
    Ok(out)
}

pub fn load_harnesses(repo: &Path, explicit: Option<&Path>, needed: bool) -> Harnesses {
    let path = match explicit {
        Some(path) => path.to_path_buf(),
        None => {
            let repo_file = repo.join("harnesses.json");
            if repo_file.exists() {
                repo_file
            } else {
                return if needed {
                    Harnesses::Error(
                        "harnesses.json not found; generate it with the harness-map skill"
                            .to_owned(),
                    )
                } else {
                    Harnesses::Unused
                };
            }
        }
    };
    let parsed = fs_ops::read_text(&path)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))
        .and_then(|text| parse_harnesses(&text).map_err(|e| e.to_string()));
    match parsed {
        Ok(harnesses) => Harnesses::Ready(harnesses),
        Err(e) if needed || explicit.is_some() => Harnesses::Error(e),
        Err(_) => Harnesses::Unused,
    }
}

fn commands_dir_of(value: Option<&Value>) -> io::Result<CommandsDir> {
    match value {
        None => Ok(CommandsDir::Default),
        Some(Value::String(name)) if !name.is_empty() => Ok(CommandsDir::Name(name.clone())),
        Some(Value::Bool(false)) => Ok(CommandsDir::Off),
        Some(_) => Err(io::Error::other(
            "a fanout commands entry must be a name or false",
        )),
    }
}

fn parse_fanout(value: Option<&Value>) -> io::Result<Vec<Fanout>> {
    let entry = |item: &Value| -> io::Result<Fanout> {
        if let Some(obj) = item.as_object() {
            check_keys(
                obj,
                &[
                    "path", "target", "only", "exclude", "commands", "copies", "base",
                ],
                "setup.json fanout",
            )?;
        }
        let base_val = item.get("base");
        let address = match (item, text_of(item.get("path")), text_of(item.get("target"))) {
            (Value::String(path), _, _) => FanoutAddress::Path(path.clone()),
            (Value::Object(_), Some(_), Some(_)) => {
                return Err(io::Error::other(
                    "a fanout entry names a path or a target, not both",
                ))
            }
            (Value::Object(_), Some(path), _) => {
                if base_val.is_some() {
                    return Err(io::Error::other(
                        "a fanout base entry is only valid for target entries",
                    ));
                }
                FanoutAddress::Path(path)
            }
            (Value::Object(_), None, Some(id)) => {
                let base = match base_val {
                    None => Base::Home,
                    Some(Value::String(text)) if text == "home" => Base::Home,
                    Some(Value::String(text)) if text == "repo" => Base::Repo,
                    Some(other) => {
                        return Err(io::Error::other(format!(
                            "a fanout base entry must be \"home\" or \"repo\": {other}"
                        )))
                    }
                };
                FanoutAddress::Target { id, base }
            }
            (Value::Object(_), None, None) => {
                return Err(io::Error::other("a fanout entry needs a path or a target"))
            }
            _ => {
                return Err(io::Error::other(
                    "a fanout entry must be a path or an object",
                ))
            }
        };
        let copies = match item.get("copies") {
            None => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => return Err(io::Error::other("a fanout copies entry must be a boolean")),
        };
        Ok(Fanout {
            address,
            only: string_list(item.get("only"))?,
            exclude: string_list(item.get("exclude"))?,
            commands: commands_dir_of(item.get("commands"))?,
            copies,
        })
    };
    match value {
        Some(Value::Array(items)) => items.iter().map(entry).collect(),
        Some(item @ Value::String(_)) => Ok(vec![entry(item)?]),
        Some(other) => Err(io::Error::other(format!(
            "fanout must be a path or a list: {other}"
        ))),
        None => Ok(Vec::new()),
    }
}

pub fn name_matches<'a>(list: impl IntoIterator<Item = &'a String>, name: &str) -> bool {
    list.into_iter()
        .any(|item| item == name || name.strip_suffix(".md").is_some_and(|stem| item == stem))
}

fn text_of(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

pub fn is_commit_id(revision: &str) -> bool {
    revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn without_git_suffix(url: &str) -> &str {
    match url.get(url.len().saturating_sub(4)..) {
        Some(tail) if tail.eq_ignore_ascii_case(".git") => &url[..url.len() - tail.len()],
        _ => url,
    }
}

fn source_slug(url: &str, name: &str) -> Result<String, String> {
    let trimmed = without_git_suffix(url.trim());
    let after_scheme = match trimmed.find("://") {
        Some(index) => &trimmed[index + 3..],
        None => trimmed,
    };
    let after_user = match after_scheme.find('@') {
        Some(index)
            if !after_scheme[..index].contains('/') && !after_scheme[..index].contains(':') =>
        {
            &after_scheme[index + 1..]
        }
        _ => after_scheme,
    };
    let path = match after_user.find(['/', ':']) {
        Some(index) => &after_user[index + 1..],
        None => return Err(derivation_error(name)),
    };
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if segments.len() < 2
        || segments[segments.len() - 2..]
            .iter()
            .any(|part| matches!(*part, "." | "..") || part.contains(['\\', ':']))
    {
        return Err(derivation_error(name));
    }
    Ok(format!(
        "{}/{}",
        segments[segments.len() - 2],
        segments[segments.len() - 1]
    ))
}

fn derivation_error(name: &str) -> String {
    format!("Cannot derive the developer of the source url: {name}")
}

fn parse_sources(value: Option<&Value>, repo: &Path) -> io::Result<Vec<Source>> {
    let mut sources = Vec::new();
    let map = match value {
        Some(Value::Object(map)) => map,
        Some(other) => {
            return Err(io::Error::other(format!(
                "sources must be an object of sources: {other}"
            )))
        }
        None => return Ok(sources),
    };
    let mut slugs: Vec<String> = Vec::new();
    for (name, spec) in map {
        let obj = spec.as_object().ok_or_else(|| {
            io::Error::other(format!("Source entry must be an object: {name}"))
        })?;
        check_keys(
            obj,
            &["url", "revision", "track", "path", "select"],
            &format!("setup.json source {name}"),
        )?;
        let url = text_of(obj.get("url"));
        let local = text_of(obj.get("path"));
        if url.is_some() == local.is_some() {
            return Err(io::Error::other(format!(
                "Source names exactly one of url or path: {name}"
            )));
        }
        let (origin, path) = match (url, local) {
            (Some(url), None) => {
                let revision = text_of(obj.get("revision")).unwrap_or_default();
                let track = match obj.get("track") {
                    None => Some("main".to_owned()),
                    Some(Value::Bool(false)) => None,
                    Some(Value::String(branch))
                        if !branch.is_empty()
                            && !branch.starts_with('-')
                            && !branch.contains('\0')
                            && crate::git::try_run(
                                repo,
                                &["check-ref-format", &format!("refs/heads/{branch}")],
                            )?
                            .is_some() =>
                    {
                        Some(branch.clone())
                    }
                    _ => {
                        return Err(io::Error::other(format!(
                            "Expected a Git branch or false for track: {name}"
                        )))
                    }
                };
                if (track.is_none() || obj.contains_key("revision")) && !is_commit_id(&revision) {
                    return Err(io::Error::other(format!(
                        "Source revision must be a full 40 character commit id: {name}"
                    )));
                }
                let slug = source_slug(&url, name).map_err(io::Error::other)?;
                if slugs.contains(&slug) {
                    return Err(io::Error::other(format!(
                        "Sources share the same location: {slug}"
                    )));
                }
                slugs.push(slug.clone());
                let mut base = repo.join(".sources");
                if track.is_some() {
                    base.push(".tracked");
                }
                let path = fs_ops::normalize(&base.join(&slug));
                if !fs_ops::starts_with_dir(&path, repo) {
                    return Err(io::Error::other(format!(
                        "Path leaves the checkout: {name}"
                    )));
                }
                (
                    Origin::Git {
                        url,
                        revision: revision.to_lowercase(),
                        track,
                    },
                    path,
                )
            }
            (None, Some(raw)) => {
                if obj.contains_key("track") {
                    return Err(io::Error::other(format!(
                        "track requires a Git url: {name}"
                    )));
                }
                let path = fs_ops::normalize(&repo.join(&raw));
                (Origin::Local, path)
            }
            _ => unreachable!("checked exactly one of url or path"),
        };
        sources.push(Source {
            name: name.clone(),
            origin,
            select: parse_select(string_list(obj.get("select"))?, name)?,
            path,
        });
    }
    Ok(sources)
}

pub fn valid_skill_name(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

pub fn normalized_skill_name(value: &str) -> Option<String> {
    let mut out = String::new();
    let mut separated = true;
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() {
            out.push(byte.to_ascii_lowercase() as char);
            separated = false;
        } else if !separated && !out.is_empty() {
            out.push('-');
            separated = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    valid_skill_name(&out).then_some(out)
}

pub fn skill_name(body: &str, file: &str) -> io::Result<String> {
    for line in frontmatter(body).unwrap_or(body).split('\n') {
        let line = line.trim_end_matches('\r');
        let rest = match line.strip_prefix("name:") {
            Some(rest) => rest,
            None => continue,
        };
        let value = rest.trim();
        let value = value.strip_prefix('"').unwrap_or(value);
        let value = value.strip_prefix('\'').unwrap_or(value);
        let value = value.strip_suffix('"').unwrap_or(value);
        let value = value.strip_suffix('\'').unwrap_or(value);
        if valid_skill_name(value) {
            return Ok(value.to_owned());
        }
        if let Some(normalized) = normalized_skill_name(value) {
            return Ok(normalized);
        }
    }
    Err(io::Error::other(format!(
        "Selected Skill has no valid name: {file}"
    )))
}

fn frontmatter(text: &str) -> Option<&str> {
    let start = if text.starts_with("---\r\n") {
        5
    } else if text.starts_with("---\n") {
        4
    } else {
        return None;
    };
    let mut at = start;
    while let Some(found) = text[at..].find("\n---") {
        let index = at + found;
        let after = &text[index + 4..];
        if after.is_empty() || after.starts_with(['\r', '\n', ' ', '\t']) {
            return Some(&text[start..index + 1]);
        }
        at = index + 1;
    }
    None
}
