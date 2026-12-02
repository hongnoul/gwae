#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

fn sandbox() -> PathBuf {
    static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "gwae-update-e2e-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("config/gwae")).expect("config dir");
    std::fs::create_dir_all(dir.join("state/gwae")).expect("state dir");
    dir
}

fn run(dir: &Path, config: Option<&str>, args: &[&str]) -> (String, String, i32) {
    if let Some(body) = config {
        std::fs::write(dir.join("config/gwae/gwae.toml"), body).expect("write config");
    }
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_gwae"))
        .args(args)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .output()
        .expect("run gwae");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

#[test]
fn doctor_reports_how_this_binary_would_upgrade() {
    let dir = sandbox();
    let (out, _, code) = run(&dir, None, &["doctor"]);
    assert_eq!(code, 0, "doctor should exit cleanly");
    let line = out
        .lines()
        .find(|l| l.trim_start().starts_with("updates:"))
        .unwrap_or_else(|| panic!("doctor has no updates line:\n{out}"));
    assert!(line.contains("source"), "{line}");
    assert!(
        line.contains("git pull") || line.contains("make install"),
        "a binary built in a checkout must be told to rebuild, got: {line}"
    );
    assert!(
        line.contains("`gwae upgrade` ->"),
        "the route must be named, got: {line}"
    );
}

#[test]
fn doctor_says_when_the_check_is_switched_off() {
    let dir = sandbox();
    let (on, _, _) = run(&dir, Some("[update]\ncheck = true\n"), &["doctor"]);
    assert!(on.contains("checks daily"), "{on}");
    let (off, _, _) = run(&dir, Some("[update]\ncheck = false\n"), &["doctor"]);
    assert!(off.contains("check off"), "{off}");
    assert!(!off.contains("checks daily"), "{off}");
}

#[test]
fn a_pinned_source_is_used_and_shown_as_a_fact_not_a_guess() {
    let dir = sandbox();
    let (out, _, _) = run(&dir, Some("[update]\nsource = \"brew\"\n"), &["doctor"]);
    let line = out
        .lines()
        .find(|l| l.trim_start().starts_with("updates:"))
        .expect("updates line");
    assert!(line.contains("brew (from config)"), "{line}");
    assert!(line.contains("brew upgrade gwae"), "{line}");
    assert!(
        !line.contains("detected from path"),
        "config must not be described as detection: {line}"
    );
}

#[test]
fn a_misspelled_source_is_reported_rather_than_silently_obeyed() {
    let dir = sandbox();
    let (out, _, code) = run(&dir, Some("[update]\nsource = \"homebrü\"\n"), &["doctor"]);
    assert_eq!(code, 0, "a bad key must not break doctor");
    let line = out
        .lines()
        .find(|l| l.trim_start().starts_with("updates:"))
        .expect("updates line");
    assert!(line.contains("INVALID"), "{line}");
    assert!(
        line.contains("brew"),
        "the valid names must be listed: {line}"
    );
}

#[test]
fn an_install_receipt_decides_the_route_over_the_path() {
    let dir = sandbox();
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_gwae"));
    let bin_dir = exe.parent().expect("bin dir");
    std::fs::write(
        dir.join("state/gwae/install.toml"),
        format!(
            "source = \"install.sh\"\ndir = {:?}\nversion = \"0.0.1\"\n",
            bin_dir
        ),
    )
    .expect("write receipt");
    let (out, _, _) = run(&dir, None, &["doctor"]);
    let line = out
        .lines()
        .find(|l| l.trim_start().starts_with("updates:"))
        .expect("updates line");
    assert!(
        line.contains("install.sh (from install receipt)"),
        "the receipt must beat the target/ path heuristic: {line}"
    );
    assert!(
        line.contains("re-run the installer"),
        "curl route upgrades by re-running the installer: {line}"
    );
}

#[test]
fn a_receipt_pointing_somewhere_else_does_not_speak_for_this_binary() {
    let dir = sandbox();
    std::fs::write(
        dir.join("state/gwae/install.toml"),
        "source = \"install.sh\"\ndir = \"/somewhere/else/bin\"\nversion = \"0.0.1\"\n",
    )
    .expect("write receipt");
    let (out, _, _) = run(&dir, None, &["doctor"]);
    let line = out
        .lines()
        .find(|l| l.trim_start().starts_with("updates:"))
        .expect("updates line");
    assert!(
        line.contains("detected from path"),
        "a stale receipt must be ignored, got: {line}"
    );
    assert!(
        line.contains("/somewhere/else/bin"),
        "the ignored receipt must be named, got: {line}"
    );
}

#[test]
fn upgrade_names_the_receipt_it_is_ignoring() {
    let dir = sandbox();
    std::fs::write(
        dir.join("state/gwae/install.toml"),
        "source = \"install.sh\"\ndir = \"/somewhere/else/bin\"\nversion = \"0.0.1\"\n",
    )
    .expect("write receipt");
    let (out, _, code) = run(&dir, Some("[update]\nsource = \"unknown\"\n"), &["upgrade"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("will not guess"), "must still refuse: {out}");
    assert!(
        out.contains("/somewhere/else/bin"),
        "the refusal must name the ignored receipt: {out}"
    );
}

#[test]
fn upgrade_check_never_runs_an_upgrade_command() {
    let dir = sandbox();
    let (out, err, code) = run(&dir, Some("[update]\nsource = \"nix\"\n"), &["upgrade"]);
    assert!(
        code == 0 || code == 1,
        "check exits cleanly or reports it could not reach github, got {code}: {err}"
    );
    assert!(out.contains("source:  nix"), "{out}");
    assert!(
        out.contains("nix flake update") || out.contains("nix profile upgrade"),
        "a Nix install must be handed to Nix: {out}"
    );
    assert!(
        !out.contains("upgraded."),
        "check mode must never report having upgraded: {out}"
    );
}

#[test]
fn upgrade_refuses_to_guess_when_it_cannot_tell() {
    let dir = sandbox();
    let (out, _, code) = run(&dir, Some("[update]\nsource = \"unknown\"\n"), &["upgrade"]);
    assert_eq!(code, 1, "an unresolvable route is a failure, not a no-op");
    assert!(
        out.contains("will not guess") || out.contains("latest:  unknown"),
        "{out}"
    );
}

#[test]
fn the_env_kill_switch_is_visible_in_doctor() {
    let dir = sandbox();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_gwae"))
        .arg("doctor")
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("GWAE_NO_UPDATE_CHECK", "1")
        .output()
        .expect("run gwae doctor");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("check off (env)"),
        "the kill switch must be visible, not silent:\n{text}"
    );
}

#[test]
fn update_is_accepted_as_an_alias_for_upgrade() {
    let dir = sandbox();
    let (out, _, _) = run(&dir, Some("[update]\nsource = \"nix\"\n"), &["update"]);
    assert!(out.contains("source:  nix"), "{out}");
}

fn run_with_fake_release(
    dir: &Path,
    config: &str,
    latest: &str,
    args: &[&str],
) -> (String, String, i32) {
    let fakebin = dir.join("fakebin");
    std::fs::create_dir_all(&fakebin).expect("fakebin");
    for tool in ["brew", "cargo"] {
        let p = fakebin.join(tool);
        std::fs::write(&p, format!("#!/bin/sh\necho RAN-{tool} \"$@\"\n")).expect("stub");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
    }
    std::fs::write(dir.join("config/gwae/gwae.toml"), config).expect("write config");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_gwae"))
        .args(args)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("GWAE_UPDATE_LATEST", latest)
        .env("PATH", format!("{}:/usr/bin:/bin", fakebin.display()))
        .output()
        .expect("run gwae");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

#[test]
fn with_a_newer_release_check_mode_still_runs_nothing() {
    let dir = sandbox();
    let (out, _, code) = run_with_fake_release(
        &dir,
        "[update]\nsource = \"brew\"\n",
        "99.0.0",
        &["upgrade"],
    );
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("99.0.0"), "the new version is reported: {out}");
    assert!(out.contains("brew upgrade gwae"), "{out}");
    assert!(
        !out.contains("RAN-brew"),
        "check mode executed the upgrade: {out}"
    );
    assert!(!out.contains("upgraded."), "{out}");
}

#[test]
fn with_a_newer_release_upgrade_prints_but_never_runs_the_command() {
    let dir = sandbox();
    let (out, err, code) = run_with_fake_release(
        &dir,
        "[update]\nsource = \"brew\"\n",
        "99.0.0",
        &["upgrade"],
    );
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(
        out.contains("brew upgrade gwae"),
        "prints the command: {out}"
    );
    assert!(
        !out.contains("RAN-brew"),
        "must never execute the upgrade: {out}"
    );
    assert!(!out.contains("upgraded."), "{out}");
    assert!(!out.contains("RAN-cargo"), "{out}");
}

#[test]
fn with_a_newer_release_a_managed_install_is_still_never_touched() {
    let dir = sandbox();
    let (out, _, code) =
        run_with_fake_release(&dir, "[update]\nsource = \"nix\"\n", "99.0.0", &["upgrade"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        !out.contains("RAN-"),
        "a Nix install must never be upgraded by gwae: {out}"
    );
    assert!(out.contains("managed elsewhere"), "{out}");
    assert!(out.contains("nix"), "{out}");
}

#[test]
fn a_cargo_install_is_upgraded_with_locked_and_force() {
    let dir = sandbox();
    let (out, _, code) = run_with_fake_release(
        &dir,
        "[update]\nsource = \"cargo\"\n",
        "99.0.0",
        &["upgrade"],
    );
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("cargo install gwae --locked --force"),
        "prints the command: {out}"
    );
    assert!(!out.contains("RAN-cargo"), "must never execute: {out}");
}

#[test]
fn the_check_writes_a_cache_so_the_next_session_stays_quiet() {
    let dir = sandbox();
    let (_, _, _) =
        run_with_fake_release(&dir, "[update]\nsource = \"nix\"\n", "99.0.0", &["upgrade"]);
    let cache = std::fs::read_to_string(dir.join("state/gwae/update.toml"))
        .expect("the check must record what it found");
    assert!(cache.contains("99.0.0"), "{cache}");
    assert!(cache.contains("last_check"), "{cache}");
    let (out, _, _) = run(&dir, None, &["doctor"]);
    assert!(
        out.contains("99.0.0 available"),
        "doctor must report the cached finding:\n{out}"
    );
}

#[test]
#[cfg(unix)]
fn a_running_session_performs_the_check_and_writes_the_cache() {
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};
    use std::io::Read;
    use std::time::Duration;

    let dir = sandbox();
    std::fs::write(
        dir.join("config/gwae/gwae.toml"),
        "[update]\ncheck = true\nsource = \"brew\"\n",
    )
    .expect("write config");

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("openpty");
    let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_gwae"));
    cmd.env("XDG_CONFIG_HOME", dir.join("config"));
    cmd.env("XDG_STATE_HOME", dir.join("state"));
    cmd.env("TERM", "xterm-256color");
    cmd.env("GWAE_UPDATE_LATEST", "99.0.0");
    cmd.arg("run");
    cmd.arg("sleep 60");
    cmd.env("GWAE_NO_CONTROL", "1");
    let mut child = pair.slave.spawn_command(cmd).expect("spawn gwae");
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().expect("reader");
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    let cache_path = dir.join("state/gwae/update.toml");
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        let _ = rx.recv_timeout(Duration::from_millis(250));
        if std::fs::read_to_string(&cache_path).is_ok_and(|c| c.contains("99.0.0")) {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();

    let cache = std::fs::read_to_string(&cache_path)
        .expect("a running session must record what the check found");
    assert!(cache.contains("99.0.0"), "{cache}");
    let (out, _, _) = run(&dir, None, &["doctor"]);
    assert!(
        out.contains("99.0.0 available"),
        "doctor must report the session's cached finding:\n{out}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
