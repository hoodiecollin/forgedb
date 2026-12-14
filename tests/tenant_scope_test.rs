use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

const ROOT: &str = "var/db";

fn forgedb(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forgedb"))
        .current_dir(dir)
        .env("FORGEDB_HOME", dir.join(".forgedb-home"))
        .args(args)
        .output()
        .expect("run forgedb")
}

fn describe(out: &Output) -> String {
    format!(
        "status: {:?}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(dir: &Path, args: &[&str]) -> Output {
    let out = forgedb(dir, args);
    assert!(
        out.status.success(),
        "`forgedb {}` failed\n{}",
        args.join(" "),
        describe(&out)
    );
    out
}

fn project_with_tenants(tenants: &[&str]) -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    fs::write(
        dir.path().join("forgedb.toml"),
        format!("[tenant]\nroot = \"{ROOT}\"\n"),
    )
    .expect("write config");
    for tenant in tenants {
        ok(dir.path(), &["tenant", "create", tenant]);
    }
    dir
}

fn break_tenant(dir: &Path, tenant: &str) {
    fs::create_dir_all(dir.join(ROOT).join(tenant).join("model_without_manifest"))
        .expect("create model dir");
}

#[test]
fn tenant_flag_resolves_under_the_configured_tenant_root() {
    let project = project_with_tenants(&["acme"]);
    let dir = project.path();

    let stats = ok(dir, &["compact", "stats", "--tenant", "acme", "--json"]);
    let parsed: serde_json::Value =
        serde_json::from_slice(&stats.stdout).expect("single-tenant --json stays one stats object");
    assert!(parsed.get("models").is_some(), "{}", describe(&stats));

    let analyze = ok(dir, &["compact", "analyze", "--tenant", "acme"]);
    assert!(
        String::from_utf8_lossy(&analyze.stdout).contains("tenant acme (var/db/acme)"),
        "text output must name the tenant it is for\n{}",
        describe(&analyze)
    );

    ok(
        dir,
        &["backup", "create", "--tenant", "acme", "-o", "acme.forgebk"],
    );
    assert!(
        dir.join("acme.forgebk").is_file(),
        "backup create --tenant wrote no archive"
    );

    ok(
        dir,
        &["backup", "restore", "acme.forgebk", "--tenant", "copy"],
    );
    assert!(
        dir.join(ROOT).join("copy").is_dir(),
        "backup restore --tenant must restore into <[tenant].root>/<name>"
    );
    assert!(
        !dir.join("data").exists(),
        "nothing may touch ./data when a tenant is named"
    );
}

#[test]
fn tenant_flag_names_a_missing_tenant_instead_of_reading_an_empty_dir() {
    let project = project_with_tenants(&["acme"]);
    let out = forgedb(project.path(), &["compact", "stats", "--tenant", "nope"]);
    assert!(!out.status.success(), "{}", describe(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("tenant 'nope' does not exist at var/db/nope"),
        "{}",
        describe(&out)
    );
}

#[test]
fn data_dir_tenant_and_all_tenants_are_mutually_exclusive() {
    let project = project_with_tenants(&["acme"]);
    let dir = project.path();
    for command in [
        &["compact", "stats"][..],
        &["compact", "analyze"][..],
        &["backup", "create"][..],
    ] {
        for flags in [
            &["--data-dir", "x", "--tenant", "acme"][..],
            &["--data-dir", "x", "--all-tenants"][..],
            &["--tenant", "acme", "--all-tenants"][..],
        ] {
            let args: Vec<&str> = command.iter().chain(flags).copied().collect();
            let out = forgedb(dir, &args);
            assert_eq!(
                out.status.code(),
                Some(2),
                "`forgedb {}` must be a usage error\n{}",
                args.join(" "),
                describe(&out)
            );
            assert!(String::from_utf8_lossy(&out.stderr).contains("cannot be used with"));
        }
    }
    let out = forgedb(
        dir,
        &[
            "backup",
            "restore",
            "a.forgebk",
            "--output",
            "x",
            "--tenant",
            "acme",
        ],
    );
    assert_eq!(out.status.code(), Some(2), "{}", describe(&out));
}

#[test]
fn all_tenants_reports_every_tenant_and_fails_if_any_failed() {
    let project = project_with_tenants(&["acme", "beta", "gamma"]);
    let dir = project.path();
    break_tenant(dir, "beta");

    let out = forgedb(dir, &["backup", "create", "--all-tenants", "-o", "nightly"]);
    assert!(
        !out.status.success(),
        "one failed tenant must fail the run\n{}",
        describe(&out)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    for tenant in ["acme", "beta", "gamma"] {
        assert!(
            stdout.contains(&format!("=== tenant {tenant} ")),
            "{}",
            describe(&out)
        );
    }
    assert!(stderr.contains("error: tenant beta:"), "{}", describe(&out));
    assert!(
        stderr.contains("1 of 3 tenant(s) failed: beta"),
        "{}",
        describe(&out)
    );
    assert!(
        dir.join("nightly/acme.forgebk").is_file(),
        "a tenant before the failure lost its archive"
    );
    assert!(
        dir.join("nightly/gamma.forgebk").is_file(),
        "a tenant after the failure was skipped"
    );
    assert!(!dir.join("nightly/beta.forgebk").exists());
}

#[test]
fn all_tenants_json_is_one_array_with_a_result_or_error_per_tenant() {
    let project = project_with_tenants(&["acme", "beta"]);
    let dir = project.path();

    let out = ok(dir, &["compact", "analyze", "--all-tenants", "--json"]);
    let parsed: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("stdout is one JSON document");
    let rows = parsed.as_array().expect("an array");
    let tenants: Vec<&str> = rows.iter().map(|r| r["tenant"].as_str().unwrap()).collect();
    assert_eq!(tenants, ["acme", "beta"]);
    assert!(
        rows.iter().all(|r| r["result"]["models"].is_array()),
        "{parsed}"
    );

    let out = forgedb(
        dir,
        &[
            "compact",
            "stats",
            "--all-tenants",
            "--json",
            "--model",
            "missing",
        ],
    );
    assert!(!out.status.success(), "{}", describe(&out));
    let parsed: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("failures still print one JSON document");
    assert!(
        parsed
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["error"].is_string() && r.get("result").is_none()),
        "{parsed}"
    );
}

#[test]
fn all_tenants_without_tenants_is_an_error() {
    let project = project_with_tenants(&[]);
    let out = forgedb(project.path(), &["compact", "stats", "--all-tenants"]);
    assert!(!out.status.success(), "{}", describe(&out));
    assert!(String::from_utf8_lossy(&out.stderr).contains("found no tenants under var/db"));
}

#[test]
fn all_tenants_backup_refuses_an_output_dir_inside_the_tenant_root() {
    let project = project_with_tenants(&["acme"]);
    let dir = project.path();
    let out = forgedb(
        dir,
        &["backup", "create", "--all-tenants", "-o", "var/db/backups"],
    );
    assert!(!out.status.success(), "{}", describe(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("is inside the tenant root var/db"),
        "{}",
        describe(&out)
    );
    assert!(
        !dir.join(ROOT).join("backups").exists(),
        "the refused output dir would be read as a tenant on the next run"
    );
}

#[test]
fn all_tenants_incremental_reads_bases_from_an_earlier_all_tenants_run() {
    let project = project_with_tenants(&["acme", "beta"]);
    let dir = project.path();
    ok(dir, &["backup", "create", "--all-tenants", "-o", "full"]);
    ok(
        dir,
        &[
            "backup",
            "create",
            "--all-tenants",
            "--incremental",
            "--base",
            "full",
            "-o",
            "delta",
        ],
    );
    for tenant in ["acme", "beta"] {
        assert!(dir.join(format!("delta/{tenant}.forgebk")).is_file());
    }

    let out = forgedb(
        dir,
        &[
            "backup",
            "create",
            "--all-tenants",
            "--incremental",
            "--base",
            "full",
            "-o",
            "full",
        ],
    );
    assert!(
        !out.status.success(),
        "writing deltas over their own bases must be refused\n{}",
        describe(&out)
    );
}

#[test]
fn restore_refuses_all_tenants() {
    let project = project_with_tenants(&["acme"]);
    let dir = project.path();
    ok(
        dir,
        &["backup", "create", "--tenant", "acme", "-o", "acme.forgebk"],
    );
    let out = forgedb(dir, &["backup", "restore", "acme.forgebk", "--all-tenants"]);
    assert!(!out.status.success(), "{}", describe(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--tenant <name>"),
        "{}",
        describe(&out)
    );
}

#[test]
fn without_scope_flags_the_data_dir_stays_dot_data() {
    let project = project_with_tenants(&["acme"]);
    let dir = project.path();
    fs::create_dir_all(dir.join("data")).expect("create ./data");
    ok(dir, &["backup", "create"]);
    assert!(dir.join("backup.forgebk").is_file());
    let out = ok(dir, &["compact", "stats"]);
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .trim_start()
            .starts_with("Database Statistics"),
        "a plain data dir must print no tenant header\n{}",
        describe(&out)
    );
}
