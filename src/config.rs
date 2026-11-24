use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::fs_ops;

#[derive(Clone)]
pub enum Origin {
    Git { url: String, revision: String },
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

    pub fn raw(&self) -> String {
        match self {
            Select::All => "*".to_owned(),
            Select::Path(path) => path.clone(),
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

const TARGETS: &[(&str, &str, Option<&str>)] = &[
    ("agents", ".agents/skills", Some("commands")),
    ("claude", ".claude/skills", Some("commands")),
    ("codex", ".agents/skills", Some("commands")),
    ("cursor", ".cursor/skills", Some("commands")),
    ("windsurf", ".windsurf/skills", Some("workflows")),
    ("opencode", ".opencode/skills", Some("commands")),
    ("kiro", ".kiro/skills", None),
    ("grok", ".grok/skills", None),
    ("github", ".github/skills", None),
    ("copilot", ".github/skills", None),
    ("devin", ".devin/skills", None),
    ("amp", ".agents/skills", None),
    ("cline", ".agents/skills", None),
    ("gemini", ".agents/skills", None),
    ("goose", ".agents/skills", None),
    ("junie", ".agents/skills", None),
    ("warp", ".agents/skills", None),
    ("zed", ".agents/skills", None),
];

pub const DEFAULT_WINDOW: &str = ".agents/skills";

fn target(id: &str) -> io::Result<(&'static str, Option<&'static str>)> {
    (TARGETS.iter().find(|(known, _, _)| *known == id))
        .map(|(_, dir, commands)| (*dir, *commands))
        .ok_or_else(|| {
            io::Error::other(format!(
                "Unknown target: {id}. Known: {}",
                TARGETS
                    .iter()
                    .map(|(id, _, _)| *id)
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
}

pub enum CommandsDir {
    Name(String),
    Off,
}

pub struct Fanout {
    pub path: String,
    pub only: Vec<String>,
    pub exclude: Vec<String>,
    pub commands: CommandsDir,
    pub copies: bool,
}

pub struct Config {
    pub sources: Vec<Source>,
    pub disabled: Vec<String>,
    pub fanout: Vec<Fanout>,
}

pub enum Retired {
    Window {
        dir: PathBuf,
        commands_dir: Option<PathBuf>,
        copies: bool,
    },
    CommandsDir {
        dir: PathBuf,
    },
}

impl Config {
    pub fn parse(text: &str, repo: &Path) -> io::Result<Config> {
        let root: Value = serde_json::from_str(text)
            .map_err(|e| io::Error::other(format!("setup.json is not valid JSON: {e}")))?;
        let object = root
            .as_object()
            .ok_or_else(|| io::Error::other("setup.json must hold a JSON object"))?;
        Ok(Config {
            sources: parse_sources(object.get("sources"), repo)?,
            disabled: string_list(object.get("disabled"))?,
            fanout: parse_fanout(object.get("fanout"))?,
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

fn commands_dir_of(default: Option<&str>, value: Option<&Value>) -> io::Result<CommandsDir> {
    match value {
        None => Ok(match default {
            Some(name) => CommandsDir::Name(name.to_owned()),
            None => CommandsDir::Off,
        }),
        Some(Value::String(name)) if !name.is_empty() => Ok(CommandsDir::Name(name.clone())),
        Some(Value::Bool(false)) => Ok(CommandsDir::Off),
        Some(_) => Err(io::Error::other(
            "a fanout commands entry must be a name or false",
        )),
    }
}

fn parse_fanout(value: Option<&Value>) -> io::Result<Vec<Fanout>> {
    let entry = |item: &Value| -> io::Result<Fanout> {
        let (path, default_commands) =
            match (item, text_of(item.get("path")), text_of(item.get("target"))) {
                (Value::String(path), _, _) => (path.clone(), Some("commands")),
                (Value::Object(_), Some(_), Some(_)) => {
                    return Err(io::Error::other(
                        "a fanout entry names a path or a target, not both",
                    ))
                }
                (Value::Object(_), Some(path), _) => (path, Some("commands")),
                (Value::Object(_), None, Some(id)) => {
                    let (dir, commands) = target(&id)?;
                    (dir.to_owned(), commands)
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
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => {
                return Err(io::Error::other(
                    "a fanout copies entry must be a boolean",
                ))
            }
        };
        Ok(Fanout {
            path,
            only: string_list(item.get("only"))?,
            exclude: string_list(item.get("exclude"))?,
            commands: commands_dir_of(default_commands, item.get("commands"))?,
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
        let url = text_of(spec.get("url"));
        let local = text_of(spec.get("path"));
        if url.is_some() == local.is_some() {
            return Err(io::Error::other(format!(
                "Source names exactly one of url or path: {name}"
            )));
        }
        let (origin, path) = match (url, local) {
            (Some(url), None) => {
                let revision = text_of(spec.get("revision")).unwrap_or_default();
                if !is_commit_id(&revision) {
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
                let path = fs_ops::normalize(&repo.join(".sources").join(&slug));
                if !fs_ops::starts_with_dir(&path, repo) {
                    return Err(io::Error::other(format!(
                        "Path leaves the checkout: {name}"
                    )));
                }
                (
                    Origin::Git {
                        url,
                        revision: revision.to_lowercase(),
                    },
                    path,
                )
            }
            (None, Some(raw)) => {
                let path = fs_ops::normalize(&repo.join(&raw));
                (Origin::Local, path)
            }
            _ => unreachable!("checked exactly one of url or path"),
        };
        sources.push(Source {
            name: name.clone(),
            origin,
            select: parse_select(string_list(spec.get("select"))?, name)?,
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
