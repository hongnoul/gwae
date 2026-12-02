#![cfg(unix)]

use std::sync::atomic::{AtomicUsize, Ordering};

fn doctor(config_body: Option<&str>) -> String {
    doctor_with_agents(config_body, &[])
}

fn doctor_with_agents(config_body: Option<&str>, agents: &[&str]) -> String {
    static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "gwae-doctor-e2e-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("gwae")).expect("temp config dir");
    if let Some(body) = config_body {
        std::fs::write(dir.join("gwae/gwae.toml"), body).expect("write config");
    }
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_gwae"));
    cmd.arg("doctor")
        .env("XDG_CONFIG_HOME", &dir)
        .env("XDG_STATE_HOME", dir.join("state"));
    if !agents.is_empty() {
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("bin dir");
        for a in agents {
            let p = bin.join(a);
            std::fs::write(&p, "#!/bin/sh\nexit 0\n").expect("stub");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755))
                    .expect("chmod stub");
            }
        }
        cmd.env("PATH", format!("{}:/bin:/usr/bin", bin.display()));
    }
    let out = cmd.output().expect("run gwae doctor");
    assert!(out.status.success(), "doctor should exit cleanly");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn retired_theme_keys_do_not_break_doctor() {
    for body in [
        "theme = \"nord\"\n",
        "theme = \"tokyonight-storm\"\n",
        "[theme]\npreset = \"nord\"\n",
        "[theme]\naccent = \"#ff0000\"\n",
        "focus_color = \"#ff0000\"\n",
        "startup_panes = 2\n",
    ] {
        let out = doctor(Some(body));
        assert!(
            !out.contains("UNKNOWN") && !out.contains("INVALID"),
            "retired theme keys in {body:?} should be ignored; got:\n{out}"
        );
    }
}

#[test]
fn flags_a_config_file_that_is_being_ignored() {
    let out = doctor(Some("startup_panes = 2\nthis is not valid toml <<<\n"));
    assert!(
        out.contains("INVALID"),
        "a broken config must be reported as ignored; got:\n{out}"
    );
    assert!(
        out.contains("line 2"),
        "the parse error should locate the problem; got:\n{out}"
    );
}

#[test]
fn a_valid_config_is_never_reported_as_a_problem() {
    for body in ["startup_panes = 2\n", "focus_color = \"#ff0000\"\n"] {
        let out = doctor(Some(body));
        assert!(
            !out.contains("UNKNOWN") && !out.contains("INVALID"),
            "valid config {body:?} should be clean; got:\n{out}"
        );
    }
}

#[test]
fn doctor_has_no_agent_line() {
    for body in ["agent = \"sh\"\n", "startup_panes = 1\n"] {
        let out = doctor(Some(body));
        assert!(!out.contains("agent:"), "got:\n{out}");
    }
}

#[test]
fn doctor_reports_whether_input_latency_is_tuned() {
    let out = doctor(Some("input_poll_ms = 10\n"));
    assert!(out.contains("latency:"), "got:\n{out}");
    assert!(
        !out.contains("input_poll_ms"),
        "retired knob must not be flagged; got:\n{out}"
    );
}
