//! `cargo xtask ui [--native] <task>` (phase 15 task 1; 04 M21; plan
//! decision E, approved 2026-12-18): runs pnpm for the `ui/` workspace.
//!
//! By default every command runs inside a container built from
//! `ui/container/Dockerfile` (Node pinned by digest, pnpm checked against a
//! pinned sha512), so no package code runs on the host and `node_modules`
//! never exists there:
//!
//! - the repo's `ui/` is mounted read-only at `/src/ui`, and
//!   `ui/container/run.sh` copies it into a work copy in a named volume,
//!   where `node_modules` and the pnpm store stay between runs;
//! - the only host folder the container can write is `<target>/ui` (the
//!   target folder follows `CARGO_TARGET_DIR`, [`crate::target_dir`]):
//!   build outputs, and the lockfile that `install` hands back, which xtask
//!   then copies to `ui/pnpm-lock.yaml`;
//! - only `install` has a network; nothing from the host is passed in (no
//!   environment, credentials, SSH agent or Docker socket).
//!
//! `--native` runs the same commands directly in `ui/`, for CI on Linux.
//!
//! `e2e` runs the preview's Playwright tests in Playwright's own image,
//! pinned by digest ([`PLAYWRIGHT_IMAGE`]), with the same lockdown and the
//! same volume (phase 15 tasks 9 and 10). It also reads, read-only,
//! `tests/`, the test-module packages, render-core and its glue, and the
//! `camilla` binary given with `--camilla`: a Linux build with the
//! `dev-pages` feature, which the tests start on loopback. Without one, only
//! the tests that need no server run.
//!
//! docs/dev/ui.md is the user-facing description.

use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::build_wasm::sha256_hex;

/// What `cargo xtask ui` runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiTask {
    /// `install [--frozen]`: `pnpm install`, with `--frozen-lockfile`.
    Install { frozen: bool },
    /// `lint`: `pnpm -r lint`.
    Lint,
    /// `typecheck`: `pnpm -r typecheck`.
    Typecheck,
    /// `test`: `pnpm -r test`.
    Test,
    /// `build`: the preview worker bundle into `<target>/ui/preview-worker`.
    Build,
    /// `check-m21`: `ui/container/check-m21.sh` (04 M21).
    CheckM21,
    /// `exec -- <command...>`: any command in the workspace folder.
    Exec(Vec<String>),
    /// `e2e [--camilla <path>] [-- <playwright args...>]`: the preview's
    /// Playwright tests, in [`PLAYWRIGHT_IMAGE`].
    E2e {
        camilla: Option<PathBuf>,
        args: Vec<String>,
    },
}

/// The parsed `ui` arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiArgs {
    /// `--native`: run on the host, not in the container (CI on Linux).
    pub native: bool,
    pub task: UiTask,
}

/// Parses the arguments after `cargo xtask ui`.
pub fn parse(args: &[String]) -> Result<UiArgs, String> {
    let (native, rest) = match args.split_first() {
        Some((flag, rest)) if flag == "--native" => (true, rest),
        _ => (false, args),
    };
    let (name, rest) = rest.split_first().ok_or("ui: no task given")?;
    let task = match (name.as_str(), rest) {
        ("install", []) => UiTask::Install { frozen: false },
        ("install", [flag]) if flag == "--frozen" => UiTask::Install { frozen: true },
        ("lint", []) => UiTask::Lint,
        ("typecheck", []) => UiTask::Typecheck,
        ("test", []) => UiTask::Test,
        ("build", []) => UiTask::Build,
        ("check-m21", []) => UiTask::CheckM21,
        ("exec", [dashes, command @ ..]) if dashes == "--" && !command.is_empty() => {
            UiTask::Exec(command.to_vec())
        }
        ("exec", _) => return Err("ui exec: usage: ui exec -- <command...>".to_owned()),
        ("e2e", rest) => parse_e2e(rest)?,
        ("install" | "lint" | "typecheck" | "test" | "build" | "check-m21", [extra, ..]) => {
            return Err(format!("ui {name}: unexpected argument {extra:?}"));
        }
        (other, _) => return Err(format!("ui: unknown task {other:?}")),
    };
    Ok(UiArgs { native, task })
}

/// `e2e [--camilla <path>] [-- <playwright args...>]`.
fn parse_e2e(mut rest: &[String]) -> Result<UiTask, String> {
    let mut camilla = None;
    if let Some((flag, after)) = rest.split_first()
        && flag == "--camilla"
    {
        let (path, after) = after
            .split_first()
            .ok_or("ui e2e: --camilla needs a path")?;
        camilla = Some(PathBuf::from(path));
        rest = after;
    }
    let args = match rest.split_first() {
        None => Vec::new(),
        Some((dashes, args)) if dashes == "--" => args.to_vec(),
        Some((extra, _)) => return Err(format!("ui e2e: unexpected argument {extra:?}")),
    };
    Ok(UiTask::E2e { camilla, args })
}

/// Playwright's image for `e2e` (04 M21, workflows.md): pinned by its
/// multi-arch index digest, at the version of `@playwright/test` in the
/// catalog (`m21_playwright_image_matches_the_catalog`).
pub const PLAYWRIGHT_IMAGE: &str = "mcr.microsoft.com/playwright:v1.66.0-noble@sha256:34fd38488e4367bb217f88795119f8f07eb2822ee8684d7f24d3430945319bbe";
/// The Playwright image's uid 1000, which owns the volume's files (the
/// Node image's `node`).
const E2E_USER: &str = "1000:1000";
/// Browsers need more scratch and shared memory than pnpm.
const E2E_TMPFS: &str = "/tmp:rw,nosuid,nodev,size=2g";
/// Where `e2e` sees the repo's read-only inputs (`CAMILLA_REPO`).
const E2E_REPO: &str = "/repo";
/// Where `e2e` sees the `camilla` binary.
const E2E_CAMILLA: &str = "/opt/camilla/camilla";

/// Where the container sees things (`ui/container/run.sh` uses the same).
const SRC_UI: &str = "/src/ui";
const VOLUME_ROOT: &str = "/camilla";
const WORK_UI: &str = "/camilla/ui";
const OUT_UI: &str = "/camilla/target/ui";
const HOME: &str = "/camilla/home";
/// The image's unprivileged user (uid 1000 in the Node images).
const USER: &str = "node";
/// Scratch space: the root file system is read-only.
const TMPFS: &str = "/tmp:rw,nosuid,nodev,size=512m";

/// The package that `build` builds (phase 15: the worker bundle).
const BUILD_PACKAGE: &str = "@camilla/preview-worker";

/// The command `task` runs in the workspace folder. `out` is the target
/// folder's `ui/` as the command sees it, and `ui` the workspace folder.
fn command(task: &UiTask, out: &str, ui: &str) -> Vec<String> {
    let words = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    match task {
        UiTask::Install { frozen } => {
            let mut c = words(&["pnpm", "install"]);
            if *frozen {
                c.push("--frozen-lockfile".to_owned());
            }
            c
        }
        UiTask::Lint => words(&["pnpm", "-r", "lint"]),
        UiTask::Typecheck => words(&["pnpm", "-r", "typecheck"]),
        UiTask::Test => words(&["pnpm", "-r", "test"]),
        // Three Vite builds (the worker, the frame, the dev page), so the
        // output folder goes in the environment rather than as `--outDir`
        // (ui/preview-worker/vite.config.ts).
        UiTask::Build => {
            let mut c = vec![
                "env".to_owned(),
                format!("CAMILLA_UI_OUT={out}/preview-worker"),
            ];
            c.extend(words(&["pnpm", "--filter", BUILD_PACKAGE, "run", "build"]));
            c
        }
        UiTask::CheckM21 => vec![
            "sh".to_owned(),
            format!("{ui}/container/check-m21.sh"),
            ui.to_owned(),
        ],
        UiTask::Exec(command) => command.clone(),
        // pnpm isn't in Playwright's image; the package's own shim runs
        // Playwright with the image's Node.
        UiTask::E2e { args, .. } => {
            let mut c = words(&[
                "sh",
                "-c",
                "cd preview-worker && exec ./node_modules/.bin/playwright test \"$@\"",
                "e2e",
            ]);
            c.extend(args.iter().cloned());
            c
        }
    }
}

/// The container's arguments to `ui/container/run.sh`: its mode, then the
/// command.
fn run_sh_args(task: &UiTask) -> Vec<String> {
    let mode = match task {
        UiTask::Install { .. } => "install",
        UiTask::CheckM21 => return vec!["check-m21".to_owned()],
        _ => "run",
    };
    let mut args = vec![mode.to_owned()];
    let mut c = command(task, OUT_UI, WORK_UI);
    if let UiTask::Install { .. } = task {
        // run.sh runs `pnpm install` itself and takes only its options.
        c.drain(..2);
    }
    args.extend(c);
    args
}

/// The host paths `e2e` mounts read-only, as (host, container) pairs:
/// what exists of `tests/`, the test-module packages, render-core and its
/// glue, and the `camilla` binary.
fn e2e_mounts(
    root: &Path,
    target: &Path,
    camilla: Option<&Path>,
) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (host, inner) in [
        (root.join("tests"), format!("{E2E_REPO}/tests")),
        (
            target.join("test-modules").join("packages"),
            format!("{E2E_REPO}/target/test-modules/packages"),
        ),
        (
            target.join("render-core.wasm"),
            format!("{E2E_REPO}/target/render-core.wasm"),
        ),
        (target.join("glue"), format!("{E2E_REPO}/target/glue")),
    ] {
        if host.exists() {
            out.push((mount_path(&host)?, inner));
        }
    }
    if let Some(bin) = camilla {
        let bin = bin
            .canonicalize()
            .map_err(|e| format!("--camilla {}: {e}", bin.display()))?;
        out.push((mount_path(&bin)?, E2E_CAMILLA.to_owned()));
    }
    Ok(out)
}

/// Host paths and names for one run in the container.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Container {
    /// The repo's `ui/` folder.
    ui: String,
    /// `<target>/ui`.
    out: String,
    /// The named volume for this checkout.
    volume: String,
    /// The image tag.
    image: String,
    /// `e2e` only: read-only (host, container) mounts.
    inputs: Vec<(String, String)>,
}

/// A host path for `docker run --mount`: absolute UTF-8, with no character
/// that `--mount`'s comma-separated syntax would misread.
fn mount_path(path: &Path) -> Result<String, String> {
    let s = path
        .to_str()
        .ok_or_else(|| format!("{} is not UTF-8", path.display()))?;
    if !path.is_absolute() || s.contains([',', '"', '\n']) {
        return Err(format!(
            "cannot mount {s:?} into the container: it must be absolute, with no comma, quote or newline"
        ));
    }
    Ok(s.to_owned())
}

/// The image tag: `camilla-ui:` and the Dockerfile's sha256, so a changed
/// Dockerfile builds a new image and an unchanged one is reused.
fn image_tag(dockerfile: &[u8]) -> String {
    let hash = sha256_hex(dockerfile);
    format!("camilla-ui:{}", &hash[..16])
}

/// The named volume holding this checkout's work copy, `node_modules` and
/// pnpm store; one per checkout, so worktrees don't share one.
fn volume_name(root: &Path) -> String {
    let hash = sha256_hex(root.as_os_str().as_encoded_bytes());
    format!("camilla-ui-{}", &hash[..16])
}

/// `docker build` for the image.
fn docker_build_args(image: &str, context: &str) -> Vec<String> {
    vec![
        "build".to_owned(),
        "--tag".to_owned(),
        image.to_owned(),
        "--file".to_owned(),
        format!("{context}/Dockerfile"),
        context.to_owned(),
    ]
}

/// `docker run` for `task` (04 M21): an unprivileged user, a read-only root
/// file system, no capabilities, a network only for `install`, the repo's
/// `ui/` read-only, and nothing else from the host but `<target>/ui`.
fn docker_run_args(c: &Container, task: &UiTask, tty: bool) -> Vec<String> {
    let network = if matches!(task, UiTask::Install { .. }) {
        "bridge"
    } else {
        "none"
    };
    let e2e = matches!(task, UiTask::E2e { .. });
    let mut args: Vec<String> = [
        "run",
        "--rm",
        "--init",
        "--network",
        network,
        "--user",
        if e2e { E2E_USER } else { USER },
        "--read-only",
        "--tmpfs",
        if e2e { E2E_TMPFS } else { TMPFS },
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--env",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    args.push(format!("HOME={HOME}"));
    if let UiTask::E2e { camilla, .. } = task {
        args.extend(["--shm-size".to_owned(), "1g".to_owned()]);
        args.extend(["--env".to_owned(), format!("CAMILLA_REPO={E2E_REPO}")]);
        args.extend([
            "--env".to_owned(),
            format!("CAMILLA_E2E_OUT={OUT_UI}/e2e-results"),
        ]);
        if camilla.is_some() {
            args.extend(["--env".to_owned(), format!("CAMILLA_BIN={E2E_CAMILLA}")]);
        }
        for (host, inner) in &c.inputs {
            args.extend([
                "--mount".to_owned(),
                format!("type=bind,src={host},dst={inner},readonly"),
            ]);
        }
    }
    args.extend([
        "--mount".to_owned(),
        format!("type=volume,src={},dst={VOLUME_ROOT}", c.volume),
        "--mount".to_owned(),
        format!("type=bind,src={},dst={SRC_UI},readonly", c.ui),
        "--mount".to_owned(),
        format!("type=bind,src={},dst={OUT_UI}", c.out),
        "--workdir".to_owned(),
        WORK_UI.to_owned(),
    ]);
    if tty {
        args.extend(["--interactive".to_owned(), "--tty".to_owned()]);
    }
    args.push(c.image.clone());
    args.extend(["sh".to_owned(), format!("{SRC_UI}/container/run.sh")]);
    args.extend(run_sh_args(task));
    args
}

fn say(line: &str) {
    // A failed write to stderr is not a reason to stop the task.
    let _ = writeln!(io::stderr(), "xtask: [ui] {line}");
}

/// Runs `program` with `args` in `dir`, with output passed through.
fn status(program: &str, args: &[String], dir: &Path) -> Result<(), String> {
    say(&format!("{program} {}", args.join(" ")));
    let status = Command::new(program)
        .args(args)
        .current_dir(dir)
        .status()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited with {status}"))
    }
}

/// Builds the image unless an image with its tag exists.
fn ensure_image(ui: &Path, image: &str) -> Result<(), String> {
    let exists = Command::new("docker")
        .args(["image", "inspect", image])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("cannot run docker (04 M21 needs it: docs/dev/ui.md): {e}"))?
        .success();
    if exists {
        return Ok(());
    }
    say(&format!("building {image} (once per Dockerfile change)"));
    let context = mount_path(&ui.join("container"))?;
    status("docker", &docker_build_args(image, &context), ui)
}

/// Copies the lockfile `install` handed back into `ui/` when it changed.
fn take_lockfile(handed: &Path, ui: &Path) -> Result<(), String> {
    let new = fs::read(handed).map_err(|e| format!("no lockfile came back: {e}"))?;
    let dest = ui.join("pnpm-lock.yaml");
    if fs::read(&dest).ok().as_deref() == Some(new.as_slice()) {
        say("ui/pnpm-lock.yaml is unchanged");
        return Ok(());
    }
    let tmp = ui.join(".pnpm-lock.yaml.xtask-tmp");
    fs::write(&tmp, &new).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &dest).map_err(|e| format!("cannot replace {}: {e}", dest.display()))?;
    say("updated ui/pnpm-lock.yaml");
    Ok(())
}

/// Runs `args` for the workspace at `root`, with the target folder `target`.
pub fn run(root: &Path, target: &Path, args: &UiArgs) -> Result<(), String> {
    if args.native && !cfg!(target_os = "linux") {
        return Err(
            "--native is for CI on Linux; on a developer machine pnpm runs only in the \
             container (04 M21, docs/dev/ui.md)"
                .to_owned(),
        );
    }
    let ui = root.join("ui");
    let out = target.join("ui");
    fs::create_dir_all(&out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
    if args.native && matches!(args.task, UiTask::E2e { .. }) {
        return Err("e2e runs only in Playwright's pinned image (workflows.md)".to_owned());
    }
    if args.native {
        let ui_str = mount_path(&ui)?;
        let c = command(&args.task, &mount_path(&out)?, &ui_str);
        let (program, rest) = c.split_first().ok_or("empty command")?;
        return status(program, rest, &ui);
    }
    let dockerfile = ui.join("container").join("Dockerfile");
    let bytes =
        fs::read(&dockerfile).map_err(|e| format!("cannot read {}: {e}", dockerfile.display()))?;
    let (image, inputs) = match &args.task {
        UiTask::E2e { camilla, .. } => (
            PLAYWRIGHT_IMAGE.to_owned(),
            e2e_mounts(root, target, camilla.as_deref())?,
        ),
        _ => (image_tag(&bytes), Vec::new()),
    };
    let container = Container {
        ui: mount_path(&ui)?,
        out: mount_path(&out)?,
        volume: volume_name(root),
        image,
        inputs,
    };
    if !matches!(args.task, UiTask::E2e { .. }) {
        ensure_image(&ui, &container.image)?;
    }
    let handed = out.join("pnpm-lock.yaml");
    if handed.exists() {
        fs::remove_file(&handed).map_err(|e| format!("cannot remove {}: {e}", handed.display()))?;
    }
    let tty = matches!(args.task, UiTask::Exec(_))
        && io::stdin().is_terminal()
        && io::stdout().is_terminal();
    status(
        "docker",
        &docker_run_args(&container, &args.task, tty),
        root,
    )?;
    if let UiTask::Install { .. } = args.task {
        take_lockfile(&handed, &ui)?;
    }
    Ok(())
}

/// The 04 M4 grep behind the `m4_no_post_message_star` test (phase 15
/// task 1): no `postMessage(…, "*")` in any ui/ source file, including
/// the `.html` and `.vue` files ESLint doesn't read.
#[cfg(test)]
mod m4_grep {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// 04 M4: the 1-based lines in `text` that post a message to the target
    /// origin `"*"`: a `postMessage` call whose second argument is `"*"`,
    /// `'*'` or `` `*` ``, or a `targetOrigin` property set to one of them.
    /// Lines that start as comments are skipped, so the rule can be named in
    /// prose. This is a text scan, kept simple on purpose; ESLint's
    /// `no-restricted-syntax` rule (ui/eslint.config.js) is the exact check
    /// for the files it reads.
    pub fn post_message_star_lines(text: &str) -> Vec<usize> {
        let line_starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let line_of = |at: usize| line_starts.partition_point(|&start| start <= at);
        let is_comment = |line: usize| {
            let start = line_starts.get(line - 1).copied().unwrap_or(0);
            let rest = text.get(start..).unwrap_or("").trim_start();
            ["//", "/*", "*", "<!--"]
                .iter()
                .any(|p| rest.starts_with(p))
        };
        let mut lines = Vec::new();
        for (word, check) in [
            ("postMessage", second_argument_is_star as fn(&str) -> bool),
            ("targetOrigin", property_is_star),
        ] {
            for (at, _) in text.match_indices(word) {
                let before = text[..at].chars().next_back();
                let after_at = at + word.len();
                let after = text[after_at..].chars().next();
                if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
                    continue;
                }
                let line = line_of(at);
                if !is_comment(line) && check(&text[after_at..]) && !lines.contains(&line) {
                    lines.push(line);
                }
            }
        }
        lines.sort_unstable();
        lines
    }

    fn is_ident(c: char) -> bool {
        c.is_alphanumeric() || c == '_' || c == '$'
    }

    /// How far the argument scan looks; a call longer than this isn't checked.
    const SCAN_LIMIT: usize = 4096;

    /// Skips whitespace and comments.
    fn skip_blank(mut s: &str) -> &str {
        loop {
            let t = s.trim_start();
            if let Some(rest) = t.strip_prefix("//") {
                s = rest.find('\n').map_or("", |i| &rest[i..]);
            } else if let Some(rest) = t.strip_prefix("/*") {
                s = rest.find("*/").map_or("", |i| &rest[i + 2..]);
            } else {
                return t;
            }
        }
    }

    /// Whether `s` starts with a string literal holding just `*`, after which
    /// the argument or property ends.
    fn starts_with_star(s: &str) -> bool {
        ["\"*\"", "'*'", "`*`"].iter().any(|lit| {
            s.strip_prefix(lit).is_some_and(|rest| {
                matches!(skip_blank(rest).chars().next(), Some(',' | ')' | '}'))
            })
        })
    }

    /// After `postMessage`: whether this is a call whose second argument is
    /// `"*"`. Also takes `x["postMessage"](…)` and `x.postMessage?.(…)`.
    fn second_argument_is_star(after: &str) -> bool {
        let mut s = after;
        if let Some(rest) = s.strip_prefix(['"', '\'', '`']) {
            match rest.trim_start().strip_prefix(']') {
                Some(rest) => s = rest,
                None => return false,
            }
        }
        s = skip_blank(s);
        s = s.strip_prefix("?.").map_or(s, skip_blank);
        let Some(args) = s.strip_prefix('(') else {
            return false;
        };
        // Skip the first argument: up to a comma outside brackets and strings.
        let mut depth = 0usize;
        let mut chars = args.char_indices().take_while(|(i, _)| *i < SCAN_LIMIT);
        while let Some((i, c)) = chars.next() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' if depth == 0 => return false,
                ')' | ']' | '}' => depth -= 1,
                '"' | '\'' | '`' => {
                    let mut escaped = false;
                    for (_, d) in chars.by_ref() {
                        if escaped {
                            escaped = false;
                        } else if d == '\\' {
                            escaped = true;
                        } else if d == c {
                            break;
                        }
                    }
                }
                ',' if depth == 0 => return starts_with_star(skip_blank(&args[i + 1..])),
                _ => {}
            }
        }
        false
    }

    /// After `targetOrigin`: whether the property's value is `"*"`. Takes a
    /// quoted key too (`"targetOrigin": "*"`).
    fn property_is_star(after: &str) -> bool {
        let s = after.strip_prefix(['"', '\'']).unwrap_or(after);
        skip_blank(s)
            .strip_prefix(':')
            .is_some_and(|rest| starts_with_star(skip_blank(rest)))
    }

    /// File types the M4 grep reads, and folders it never enters.
    const SCAN_EXTENSIONS: [&str; 10] = [
        "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "html", "vue",
    ];
    const SKIP_DIRS: [&str; 5] = [
        "node_modules",
        "dist",
        "coverage",
        "test-results",
        "playwright-report",
    ];

    /// Every `(file, line)` under `dir` that [`post_message_star_lines`]
    /// flags, with paths relative to `dir`. Links are not followed.
    pub fn scan_post_message_star(dir: &Path) -> Result<Vec<(PathBuf, usize)>, String> {
        let mut hits = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(folder) = stack.pop() {
            let entries = fs::read_dir(&folder)
                .map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
            for entry in entries {
                let entry = entry.map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
                let path = entry.path();
                let kind = entry
                    .file_type()
                    .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
                let name = entry.file_name();
                if kind.is_dir() {
                    if !SKIP_DIRS.iter().any(|d| name == *d) {
                        stack.push(path);
                    }
                } else if kind.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| SCAN_EXTENSIONS.contains(&e))
                {
                    let text = fs::read_to_string(&path)
                        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
                    let rel = path.strip_prefix(dir).unwrap_or(&path).to_path_buf();
                    for line in post_message_star_lines(&text) {
                        hits.push((rel.clone(), line));
                    }
                }
            }
        }
        hits.sort();
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::m4_grep::{post_message_star_lines, scan_post_message_star};
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn container() -> Container {
        Container {
            ui: "/repo/ui".to_owned(),
            out: "/repo/target/ui".to_owned(),
            volume: "camilla-ui-0123456789abcdef".to_owned(),
            image: "camilla-ui:fedcba9876543210".to_owned(),
            inputs: Vec::new(),
        }
    }

    /// Phase 15 tasks 9 and 10: `e2e` with and without a `camilla`.
    #[test]
    fn parses_e2e() {
        let parsed = |list: &[&str]| parse(&args(list)).map(|a| a.task);
        assert_eq!(
            parsed(&["e2e"]),
            Ok(UiTask::E2e {
                camilla: None,
                args: Vec::new()
            })
        );
        assert_eq!(
            parsed(&[
                "e2e",
                "--camilla",
                "/b/camilla",
                "--",
                "tests/jco",
                "--project",
                "webkit"
            ]),
            Ok(UiTask::E2e {
                camilla: Some(PathBuf::from("/b/camilla")),
                args: args(&["tests/jco", "--project", "webkit"])
            })
        );
        for bad in [
            &["e2e", "--camilla"][..],
            &["e2e", "tests/jco"],
            &["e2e", "--x"],
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad:?}");
        }
    }

    /// 04 M21, M4: `e2e` runs in Playwright's pinned image with the same
    /// lockdown, no network (loopback only), and its inputs read-only.
    #[test]
    fn e2e_runs_locked_down_in_the_playwright_image() {
        let mut c = container();
        c.image = PLAYWRIGHT_IMAGE.to_owned();
        c.inputs = vec![
            ("/r/tests".to_owned(), "/repo/tests".to_owned()),
            ("/b/camilla".to_owned(), E2E_CAMILLA.to_owned()),
        ];
        let task = UiTask::E2e {
            camilla: Some(PathBuf::from("/b/camilla")),
            args: args(&["tests/jco"]),
        };
        let a = docker_run_args(&c, &task, false).join(" ");
        for want in [
            "--network none",
            "--user 1000:1000",
            "--read-only",
            "--cap-drop ALL",
            "--security-opt no-new-privileges",
            "--env CAMILLA_REPO=/repo",
            "--env CAMILLA_BIN=/opt/camilla/camilla",
            "type=bind,src=/r/tests,dst=/repo/tests,readonly",
            "type=bind,src=/b/camilla,dst=/opt/camilla/camilla,readonly",
            "type=bind,src=/repo/ui,dst=/src/ui,readonly",
            PLAYWRIGHT_IMAGE,
            "playwright test \"$@\" e2e tests/jco",
        ] {
            assert!(a.contains(want), "{want}: {a}");
        }
        let none = UiTask::E2e {
            camilla: None,
            args: Vec::new(),
        };
        assert!(
            !docker_run_args(&c, &none, false)
                .join(" ")
                .contains("CAMILLA_BIN")
        );
    }

    /// workflows.md: the image is pinned by digest, at the catalog's
    /// `@playwright/test` version.
    #[test]
    fn m21_playwright_image_matches_the_catalog() {
        let catalog = fs::read_to_string(
            crate::workspace_root()
                .join("ui")
                .join("pnpm-workspace.yaml"),
        )
        .expect("ui/pnpm-workspace.yaml");
        let version = catalog
            .lines()
            .find_map(|l| l.trim().strip_prefix("\"@playwright/test\": "))
            .expect("@playwright/test in the catalog")
            .trim();
        assert!(
            PLAYWRIGHT_IMAGE.starts_with(&format!(
                "mcr.microsoft.com/playwright:v{version}-noble@sha256:"
            )),
            "{PLAYWRIGHT_IMAGE} vs {version}"
        );
        let digest = PLAYWRIGHT_IMAGE
            .rsplit_once("@sha256:")
            .map_or("", |(_, d)| d);
        assert!(digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn parses_every_task() {
        let parsed = |list: &[&str]| parse(&args(list));
        let task = |task| {
            Ok(UiArgs {
                native: false,
                task,
            })
        };
        assert_eq!(
            parsed(&["install"]),
            task(UiTask::Install { frozen: false })
        );
        assert_eq!(
            parsed(&["install", "--frozen"]),
            task(UiTask::Install { frozen: true })
        );
        assert_eq!(parsed(&["lint"]), task(UiTask::Lint));
        assert_eq!(parsed(&["typecheck"]), task(UiTask::Typecheck));
        assert_eq!(parsed(&["test"]), task(UiTask::Test));
        assert_eq!(parsed(&["build"]), task(UiTask::Build));
        assert_eq!(parsed(&["check-m21"]), task(UiTask::CheckM21));
        assert_eq!(
            parsed(&["exec", "--", "pnpm", "ls", "-r"]),
            task(UiTask::Exec(args(&["pnpm", "ls", "-r"])))
        );
        assert_eq!(
            parsed(&["--native", "install", "--frozen"]),
            Ok(UiArgs {
                native: true,
                task: UiTask::Install { frozen: true }
            })
        );
    }

    #[test]
    fn refuses_bad_arguments() {
        for bad in [
            &[][..],
            &["--native"],
            &["nope"],
            &["lint", "extra"],
            &["install", "--frozen-lockfile"],
            &["exec"],
            &["exec", "--"],
            &["exec", "pnpm", "ls"],
            &["lint", "--native"],
            &["check-m21", "x"],
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad:?}");
        }
    }

    /// The acceptance commands: `pnpm -r lint|typecheck|test`, and a frozen
    /// lockfile when asked (CI; 04 M21).
    #[test]
    fn m21_commands_are_the_workspace_scripts() {
        let c = |task| command(&task, "/out", "/ui");
        assert_eq!(c(UiTask::Lint), ["pnpm", "-r", "lint"]);
        assert_eq!(c(UiTask::Typecheck), ["pnpm", "-r", "typecheck"]);
        assert_eq!(c(UiTask::Test), ["pnpm", "-r", "test"]);
        assert_eq!(c(UiTask::Install { frozen: false }), ["pnpm", "install"]);
        assert_eq!(
            c(UiTask::Install { frozen: true }),
            ["pnpm", "install", "--frozen-lockfile"]
        );
        assert_eq!(
            c(UiTask::CheckM21),
            ["sh", "/ui/container/check-m21.sh", "/ui"]
        );
    }

    /// Build output goes to the target folder, never into ui/.
    #[test]
    fn build_writes_to_the_target_folder() {
        assert_eq!(
            command(&UiTask::Build, "/t/ui", "/ui"),
            [
                "env",
                "CAMILLA_UI_OUT=/t/ui/preview-worker",
                "pnpm",
                "--filter",
                "@camilla/preview-worker",
                "run",
                "build"
            ]
        );
    }

    #[test]
    fn run_sh_gets_a_mode_and_the_command() {
        assert_eq!(run_sh_args(&UiTask::Install { frozen: false }), ["install"]);
        assert_eq!(
            run_sh_args(&UiTask::Install { frozen: true }),
            ["install", "--frozen-lockfile"]
        );
        assert_eq!(run_sh_args(&UiTask::Lint), ["run", "pnpm", "-r", "lint"]);
        assert_eq!(run_sh_args(&UiTask::CheckM21), ["check-m21"]);
        assert_eq!(
            run_sh_args(&UiTask::Exec(args(&["pnpm", "ls"]))),
            ["run", "pnpm", "ls"]
        );
        let build = run_sh_args(&UiTask::Build);
        assert!(build.contains(&"CAMILLA_UI_OUT=/camilla/target/ui/preview-worker".to_owned()));
    }

    fn value_after<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
        args.windows(2)
            .filter(|w| w[0] == flag)
            .map(|w| w[1].as_str())
            .collect()
    }

    /// 04 M21, decision E: a network only for `install`.
    #[test]
    fn m21_only_install_has_a_network() {
        for task in [
            UiTask::Lint,
            UiTask::Typecheck,
            UiTask::Test,
            UiTask::Build,
            UiTask::CheckM21,
            UiTask::Exec(args(&["sh"])),
        ] {
            let a = docker_run_args(&container(), &task, false);
            assert_eq!(value_after(&a, "--network"), ["none"], "{task:?}");
        }
        for frozen in [false, true] {
            let a = docker_run_args(&container(), &UiTask::Install { frozen }, false);
            assert_eq!(value_after(&a, "--network"), ["bridge"]);
        }
    }

    /// 04 M21, decision E: the repo's ui/ is read-only, the only writable
    /// host folder is <target>/ui, node_modules stays in the volume, and
    /// nothing else from the host is mounted or passed in.
    #[test]
    fn m21_mounts_keep_node_modules_off_the_host() {
        let a = docker_run_args(&container(), &UiTask::Install { frozen: false }, false);
        assert_eq!(
            value_after(&a, "--mount"),
            [
                "type=volume,src=camilla-ui-0123456789abcdef,dst=/camilla",
                "type=bind,src=/repo/ui,dst=/src/ui,readonly",
                "type=bind,src=/repo/target/ui,dst=/camilla/target/ui",
            ]
        );
        assert!(!a.iter().any(|s| s == "-v" || s == "--volume"));
        assert_eq!(value_after(&a, "--env"), ["HOME=/camilla/home"]);
        assert!(!a.iter().any(|s| s.starts_with("--env-file")));
        for forbidden in [
            "docker.sock",
            "SSH_AUTH_SOCK",
            ".npmrc",
            ".ssh",
            "--privileged",
        ] {
            assert!(
                !a.iter().any(|s| s.contains(forbidden)),
                "{forbidden} in {a:?}"
            );
        }
        assert_eq!(value_after(&a, "--workdir"), ["/camilla/ui"]);
    }

    #[test]
    fn container_runs_unprivileged() {
        let a = docker_run_args(&container(), &UiTask::Test, false);
        assert_eq!(value_after(&a, "--user"), ["node"]);
        assert_eq!(value_after(&a, "--cap-drop"), ["ALL"]);
        assert_eq!(value_after(&a, "--security-opt"), ["no-new-privileges"]);
        assert!(a.contains(&"--read-only".to_owned()));
        assert!(a.contains(&"--rm".to_owned()));
        assert!(!a.contains(&"--tty".to_owned()));
        // The image, then run.sh from the read-only mount, then its mode.
        let at = a
            .iter()
            .position(|s| s == "camilla-ui:fedcba9876543210")
            .expect("image");
        assert_eq!(
            a[at + 1..],
            [
                "sh",
                "/src/ui/container/run.sh",
                "run",
                "pnpm",
                "-r",
                "test"
            ]
        );
    }

    #[test]
    fn exec_gets_a_tty_only_when_asked() {
        let a = docker_run_args(&container(), &UiTask::Exec(args(&["sh"])), true);
        let image = a
            .iter()
            .position(|s| s.starts_with("camilla-ui:"))
            .expect("image");
        let tty = a.iter().position(|s| s == "--tty").expect("tty");
        assert!(tty < image);
    }

    #[test]
    fn image_tag_follows_the_dockerfile() {
        let a = image_tag(b"FROM x\n");
        assert_eq!(a, image_tag(b"FROM x\n"));
        assert_ne!(a, image_tag(b"FROM y\n"));
        assert!(a.starts_with("camilla-ui:"));
        assert_eq!(a.len(), "camilla-ui:".len() + 16);
    }

    #[test]
    fn each_checkout_gets_its_own_volume() {
        let a = volume_name(Path::new("/a/camilla"));
        assert_ne!(a, volume_name(Path::new("/b/camilla")));
        assert!(a.starts_with("camilla-ui-"));
    }

    #[test]
    fn docker_build_uses_the_container_folder() {
        assert_eq!(
            docker_build_args("camilla-ui:1", "/repo/ui/container"),
            [
                "build",
                "--tag",
                "camilla-ui:1",
                "--file",
                "/repo/ui/container/Dockerfile",
                "/repo/ui/container"
            ]
        );
    }

    #[test]
    fn mount_paths_must_be_plain() {
        assert!(mount_path(Path::new("relative/ui")).is_err());
        assert!(mount_path(Path::new("/a,b/ui")).is_err());
        assert!(mount_path(Path::new("/a\"b/ui")).is_err());
        assert_eq!(mount_path(Path::new("/a b/ui")), Ok("/a b/ui".to_owned()));
    }

    /// 04 M21: the base image is pinned by digest, and pnpm by version and
    /// sha512 (ui/container/Dockerfile).
    #[test]
    fn m21_image_and_pnpm_are_pinned() {
        let dockerfile = fs::read_to_string(
            crate::workspace_root()
                .join("ui")
                .join("container")
                .join("Dockerfile"),
        )
        .expect("ui/container/Dockerfile");
        let from: Vec<&str> = dockerfile
            .lines()
            .filter(|l| l.trim_start().starts_with("FROM "))
            .collect();
        assert!(!from.is_empty(), "no FROM line");
        for line in from {
            let digest = line
                .split_once("@sha256:")
                .map(|(_, d)| d.split_whitespace().next().unwrap_or(""))
                .unwrap_or("");
            assert!(
                digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()),
                "not pinned by digest: {line}"
            );
        }
        for arch in ["LINUX_ARM64", "LINUX_X64"] {
            let prefix = format!("ARG PNPM_SHA512_{arch}=");
            let sha512 = dockerfile
                .lines()
                .find_map(|l| l.trim().strip_prefix(prefix.as_str()))
                .unwrap_or_else(|| panic!("no {prefix}"));
            assert!(
                sha512.len() == 128 && sha512.chars().all(|c| c.is_ascii_hexdigit()),
                "{prefix} is not a sha512"
            );
        }
        assert!(dockerfile.contains("sha512sum -c"));
        assert!(dockerfile.contains("--ignore-scripts"));
        let manifest = fs::read_to_string(crate::workspace_root().join("ui").join("package.json"))
            .expect("ui/package.json");
        let version = dockerfile
            .lines()
            .find_map(|l| l.trim().strip_prefix("ARG PNPM_VERSION="))
            .expect("ARG PNPM_VERSION");
        assert!(
            manifest.contains(&format!("\"packageManager\": \"pnpm@{version}\"")),
            "ui/package.json packageManager must match the image's pnpm {version}"
        );
    }

    #[test]
    fn m4_grep_finds_star_targets() {
        for (code, lines) in [
            ("window.postMessage(data, \"*\");", vec![1]),
            ("frame.contentWindow.postMessage(data, '*')", vec![1]),
            ("parent.postMessage(data, `*`, [buf]);", vec![1]),
            ("w?.postMessage?.(data, '*')", vec![1]),
            ("w[\"postMessage\"](data, \"*\")", vec![1]),
            ("postMessage({ a: [1, 2], b: \"x,y\" }, \"*\")", vec![1]),
            ("postMessage(f(a, b), /* any */ '*')", vec![1]),
            ("x;\nw.postMessage(\n  data,\n  \"*\",\n);", vec![2]),
            ("w.postMessage(data, { targetOrigin: \"*\" })", vec![1]),
            ("const o = { \"targetOrigin\": '*' };", vec![1]),
            ("a.postMessage(d, '*'); b.postMessage(d, '*');", vec![1]),
            ("<script>top.postMessage(msg, '*')</script>", vec![1]),
        ] {
            assert_eq!(post_message_star_lines(code), lines, "{code}");
        }
    }

    #[test]
    fn m4_grep_allows_other_targets() {
        for code in [
            "port.postMessage(data);",
            "port.postMessage(data, [buffer]);",
            "w.postMessage(data, origin);",
            "w.postMessage(data, \"https://example.org\");",
            "w.postMessage(data, '*.example.org');",
            "w.postMessage(\"*\");",
            "w.postMessage(\"*\", origin);",
            "w.postMessage(data, { targetOrigin: origin });",
            "myPostMessage(data, '*'); postMessages(data, '*');",
            "// never postMessage(data, \"*\")",
            " * postMessage(…, \"*\") is refused (04 M4)",
            "const name = 'postMessage';",
        ] {
            assert_eq!(post_message_star_lines(code), Vec::<usize>::new(), "{code}");
        }
    }

    /// 04 M4: no `postMessage(…, "*")` anywhere under ui/. The ESLint rule's
    /// own fixture test is the one known file: the grep must find its
    /// snippets, which shows that it reads real files.
    #[test]
    fn m4_no_post_message_star() {
        let ui = crate::workspace_root().join("ui");
        let hits = scan_post_message_star(&ui).expect("scan ui/");
        let fixture = Path::new("tests").join("eslint-m4.test.ts");
        let (known, found): (Vec<_>, Vec<_>) = hits.into_iter().partition(|(p, _)| *p == fixture);
        let listed: Vec<String> = found
            .iter()
            .map(|(p, line)| format!("ui/{}:{line}", p.display()))
            .collect();
        assert!(
            listed.is_empty(),
            "postMessage to \"*\" (04 M4); use the MessageChannel port: {listed:?}"
        );
        assert!(
            known.len() >= 8,
            "the grep should find the ESLint fixture's snippets in ui/{}, found {known:?}",
            fixture.display()
        );
    }
}
