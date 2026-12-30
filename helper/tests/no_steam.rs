//! Runs the real helper where it cannot reach Steam: bubblewrap with its own processes, IPC and network, no home
//! folder (so no steamclient.so) and an empty /run and /tmp. Never run it here without that sandbox: it would use
//! the account of whoever is logged in. Skipped where bubblewrap is missing or may not make a sandbox.
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

fn sandbox() -> Command {
    let mut command = Command::new("bwrap");
    command
        .args(["--unshare-all", "--die-with-parent", "--new-session", "--clearenv"])
        .args(["--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin"])
        .args(["--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64"])
        .args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run"])
        .args(["--setenv", "HOME", "/nonexistent"]);
    command
}

/// The helper in the sandbox, or None where there is no sandbox to be had
fn helper(args: &[&str]) -> Option<Child> {
    // cargo puts the build folder of libsteam_api.so on the library path
    let library = std::env::var_os("LD_LIBRARY_PATH")
        .and_then(|paths| std::env::split_paths(&paths).map(|path| path.join("libsteam_api.so")).find(|path| path.is_file()));
    let usable = sandbox().arg("/usr/bin/true").output().is_ok_and(|output| output.status.success());
    let (Some(library), true) = (library, usable) else {
        eprintln!("skipped: no bubblewrap sandbox or no libsteam_api.so");
        return None;
    };
    let binary = PathBuf::from(env!("CARGO_BIN_EXE_ricelin-steam"));
    let child = sandbox()
        .arg("--ro-bind").arg(binary).arg("/app/ricelin-steam")
        .arg("--ro-bind").arg(library).arg("/app/libsteam_api.so")
        .arg("/app/ricelin-steam")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    Some(child)
}

/// Waits for the helper to end by itself; stdin stays open meanwhile
fn finish(mut child: Child) -> Output {
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("the helper is still running");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    child.stdout.take().unwrap().read_to_end(&mut stdout).unwrap();
    child.stderr.take().unwrap().read_to_end(&mut stderr).unwrap();
    Output { status, stdout, stderr }
}

#[test]
fn session_reports_missing_steam_and_ends() {
    let Some(child) = helper(&["session"]) else { return };
    let output = finish(child);
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(1), "{text} {}", String::from_utf8_lossy(&output.stderr));
    let events: Vec<serde_json::Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(events.len(), 1, "{text}");
    assert_eq!(events[0]["event"], "error");
    assert!(events[0]["message"].as_str().unwrap().starts_with("Steam is not running"), "{text}");
}

#[test]
fn search_reports_missing_steam_and_ends() {
    let Some(child) = helper(&["search", "not json"]) else { return };
    let output = finish(child);
    assert_eq!(output.status.code(), Some(1));
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(answer["error"].as_str().unwrap().starts_with("Steam is not running"), "{answer}");
}

#[test]
fn no_usable_id_is_a_usage_error() {
    for args in [&["-5"][..], &["1.5"], &["unsub", "abc"], &[]] {
        let Some(child) = helper(args) else { return };
        let output = finish(child);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("usage: "));
    }
}
