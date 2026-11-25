use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

#[cfg(windows)]
fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        if rest.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

pub fn bin_on_path(name: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .map(|raw| raw.split(';').map(str::to_owned).collect())
            .unwrap_or_else(|_| vec![".EXE".to_owned(), ".BAT".to_owned(), ".CMD".to_owned()])
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&paths) {
        for ext in &exts {
            if dir.join(format!("{name}{ext}")).is_file() {
                return true;
            }
        }
    }
    false
}

pub fn normalize(path: &Path) -> PathBuf {
    #[cfg(windows)]
    let path = &strip_verbatim(path);
    let mut out = PathBuf::new();
    let mut rooted = false;
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => {
                out.push(component.as_os_str());
                rooted = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !rooted {
                    out.push("..");
                }
            }
            Component::Normal(_) => out.push(component.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

pub fn path_eq(left: &Path, right: &Path) -> bool {
    let left = left.to_string_lossy();
    let right = right.to_string_lossy();
    if cfg!(windows) {
        left.eq_ignore_ascii_case(&right)
    } else {
        left == right
    }
}

pub fn starts_with_dir(path: &Path, base: &Path) -> bool {
    let path = normalize(path);
    let base = normalize(base);
    let path = path.to_string_lossy();
    let base = base.to_string_lossy();
    let prefix = if base.ends_with(std::path::MAIN_SEPARATOR) || base.ends_with('/') {
        base.into_owned()
    } else {
        format!("{base}{}", std::path::MAIN_SEPARATOR)
    };
    if cfg!(windows) {
        path.to_lowercase().starts_with(&prefix.to_lowercase())
    } else {
        path.starts_with(&prefix)
    }
}

pub fn resolves_within(path: &Path, base: &Path) -> bool {
    let real = |p: &Path| fs::canonicalize(p).ok();
    match (
        path.ancestors().find(|a| a.exists()).and_then(real),
        real(base),
    ) {
        (Some(path), Some(base)) => path.starts_with(base),
        _ => false,
    }
}

pub fn read_text(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path).map_err(|e| context("read", path, e))?;
    let body = bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF][..])
        .unwrap_or(&bytes);
    String::from_utf8(body.to_vec())
        .map_err(|e| io::Error::other(format!("{} is not UTF-8 text: {e}", path.display())))
}

fn staged(path: &Path) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other(format!("Not a file path: {}", path.display())))?;
    let mut temp = name.to_os_string();
    temp.push(format!(".tmp-{}", std::process::id()));
    Ok(path.with_file_name(temp))
}

fn commit(temp: &Path, path: &Path, result: io::Result<()>) -> io::Result<()> {
    let result = result.and_then(|()| fs::rename(temp, path));
    if result.is_err() {
        fs::remove_file(temp).ok();
    }
    result.map_err(|e| context("write", path, e))
}

pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    let temp = staged(path)?;
    let result = (|| {
        use std::io::Write;
        let mut file = fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    commit(&temp, path, result)
}

pub fn copy_atomic(from: &Path, to: &Path) -> io::Result<()> {
    let temp = staged(to)?;
    let result = fs::copy(from, &temp).map(|_| ());
    commit(&temp, to, result)
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let meta = match fs::symlink_metadata(&next) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if is_reparse(&next) {
            continue;
        }
        if meta.is_dir() {
            for entry in fs::read_dir(&next)? {
                stack.push(entry?.path());
            }
        } else {
            out.push(next);
        }
    }
    Ok(())
}

fn fnv1a(bytes: &[u8], mut hash: u64) -> u64 {
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub fn tree_hash(dir: &Path) -> io::Result<u64> {
    if is_reparse(dir) {
        return Err(io::Error::other(format!(
            "Refusing to hash a link as a directory: {}",
            dir.display()
        )));
    }
    let mut files = Vec::new();
    walk_files(dir, &mut files)?;
    let mut keyed: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|file| {
            let rel = file
                .strip_prefix(dir)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            (rel, file)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hash: u64 = 0xcbf29ce484222325;
    for (rel, file) in &keyed {
        hash = fnv1a(rel.as_bytes(), hash);
        hash = fnv1a(&[0], hash);
        hash = fnv1a(&fs::read(file)?, hash);
    }
    Ok(hash)
}

pub fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    if is_reparse(from) {
        return Err(io::Error::other(format!(
            "Refusing to copy a link as a directory: {}",
            from.display()
        )));
    }
    fs::create_dir_all(to)?;
    let mut files = Vec::new();
    walk_files(from, &mut files)?;
    for file in files {
        let rel = file.strip_prefix(from).unwrap_or(&file);
        let dest = to.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        copy_atomic(&file, &dest)?;
    }
    Ok(())
}

pub fn escaping_links(root: &Path, dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let base = fs::canonicalize(root)?;
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let meta = match fs::symlink_metadata(&next) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if is_reparse(&next) {
            match fs::canonicalize(&next) {
                Ok(real) if real.starts_with(&base) => {
                    if real.is_dir() {
                        stack.push(real);
                    }
                }
                _ => out.push(next),
            }
            continue;
        }
        if meta.is_dir() && seen.insert(fs::canonicalize(&next)?) {
            for entry in fs::read_dir(&next)? {
                let entry = entry?;
                if entry.file_name() != ".git" {
                    stack.push(entry.path());
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

fn context(action: &str, path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("Cannot {action} {}: {error}", path.display()),
    )
}

pub fn is_reparse(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
        || link_target(path).is_some()
}

#[cfg(windows)]
pub fn link_target(path: &Path) -> Option<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    let meta = fs::symlink_metadata(path).ok()?;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return None;
    }
    junction::get_target(path)
        .ok()
        .or_else(|| fs::read_link(path).ok())
        .map(|target| normalize(&target))
}

#[cfg(unix)]
pub fn link_target(path: &Path) -> Option<PathBuf> {
    fs::read_link(path).ok().map(|target| normalize(&target))
}

#[cfg(windows)]
fn create_dir_link(target: &Path, link: &Path) -> io::Result<()> {
    junction::create(target, link).map_err(|e| context("create the link", link, e))
}

#[cfg(unix)]
fn create_dir_link(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link).map_err(|e| context("create the link", link, e))
}

pub fn create_link(target: &Path, link: &Path) -> io::Result<()> {
    if !target.is_dir() {
        return Err(io::Error::other(format!(
            "Link target is not a directory: {}",
            target.display()
        )));
    }
    create_dir_link(target, link)
}

#[cfg(windows)]
fn remove_link_only(path: &Path) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    let meta = fs::symlink_metadata(path).map_err(|e| context("inspect the link", path, e))?;
    if meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
        fs::remove_dir(path).map_err(|e| context("delete the link", path, e))
    } else {
        fs::remove_file(path).map_err(|e| context("delete the link", path, e))
    }
}

#[cfg(unix)]
fn remove_link_only(path: &Path) -> io::Result<()> {
    fs::remove_file(path).map_err(|e| context("delete the link", path, e))
}

pub fn remove_tree(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    if is_reparse(path) {
        return remove_link_only(path);
    }
    if !path.is_dir() {
        return fs::remove_file(path).map_err(|e| context("remove the file", path, e));
    }
    for entry in fs::read_dir(path).map_err(|e| context("list the directory", path, e))? {
        let entry = entry.map_err(|e| context("read an entry of", path, e))?;
        let child = entry.path();
        if is_reparse(&child) {
            remove_link_only(&child)?;
        } else if entry.file_type()?.is_dir() {
            remove_tree(&child)?;
        } else {
            fs::remove_file(&child).map_err(|e| context("remove the file", &child, e))?;
        }
    }
    fs::remove_dir(path).map_err(|e| context("remove the directory", path, e))
}
