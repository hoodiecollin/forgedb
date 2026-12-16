mod common;

const SCHEMA: &str = r#"
Vendor {
  id: string(4!)
  name: string
}

Ledger {
  ref_id: +uuid
  note: string
  at: +timestamp
  seq: u64
}

Reading {
  id: +u64
  value: f64
  taken_at: +timestamp
  memo: string?
}
"#;

#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn the_documented_create_body_is_accepted_by_the_generated_handler() {
    let (out, proj) = common::generate_compile_run("createshape", SCHEMA, DRIVER);
    common::assert_driver_ok(&out, &proj, "a documented create body was refused");
}

const DRIVER: &str = r##"mod database;
use database::*;

mod api;

use axum::body::Body;
use axum::http::{Method, Request};
use std::sync::Arc;
use tokio::sync::RwLock;
use tower::ServiceExt;

static mut FAILURES: u32 = 0;

fn value_for(field: &str) -> serde_json::Value {
    match field {
        "id" => serde_json::json!("abcd"),
        "name" | "note" => serde_json::json!("x"),
        "seq" => serde_json::json!(1),
        "value" => serde_json::json!(1.5),
        other => panic!("the driver has no value for required field `{other}`"),
    }
}

async fn post(router: axum::Router, uri: &str, body: &serde_json::Value) -> (u16, String) {
    let req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = router.oneshot(req).await.expect("router call");
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("read body");
    (status, String::from_utf8(bytes.to_vec()).expect("utf8 body"))
}

#[tokio::main]
async fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("data dir arg"));
    let _ = std::fs::remove_dir_all(&dir);
    let db = Arc::new(RwLock::new(Database::open_at(dir)));
    let spec: serde_json::Value =
        serde_json::from_str(include_str!("openapi.json")).expect("openapi.json parses");

    for (model, uri) in [("Vendor", "/api/vendor"), ("Ledger", "/api/ledger"), ("Reading", "/api/reading")] {
        let create = &spec["components"]["schemas"][format!("{model}Create")];
        let required = create["required"]
            .as_array()
            .unwrap_or_else(|| panic!("{model}Create has no required list"));
        let mut body = serde_json::Map::new();
        for f in required {
            let f = f.as_str().unwrap();
            body.insert(f.to_string(), value_for(f));
        }
        let body = serde_json::Value::Object(body);
        let (status, text) = post(api::create_router(db.clone()), uri, &body).await;
        if status == 201 {
            println!("  ok   201 POST {uri} {body}");
        } else {
            println!("  FAIL POST {uri} {body}\n    got {status} {text}");
            unsafe { FAILURES += 1 }
        }
    }

    let failures = unsafe { FAILURES };
    if failures > 0 {
        eprintln!("{failures} documented create body(ies) refused");
        std::process::exit(1);
    }
    println!("all documented create bodies accepted");
}
"##;
