#[allow(dead_code)]
mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

const SCHEMA: &str = r#"enum Color { Red, Green, Blue }

struct Point {
  x: i32
  y: i32
  z: i64?
}

Target {
  id: +u64
}

Sample {
  id: +u64
  n_u32: u32?
  n_i32: i32?
  n_u64: u64?
  n_i64: i64?
  n_f64: f64?
  n_bool: bool?
  n_uuid: uuid?
  n_ts: timestamp(us)?
  n_dec: decimal?
  n_bytes: bytes(3)?
  n_arr: [u32; 3]?
  n_color: Color?
  n_point: Point?
  point: Point
  n_ref: ?Target
}
"#;

const DRIVER: &str = r##"mod database;
use database::*;
mod api;

fn none_row() -> Sample {
    Sample {
        id: 0,
        n_u32: None,
        n_i32: None,
        n_u64: None,
        n_i64: None,
        n_f64: None,
        n_bool: None,
        n_uuid: None,
        n_ts: None,
        n_dec: None,
        n_bytes: None,
        n_arr: None,
        n_color: None,
        n_point: None,
        point: Point { x: 5, y: 6, z: None },
        n_ref: None,
    }
}

fn some_row() -> Sample {
    Sample {
        id: 0,
        n_u32: Some(7),
        n_i32: Some(-2),
        n_u64: Some(9),
        n_i64: Some(-3),
        n_f64: Some(1.5),
        n_bool: Some(true),
        n_uuid: Some("01020304-0506-0708-090a-0b0c0d0e0f10".parse().expect("uuid")),
        n_ts: Some(forgedb_types::Timestamp::from_micros(1_700_000_000_000_000)),
        n_dec: Some("12.34".parse().expect("decimal")),
        n_bytes: Some([1, 2, 3]),
        n_arr: Some([1, 2, 3]),
        n_color: Some(Color::Blue),
        n_point: Some(Point { x: 1, y: 2, z: Some(3) }),
        point: Point { x: -1, y: 0, z: Some(-1) },
        n_ref: Some(1),
    }
}

fn low_row() -> Sample {
    Sample {
        n_bool: Some(false),
        n_color: Some(Color::Red),
        ..none_row()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(&args[2]);
    match args[1].as_str() {
        "write" => {
            let mut db = Database::open_at(dir);
            db.create_target(Target { id: 0 }).expect("create target");
            for row in [none_row(), some_row(), low_row()] {
                db.create_sample(row).expect("create sample");
            }
        }
        "read" => {
            let db = Database::open_at(dir);
            let mut rows = db.sample.all();
            rows.sort_by_key(|r| r.id);
            println!("{}", serde_json::to_string(&rows).expect("serialize rows"));
        }
        other => panic!("unknown mode {other}"),
    }
}
"##;

fn driver() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| common::generate_compile("fixedenc", SCHEMA, DRIVER).0)
}

fn data_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("forgedb-fixedenc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn run(mode: &str, dir: &Path) -> Output {
    Command::new(driver())
        .arg(mode)
        .arg(dir)
        .output()
        .expect("run driver")
}

fn run_ok(mode: &str, dir: &Path) -> String {
    let out = run(mode, dir);
    assert!(
        out.status.success(),
        "driver `{mode}` failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn written(tag: &str) -> PathBuf {
    let dir = data_dir(tag);
    run_ok("write", &dir);
    dir
}

const COLUMNS: &[&str] = &[
    "id", "n_u32", "n_i32", "n_u64", "n_i64", "n_f64", "n_bool", "n_uuid", "n_ts", "n_dec",
    "n_bytes", "n_arr", "n_color", "n_point", "point", "n_ref",
];

fn column_file(dir: &Path, field: &str) -> PathBuf {
    let index = COLUMNS
        .iter()
        .position(|c| *c == field)
        .unwrap_or_else(|| panic!("{field} is not a Sample column"));
    let suffix = format!("_{index}.bin");
    let fixed = dir.join("sample").join("fixed");
    std::fs::read_dir(&fixed)
        .unwrap_or_else(|e| panic!("no column dir {}: {e}", fixed.display()))
        .flatten()
        .map(|e| e.path())
        .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&suffix)))
        .unwrap_or_else(|| panic!("no column file for {field} (*{suffix}) in {}", fixed.display()))
}

fn column(dir: &Path, field: &str) -> Vec<u8> {
    std::fs::read(column_file(dir, field)).expect("read column file")
}

fn some(payload: &[u8]) -> Vec<u8> {
    let mut v = vec![1u8];
    v.extend_from_slice(payload);
    v
}

fn none(width: usize) -> Vec<u8> {
    vec![0u8; width + 1]
}

fn rows(rows: &[Vec<u8>]) -> Vec<u8> {
    rows.concat()
}

fn decimal_payload() -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&(2u32 << 16).to_le_bytes());
    v.extend_from_slice(&1234u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v
}

fn point(x: i32, y: i32, z: Option<i64>) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&x.to_le_bytes());
    v.extend_from_slice(&y.to_le_bytes());
    match z {
        Some(z) => v.extend(some(&z.to_le_bytes())),
        None => v.extend(none(8)),
    }
    v
}

fn expected_columns() -> Vec<(&'static str, Vec<u8>)> {
    let uuid: Vec<u8> = (1u8..=16).collect();
    vec![
        ("n_u32", rows(&[none(4), some(&7u32.to_le_bytes()), none(4)])),
        ("n_i32", rows(&[none(4), some(&(-2i32).to_le_bytes()), none(4)])),
        ("n_u64", rows(&[none(8), some(&9u64.to_le_bytes()), none(8)])),
        ("n_i64", rows(&[none(8), some(&(-3i64).to_le_bytes()), none(8)])),
        ("n_f64", rows(&[none(8), some(&1.5f64.to_bits().to_le_bytes()), none(8)])),
        ("n_bool", vec![0b00, 0b11, 0b01]),
        ("n_uuid", rows(&[none(16), some(&uuid), none(16)])),
        (
            "n_ts",
            rows(&[none(8), some(&1_700_000_000_000_000i64.to_le_bytes()), none(8)]),
        ),
        ("n_dec", rows(&[none(16), some(&decimal_payload()), none(16)])),
        ("n_bytes", rows(&[none(3), some(&[1, 2, 3]), none(3)])),
        (
            "n_arr",
            rows(&[
                none(12),
                some(&[1u32, 2, 3].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>()),
                none(12),
            ]),
        ),
        ("n_color", vec![0, 3, 1]),
        ("n_point", rows(&[none(17), some(&point(1, 2, Some(3))), none(17)])),
        (
            "point",
            rows(&[point(5, 6, None), point(-1, 0, Some(-1)), point(5, 6, None)]),
        ),
        ("n_ref", rows(&[none(8), some(&1u64.to_le_bytes()), none(8)])),
    ]
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

#[test]
#[ignore = "generates and compiles a crate; run with --ignored (see `make fixed-encoding-test`)"]
fn every_nullable_kind_is_written_in_the_stated_encoding() {
    let dir = written("bytes");
    let mut wrong = Vec::new();
    for (field, want) in expected_columns() {
        let got = column(&dir, field);
        if got != want {
            wrong.push(format!(
                "{field}: {} bytes, want {}\n    got  {}\n    want {}",
                got.len(),
                want.len(),
                hex(&got),
                hex(&want)
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "column files differ from the stated generation-3 encoding (#267):\n  {}",
        wrong.join("\n  ")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn read_rows(dir: &Path) -> Vec<serde_json::Value> {
    serde_json::from_str(&run_ok("read", dir)).expect("driver prints a JSON array")
}

// REGRESSION(#267): the crash-recovery zero fill decoded as Some(false) and Some(Point { 0, 0, None }).
#[test]
#[ignore = "generates and compiles a crate; run with --ignored (see `make fixed-encoding-test`)"]
fn a_zero_filled_nullable_slot_reads_back_as_none() {
    let dir = written("zerofill");
    for field in ["n_bool", "n_point", "n_color"] {
        std::fs::write(column_file(&dir, field), b"").expect("truncate column file");
    }
    let rows = read_rows(&dir);
    assert_eq!(rows.len(), 3, "the three rows survive recovery: {rows:?}");
    for row in &rows {
        for field in ["n_bool", "n_point", "n_color"] {
            assert_eq!(
                row[field],
                serde_json::Value::Null,
                "recovery backfilled {field} with zeros, and zeros must decode as None: {row}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn nullable_i64(slot: &[u8]) -> Option<i64> {
    match slot[0] {
        0 => None,
        1 => Some(i64::from_le_bytes(slot[1..9].try_into().unwrap())),
        b => panic!("presence byte {b}"),
    }
}

fn nullable_decimal(slot: &[u8]) -> Option<String> {
    match slot[0] {
        0 => None,
        1 => {
            let word = |i: usize| u32::from_le_bytes(slot[1 + 4 * i..5 + 4 * i].try_into().unwrap());
            let (flags, lo, mid, hi) = (word(0), word(1), word(2), word(3));
            let mantissa = (u128::from(hi) << 64) | (u128::from(mid) << 32) | u128::from(lo);
            let scale = ((flags >> 16) & 0xff) as usize;
            let digits = format!("{mantissa:0>width$}", width = scale + 1);
            let (int, frac) = digits.split_at(digits.len() - scale);
            let sign = if flags >> 31 == 1 { "-" } else { "" };
            Some(if scale == 0 {
                format!("{sign}{int}")
            } else {
                format!("{sign}{int}.{frac}")
            })
        }
        b => panic!("presence byte {b}"),
    }
}

fn nullable_bool(slot: &[u8]) -> Option<bool> {
    match slot[0] {
        0b00 => None,
        0b01 => Some(false),
        0b11 => Some(true),
        b => panic!("bool? byte {b:#04b}"),
    }
}

fn nullable_point(slot: &[u8]) -> Option<(i32, i32, Option<i64>)> {
    match slot[0] {
        0 => None,
        1 => Some((
            i32::from_le_bytes(slot[1..5].try_into().unwrap()),
            i32::from_le_bytes(slot[5..9].try_into().unwrap()),
            nullable_i64(&slot[9..18]),
        )),
        b => panic!("presence byte {b}"),
    }
}

fn slots<T>(bytes: &[u8], width: usize, decode: impl Fn(&[u8]) -> T) -> Vec<T> {
    assert_eq!(bytes.len() % width, 0, "column length is a multiple of the slot width {width}");
    bytes.chunks(width).map(decode).collect()
}

#[test]
#[ignore = "generates and compiles a crate; run with --ignored (see `make fixed-encoding-test`)"]
fn the_column_files_decode_from_the_spec_alone() {
    let dir = written("spec");
    assert_eq!(
        slots(&column(&dir, "n_i64"), 9, nullable_i64),
        vec![None, Some(-3), None]
    );
    assert_eq!(
        slots(&column(&dir, "n_dec"), 17, nullable_decimal),
        vec![None, Some("12.34".to_string()), None]
    );
    assert_eq!(
        slots(&column(&dir, "n_bool"), 1, nullable_bool),
        vec![None, Some(true), Some(false)]
    );
    assert_eq!(
        slots(&column(&dir, "n_point"), 18, nullable_point),
        vec![None, Some((1, 2, Some(3))), None]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "generates and compiles a crate; run with --ignored (see `make fixed-encoding-test`)"]
fn a_generation_2_directory_is_refused_with_the_migrate_engine_message() {
    let dir = written("gen2");
    let manifest = dir.join("sample").join("manifest.json");
    let mut json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest).expect("read manifest"))
            .expect("manifest is JSON");
    json["engine_version"] = serde_json::json!(2);
    std::fs::write(&manifest, serde_json::to_string(&json).unwrap()).expect("write manifest");

    let out = run("read", &dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "a generation-3 binary opened a generation-2 directory:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        stderr.contains("format generation 2") && stderr.contains("forgedb migrate engine"),
        "the refusal names the generation and the command that migrates it:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
