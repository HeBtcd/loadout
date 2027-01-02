use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::config::{is_commit_id, Config, Origin};
use crate::{fs_ops, git};

#[derive(Serialize, Deserialize, PartialEq)]
pub struct Pin {
    track: String,
    previous: String,
    revision: String,
}

pub type Pins = BTreeMap<String, Pin>;

pub enum Resolve<'a> {
    Latest,
    Installed,
    Planned(&'a Pins),
}

fn latest(repo: &Path, url: &str, branch: &str, name: &str) -> io::Result<String> {
    git::check_url(url)?;
    let reference = format!("refs/heads/{branch}");
    let output = git::run(repo, &["ls-remote", "--refs", "--", url, &reference])?;
    output
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .find(|(sha, path)| *path == reference && is_commit_id(sha))
        .map(|(sha, _)| sha.to_owned())
        .ok_or_else(|| io::Error::other(format!("Cannot resolve branch {branch} for {name}")))
}

pub fn resolve(repo: &Path, config: &mut Config, mode: Resolve) -> io::Result<Pins> {
    let mut pins = Pins::new();
    for spec in &mut config.sources {
        let Origin::Git {
            url,
            revision,
            track: Some(branch),
        } = &mut spec.origin
        else {
            continue;
        };
        let previous = revision.clone();
        *revision = match mode {
            Resolve::Latest => latest(repo, url, branch, &spec.name)?,
            Resolve::Installed => previous.clone(),
            Resolve::Planned(pins) => pins
                .get(&spec.name)
                .filter(|p| {
                    p.track == *branch && p.previous == previous && is_commit_id(&p.revision)
                })
                .ok_or_else(|| {
                    io::Error::other(format!("Missing or stale plan pin for {}", spec.name))
                })?
                .revision
                .clone(),
        };
        spec.path.push(if revision.is_empty() {
            "uninstalled"
        } else {
            revision.as_str()
        });
        if !fs_ops::resolves_within(&spec.path, repo) || fs_ops::is_reparse(&spec.path) {
            return Err(io::Error::other(format!(
                "Invalid cache path for {}",
                spec.name
            )));
        }
        if matches!(mode, Resolve::Planned(_))
            && (!spec.path.join(".git").is_dir()
                || git::run(&spec.path, &["config", "--get", "remote.origin.url"])?.trim_end()
                    != url
                || git::run(&spec.path, &["rev-parse", "HEAD"])?.trim() != revision
                || !git::run(&spec.path, &["status", "--porcelain"])?.is_empty())
        {
            return Err(io::Error::other(format!(
                "Planned checkout changed for {}",
                spec.name
            )));
        }
        pins.insert(
            spec.name.clone(),
            Pin {
                track: branch.clone(),
                previous,
                revision: revision.clone(),
            },
        );
    }
    if matches!(mode, Resolve::Planned(expected) if expected != &pins) {
        return Err(io::Error::other("Tracked sources changed since planning"));
    }
    Ok(pins)
}

fn updated(text: &str, pins: &Pins) -> io::Result<String> {
    type Object<'a> = BTreeMap<String, &'a RawValue>;
    let root: Object = serde_json::from_str(text)?;
    let sources: Object = serde_json::from_str(root["sources"].get())?;
    let mut edits = Vec::new();
    let offset = |s: &str| s.as_ptr() as usize - text.as_ptr() as usize;
    for (name, pin) in pins {
        if pin.previous == pin.revision {
            continue;
        }
        let raw = sources[name].get();
        let fields: Object = serde_json::from_str(raw)?;
        let sha = format!("\"{}\"", pin.revision);
        if let Some(value) = fields.get("revision") {
            let start = offset(value.get());
            edits.push((start..start + value.get().len(), sha));
        } else {
            let body = raw[1..].trim_start();
            let start = offset(body);
            let spacing = &raw[1..raw.len() - body.len()];
            let gap = if spacing.is_empty() { "" } else { " " };
            edits.push((start..start, format!("\"revision\":{gap}{sha},{spacing}")));
        }
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = text.to_owned();
    for (range, replacement) in edits.into_iter().rev() {
        out.replace_range(range, &replacement);
    }
    Ok(out)
}

pub struct Pending {
    path: PathBuf,
    lock: PathBuf,
    original: String,
}

impl Pending {
    pub fn stage(
        repo: &Path,
        decl: Option<&Path>,
        text: &str,
        pins: &Pins,
    ) -> io::Result<Option<Self>> {
        if decl == Some(Path::new("-")) || pins.values().all(|p| p.previous == p.revision) {
            return Ok(None);
        }
        let path = decl
            .map(Path::to_owned)
            .unwrap_or_else(|| repo.join("setup.json"));
        let original = fs::read_to_string(&path)?;
        let body = original.strip_prefix('\u{feff}').unwrap_or(&original);
        if body != text || fs_ops::is_reparse(&path) {
            return Err(io::Error::other(format!(
                "Declaration changed or is a link: {}",
                path.display()
            )));
        }
        let new = updated(body, pins)?;
        let mut lock = path.as_os_str().to_owned();
        lock.push(".lock");
        let lock = PathBuf::from(lock);
        let permissions = fs::metadata(&path)?.permissions();
        if permissions.readonly() {
            return Err(io::Error::other(format!(
                "Read-only declaration: {}",
                path.display()
            )));
        }
        let mut file = fs::File::create_new(&lock)
            .map_err(|e| io::Error::other(format!("Cannot lock {}: {e}", path.display())))?;
        let pending = Self {
            path,
            lock,
            original,
        };
        file.set_permissions(permissions)?;
        if pending.original.starts_with('\u{feff}') {
            file.write_all(b"\xef\xbb\xbf")?;
        }
        file.write_all(new.as_bytes())?;
        file.sync_all()?;
        Ok(Some(pending))
    }

    pub fn commit(mut self) -> io::Result<()> {
        if fs_ops::is_reparse(&self.path) || fs::read_to_string(&self.path)? != self.original {
            return Err(io::Error::other(format!(
                "Declaration changed during install: {}",
                self.path.display()
            )));
        }
        fs::rename(&self.lock, &self.path)?;
        self.lock.clear();
        Ok(())
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if !self.lock.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.lock);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_declaration_edit_survives_staged_multi_source_update() {
        let path = std::env::temp_dir().join(format!("loadout-{}-pins.json", std::process::id()));
        let text = r#"{"sources":{"one":{"url":"a"},"two":{"url":"b","revision":"old"}}}"#;
        let pins = Pins::from([
            (
                "one".into(),
                Pin {
                    track: "main".into(),
                    previous: String::new(),
                    revision: "1".repeat(40),
                },
            ),
            (
                "two".into(),
                Pin {
                    track: "next".into(),
                    previous: "old".into(),
                    revision: "2".repeat(40),
                },
            ),
        ]);
        fs::write(&path, text).unwrap();
        let pending = Pending::stage(Path::new("."), Some(&path), text, &pins)
            .unwrap()
            .unwrap();
        let lock = pending.lock.clone();
        let staged: serde_json::Value = serde_json::from_slice(&fs::read(&lock).unwrap()).unwrap();
        assert_eq!(staged["sources"]["one"]["revision"], "1".repeat(40));
        assert_eq!(staged["sources"]["two"]["revision"], "2".repeat(40));
        fs::write(&path, "{}").unwrap();
        assert!(pending.commit().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
        assert!(!lock.exists());
        fs::remove_file(path).unwrap();
    }
}
