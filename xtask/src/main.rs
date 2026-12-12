//! Build and check tasks for the Camilla workspace (01 §1.2, phase 00 task 4).
//!
//! `cargo xtask ci` runs the local CI suite in order and stops at the first
//! failure. Later phases add `build-wasm`, `check-imports`, `conformance`,
//! `dist` and `test-modules`.
//!
//! Std only: no dependencies until one is approved (04 M21).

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
/// (M21: `--locked` everywhere).
fn ci_steps(cargo: &OsString) -> Vec<Step> {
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
    "usage: cargo xtask <task>\n\ntasks:\n  ci    fmt, clippy, test and the annotation oracle; stops at the first failure"
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut err = io::stderr();
    match args.first().map(String::as_str) {
        Some("ci") => {
            let cargo = env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
            let root = workspace_root();
            match run_steps(&ci_steps(&cargo), |step| run_process(&root, step)) {
                Ok(()) => {
                    let _ = writeln!(err, "xtask: ci passed");
                    ExitCode::SUCCESS
                }
                Err(failure) => {
                    let _ = writeln!(err, "xtask: ci failed: {failure:?}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            let _ = writeln!(err, "{}", usage());
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_steps_run_in_documented_order() {
        let steps = ci_steps(&OsString::from("cargo"));
        let names: Vec<_> = steps.iter().map(|s| s.name).collect();
        assert_eq!(names, ["fmt", "clippy", "test", "annotation-oracle"]);
    }

    #[test]
    fn m21_cargo_steps_are_locked() {
        for step in ci_steps(&OsString::from("cargo")) {
            if matches!(step.name, "clippy" | "test") {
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
        let steps = ci_steps(&OsString::from("cargo"));
        let clippy = steps
            .iter()
            .find(|s| s.name == "clippy")
            .expect("clippy step");
        assert!(clippy.args.ends_with(&["--", "-D", "warnings"]));
    }

    #[test]
    fn oracle_runs_python_isolated() {
        let steps = ci_steps(&OsString::from("cargo"));
        let oracle = steps.last().expect("oracle step");
        assert_eq!(oracle.program, OsString::from("python3"));
        assert_eq!(oracle.args.first(), Some(&"-I"));
    }

    #[test]
    fn stops_at_first_failure() {
        let steps = ci_steps(&OsString::from("cargo"));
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
        let steps = ci_steps(&OsString::from("cargo"));
        let mut ran = 0;
        let result = run_steps(&steps, |_| {
            ran += 1;
            Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
        });
        assert_eq!(ran, 1);
        assert!(matches!(result, Err(Failure::Spawn { step: "fmt", .. })));
    }

    #[test]
    fn all_steps_pass() {
        let steps = ci_steps(&OsString::from("cargo"));
        assert_eq!(run_steps(&steps, |_| Ok((true, Some(0)))), Ok(()));
    }
}
