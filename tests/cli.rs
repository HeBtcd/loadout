use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_loadout");

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn loadout(repo: &Path, args: &[&str]) -> Out {
    loadout_stdin(repo, args, None)
}

fn home_for(repo: &Path) -> PathBuf {
    repo.parent()
        .map(|root| root.join("home"))
        .filter(|home| home.is_dir())
        .unwrap_or_else(|| std::env::temp_dir().join("loadout-test-no-home"))
}

fn loadout_stdin(repo: &Path, args: &[&str], stdin: Option<&str>) -> Out {
    let mut cmd = Command::new(BIN);
    let no_home = home_for(repo);
    if let Some(bin) = repo
        .parent()
        .map(|root| root.join("bin"))
        .filter(|bin| bin.is_dir())
    {
        let mut path = std::ffi::OsString::from(&bin);
        if let Some(existing) = std::env::var_os("PATH") {
            path.push(if cfg!(windows) { ";" } else { ":" });
            path.push(existing);
        }
        cmd.env("PATH", path);
    }
    cmd.arg("--repo")
        .arg(repo)
        .args(args)
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("HOME", &no_home)
        .env("USERPROFILE", &no_home)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().expect("spawn loadout");
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(text.as_bytes())
            .expect("write stdin");
    }
    let out = child.wait_with_output().expect("wait for loadout");
    Out {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn doc(out: &Out) -> Value {
    serde_json::from_str(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout is not JSON ({e}): {:?} (exit={}, stderr={:?})",
            out.stdout, out.code, out.stderr
        )
    })
}

fn applied(out: &Out) -> Value {
    let j = doc(out);
    assert_eq!(out.code, 0, "expected exit 0: {}", out.stderr);
    assert_eq!(j["outcome"], "applied", "{j}");
    j
}

fn refused(out: &Out) -> Value {
    let j = doc(out);
    assert_eq!(out.code, 1, "expected exit 1: {}", out.stderr);
    assert_eq!(j["outcome"], "refused", "{j}");
    j
}

fn msgs(j: &Value) -> Vec<String> {
    j["diagnostics"]
        .as_array()
        .map(|ds| {
            ds.iter()
                .map(|d| d["msg"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("loadout-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("home")).expect("create fixture home");
        Fixture { root }
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
    fn repo(&self) -> PathBuf {
        self.path("repo")
    }
    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdirs");
        fs::write(&path, text).expect("write fixture file");
        path
    }
    fn harnesses(&self) {
        self.write(
            "repo/harnesses.json",
            include_str!("fixtures/harnesses.json"),
        );
    }
    fn setup(&self, decl: Value) {
        self.write("repo/setup.json", &decl.to_string());
        self.harnesses();
    }
    fn gone(&self, rel: &str) -> bool {
        fs::symlink_metadata(self.path(rel)).is_err()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn source_tree(fix: &Fixture) {
    fix.write(
        "repo/vendor/skills/alpha/SKILL.md",
        "---\nname: alpha\n---\nalpha\n",
    );
    fix.write(
        "repo/vendor/skills/beta/SKILL.md",
        "---\nname: beta\n---\nbeta\n",
    );
    fix.write("repo/vendor/commands/review.md", "review things\n");
}

fn copy_channel_tree(fix: &Fixture) {
    source_tree(fix);
    fix.write("repo/vendor/rules/foo.md", "rule bytes\n");
    fix.write("repo/vendor/instructions/AGENTS.md", "agent instructions\n");
}

fn agents_tree(fix: &Fixture) {
    fs::create_dir_all(fix.path("repo/vendor/agents")).unwrap();
    fs::write(
        fix.path("repo/vendor/agents/reviewer.md"),
        "agent bytes
",
    )
    .unwrap();
}

#[cfg(windows)]
fn is_link(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    fs::symlink_metadata(path)
        .map(|m| m.file_attributes() & 0x400 != 0)
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_ALLOW_PROTOCOL", "file")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn listing(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            out.push(
                path.strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
            if path.is_dir() && !is_link(&path) {
                stack.push(path);
            }
        }
    }
    out.sort();
    out
}

fn plan_doc(fix: &Fixture) -> Value {
    let out = loadout(&fix.repo(), &["plan"]);
    assert_eq!(out.code, 0, "plan failed: {}", out.stderr);
    doc(&out)
}

fn apply_rejection(fix: &Fixture, doc: &Value, needle: &str) {
    let file = fix.write("forged.json", &doc.to_string());
    let out = loadout(&fix.repo(), &["apply-plan", file.to_str().unwrap()]);
    assert_eq!(out.code, 1, "{needle}: {}", out.stdout);
    assert!(
        out.stderr.contains(needle),
        "stderr {:?} lacks {:?}",
        out.stderr,
        needle
    );
}

fn decl_error(fix: &Fixture, decl: Value, needle: &str) {
    fix.setup(decl);
    let out = loadout(&fix.repo(), &["apply"]);
    assert_eq!(out.code, 1, "{needle}: {}", out.stdout);
    assert!(
        out.stderr.contains(needle),
        "stderr {:?} lacks {:?}",
        out.stderr,
        needle
    );
}

#[test]
fn version_flag_prints_the_version() {
    let out = Command::new(BIN)
        .arg("-V")
        .env("HOME", std::env::temp_dir().join("loadout-test-no-home"))
        .env(
            "USERPROFILE",
            std::env::temp_dir().join("loadout-test-no-home"),
        )
        .output()
        .expect("run -V");
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("loadout "));
}

#[test]
fn unknown_or_incomplete_arguments_exit_two() {
    let fix = Fixture::new("arg-errors");
    fs::create_dir_all(fix.repo()).unwrap();
    let bare = Command::new(BIN)
        .env("HOME", std::env::temp_dir().join("loadout-test-no-home"))
        .env(
            "USERPROFILE",
            std::env::temp_dir().join("loadout-test-no-home"),
        )
        .output()
        .expect("run bare");
    assert_eq!(bare.status.code(), Some(2));
    for args in [
        &[][..],
        &["--bogus"][..],
        &["bogus"][..],
        &["--plan"][..],
        &["--dry-run"][..],
        &["apply-plan"][..],
        &["apply", "--decl"][..],
        &["apply", "--home"][..],
        &["apply", "--harnesses"][..],
        &["-V", "--home", "custom-home"][..],
        &["-V", "--harnesses", "harnesses.json"][..],
    ] {
        let out = loadout(&fix.repo(), args);
        assert_eq!(out.code, 2, "args {args:?} -> {}", out.stdout);
    }
}

#[test]
fn subcommands_reject_invalid_flag_and_verb_combinations() {
    let fix = Fixture::new("combine-errors");
    fs::create_dir_all(fix.repo()).unwrap();
    for args in [
        &["plan", "catalog"][..],
        &["observe", "--dry-run"][..],
        &["plan", "--dry-run"][..],
        &["catalog", "--dry-run"][..],
        &["fetch", "--dry-run"][..],
        &["--dry-run", "apply"][..],
        &["apply", "extra"][..],
        &["apply-plan", "a.json", "b.json"][..],
        &["apply-plan", "-", "--decl", "-"][..],
        &["--decl", "-", "apply-plan", "-"][..],
    ] {
        let out = loadout(&fix.repo(), args);
        assert_eq!(out.code, 2, "args {args:?} -> {}", out.stdout);
    }
}

#[test]
fn a_repo_without_a_declaration_is_fatal() {
    let fix = Fixture::new("no-decl");
    fs::create_dir_all(fix.repo()).unwrap();
    let out = loadout(&fix.repo(), &["apply"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("No setup.json"));
}

#[test]
fn declarations_that_are_not_objects_are_rejected() {
    let fix = Fixture::new("non-object-decl");
    fs::create_dir_all(fix.repo()).unwrap();
    fix.write("repo/setup.json", "not json");
    let out = loadout(&fix.repo(), &["apply"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("not valid JSON"));
    fix.write("repo/setup.json", "[1, 2]");
    let out = loadout(&fix.repo(), &["apply"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("must hold a JSON object"));
}

#[test]
fn source_specs_are_validated() {
    let fix = Fixture::new("source-validation");
    fs::create_dir_all(fix.repo()).unwrap();
    decl_error(&fix, json!({"sources": []}), "sources must be an object");
    decl_error(
        &fix,
        json!({"sources": {"s": {"url": "file:///a/b", "path": "p"}}}),
        "exactly one of url or path",
    );
    decl_error(
        &fix,
        json!({"sources": {"s": {}}}),
        "exactly one of url or path",
    );
    decl_error(
        &fix,
        json!({"sources": {"s": {"url": "file:///a/b", "revision": "deadbeef"}}}),
        "full 40 character commit id",
    );
    decl_error(
        &fix,
        json!({"sources": {"s": {"url": "file:///a/b", "track": false}}}),
        "full 40 character commit id",
    );
    for bad in [
        json!(null),
        json!(true),
        json!(""),
        json!("a..b"),
        json!("main:other"),
        json!("*"),
    ] {
        decl_error(
            &fix,
            json!({"sources":{"s":{"url":"file:///a/b","track":bad}}}),
            "track",
        );
    }
    decl_error(
        &fix,
        json!({"sources":{"s":{"path":"vendor","track":"main"}}}),
        "track",
    );
    decl_error(
        &fix,
        json!({"sources": {"s": {"path": "vendor", "select": ["*", "skills"]}}}),
        "either all owned Skills or explicit paths",
    );
}

#[test]
fn fanout_entries_are_validated() {
    let fix = Fixture::new("fanout-validation");
    fs::create_dir_all(fix.repo()).unwrap();
    decl_error(
        &fix,
        json!({"fanout": 7}),
        "fanout must be a path or a list",
    );
    decl_error(
        &fix,
        json!({"fanout": [7]}),
        "a fanout entry must be a path or an object",
    );
    decl_error(
        &fix,
        json!({"fanout": [{"path": "w", "target": "claude"}]}),
        "a path or a target, not both",
    );
    decl_error(
        &fix,
        json!({"fanout": [{"commands": false}]}),
        "needs a path or a target",
    );
    fix.setup(json!({"fanout": [{"target": "emacs"}]}));
    let out = loadout(&fix.repo(), &["apply"]);
    let j = refused(&out);
    assert!(msgs(&j).iter().any(|m| m.contains("Unknown target")));
    decl_error(
        &fix,
        json!({"fanout": [{"path": "w", "commands": 3}]}),
        "must be a name or false",
    );
    decl_error(
        &fix,
        json!({"fanout": [{"path": "w", "copies": "yes"}]}),
        "must be a boolean",
    );
}

#[test]
fn managed_or_doubled_windows_are_refused() {
    let fix = Fixture::new("refused-windows");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [".sources/inner"]
    }));
    let j = refused(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j).iter().any(|m| m.contains("managed area")));
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "agents"}, {"target": "codex"}]
    }));
    let j = refused(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j)
        .iter()
        .any(|m| m.contains("Two declarations target the same directory")));
}

#[test]
fn harness_targets_resolve_against_the_home_directory() {
    let fix = Fixture::new("target-home-base");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(
        is_link(&fix.path("home/.claude/skills/alpha")),
        "target window must land under HOME, not the repo"
    );
    assert!(fix.path("home/.claude/commands/review.md").is_file());
    assert!(fix.gone("repo/.claude"));
}

#[test]
fn installing_links_skills_and_copies_commands() {
    let fix = Fixture::new("install-happy");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}, {"target": "devin"}]
    }));
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(j["installed"], 5);

    let alpha = fix.path("home/.claude/skills/alpha");
    assert!(is_link(&alpha), ".claude/skills/alpha should be a link");
    assert_eq!(
        fs::canonicalize(&alpha).unwrap(),
        fs::canonicalize(fix.path("repo/vendor/skills/alpha")).unwrap()
    );
    assert!(is_link(&fix.path("home/.claude/skills/beta")));
    assert!(is_link(&fix.path("home/.devin/skills/alpha")));

    let review = fix.path("home/.claude/commands/review.md");
    assert!(review.is_file() && !is_link(&review));
    assert_eq!(fs::read_to_string(&review).unwrap(), "review things\n");
    let ledger: Value = serde_json::from_str(
        &fs::read_to_string(fix.path("home/.claude/commands/.agents-managed.json")).unwrap(),
    )
    .unwrap();
    assert!(ledger["review.md"].is_string());

    assert!(!fix.path("home/.devin/commands").exists());
    assert!(msgs(&j).iter().any(|m| m.contains("no commands directory")));
    assert!(fix.path("repo/.agents-state.json").is_file());
}

#[test]
fn empty_fanout_writes_nothing_and_retires_prior_windows() {
    let fix = Fixture::new("empty-fanout");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));

    fix.setup(json!({"sources": {"v": {"path": "vendor", "select": ["*"]}}}));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("repo/.agents/skills/alpha"));
    assert!(fix.gone("repo/.agents/commands/review.md"));
    assert!(fix.gone("home/.claude/skills/alpha"));
}

#[test]
fn a_second_apply_is_idempotent() {
    let fix = Fixture::new("idempotent");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(j["changes"], json!([]));
    assert_eq!(j["installed"], 0);
}

#[test]
fn a_dry_run_writes_nothing() {
    let fix = Fixture::new("dry-run");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    let out = loadout(&fix.repo(), &["apply", "--dry-run"]);
    let j = doc(&out);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(j["outcome"], "planned");
    assert!(fix.gone("home/.claude"));
    assert!(fix.gone("repo/.agents-state.json"));
}

#[test]
fn observe_writes_nothing() {
    let fix = Fixture::new("observe");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    let before = listing(&fix.repo());
    let out = loadout(&fix.repo(), &["observe"]);
    let j = doc(&out);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(j["version"], 1);
    assert!(j["windows"].as_array().is_some_and(|w| !w.is_empty()));
    assert_eq!(before, listing(&fix.repo()));
    assert!(fix.gone("repo/.agents-state.json"));
}

#[test]
fn select_names_a_scope() {
    let fix = Fixture::new("select-scope");
    fix.write(
        "repo/vendor/skills/alpha/SKILL.md",
        "---\nname: alpha\n---\n",
    );
    fix.write(
        "repo/vendor/vendor/skills/beta/SKILL.md",
        "---\nname: beta\n---\n",
    );
    fix.write("repo/vendor/vendor/commands/vcmd.md", "v\n");
    fix.write("repo/vendor/commands/root.md", "r\n");
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["vendor"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.claude/skills/beta")));
    assert!(fix.path("home/.claude/commands/vcmd.md").is_file());
    assert!(fix.gone("home/.claude/skills/alpha"));
    assert!(fix.gone("home/.claude/commands/root.md"));

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["commands"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.path("home/.claude/commands/root.md").is_file());
    assert!(fix.gone("home/.claude/commands/vcmd.md"));
    assert!(fix.gone("home/.claude/skills/beta"));
}

#[test]
fn an_unmatched_select_is_a_fatal_refusal() {
    let fix = Fixture::new("unmatched-select");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["ghost"]}},
        "fanout": [{"target": "claude"}]
    }));
    let plan = loadout(&fix.repo(), &["plan"]);
    assert_eq!(plan.code, 1);
    assert!(msgs(&doc(&plan)["plan"])
        .iter()
        .any(|m| m.contains("Select resolves to no entries")));
    let j = refused(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j)
        .iter()
        .any(|m| m.contains("Select resolves to no entries")));
    assert!(fix.gone("home/.claude"));
}

#[test]
fn disabled_names_are_not_installed() {
    let fix = Fixture::new("disabled");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}],
        "disabled": ["alpha", "review"]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("home/.claude/skills/alpha"));
    assert!(is_link(&fix.path("home/.claude/skills/beta")));
    assert!(fix.gone("home/.claude/commands/review.md"));
}

#[test]
fn only_filters_a_window() {
    let fix = Fixture::new("only-filter");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "only": ["alpha", "review"]}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));
    assert!(fix.path("home/.claude/commands/review.md").is_file());
    assert!(fix.gone("home/.claude/skills/beta"));

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "only": ["alpha", "ghost"]}]
    }));
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j)
        .iter()
        .any(|m| m.contains("Filter names no installed") && m.contains("ghost")));
    assert!(fix.gone("home/.claude/commands/review.md"));
}

#[test]
fn duplicate_skill_names_are_fatal() {
    let fix = Fixture::new("dup-skills");
    fix.write("repo/one/skills/alpha/SKILL.md", "---\nname: alpha\n---\n");
    fix.write("repo/two/skills/alpha/SKILL.md", "---\nname: alpha\n---\n");
    fix.setup(json!({
        "sources": {
            "a": {"path": "one", "select": ["*"]},
            "b": {"path": "two", "select": ["*"]}
        },
        "fanout": [{"target": "claude"}]
    }));
    let j = refused(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j)
        .iter()
        .any(|m| m.contains("Selected Skills have the same entry name: alpha")));
}

#[test]
fn a_foreign_dir_shadowing_a_skill_is_a_refusal() {
    let fix = Fixture::new("foreign-shadow");
    source_tree(&fix);
    fix.write("home/.claude/skills/alpha/SKILL.md", "mine\n");
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    let j = refused(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j)
        .iter()
        .any(|m| m.contains("Foreign entry blocks a declared Skill")));
    assert_eq!(
        fs::read_to_string(fix.path("home/.claude/skills/alpha/SKILL.md")).unwrap(),
        "mine\n"
    );
    assert!(fix.gone("home/.claude/skills/beta"));
    assert!(fix.gone("home/.claude/commands/review.md"));
}

#[test]
fn retiring_a_window_removes_owned_entries_and_keeps_foreign() {
    let fix = Fixture::new("retire-window");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    fix.write("home/.claude/skills/mine/SKILL.md", "keep\n");
    fix.write("home/.claude/commands/mine.md", "keep\n");

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "devin"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));

    assert!(fix.gone("home/.claude/skills/alpha"));
    assert!(fix.gone("home/.claude/skills/beta"));
    assert!(fix.gone("home/.claude/commands/review.md"));
    assert!(fix.gone("home/.claude/commands/.agents-managed.json"));
    assert_eq!(
        fs::read_to_string(fix.path("home/.claude/skills/mine/SKILL.md")).unwrap(),
        "keep\n"
    );
    assert_eq!(
        fs::read_to_string(fix.path("home/.claude/commands/mine.md")).unwrap(),
        "keep\n"
    );
    assert!(is_link(&fix.path("home/.devin/skills/alpha")));
    assert!(fix.path("repo/vendor/skills/alpha/SKILL.md").is_file());
}

#[test]
fn removing_a_source_removes_its_managed_entries() {
    let fix = Fixture::new("drop-source");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));

    fix.setup(json!({"fanout": [{"target": "claude"}]}));
    applied(&loadout(&fix.repo(), &["apply"]));

    assert!(fix.gone("home/.claude/skills/alpha"));
    assert!(fix.gone("home/.claude/skills/beta"));
    assert!(fix.gone("home/.claude/commands/review.md"));
    assert!(fix.path("repo/vendor/skills/alpha/SKILL.md").is_file());
}

#[test]
fn copies_materialize_directories_and_overwrite_drift() {
    let fix = Fixture::new("copies-drift");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"path": "flat", "copies": true, "commands": false}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));

    let copy = fix.path("repo/flat/alpha");
    assert!(copy.is_dir() && !is_link(&copy));
    assert_eq!(
        fs::read_to_string(copy.join("SKILL.md")).unwrap(),
        "---\nname: alpha\n---\nalpha\n"
    );
    let ledger: Value = serde_json::from_str(
        &fs::read_to_string(fix.path("repo/flat/.agents-managed.json")).unwrap(),
    )
    .unwrap();
    assert!(ledger["alpha"].is_string() && ledger["beta"].is_string());

    fs::write(
        fix.path("repo/flat/alpha/SKILL.md"),
        "---\nname: alpha\n---\nedited\n",
    )
    .unwrap();
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(j["installed"], 1);
    assert_eq!(
        fs::read_to_string(fix.path("repo/flat/alpha/SKILL.md")).unwrap(),
        "---\nname: alpha\n---\nalpha\n"
    );
}

#[test]
fn command_drift_is_overwritten_on_the_next_apply() {
    let fix = Fixture::new("commands-drift");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    fs::write(fix.path("home/.claude/commands/review.md"), "user edit\n").unwrap();
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(j["installed"], 1);
    assert_eq!(
        fs::read_to_string(fix.path("home/.claude/commands/review.md")).unwrap(),
        "review things\n"
    );
}

#[test]
fn switching_between_links_and_copies_is_symmetric() {
    let fix = Fixture::new("links-copies-roundtrip");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "copies": true}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.path("home/.claude/skills/alpha").is_dir());
    assert!(!is_link(&fix.path("home/.claude/skills/alpha")));
    assert!(fix
        .path("home/.claude/skills/.agents-managed.json")
        .is_file());

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "copies": false}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));
    assert!(fix.gone("home/.claude/skills/.agents-managed.json"));

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "copies": true}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    fs::write(
        fix.path("home/.claude/skills/alpha/SKILL.md"),
        "---\nname: alpha\n---\nedited\n",
    )
    .unwrap();
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "copies": false}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));
    assert!(fix.gone("home/.claude/skills/.agents-managed.json"));
}

#[test]
fn a_plan_round_trips_into_apply_plan() {
    let fix = Fixture::new("plan-roundtrip");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    let d = plan_doc(&fix);
    assert_eq!(d["version"], 1);
    assert_eq!(Path::new(d["repo"].as_str().unwrap()), fix.repo());
    assert!(d["windows"].as_array().is_some_and(|w| !w.is_empty()));

    let file = fix.write("plan.json", &d.to_string());
    let dry = loadout(
        &fix.repo(),
        &["apply-plan", file.to_str().unwrap(), "--dry-run"],
    );
    let j = doc(&dry);
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    assert_eq!(j["outcome"], "planned");
    assert!(fix.gone("home/.claude"));

    let out = loadout_stdin(&fix.repo(), &["apply-plan", "-"], Some(&d.to_string()));
    applied(&out);
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));
    assert!(fix.path("home/.claude/commands/review.md").is_file());
}

#[test]
fn forged_plan_documents_are_rejected() {
    let fix = Fixture::new("forged-plan");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    let base = plan_doc(&fix);

    let mut d = base.clone();
    d["version"] = json!(2);
    apply_rejection(&fix, &d, "version is not supported");

    let mut d = base.clone();
    d["repo"] = json!(fix.path("elsewhere").to_string_lossy());
    apply_rejection(&fix, &d, "was generated for");

    let mut d = base.clone();
    d["windows"] = json!([]);
    apply_rejection(&fix, &d, "do not match the declaration");

    let mut d = base.clone();
    d["windows"] = json!([{
        "dir": fix.path("repo/w").to_string_lossy(),
        "kind": "retired"
    }]);
    apply_rejection(&fix, &d, "non-declared window");

    let mut d = base.clone();
    d["plan"]["reconciles"]
        .as_array_mut()
        .unwrap()
        .push(json!({"dir": fix.path("repo/rogue").to_string_lossy(), "kind": "links"}));
    apply_rejection(&fix, &d, "does not declare");

    fix.write("home/.claude/commands/foreign.md", "mine\n");
    let mut d = plan_doc(&fix);
    let reconcile = d["plan"]["reconciles"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| {
            r["dir"]
                .as_str()
                .map(|s| s.replace('\\', "/").ends_with(".claude/commands"))
                .unwrap_or(false)
        })
        .expect("commands reconcile");
    reconcile["changes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"remove": {"name": "foreign.md"}}));
    apply_rejection(&fix, &d, "foreign");

    let mut d = base.clone();
    d["plan"]["diagnostics"]
        .as_array_mut()
        .unwrap()
        .push(json!({"level": "fatal", "msg": "forged"}));
    let file = fix.write("forged.json", &d.to_string());
    let out = loadout(&fix.repo(), &["apply-plan", file.to_str().unwrap()]);
    refused(&out);
    assert!(fix.gone("home/.claude/skills/alpha"));

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "devin"}]
    }));
    apply_rejection(&fix, &base, "do not match the declaration");
}

#[test]
fn installs_into_a_retired_window_are_rejected() {
    let fix = Fixture::new("retired-install");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "devin"}]
    }));
    let mut d = plan_doc(&fix);
    let reconcile = d["plan"]["reconciles"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| {
            r["dir"]
                .as_str()
                .map(|s| s.replace('\\', "/").ends_with(".claude/skills"))
                .unwrap_or(false)
        })
        .expect("retired .claude/skills reconcile");
    reconcile["changes"].as_array_mut().unwrap().push(json!({
        "install": {
            "name": "evil",
            "to": fix.path("repo/vendor/skills/alpha").to_string_lossy()
        }
    }));
    apply_rejection(&fix, &d, "retired window");
}

#[test]
fn warnings_do_not_block_an_apply() {
    let fix = Fixture::new("warn-only");
    fix.setup(json!({
        "sources": {"v": {"path": "missing", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j)
        .iter()
        .any(|m| m.contains("Source path does not exist")));

    fix.write("repo/vendor/skills/noname/SKILL.md", "no name here\n");
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j).iter().any(|m| m.contains("no valid name")));
    assert!(fix.gone("home/.claude/skills/noname"));
}

#[test]
fn the_decl_flag_selects_a_declaration() {
    let fix = Fixture::new("decl-flag");
    source_tree(&fix);
    fs::create_dir_all(fix.repo()).unwrap();
    let decl = json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    });
    let file = fix.write("alt.json", &decl.to_string());
    fix.harnesses();
    applied(&loadout(
        &fix.repo(),
        &["apply", "--decl", file.to_str().unwrap()],
    ));
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));

    let home = home_for(&fix.repo());
    let out = Command::new(BIN)
        .args([
            "apply",
            "--repo",
            fix.repo().to_str().unwrap(),
            "--decl",
            file.to_str().unwrap(),
        ])
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .output()
        .expect("run post-verb flags");
    applied(&Out {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    });

    let fix = Fixture::new("decl-stdin");
    source_tree(&fix);
    fs::create_dir_all(fix.repo()).unwrap();
    fix.harnesses();
    applied(&loadout_stdin(
        &fix.repo(),
        &["apply", "--decl", "-"],
        Some(&decl.to_string()),
    ));
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));
}

#[test]
fn catalog_lists_what_a_source_offers() {
    let fix = Fixture::new("catalog");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["skills"]}},
        "fanout": [{"target": "claude"}]
    }));
    let out = loadout(&fix.repo(), &["catalog"]);
    let j = doc(&out);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(j["version"], 1);
    let src = &j["sources"][0];
    assert_eq!(src["name"], "v");
    assert_eq!(src["kind"], "local");
    assert_eq!(src["url"], Value::Null);
    let names: Vec<&str> = src["skills"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["name"].as_str())
        .collect();
    assert!(names.contains(&"alpha") && names.contains(&"beta"));
    assert!(src["commands"]
        .as_array()
        .unwrap()
        .contains(&json!("commands/review.md")));
}

#[test]
fn fetch_on_local_sources_is_a_noop() {
    let fix = Fixture::new("fetch-local");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    let out = loadout(&fix.repo(), &["fetch"]);
    let j = doc(&out);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(j["diagnostics"], json!([]));
    assert!(fix.gone("home/.claude"));
}

#[test]
fn git_sources_are_materialized_and_installed() {
    let fix = Fixture::new("git-source");
    let up = fix.path("upstream/repo");
    fs::create_dir_all(&up).unwrap();
    git(&up, &["init", "--quiet"]);
    fix.write(
        "upstream/repo/skills/gamma/SKILL.md",
        "---\nname: gamma\n---\n",
    );
    fix.write("upstream/repo/commands/g.md", "g\n");
    git(&up, &["add", "-A"]);
    git(
        &up,
        &[
            "-c",
            "user.email=t@t",
            "-c",
            "user.name=t",
            "commit",
            "-qm",
            "init",
        ],
    );
    git(&up, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    git(&up, &["config", "uploadpack.allowFilter", "true"]);
    let sha = git(&up, &["rev-parse", "HEAD"]);
    assert_eq!(sha.len(), 40);

    let url = format!("file:///{}", up.to_string_lossy().replace('\\', "/"));
    fix.setup(json!({
        "sources": {"g": {"url": url, "track": false, "revision": sha, "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(j["installed"], 2);
    assert!(fix.path("repo/.sources/upstream/repo/.git").exists());
    assert!(is_link(&fix.path("home/.claude/skills/gamma")));
    assert_eq!(
        fs::read(fix.path("home/.claude/commands/g.md")).unwrap(),
        fs::read(fix.path("repo/.sources/upstream/repo/commands/g.md")).unwrap()
    );
}

fn advance(fix: &Fixture, value: &str) -> String {
    let up = fix.path("upstream/repo");
    fix.write(
        "upstream/repo/skills/gamma/SKILL.md",
        &format!("---\nname: gamma\n---\n{value}\n"),
    );
    git(&up, &["add", "-A"]);
    git(
        &up,
        &[
            "-c",
            "user.email=t@t",
            "-c",
            "user.name=t",
            "commit",
            "-qm",
            value,
        ],
    );
    git(&up, &["rev-parse", "HEAD"])
}

fn tracked_fixture(name: &str) -> (Fixture, Value, String) {
    let fix = Fixture::new(name);
    let up = fix.path("upstream/repo");
    fs::create_dir_all(&up).unwrap();
    git(&up, &["init", "-q", "-b", "main"]);
    git(&up, &["config", "uploadpack.allowFilter", "true"]);
    git(&up, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let sha = advance(&fix, "first");
    let url = format!("file:///{}", up.to_string_lossy().replace('\\', "/"));
    let setup = json!({
        "sources":{"g":{"url":url,"select":["skills"]}},
        "fanout":[{"target":"claude"}]
    });
    fix.setup(setup.clone());
    (fix, setup, sha)
}

fn installed(fix: &Fixture) -> String {
    fs::read_to_string(fix.path("home/.claude/skills/gamma/SKILL.md")).unwrap()
}

fn declaration(fix: &Fixture) -> Value {
    serde_json::from_str(&fs::read_to_string(fix.path("repo/setup.json")).unwrap()).unwrap()
}

#[test]
fn tracking_main_updates_only_after_successful_install() {
    let (fix, mut setup, first) = tracked_fixture("track-main");
    let report = applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(report["tracked"]["g"]["revision"], first);
    setup["sources"]["g"]["revision"] = json!(first);
    assert_eq!(declaration(&fix), setup);
    let second = advance(&fix, "second");
    let catalog = doc(&loadout(&fix.repo(), &["catalog"]));
    assert_eq!(catalog["sources"][0]["track"], "main");
    assert_eq!(catalog["sources"][0]["revision"], second);
    for args in [
        &["fetch"][..],
        &["apply", "--dry-run"],
        &["plan"],
        &["observe"],
    ] {
        let out = loadout(&fix.repo(), args);
        assert_eq!(out.code, 0, "{args:?} {}", out.stderr);
        assert_eq!(declaration(&fix), setup);
        assert!(installed(&fix).contains("first"));
    }
    setup["sources"]["g"]["select"] = json!(["missing"]);
    fix.setup(setup.clone());
    refused(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(declaration(&fix), setup);
    assert!(installed(&fix).contains("first"));
    setup["sources"]["g"]["select"] = json!(["skills"]);
    fix.setup(setup.clone());
    applied(&loadout(&fix.repo(), &["apply"]));
    setup["sources"]["g"]["revision"] = json!(second);
    assert_eq!(declaration(&fix), setup);
    assert!(installed(&fix).contains("second"));
    assert_eq!(applied(&loadout(&fix.repo(), &["apply"]))["installed"], 0);
}

#[test]
fn tracking_uses_the_requested_branch_and_never_falls_back() {
    let (fix, mut setup, first) = tracked_fixture("track-other");
    git(&fix.path("upstream/repo"), &["branch", "releases/stable"]);
    let second = advance(&fix, "second");
    setup["sources"]["g"]["track"] = json!("releases/stable");
    setup["sources"]["g"]["revision"] = json!(second);
    fix.setup(setup.clone());
    applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(declaration(&fix)["sources"]["g"]["revision"], first);
    assert!(installed(&fix).contains("first"));
    setup["sources"]["g"]["track"] = json!("missing");
    fix.setup(setup.clone());
    let out = loadout(&fix.repo(), &["apply"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("missing"));
    assert_eq!(declaration(&fix), setup);
    setup["sources"]["g"]["track"] = json!(false);
    setup["sources"]["g"]["revision"] = json!(first);
    fix.setup(setup.clone());
    applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(declaration(&fix), setup);
    assert!(installed(&fix).contains("first"));
}

#[test]
fn tracked_plans_install_reviewed_commit_offline_and_reject_stale_pins() {
    let (fix, setup, first) = tracked_fixture("track-planned");
    let plan = plan_doc(&fix);
    assert_eq!(plan["tracked"]["g"]["revision"], first);
    advance(&fix, "second");
    let newer = plan_doc(&fix);
    let mut forged = plan.clone();
    forged["tracked"] = newer["tracked"].clone();
    apply_rejection(&fix, &forged, "changed since planning");
    fs::rename(fix.path("upstream"), fix.path("offline")).unwrap();
    let out = loadout_stdin(
        &fix.repo(),
        &["apply-plan", "-", "--dry-run"],
        Some(&plan.to_string()),
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(declaration(&fix), setup);
    applied(&loadout_stdin(
        &fix.repo(),
        &["apply-plan", "-"],
        Some(&plan.to_string()),
    ));
    assert_eq!(declaration(&fix)["sources"]["g"]["revision"], first);
    assert!(installed(&fix).contains("first"));
    apply_rejection(&fix, &newer, "stale plan pin");
}

#[test]
fn tracking_updates_only_the_supplied_file_and_preserves_formatting() {
    let (fix, setup, first) = tracked_fixture("track-decl");
    let text = format!(
        "\u{feff}{}\r\n",
        serde_json::to_string_pretty(&setup)
            .unwrap()
            .replace('\n', "\r\n")
    );
    let path = fix.write("custom.json", &text);
    applied(&loadout_stdin(
        &fix.repo(),
        &["apply", "--decl", "-"],
        Some(&setup.to_string()),
    ));
    assert_eq!(declaration(&fix), setup);
    applied(&loadout(
        &fix.repo(),
        &["apply", "--decl", path.to_str().unwrap()],
    ));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        text.replace(
            "\"select\"",
            &format!("\"revision\": \"{first}\",\r\n      \"select\"")
        )
    );
    assert_eq!(declaration(&fix), setup);
    let second = advance(&fix, "second");
    let before = fs::read_to_string(&path).unwrap();
    applied(&loadout(
        &fix.repo(),
        &["apply", "--decl", path.to_str().unwrap()],
    ));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        before.replace(&first, &second)
    );
}

#[test]
fn state_write_failure_does_not_publish_staged_pins() {
    let (fix, mut setup, _) = tracked_fixture("track-state-failure");
    setup["fanout"] = json!(["{repo}/.agents-state.json/skills"]);
    fix.setup(setup.clone());
    let out = loadout(&fix.repo(), &["apply"]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(
        out.stderr.contains(".agents-state.json"),
        "{} {}",
        out.stdout,
        out.stderr
    );
    assert!(fix
        .path("repo/.agents-state.json/skills/gamma/SKILL.md")
        .exists());
    assert_eq!(declaration(&fix), setup);
    assert!(fix.gone("repo/setup.json.lock"));
}

#[test]
fn tracking_respects_a_concurrent_writer() {
    let (fix, setup, _) = tracked_fixture("track-failure");
    fix.write("repo/setup.json.lock", "busy");
    let out = loadout(&fix.repo(), &["apply"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("Cannot lock"));
    assert_eq!(declaration(&fix), setup);
    assert!(fix.gone("home/.claude/skills/gamma"));
    assert_eq!(
        fs::read_to_string(fix.path("repo/setup.json.lock")).unwrap(),
        "busy"
    );
}

#[test]
fn rules_fanout_lands_copies_in_the_rules_directory() {
    let fix = Fixture::new("rules-fanout");
    copy_channel_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["rules"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let copied = fix.path("home/.claude/rules/foo.md");
    assert!(copied.is_file() && !is_link(&copied));
    assert_eq!(fs::read_to_string(copied).unwrap(), "rule bytes\n");
    let ledger: Value = serde_json::from_str(
        &fs::read_to_string(fix.path("home/.claude/rules/.agents-managed.json")).unwrap(),
    )
    .unwrap();
    assert!(ledger["foo.md"].is_string());
}

#[test]
fn cursor_rules_rename_markdown_to_mdc_without_changing_bytes() {
    let fix = Fixture::new("rules-rename");
    copy_channel_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["rules"]}},
        "fanout": [{"target": "cursor"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let copied = fix.path("home/.cursor/rules/foo.mdc");
    assert!(copied.is_file());
    assert!(fix.gone("home/.cursor/rules/foo.md"));
    assert_eq!(
        fs::read(copied).unwrap(),
        fs::read(fix.path("repo/vendor/rules/foo.md")).unwrap()
    );
    let ledger: Value = serde_json::from_str(
        &fs::read_to_string(fix.path("home/.cursor/rules/.agents-managed.json")).unwrap(),
    )
    .unwrap();
    assert!(ledger["foo.mdc"].is_string());
}

#[test]
fn instructions_fanout_writes_identical_bytes_to_every_listed_path() {
    let fix = Fixture::new("instructions-fanout");
    copy_channel_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["instructions"]}},
        "fanout": [{"target": "claude"}]
    }));
    let mut harnesses: Value =
        serde_json::from_str(include_str!("fixtures/harnesses.json")).unwrap();
    harnesses["harnesses"]["claude"]["instructions"]
        .as_array_mut()
        .unwrap()
        .push(json!(".claude/CLAUDE-extra.md"));
    fix.write("repo/harnesses.json", &harnesses.to_string());
    applied(&loadout(&fix.repo(), &["apply"]));
    let source = fs::read(fix.path("repo/vendor/instructions/AGENTS.md")).unwrap();
    assert_eq!(
        fs::read(fix.path("home/.claude/CLAUDE.md")).unwrap(),
        source
    );
    assert_eq!(
        fs::read(fix.path("home/.claude/CLAUDE-extra.md")).unwrap(),
        source
    );
    let ledger: Value = serde_json::from_str(
        &fs::read_to_string(fix.path("home/.claude/.agents-managed.json")).unwrap(),
    )
    .unwrap();
    assert!(ledger["CLAUDE.md"].is_string());
    assert!(ledger["CLAUDE-extra.md"].is_string());
}

#[test]
fn harness_fanout_without_a_harness_map_is_a_machine_fatal() {
    let fix = Fixture::new("missing-harnesses");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    fs::remove_file(fix.path("repo/harnesses.json")).unwrap();
    let out = loadout(&fix.repo(), &["apply"]);
    let j = refused(&out);
    assert!(msgs(&j)
        .iter()
        .any(|m| m == "harnesses.json not found; generate it with the harness-map skill"));

    fix.write(
        "repo/setup.json",
        &json!({
            "sources": {"v": {"path": "vendor", "select": ["skills"]}},
            "fanout": [{"path": "literal", "commands": false}]
        })
        .to_string(),
    );
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("repo/literal/alpha")));
}

#[test]
fn a_foreign_file_in_a_rules_directory_is_never_touched() {
    let fix = Fixture::new("rules-foreign");
    copy_channel_tree(&fix);
    fix.write("home/.claude/rules/foreign.md", "mine\n");
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["rules"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(
        fs::read_to_string(fix.path("home/.claude/rules/foreign.md")).unwrap(),
        "mine\n"
    );
    assert!(fix.path("home/.claude/rules/foo.md").is_file());
}

#[test]
fn a_deselected_rule_is_retired_and_the_ledger_is_cleaned() {
    let fix = Fixture::new("rules-retire");
    copy_channel_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["rules"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.path("home/.claude/rules/foo.md").is_file());

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["skills"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("home/.claude/rules/foo.md"));
    assert!(fix.gone("home/.claude/rules/.agents-managed.json"));
}

#[test]
fn rules_drift_is_overwritten_on_the_next_apply() {
    let fix = Fixture::new("rules-drift");
    copy_channel_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["rules"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    fs::write(fix.path("home/.claude/rules/foo.md"), "user edit\n").unwrap();
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(j["installed"], 1);
    assert_eq!(
        fs::read_to_string(fix.path("home/.claude/rules/foo.md")).unwrap(),
        "rule bytes\n"
    );
}

fn acme_map() -> String {
    json!({
        "version": 1,
        "harnesses": {
            "acme": {
                "skills": ".acme/skills",
                "detect": {"bins": ["acme-cli"], "paths": [".acme-rc"]}
            },
            "zyx": {
                "skills": ".zyx/skills",
                "detect": {"bins": ["zyx-cli"]}
            },
            "mute": {
                "skills": ".mute/skills"
            }
        }
    })
    .to_string()
}

fn acme_setup(fix: &Fixture, decl: Value) {
    fix.setup(decl);
    fix.write("repo/harnesses.json", &acme_map());
}

#[test]
fn discovery_is_off_by_default() {
    let fix = Fixture::new("discover-default-off");
    source_tree(&fix);
    fix.write("bin/acme-cli.exe", "");
    acme_setup(
        &fix,
        json!({
            "sources": {"v": {"path": "vendor", "select": ["*"]}}
        }),
    );
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("home/.acme"));
}

#[test]
fn discovery_installs_into_detected_harnesses() {
    let fix = Fixture::new("discover-install");
    source_tree(&fix);
    fix.write("bin/acme-cli.exe", "");
    acme_setup(
        &fix,
        json!({
            "sources": {"v": {"path": "vendor", "select": ["*"]}},
            "discover": true
        }),
    );
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.acme/skills/alpha")));
    assert!(fix.gone("home/.zyx"));
    assert!(fix.gone("home/.mute"));
}

#[test]
fn discovery_without_evidence_detects_nothing() {
    let fix = Fixture::new("discover-no-evidence");
    source_tree(&fix);
    acme_setup(
        &fix,
        json!({
            "sources": {"v": {"path": "vendor", "select": ["*"]}},
            "discover": true
        }),
    );
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("home/.acme"));
    assert!(fix.gone("home/.zyx"));
}

#[test]
fn discovery_whitelist_limits_what_is_detected() {
    let fix = Fixture::new("discover-whitelist");
    source_tree(&fix);
    fix.write("bin/acme-cli.exe", "");
    fix.write("bin/zyx-cli.exe", "");
    acme_setup(
        &fix,
        json!({
            "sources": {"v": {"path": "vendor", "select": ["*"]}},
            "discover": ["zyx"]
        }),
    );
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("home/.acme"));
    assert!(is_link(&fix.path("home/.zyx/skills/alpha")));
}

#[test]
fn an_unknown_whitelist_name_is_fatal() {
    let fix = Fixture::new("discover-unknown");
    source_tree(&fix);
    acme_setup(
        &fix,
        json!({
            "sources": {"v": {"path": "vendor", "select": ["*"]}},
            "discover": ["ghost"]
        }),
    );
    let j = refused(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j).iter().any(|m| m.contains("Unknown target")));
}

#[test]
fn an_explicit_declaration_wins_over_discovery() {
    let fix = Fixture::new("discover-explicit-wins");
    source_tree(&fix);
    fix.write("bin/acme-cli.exe", "");
    acme_setup(
        &fix,
        json!({
            "sources": {"v": {"path": "vendor", "select": ["*"]}},
            "discover": true,
            "fanout": [{"target": "acme", "copies": true, "commands": false}]
        }),
    );
    applied(&loadout(&fix.repo(), &["apply"]));
    let alpha = fix.path("home/.acme/skills/alpha");
    assert!(
        alpha.is_dir() && !is_link(&alpha),
        "explicit copies mode must win"
    );
}

#[test]
fn path_evidence_detects_without_a_binary() {
    let fix = Fixture::new("discover-path-evidence");
    source_tree(&fix);
    fix.write(
        "home/.acme-rc",
        "cfg
",
    );
    acme_setup(
        &fix,
        json!({
            "sources": {"v": {"path": "vendor", "select": ["*"]}},
            "discover": true
        }),
    );
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.acme/skills/alpha")));
}

#[test]
fn uninstalling_a_harness_retires_what_was_installed() {
    let fix = Fixture::new("discover-retire");
    source_tree(&fix);
    let bin = fix.write("bin/acme-cli.exe", "");
    acme_setup(
        &fix,
        json!({
            "sources": {"v": {"path": "vendor", "select": ["*"]}},
            "discover": true
        }),
    );
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.acme/skills/alpha")));

    fs::remove_file(&bin).unwrap();
    fix.write(
        "home/.acme/skills/mine/SKILL.md",
        "keep
",
    );
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(
        fix.gone("home/.acme/skills/alpha"),
        "managed entries retire with the harness"
    );
    assert!(fix.gone("home/.acme/skills/beta"));
    assert_eq!(
        fs::read_to_string(fix.path("home/.acme/skills/mine/SKILL.md")).unwrap(),
        "keep
"
    );
}

#[test]
fn project_base_targets_resolve_against_the_repo() {
    let fix = Fixture::new("project-base");
    copy_channel_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "base": "repo"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.path("repo/.claude/skills/alpha").is_dir());
    assert!(fix.gone("home/.claude"));
}

#[test]
fn project_base_copies_by_default() {
    let fix = Fixture::new("project-copies-default");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "base": "repo"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let alpha = fix.path("repo/.claude/skills/alpha");
    assert!(
        alpha.is_dir() && !is_link(&alpha),
        "project windows default to copies"
    );
    assert!(fix
        .path("repo/.claude/skills/.agents-managed.json")
        .is_file());
}

#[test]
fn project_base_copies_can_be_overridden_to_links() {
    let fix = Fixture::new("project-copies-override");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "base": "repo", "copies": false}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("repo/.claude/skills/alpha")));
    assert!(fix.gone("repo/.claude/skills/.agents-managed.json"));
}

#[test]
fn project_instructions_land_at_the_repo_root_with_a_ledger() {
    let fix = Fixture::new("project-instructions");
    copy_channel_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["instructions"]}},
        "fanout": [{"target": "claude", "base": "repo"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let source = fs::read(fix.path("repo/vendor/instructions/AGENTS.md")).unwrap();
    assert_eq!(fs::read(fix.path("repo/CLAUDE.md")).unwrap(), source);
    assert!(fix.gone("repo/.agents-managed.json"));
    let ledger: Value = serde_json::from_str(
        &fs::read_to_string(fix.path("repo/.agents/root-managed.json")).unwrap(),
    )
    .unwrap();
    assert!(ledger["CLAUDE.md"].is_string());

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["instructions"]}},
        "fanout": []
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("repo/CLAUDE.md"));
    assert!(fix.gone("repo/.agents/root-managed.json"));
}

#[test]
fn a_target_without_a_project_layout_warns_and_is_skipped() {
    let fix = Fixture::new("project-no-layout");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "devin", "base": "repo"}]
    }));
    let j = applied(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j)
        .iter()
        .any(|m| m.contains("no project layout") && m.contains("devin")));
    assert!(fix.gone("repo/.devin"));
}

#[test]
fn project_rules_follow_the_harness_extension() {
    let fix = Fixture::new("project-rules-rename");
    copy_channel_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["rules"]}},
        "fanout": [{"target": "cursor", "base": "repo"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let copied = fix.path("repo/.cursor/rules/foo.mdc");
    assert!(copied.is_file());
    assert!(fix.gone("repo/.cursor/rules/foo.md"));
    assert_eq!(
        fs::read(copied).unwrap(),
        fs::read(fix.path("repo/vendor/rules/foo.md")).unwrap()
    );
}

#[test]
fn machine_base_remains_the_default() {
    let fix = Fixture::new("base-default-home");
    source_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));
    assert!(fix.gone("repo/.claude"));
}

#[test]
fn agents_fanout_lands_copies_in_the_agents_directory() {
    let fix = Fixture::new("agents-fanout");
    agents_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["agents"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let copied = fix.path("home/.claude/agents/reviewer.md");
    assert!(copied.is_file() && !is_link(&copied));
    assert_eq!(
        fs::read_to_string(copied).unwrap(),
        "agent bytes
"
    );
    let ledger: Value = serde_json::from_str(
        &fs::read_to_string(fix.path("home/.claude/agents/.agents-managed.json")).unwrap(),
    )
    .unwrap();
    assert!(ledger["reviewer.md"].is_string());
}

#[test]
fn a_foreign_file_in_an_agents_directory_is_never_touched() {
    let fix = Fixture::new("agents-foreign");
    agents_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["agents"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let foreign = fix.path("home/.claude/agents/mine.md");
    fs::write(
        &foreign,
        "my own agent
",
    )
    .unwrap();
    applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(
        fs::read_to_string(&foreign).unwrap(),
        "my own agent
"
    );
    let ledger: Value = serde_json::from_str(
        &fs::read_to_string(fix.path("home/.claude/agents/.agents-managed.json")).unwrap(),
    )
    .unwrap();
    assert!(ledger["mine.md"].is_null());
}

#[test]
fn agents_drift_is_overwritten_on_the_next_apply() {
    let fix = Fixture::new("agents-drift");
    agents_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["agents"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let copied = fix.path("home/.claude/agents/reviewer.md");
    fs::write(
        &copied,
        "user edit
",
    )
    .unwrap();
    applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(
        fs::read_to_string(&copied).unwrap(),
        "agent bytes
"
    );
}

#[test]
fn agents_retire_when_the_window_leaves_the_declaration() {
    let fix = Fixture::new("agents-retire");
    agents_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["agents"]}},
        "fanout": [{"target": "claude"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.path("home/.claude/agents/reviewer.md").is_file());
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["agents"]}},
        "fanout": []
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("home/.claude/agents/reviewer.md"));
}

#[test]
fn project_agents_land_in_the_repo() {
    let fix = Fixture::new("agents-project");
    agents_tree(&fix);
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["agents"]}},
        "fanout": [{"target": "claude", "base": "repo"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    let copied = fix.path("repo/.claude/agents/reviewer.md");
    assert!(copied.is_file() && !is_link(&copied));
    assert_eq!(
        fs::read_to_string(copied).unwrap(),
        "agent bytes
"
    );
    assert!(fix.gone("home/.claude/agents/reviewer.md"));
}

#[test]
fn a_bare_fanout_string_matching_a_harness_id_warns() {
    let fix = Fixture::new("bare-string-trap");
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["skills"]}},
        "fanout": ["claude"]
    }));
    let out = loadout(&fix.repo(), &["apply", "--dry-run"]);
    let j = doc(&out);
    assert!(
        msgs(&j)
            .iter()
            .any(|m| m.contains("matches a harness target id")),
        "expected the trap warning, got: {j}"
    );
}

#[test]
fn shared_root_instruction_foreign_is_caught_by_plan_and_dry_run() {
    let fix = Fixture::new("shared-root-inst-foreign");
    copy_channel_tree(&fix);
    fix.write("repo/CLAUDE.md", "handwritten claude instructions\n");
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["instructions"]}},
        "fanout": [
            {"target": "claude", "base": "repo"},
            {"target": "gemini", "base": "repo"}
        ]
    }));

    let plan = loadout(&fix.repo(), &["plan"]);
    assert_eq!(plan.code, 1, "plan must exit 1 on shadowed root file");
    assert!(
        msgs(&doc(&plan)["plan"])
            .iter()
            .any(|m| m.contains("Foreign entry blocks")),
        "plan missed foreign CLAUDE.md: {}",
        plan.stdout
    );

    let dry = loadout(&fix.repo(), &["apply", "--dry-run"]);
    assert_eq!(dry.code, 0);
    assert!(msgs(&doc(&dry))
        .iter()
        .any(|m| m.contains("Foreign entry blocks")));

    let res = refused(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&res)
        .iter()
        .any(|m| m.contains("Foreign entry blocks")));
    assert_eq!(
        fs::read_to_string(fix.path("repo/CLAUDE.md")).unwrap(),
        "handwritten claude instructions\n"
    );
    assert!(fix.gone("repo/GEMINI.md"));
}

#[test]
fn same_name_command_and_rule_do_not_cross_satisfy() {
    let fix = Fixture::new("same-name-cmd-rule");
    fix.write("repo/vendor/commands/review.md", "command bytes\n");
    fix.write("repo/vendor/rules/review.md", "rule bytes\n");
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["commands", "rules"]}},
        "fanout": [{"target": "claude"}]
    }));

    applied(&loadout(&fix.repo(), &["apply"]));
    let rule_path = fix.path("home/.claude/rules/review.md");
    assert_eq!(fs::read_to_string(&rule_path).unwrap(), "rule bytes\n");

    fs::write(&rule_path, "command bytes\n").unwrap();
    applied(&loadout(&fix.repo(), &["apply"]));
    assert_eq!(fs::read_to_string(&rule_path).unwrap(), "rule bytes\n");
}

#[test]
fn instructions_respect_disabled_and_window_filters() {
    let fix = Fixture::new("inst-filters");
    copy_channel_tree(&fix);
    fix.write("repo/vendor/skills/alpha/SKILL.md", "---\nname: alpha\n---\n");

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "disabled": ["AGENTS"],
        "fanout": [{"target": "claude", "base": "repo"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("repo/CLAUDE.md"));
    assert!(fix.path("repo/.claude/skills/alpha/SKILL.md").is_file());

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "base": "repo", "only": ["alpha"]}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(fix.gone("repo/CLAUDE.md"));

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude", "base": "repo", "exclude": ["AGENTS"]}]
    }));
    let res = applied(&loadout(&fix.repo(), &["apply"]));
    assert!(
        !msgs(&res).iter().any(|m| m.contains("Filter names no installed")),
        "AGENTS should be a known filter target: {:?}",
        msgs(&res)
    );
    assert!(fix.gone("repo/CLAUDE.md"));
    assert!(fix.path("repo/.claude/skills/alpha/SKILL.md").is_file());
}

#[test]
fn strict_schema_rejects_unknown_keys_and_path_base() {
    let fix = Fixture::new("strict-schema");
    fix.write("repo/vendor/skills/alpha/SKILL.md", "---\nname: alpha\n---\n");
    decl_error(
        &fix,
        json!({"sources": {}, "bogus": 1}),
        "Unknown key in setup.json",
    );
    decl_error(
        &fix,
        json!({"sources": {"v": {"path": "vendor", "select": ["*"], "extra": true}}}),
        "Unknown key in setup.json source v",
    );
    decl_error(
        &fix,
        json!({"sources": {}, "fanout": [{"path": "out", "extra": 1}]}),
        "Unknown key in setup.json fanout",
    );
    decl_error(
        &fix,
        json!({"sources": {}, "fanout": [{"path": "out", "base": "repo"}]}),
        "base entry is only valid for target entries",
    );

    fix.write("repo/harnesses.json", "{ not valid json");
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"path": "out/skills"}]
    }));
    applied(&loadout(&fix.repo(), &["apply"]));
    assert!(is_link(&fix.path("repo/out/skills/alpha")));
}

#[test]
fn explicit_home_and_harnesses_flags_override_environment() {
    let fix = Fixture::new("explicit-home-harnesses");
    source_tree(&fix);
    let custom_map = fix.write("external/map.json", include_str!("fixtures/harnesses.json"));
    let custom_home = fix.path("custom-home");
    fs::create_dir_all(&custom_home).unwrap();
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    fs::remove_file(fix.path("repo/harnesses.json")).unwrap();

    let raw = Command::new(BIN)
        .args([
            "--repo",
            fix.repo().to_str().unwrap(),
            "--home",
            custom_home.to_str().unwrap(),
            "--harnesses",
            custom_map.to_str().unwrap(),
            "apply",
        ])
        .env("HOME", fix.path("env-home-ignored"))
        .env("USERPROFILE", fix.path("env-home-ignored"))
        .output()
        .expect("run loadout with explicit flags");
    let out = Out {
        code: raw.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&raw.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&raw.stderr).into_owned(),
    };
    applied(&out);
    assert!(is_link(&custom_home.join(".claude/skills/alpha")));
    assert!(fix.gone("env-home-ignored/.claude"));
}

#[test]
fn no_implicit_home_harnesses_fallback() {
    let fix = Fixture::new("no-global-harnesses");
    source_tree(&fix);
    let global_map = fix.write("home/.agents/harnesses.json", include_str!("fixtures/harnesses.json"));
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "fanout": [{"target": "claude"}]
    }));
    fs::remove_file(fix.path("repo/harnesses.json")).unwrap();

    let j = refused(&loadout(&fix.repo(), &["apply"]));
    assert!(msgs(&j)
        .iter()
        .any(|m| m.contains("harnesses.json not found")));

    applied(&loadout(
        &fix.repo(),
        &["apply", "--harnesses", global_map.to_str().unwrap()],
    ));
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));
}

#[test]
fn discovery_works_against_real_harnesses_fixture() {
    let fix = Fixture::new("discover-real-fixture");
    source_tree(&fix);
    let bin_name = if cfg!(windows) {
        "bin/claude.exe"
    } else {
        "bin/claude"
    };
    fix.write(bin_name, "");
    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "discover": true
    }));

    let raw = Command::new(BIN)
        .args([
            "--repo",
            fix.repo().to_str().unwrap(),
            "--home",
            fix.path("home").to_str().unwrap(),
            "apply",
        ])
        .env("PATH", fix.path("bin"))
        .output()
        .expect("run loadout discover with isolated PATH");
    let out = Out {
        code: raw.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&raw.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&raw.stderr).into_owned(),
    };
    applied(&out);
    assert!(is_link(&fix.path("home/.claude/skills/alpha")));
    assert!(fix.gone("home/.cursor"));
    assert!(fix.gone("home/.config/opencode"));
}

#[test]
fn apply_plan_stays_valid_when_host_discovery_changes() {
    let fix = Fixture::new("apply-plan-discover-decoupled");
    source_tree(&fix);
    let bin_name = if cfg!(windows) {
        "bin/acme-cli.exe"
    } else {
        "bin/acme-cli"
    };
    let zyx_bin = if cfg!(windows) {
        "bin/zyx-cli.exe"
    } else {
        "bin/zyx-cli"
    };
    fix.write(bin_name, "");
    acme_setup(
        &fix,
        json!({
            "sources": {"v": {"path": "vendor", "select": ["*"]}},
            "discover": true
        }),
    );

    let d = plan_doc(&fix);
    let plan_file = fix.write("plan.json", &d.to_string());

    fs::remove_file(fix.path(bin_name)).unwrap();
    fix.write(zyx_bin, "");

    applied(&loadout(
        &fix.repo(),
        &["apply-plan", plan_file.to_str().unwrap()],
    ));
    assert!(is_link(&fix.path("home/.acme/skills/alpha")));
    assert!(fix.gone("home/.zyx"));

    fix.setup(json!({
        "sources": {"v": {"path": "vendor", "select": ["*"]}},
        "discover": ["zyx"]
    }));
    fix.write("repo/harnesses.json", &acme_map());
    apply_rejection(&fix, &d, "do not match the declaration");
}
