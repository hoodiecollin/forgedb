#[allow(dead_code)]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use forgedb_codegen::rust::CURRENT_ENGINE_VERSION;
use forgedb_codegen::{EngineHopPlan, EngineMigrationGenerator};

fn schema_source() -> String {
    let wide: Vec<String> = (0..256).map(|i| format!("W{i}")).collect();
    format!(
        r#"enum Color {{ Red, Green, Blue }}
enum Wide {{ {} }}

struct Point {{
  x: i32
  y: i32
  z: i64?
}}

struct Span {{
  at: timestamp(s)
  until: timestamp(s)?
  color: Color
  flags: [bool; 2]
  shade: Color?
}}

Target {{
  id: +u64
}}

Sample {{
  id: +u64
  at: timestamp(ms)
  n_ts: timestamp(us)?
  n_i64: i64?
  n_f64: f64?
  n_bool: bool?
  n_uuid: uuid?
  n_dec: decimal?
  n_bytes: bytes(3)?
  n_arr: [u32; 3]?
  marks: [timestamp(s); 2]
  n_color: Color?
  n_wide: Wide?
  n_point: Point?
  point: Point
  span: Span
  n_span: Span?
  spans: [Span; 2]
  n_ref: ?Target
  label: string?
}}
"#,
        wide.join(", ")
    )
}

const DRIVER: &str = r##"#![allow(warnings)]
mod ek;
mod e3;

const T: i64 = 1_000;
const SECOND: i64 = 1_000_000;

macro_rules! rows {
    ($m:ident, $scale:expr) => {{
        use $m::*;
        let ts = |n: i64| forgedb_types::Timestamp::from_micros(n * SECOND * $scale);
        let span = |k: i64, until: Option<i64>, color: Color, shade: Option<Color>| Span {
            at: ts(T + k),
            until: until.map(ts),
            color,
            flags: [k % 2 == 0, true],
            shade,
        };
        vec![
            Sample {
                id: 1,
                at: ts(T),
                n_ts: Some(ts(T + 1)),
                n_i64: Some(-3),
                n_f64: Some(-0.25),
                n_bool: Some(false),
                n_uuid: Some("01020304-0506-0708-090a-0b0c0d0e0f10".parse().expect("uuid")),
                n_dec: Some("-12.340".parse().expect("decimal")),
                n_bytes: Some([0, 255, 7]),
                n_arr: Some([u32::MAX, 0, 9]),
                marks: [ts(T + 2), ts(T + 3)],
                n_color: Some(Color::Red),
                n_wide: Some(Wide::W255),
                n_point: Some(Point { x: 1, y: -2, z: Some(i64::MIN) }),
                point: Point { x: 7, y: 8, z: None },
                span: span(4, Some(T + 5), Color::Green, Some(Color::Blue)),
                n_span: Some(span(6, None, Color::Blue, None)),
                spans: [
                    span(7, Some(T + 8), Color::Red, Some(Color::Red)),
                    span(9, None, Color::Green, None),
                ],
                n_ref: Some(1),
                label: Some("kept".to_string()),
            },
            Sample {
                id: 2,
                at: ts(T + 10),
                n_ts: None,
                n_i64: None,
                n_f64: None,
                n_bool: None,
                n_uuid: None,
                n_dec: None,
                n_bytes: None,
                n_arr: None,
                marks: [ts(T + 11), ts(T + 12)],
                n_color: None,
                n_wide: Some(Wide::W0),
                n_point: None,
                point: Point { x: 0, y: 0, z: Some(0) },
                span: span(13, None, Color::Red, None),
                n_span: None,
                spans: [
                    span(14, None, Color::Blue, Some(Color::Green)),
                    span(15, Some(T + 16), Color::Red, None),
                ],
                n_ref: None,
                label: None,
            },
        ]
    }};
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(&args[2]);
    match args[1].as_str() {
        "write" => {
            let mut db = ek::Database::open_at(dir);
            db.create_target(ek::Target { id: 1 }).expect("create target");
            for row in rows!(ek, 1) {
                db.create_sample(row).expect("create sample");
            }
        }
        "check" => {
            let scale: i64 = args[3].parse().expect("scale");
            let db = e3::Database::open_at(dir);
            let mut got = db.sample.all();
            got.sort_by_key(|r| r.id);
            let got = serde_json::to_value(&got).expect("serialize migrated rows");
            let want = serde_json::to_value(rows!(e3, scale)).expect("serialize expected rows");
            assert_eq!(got, want, "the hop changed a value");
            assert_eq!(db.target.all().len(), 1, "the target row was copied");
            println!("every value survived the hop");
        }
        other => panic!("unknown mode {other}"),
    }
}
"##;

fn work_dir(from: u32) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("forgedb-enginehop-{from}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn build(proj: &Path, name: &str, target: &Path) -> PathBuf {
    common::write(&proj.join("Cargo.toml"), &common::path_dep_cargo_toml(name));
    let out = Command::new("cargo")
        .args(["build", "--quiet"])
        .current_dir(proj)
        .env("CARGO_TARGET_DIR", target)
        .output()
        .expect("run cargo build");
    assert!(
        out.status.success(),
        "{name} failed to compile:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    target.join("debug").join(name)
}

fn run(bin: &Path, args: &[&Path], extra: &[&str], what: &str) {
    let out = Command::new(bin).args(args).args(extra).output().expect("run binary");
    assert!(
        out.status.success(),
        "{what} failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn hop_keeps_every_value(from: u32, scale: i64) {
    let src = schema_source();
    let schema = forgedb_parser::Parser::new(&src)
        .and_then(|mut p| p.parse())
        .expect("the hop schema parses");
    let plan = EngineHopPlan {
        schema: &schema,
        schema_version: 1,
        from_engine: from,
        to_engine: CURRENT_ENGINE_VERSION,
    };
    let hop_name = format!("enginehop{from}");
    let hop = EngineMigrationGenerator::generate(&plan, &hop_name).expect("generate the hop crate");
    let source = |rel: &str| {
        hop.sources
            .iter()
            .find(|(p, _)| p == rel)
            .unwrap_or_else(|| panic!("the hop crate has no {rel}"))
            .1
            .clone()
    };

    let work = work_dir(from);
    let target =
        std::env::temp_dir().join(format!("forgedb-enginehop-target-{}", std::process::id()));

    let hop_dir = work.join("hop");
    for (rel, body) in &hop.sources {
        common::write(&hop_dir.join(rel), body);
    }
    let hop_bin = build(&hop_dir, &hop_name, &target);

    let driver_name = format!("enginehopdriver{from}");
    let driver_dir = work.join("driver");
    common::write(&driver_dir.join("src/ek.rs"), &source(&format!("src/e{from}.rs")));
    common::write(
        &driver_dir.join("src/e3.rs"),
        &source(&format!("src/e{CURRENT_ENGINE_VERSION}.rs")),
    );
    common::write(&driver_dir.join("src/main.rs"), DRIVER);
    let driver = build(&driver_dir, &driver_name, &target);

    let old = work.join("old");
    let new = work.join("new");
    run(&driver, &[Path::new("write"), &old], &[], "writing the old generation");
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(old.join("sample").join("manifest.json")).expect("read manifest"),
    )
    .expect("manifest is JSON");
    assert_eq!(
        manifest["engine_version"],
        serde_json::json!(from),
        "the source directory is stamped with the generation it was written by"
    );
    run(&hop_bin, &[&old, &new], &[], "the engine hop");
    run(
        &driver,
        &[Path::new("check"), &new],
        &[&scale.to_string()],
        "reading the migrated directory",
    );
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
#[ignore = "generates and compiles two crates; run with --ignored (see `make engine-hop-test`)"]
fn a_generation_2_directory_hops_to_generation_3_with_every_value() {
    hop_keeps_every_value(2, 1);
}

#[test]
#[ignore = "generates and compiles two crates; run with --ignored (see `make engine-hop-test`)"]
fn a_generation_1_directory_hops_to_generation_3_and_rescales_its_timestamps() {
    hop_keeps_every_value(1, 1_000_000);
}
