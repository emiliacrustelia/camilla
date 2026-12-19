//! Build and check tasks for the Camilla workspace (01 §1.2, phase 00 task 4,
//! phase 06 task 3).
//!
//! - `cargo xtask ci` runs the local CI suite in order and stops at the first
//!   failure.
//! - `cargo xtask build-wasm [--verify-reproducible]` builds
//!   `target/render-core.wasm` ([`build_wasm`]).
//! - `cargo xtask check-imports [path]` fails unless the component imports
//!   nothing and holds no relaxed-SIMD instruction ([`check_imports`];
//!   DEC-16, S05).
//! - `cargo xtask test-modules [--build-only | --install <dir>]` builds the
//!   test modules and their packages into `target/test-modules/` and runs
//!   the module host's tests against them, or installs the packages into
//!   the data folder `<dir>` ([`test_modules`], phases 07 and 13).
//! - `cargo xtask conformance` builds `target/render-core.wasm` and runs the
//!   annotation conformance suite against it and against native
//!   render-core, which must agree byte for byte ([`CONFORMANCE_TEST`];
//!   AN6, spec §5.8, phase 08).
//! - `cargo xtask transpile [component.wasm [out-dir]]` writes a
//!   component's browser glue (default `target/render-core.wasm` into
//!   `target/glue/<component-sha256>/`) with the editor's own transpile
//!   function ([`transpile`]; 01 §1.3, phase 15 decision D).
//! - `cargo xtask ui [--native] <task>` runs pnpm for the `ui/` workspace
//!   in a pinned container ([`ui`]; 04 M21, phase 15).
//!
//! `target/` above means the target folder: `CARGO_TARGET_DIR`, read from
//! the root when relative, else `<root>/target` ([`target_dir`]; phase 14
//! decision N). `crates/camilla/build.rs` and the tests that read
//! these artifacts include the same file, so they follow the same rule.
//!
//! A later phase adds `dist`. Dependencies (04 M21,
//! approved for phase 06): `sha2`, `wasmparser`, `wit-component`; and the
//! workspace's own `model`, to read test module manifests (phase 07), and
//! `module-host`, for `transpile` (phase 15 decision B).

mod build_wasm;
mod check_imports;
mod sitemod;
mod target_dir;
mod test_modules;
mod transpile;
mod ui;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// One step of a task: a program and its arguments, run from the workspace root.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    name: &'static str,
    program: OsString,
    args: Vec<&'static str>,
}

/// The `ci` steps, in the order CLAUDE.md "Testing and verification" lists them
/// (M21: `--locked` everywhere). `xtask` is this program: the wasm steps
/// run it again, so each one is a separate, named step. The wasm artifacts
/// are built before `test`, because tests that need `target/render-core.wasm`
/// or `target/test-modules/` fail when they are missing (phase 07 decision G).
fn ci_steps(cargo: &OsString, xtask: &OsString) -> Vec<Step> {
    vec![
        Step {
            name: "fmt",
            program: cargo.clone(),
            args: vec!["fmt", "--all", "--check"],
        },
        Step {
            name: "clippy",
            program: cargo.clone(),
            args: vec![
                "clippy",
                "--workspace",
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
        },
        // The fuzz target builds (04 T4.6; phase 08 decision F). It lives
        // outside the workspace, with its own lockfile; running it is phase
        // 30's nightly job.
        Step {
            name: "fuzz-check",
            program: cargo.clone(),
            args: vec!["check", "--manifest-path", "fuzz/Cargo.toml", "--locked"],
        },
        Step {
            name: "build-wasm",
            program: xtask.clone(),
            args: vec!["build-wasm"],
        },
        Step {
            name: "check-imports",
            program: xtask.clone(),
            args: vec!["check-imports"],
        },
        Step {
            name: "test-modules",
            program: xtask.clone(),
            args: vec!["test-modules", "--build-only"],
        },
        Step {
            name: "test",
            program: cargo.clone(),
            args: vec!["test", "--workspace", "--locked"],
        },
        Step {
            name: "annotation-oracle",
            program: OsString::from("python3"),
            args: vec!["-I", "planning/design/annotation_ref/annref.py", "test"],
        },
    ]
}

/// A task and its options, from the command line.
#[derive(Debug, PartialEq, Eq)]
enum Task {
    /// `ci`.
    Ci,
    /// `build-wasm [--verify-reproducible]`.
    BuildWasm { verify_reproducible: bool },
    /// `check-imports [path]`; `None` is `target/render-core.wasm`.
    CheckImports { path: Option<PathBuf> },
    /// `test-modules [--build-only | --install <dir>]`.
    TestModules { after: test_modules::After },
    /// `conformance`.
    Conformance,
    /// `transpile [component.wasm [out-dir]]`; `None` is
    /// `target/render-core.wasm`, and `target/glue/<sha256>/`.
    Transpile {
        component: Option<PathBuf>,
        out: Option<PathBuf>,
    },
    /// `ui [--native] <task>`.
    Ui(ui::UiArgs),
}

/// The cargo arguments of `conformance` after `build-wasm`: the wasm
/// conformance test, which also runs the native backend and compares the
/// two (AN6, spec §5.8; M21: `--locked`). `--nocapture` shows the per-case
/// lines, the coverage matrix and the summary.
const CONFORMANCE_TEST: [&str; 8] = [
    "test",
    "-p",
    "module-host",
    "--test",
    "conformance_wasm",
    "--locked",
    "--",
    "--nocapture",
];

/// Parses the arguments after `cargo xtask`.
fn parse_args(args: &[String]) -> Result<Task, String> {
    let (task, rest) = args.split_first().ok_or("no task given")?;
    match task.as_str() {
        "ci" => match rest {
            [] => Ok(Task::Ci),
            [extra, ..] => Err(format!("ci takes no arguments, got {extra:?}")),
        },
        "build-wasm" => match rest {
            [] => Ok(Task::BuildWasm {
                verify_reproducible: false,
            }),
            [flag] if flag == "--verify-reproducible" => Ok(Task::BuildWasm {
                verify_reproducible: true,
            }),
            [extra, ..] => Err(format!("build-wasm: unexpected argument {extra:?}")),
        },
        "check-imports" => match rest {
            [] => Ok(Task::CheckImports { path: None }),
            [path] if !path.starts_with('-') => Ok(Task::CheckImports {
                path: Some(PathBuf::from(path)),
            }),
            [extra, ..] => Err(format!("check-imports: unexpected argument {extra:?}")),
        },
        "test-modules" => match rest {
            [] => Ok(Task::TestModules {
                after: test_modules::After::Test,
            }),
            [flag] if flag == "--build-only" => Ok(Task::TestModules {
                after: test_modules::After::Nothing,
            }),
            [flag, dir] if flag == "--install" && !dir.starts_with('-') => Ok(Task::TestModules {
                after: test_modules::After::Install(PathBuf::from(dir)),
            }),
            [extra, ..] => Err(format!("test-modules: unexpected argument {extra:?}")),
        },
        "conformance" => match rest {
            [] => Ok(Task::Conformance),
            [extra, ..] => Err(format!("conformance takes no arguments, got {extra:?}")),
        },
        "transpile" => {
            if let Some(flag) = rest.iter().find(|a| a.starts_with('-')) {
                return Err(format!("transpile: unexpected argument {flag:?}"));
            }
            match rest {
                [] => Ok(Task::Transpile {
                    component: None,
                    out: None,
                }),
                [component] => Ok(Task::Transpile {
                    component: Some(PathBuf::from(component)),
                    out: None,
                }),
                [component, out] => Ok(Task::Transpile {
                    component: Some(PathBuf::from(component)),
                    out: Some(PathBuf::from(out)),
                }),
                [_, _, extra, ..] => Err(format!("transpile: unexpected argument {extra:?}")),
            }
        }
        "ui" => ui::parse(rest).map(Task::Ui),
        other => Err(format!("unknown task {other:?}")),
    }
}

/// Why a task stopped.
#[derive(Debug, PartialEq, Eq)]
enum Failure {
    /// The step ran and exited unsuccessfully (exit code, if any).
    Failed {
        step: &'static str,
        code: Option<i32>,
    },
    /// The step could not be started.
    Spawn { step: &'static str, error: String },
}

/// Runs `steps` in order with `run`, stopping at the first failure.
/// `run` returns `Ok(success)` or a spawn error.
fn run_steps<F>(steps: &[Step], mut run: F) -> Result<(), Failure>
where
    F: FnMut(&Step) -> Result<(bool, Option<i32>), io::Error>,
{
    for step in steps {
        match run(step) {
            Ok((true, _)) => {}
            Ok((false, code)) => {
                return Err(Failure::Failed {
                    step: step.name,
                    code,
                });
            }
            Err(error) => {
                return Err(Failure::Spawn {
                    step: step.name,
                    error: error.to_string(),
                });
            }
        }
    }
    Ok(())
}

/// The workspace root: the parent of this crate's manifest directory.
fn workspace_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest.parent().unwrap_or(manifest).to_path_buf()
}

fn run_process(root: &Path, step: &Step) -> Result<(bool, Option<i32>), io::Error> {
    let mut err = io::stderr();
    // A failed write to stderr is not a reason to stop the task.
    let _ = writeln!(
        err,
        "xtask: [{}] {:?} {}",
        step.name,
        step.program,
        step.args.join(" ")
    );
    let status = Command::new(&step.program)
        .args(&step.args)
        .current_dir(root)
        .status()?;
    Ok((status.success(), status.code()))
}

fn usage() -> &'static str {
    "usage: cargo xtask <task>\n\n\
     tasks:\n  \
     ci                                    fmt, clippy, build-wasm, check-imports, test-modules\n                                        \
     --build-only, test and the annotation oracle; stops at\n                                        \
     the first failure\n  \
     build-wasm [--verify-reproducible]    build target/render-core.wasm; with the flag, build\n                                        \
     twice from scratch and require identical bytes\n  \
     check-imports [path]                  fail unless the component (default\n                                        \
     target/render-core.wasm) imports nothing and holds no\n                                        \
     relaxed-SIMD instruction\n  \
     test-modules [--build-only]           build tests/modules/* into target/test-modules/;\n                                        \
     without the flag, also build render-core.wasm and run\n                                        \
     cargo test -p module-host --test modules\n  \
     conformance                           build render-core.wasm, then run the annotation\n                                        \
     conformance suite against it and native render-core\n                                        \
     (cargo test -p module-host --test conformance_wasm)\n  \
     transpile [component.wasm [out-dir]]  write the component's browser glue (default\n                                        \
     target/render-core.wasm) into out-dir (default\n                                        \
     target/glue/<component-sha256>/), as the editor makes it\n  \
     ui [--native] <task>                  run pnpm for ui/ in the pinned container (docs/dev/ui.md):\n                                        \
     install [--frozen], lint, typecheck, test, build,\n                                        \
     check-m21, exec -- <command...>,\n                                        \
     e2e [--camilla <linux binary>] [-- <playwright args...>]"
}

/// The target folder ([`target_dir::target_dir`]).
fn target(root: &Path) -> PathBuf {
    target_dir::target_dir(root, env::var_os("CARGO_TARGET_DIR"))
}

/// This machine's paths for `build-wasm`. The sysroot comes from the
/// toolchain `rust-toolchain.toml` pins; without it, the build still runs
/// and the path scan still guards the artifact.
fn machine(root: PathBuf, cargo: OsString) -> build_wasm::Machine {
    let target = target(&root);
    let var = |name: &str| {
        env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let (home, profile) = (var("HOME"), var("USERPROFILE"));
    // Cargo's own default home: `USERPROFILE` on Windows, where `HOME` may
    // be a POSIX-style path from Git Bash; `HOME` elsewhere.
    let default_home = if cfg!(windows) {
        profile.clone().or_else(|| home.clone())
    } else {
        home.clone().or_else(|| profile.clone())
    };
    let cargo_home = var("CARGO_HOME").or_else(|| default_home.map(|h| h.join(".cargo")));
    let mut homes: Vec<PathBuf> = Vec::new();
    for h in [home, profile].into_iter().flatten() {
        if !homes.contains(&h) {
            homes.push(h);
        }
    }
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    let sysroot = Command::new(rustc)
        .args(["--print", "sysroot"])
        .current_dir(&root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| p.is_absolute());
    build_wasm::Machine {
        root,
        cargo,
        cargo_home,
        homes,
        sysroot,
        target,
    }
}

fn run_task(task: Task) -> Result<(), String> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    let root = workspace_root();
    match task {
        Task::Ci => {
            let xtask = env::current_exe()
                .map_err(|e| format!("cannot find the xtask binary: {e}"))?
                .into_os_string();
            run_steps(&ci_steps(&cargo, &xtask), |step| run_process(&root, step))
                .map_err(|failure| format!("ci failed: {failure:?}"))
        }
        Task::BuildWasm {
            verify_reproducible,
        } => build_wasm::run(&machine(root, cargo), verify_reproducible),
        Task::CheckImports { path } => match path {
            Some(path) => {
                let shown = path.display().to_string();
                check_imports::run(&path, &shown)
            }
            None => check_imports::run(
                &target(&root).join(build_wasm::COMPONENT_FILE),
                &format!("target/{}", build_wasm::COMPONENT_FILE),
            ),
        },
        Task::TestModules { after } => test_modules::run(&machine(root, cargo), &after),
        Task::Transpile { component, out } => {
            let target = target(&root);
            let component = component.unwrap_or_else(|| target.join(build_wasm::COMPONENT_FILE));
            let (out, glue) = transpile::run(&component, out.as_deref(), &target)?;
            let _ = write!(
                io::stderr(),
                "{}",
                transpile::summary(&component, &out, &glue)
            );
            Ok(())
        }
        Task::Conformance => {
            build_wasm::run(&machine(root.clone(), cargo.clone()), false)?;
            let step = Step {
                name: "conformance",
                program: cargo,
                args: CONFORMANCE_TEST.to_vec(),
            };
            match run_process(&root, &step) {
                Ok((true, _)) => Ok(()),
                Ok((false, code)) => Err(format!(
                    "the conformance suite failed (exit code {code:?}); \
                     its output lists every failing case and check"
                )),
                Err(e) => Err(format!("cannot run cargo: {e}")),
            }
        }
        Task::Ui(args) => ui::run(&root, &target(&root), &args),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut err = io::stderr();
    let task = match parse_args(&args) {
        Ok(task) => task,
        Err(e) => {
            let _ = writeln!(err, "xtask: {e}\n\n{}", usage());
            return ExitCode::from(2);
        }
    };
    let name = match task {
        Task::Ci => "ci",
        Task::BuildWasm { .. } => "build-wasm",
        Task::CheckImports { .. } => "check-imports",
        Task::TestModules { .. } => "test-modules",
        Task::Conformance => "conformance",
        Task::Transpile { .. } => "transpile",
        Task::Ui(_) => "ui",
    };
    match run_task(task) {
        Ok(()) => {
            let _ = writeln!(err, "xtask: {name} passed");
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "xtask: {name} failed: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_steps_run_in_documented_order() {
        let steps = ci_steps(&OsString::from("cargo"), &OsString::from("xtask"));
        let names: Vec<_> = steps.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "fmt",
                "clippy",
                "fuzz-check",
                "build-wasm",
                "check-imports",
                "test-modules",
                "test",
                "annotation-oracle"
            ]
        );
    }

    #[test]
    fn m21_cargo_steps_are_locked() {
        for step in ci_steps(&OsString::from("cargo"), &OsString::from("xtask")) {
            if matches!(step.name, "clippy" | "fuzz-check" | "test") {
                assert!(
                    step.args.contains(&"--locked"),
                    "{} lacks --locked",
                    step.name
                );
            }
        }
    }

    #[test]
    fn clippy_denies_warnings() {
        let steps = ci_steps(&OsString::from("cargo"), &OsString::from("xtask"));
        let clippy = steps
            .iter()
            .find(|s| s.name == "clippy")
            .expect("clippy step");
        assert!(clippy.args.ends_with(&["--", "-D", "warnings"]));
    }

    #[test]
    fn oracle_runs_python_isolated() {
        let steps = ci_steps(&OsString::from("cargo"), &OsString::from("xtask"));
        let oracle = steps.last().expect("oracle step");
        assert_eq!(oracle.program, OsString::from("python3"));
        assert_eq!(oracle.args.first(), Some(&"-I"));
    }

    #[test]
    fn stops_at_first_failure() {
        let steps = ci_steps(&OsString::from("cargo"), &OsString::from("xtask"));
        let mut ran = Vec::new();
        let result = run_steps(&steps, |step| {
            ran.push(step.name);
            Ok((step.name != "clippy", Some(101)))
        });
        assert_eq!(ran, ["fmt", "clippy"]);
        assert_eq!(
            result,
            Err(Failure::Failed {
                step: "clippy",
                code: Some(101)
            })
        );
    }

    #[test]
    fn spawn_error_stops_the_run() {
        let steps = ci_steps(&OsString::from("cargo"), &OsString::from("xtask"));
        let mut ran = 0;
        let result = run_steps(&steps, |_| {
            ran += 1;
            Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
        });
        assert_eq!(ran, 1);
        assert!(matches!(result, Err(Failure::Spawn { step: "fmt", .. })));
    }

    #[test]
    fn wasm_steps_rerun_xtask() {
        let steps = ci_steps(&OsString::from("cargo"), &OsString::from("xtask"));
        for name in ["build-wasm", "check-imports"] {
            let step = steps.iter().find(|s| s.name == name).expect("wasm step");
            assert_eq!(step.program, OsString::from("xtask"));
            assert_eq!(step.args, [name]);
        }
        let step = steps
            .iter()
            .find(|s| s.name == "test-modules")
            .expect("test-modules step");
        assert_eq!(step.program, OsString::from("xtask"));
        assert_eq!(step.args, ["test-modules", "--build-only"]);
    }

    /// Phase 07 decision G: tests that need the wasm artifacts fail when
    /// they are missing, so `ci` builds them first.
    #[test]
    fn wasm_artifacts_are_built_before_test() {
        let steps = ci_steps(&OsString::from("cargo"), &OsString::from("xtask"));
        let at = |name: &str| steps.iter().position(|s| s.name == name).expect("step");
        assert!(at("build-wasm") < at("test"));
        assert!(at("test-modules") < at("test"));
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_every_task() {
        assert_eq!(parse_args(&args(&["ci"])), Ok(Task::Ci));
        assert_eq!(
            parse_args(&args(&["build-wasm"])),
            Ok(Task::BuildWasm {
                verify_reproducible: false
            })
        );
        assert_eq!(
            parse_args(&args(&["build-wasm", "--verify-reproducible"])),
            Ok(Task::BuildWasm {
                verify_reproducible: true
            })
        );
        assert_eq!(
            parse_args(&args(&["check-imports"])),
            Ok(Task::CheckImports { path: None })
        );
        assert_eq!(
            parse_args(&args(&["check-imports", "x/y.wasm"])),
            Ok(Task::CheckImports {
                path: Some(PathBuf::from("x/y.wasm"))
            })
        );
        assert_eq!(
            parse_args(&args(&["test-modules"])),
            Ok(Task::TestModules {
                after: test_modules::After::Test
            })
        );
        assert_eq!(
            parse_args(&args(&["test-modules", "--build-only"])),
            Ok(Task::TestModules {
                after: test_modules::After::Nothing
            })
        );
        assert_eq!(
            parse_args(&args(&["test-modules", "--install", "target/fixture-data"])),
            Ok(Task::TestModules {
                after: test_modules::After::Install(PathBuf::from("target/fixture-data"))
            })
        );
        assert!(parse_args(&args(&["test-modules", "--install"])).is_err());
        assert!(parse_args(&args(&["test-modules", "--install", "--build-only"])).is_err());
        assert_eq!(parse_args(&args(&["conformance"])), Ok(Task::Conformance));
        assert_eq!(
            parse_args(&args(&["transpile"])),
            Ok(Task::Transpile {
                component: None,
                out: None
            })
        );
        assert_eq!(
            parse_args(&args(&["transpile", "a.wasm"])),
            Ok(Task::Transpile {
                component: Some(PathBuf::from("a.wasm")),
                out: None
            })
        );
        assert_eq!(
            parse_args(&args(&["transpile", "a.wasm", "out"])),
            Ok(Task::Transpile {
                component: Some(PathBuf::from("a.wasm")),
                out: Some(PathBuf::from("out"))
            })
        );
        assert!(usage().contains("transpile [component.wasm [out-dir]]"));
    }

    /// AN6, spec §5.8: `conformance` runs the wasm conformance test, which
    /// compares render-core.wasm with native render-core, locked (M21).
    #[test]
    fn an6_task_runs_the_wasm_conformance_suite_locked() {
        let (cargo, rest) = CONFORMANCE_TEST.split_at(6);
        assert_eq!(
            cargo,
            [
                "test",
                "-p",
                "module-host",
                "--test",
                "conformance_wasm",
                "--locked"
            ]
        );
        assert_eq!(rest, ["--", "--nocapture"]);
        assert!(usage().contains("conformance "));
    }

    #[test]
    fn refuses_bad_arguments() {
        for bad in [
            &[][..],
            &["nope"],
            &["ci", "extra"],
            &["build-wasm", "--verify"],
            &["build-wasm", "--verify-reproducible", "again"],
            &["check-imports", "--help"],
            &["check-imports", "a.wasm", "b.wasm"],
            &["test-modules", "--build"],
            &["test-modules", "--build-only", "extra"],
            &["conformance", "--native"],
            &["transpile", "--out", "x"],
            &["transpile", "a.wasm", "-o"],
            &["transpile", "a.wasm", "out", "extra"],
        ] {
            assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn all_steps_pass() {
        let steps = ci_steps(&OsString::from("cargo"), &OsString::from("xtask"));
        assert_eq!(run_steps(&steps, |_| Ok((true, Some(0)))), Ok(()));
    }
}
