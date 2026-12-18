//! End-to-end tests of the compiled `compacth5p` binary.
//! stdin is never a terminal here, so the interactive y/N prompt itself is not exercised;
//! the non-interactive path (exit 2 unless --force) is.

mod common;

use common::*;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn bin(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_compacth5p"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Copy the fixture into a fresh temp dir as `foo.h5p`.
fn setup() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("foo.h5p");
    std::fs::copy(fixture(), &file).unwrap();
    (dir, file)
}

fn dir_entries(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

// Note: running the binary with *no* arguments and *no* terminal means "double-clicked" and
// opens the GUI, so the no-arguments case is tested inside a pseudo-terminal (see below).
#[test]
fn help_prints_usage_and_structure() {
    let o = bin(&["--help".as_ref()]);
    assert_eq!(o.status.code(), Some(0));
    assert!(stdout(&o).contains("Usage:"));
    assert!(stdout(&o).contains("--gui"));
    assert_eq!(stdout(&o).matches("Expected .h5p structure").count(), 1);
}

#[test]
fn gui_conflicts_with_cli_options() {
    let o = bin(&["--gui".as_ref(), "-l".as_ref()]);
    assert_eq!(o.status.code(), Some(1));
}

#[test]
fn file_without_option_is_an_error() {
    let (_dir, file) = setup();
    let o = bin(&[file.as_os_str()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("At least one of -c/--content or -l/--libraries"));
}

#[test]
fn missing_file_is_an_error() {
    let o = bin(&["-l".as_ref(), "does-not-exist.h5p".as_ref()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("File not found"));
}

#[test]
fn unknown_option_is_exit_1() {
    let o = bin(&["--bogus".as_ref()]);
    assert_eq!(o.status.code(), Some(1));
}

#[test]
fn content_reports_duplicates() {
    let (_dir, file) = setup();
    let o = bin(&["-c".as_ref(), file.as_os_str()]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stdout(&o).contains("2 files could be removed as duplicates."));
    assert!(!stdout(&o).contains("libraries"));
}

#[test]
fn content_and_libraries_together() {
    let (_dir, file) = setup();
    let o = bin(&["-c".as_ref(), "-l".as_ref(), file.as_os_str()]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stdout(&o).contains("2 files could be removed as duplicates."));
    assert!(stdout(&o).contains("5 libraries have been removed."));
}

#[test]
fn libraries_default_output_name() {
    let (dir, file) = setup();
    let o = bin(&["-l".as_ref(), file.as_os_str()]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stdout(&o).contains("5 libraries have been removed."));
    assert!(stdout(&o).contains("% smaller"));

    let out = std::fs::read(dir.path().join("foo-compacted.h5p")).unwrap();
    assert_eq!(total_extra_field_bytes(&out), 0);
    // No temp files left behind.
    assert_eq!(dir_entries(dir.path()), ["foo-compacted.h5p", "foo.h5p"]);
}

#[cfg(unix)]
#[test]
fn new_output_gets_normal_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, file) = setup();
    assert_eq!(
        bin(&["-l".as_ref(), file.as_os_str()]).status.code(),
        Some(0)
    );
    let mode = std::fs::metadata(dir.path().join("foo-compacted.h5p"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o644);
}

#[test]
fn existing_output_without_force_exits_2_and_is_untouched() {
    let (dir, file) = setup();
    let out = dir.path().join("out.h5p");
    std::fs::write(&out, b"keep me").unwrap();
    let o = bin(&["-l".as_ref(), file.as_os_str(), out.as_os_str()]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("--force"));
    assert_eq!(std::fs::read(&out).unwrap(), b"keep me");
}

#[test]
fn force_overwrites_existing_output() {
    let (dir, file) = setup();
    let out = dir.path().join("out.h5p");
    std::fs::write(&out, b"old").unwrap();
    let o = bin(&[
        "-l".as_ref(),
        "-f".as_ref(),
        file.as_os_str(),
        out.as_os_str(),
    ]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(names(&std::fs::read(&out).unwrap()).contains(&"h5p.json".to_string()));
}

#[test]
fn output_may_be_the_input_file() {
    let (dir, file) = setup();
    let before = std::fs::metadata(&file).unwrap().len();
    let o = bin(&[
        "-l".as_ref(),
        "--force".as_ref(),
        file.as_os_str(),
        file.as_os_str(),
    ]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let after = std::fs::read(&file).unwrap();
    assert!((after.len() as u64) < before);
    assert!(names(&after).contains(&"h5p.json".to_string()));
    assert_eq!(dir_entries(dir.path()), ["foo.h5p"]);
}

#[test]
fn invalid_input_leaves_no_output_and_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("broken.h5p");
    std::fs::write(&file, b"this is not a zip").unwrap();
    let o = bin(&["-l".as_ref(), file.as_os_str()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("Error:"));
    assert_eq!(dir_entries(dir.path()), ["broken.h5p"]);
}

/// Run the binary inside a pseudo-terminal (util-linux `script`), so stdin is a terminal and
/// the y/N prompt appears. `answer` is typed into it. Returns (exit code, terminal output).
#[cfg(target_os = "linux")]
fn run_in_terminal(args: &str, answer: &str) -> Option<(Option<i32>, String)> {
    use std::io::Write;
    let cmd = format!("{} {args}", env!("CARGO_BIN_EXE_compacth5p"));
    let mut child = Command::new("script")
        .args(["-q", "-e", "-c", &cmd, "/dev/null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(answer.as_bytes())
        .unwrap();
    let o = child.wait_with_output().unwrap();
    Some((o.status.code(), stdout(&o)))
}

#[cfg(target_os = "linux")]
#[test]
fn interactive_prompt_no_keeps_file_and_exits_2() {
    let (dir, file) = setup();
    let out = dir.path().join("out.h5p");
    std::fs::write(&out, b"keep me").unwrap();
    let args = format!("-l '{}' '{}'", file.display(), out.display());
    let Some((code, text)) = run_in_terminal(&args, "n\n") else {
        eprintln!("skipped: `script` not available");
        return;
    };
    assert!(text.contains("Replace"), "{text}");
    assert!(text.contains("Aborted, output not written."), "{text}");
    assert_eq!(code, Some(2));
    assert_eq!(std::fs::read(&out).unwrap(), b"keep me");
}

#[cfg(target_os = "linux")]
#[test]
fn interactive_prompt_yes_overwrites() {
    let (dir, file) = setup();
    let out = dir.path().join("out.h5p");
    std::fs::write(&out, b"old").unwrap();
    let args = format!("-l '{}' '{}'", file.display(), out.display());
    let Some((code, text)) = run_in_terminal(&args, "y\n") else {
        eprintln!("skipped: `script` not available");
        return;
    };
    assert!(text.contains("Replace"), "{text}");
    assert_eq!(code, Some(0), "{text}");
    assert!(names(&std::fs::read(&out).unwrap()).contains(&"h5p.json".to_string()));
}

#[cfg(target_os = "linux")]
#[test]
fn no_arguments_in_a_terminal_prints_usage() {
    let Some((code, text)) = run_in_terminal("", "") else {
        eprintln!("skipped: `script` not available");
        return;
    };
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("Usage:"), "{text}");
    assert_eq!(text.matches("Expected .h5p structure").count(), 1);
}
