use std::io;
use std::path::Path;
use std::process::Command;

pub fn executable() -> &'static str {
    if cfg!(windows) {
        "git.exe"
    } else {
        "git"
    }
}

pub fn run(dir: &Path, args: &[&str]) -> io::Result<String> {
    let output = Command::new(executable())
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "Git {} failed in {}.",
            args.first().copied().unwrap_or(""),
            dir.display()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn try_run(dir: &Path, args: &[&str]) -> io::Result<Option<String>> {
    let output = Command::new(executable())
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()?;
    Ok(output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned()))
}

pub fn lines(dir: &Path, args: &[&str]) -> io::Result<Vec<String>> {
    Ok(split_lines(&run(dir, args)?))
}

pub fn split_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn show_many(dir: &Path, specs: &[String]) -> io::Result<Vec<Option<String>>> {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;
    let mut child = Command::new(executable())
        .arg("-C")
        .arg(dir)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let input: String = specs.iter().map(|s| format!("{s}\n")).collect();

    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let mut out = BufReader::new(child.stdout.take().expect("piped stdout"));
    let mut bodies = Vec::with_capacity(specs.len());
    for _ in specs {
        let mut header = String::new();
        out.read_line(&mut header)?;
        let size = match header.trim_end().rsplit_once(' ') {
            Some((_, n)) if !header.trim_end().ends_with("missing") => n.parse::<usize>().ok(),
            _ => None,
        };
        bodies.push(match size {
            Some(n) => {
                let mut buf = vec![0u8; n + 1];
                out.read_exact(&mut buf)?;
                buf.pop();
                Some(String::from_utf8_lossy(&buf).into_owned())
            }
            None => None,
        });
    }
    writer.join().expect("writer thread")?;
    child.wait()?;
    Ok(bodies)
}

pub fn check_url(url: &str) -> io::Result<()> {
    let helper = url
        .split_once("::")
        .is_some_and(|(scheme, _)| !scheme.contains(['/', ':']));
    if url.starts_with('-') || helper || url.trim().is_empty() {
        return Err(io::Error::other(format!("Refusing remote url: {url}")));
    }
    Ok(())
}

pub fn ls_tree(dir: &Path, rev: &str) -> io::Result<Vec<String>> {
    let output = Command::new(executable())
        .arg("-C")
        .arg(dir)
        .args(["ls-tree", "-r", "-z", "--name-only", "--", rev])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git ls-tree failed for {rev} in {}: {}",
            dir.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect())
}

pub fn ls_tree_gitlinks(dir: &Path, rev: &str) -> io::Result<Vec<String>> {
    let output = Command::new(executable())
        .arg("-C")
        .arg(dir)
        .args(["ls-tree", "-r", "-z", "--", rev])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git ls-tree failed for {rev} in {}: {}",
            dir.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            meta.starts_with("160000").then(|| path.to_owned())
        })
        .collect())
}
