mod common;

const SCHEMA: &str = r#"
User {
  id: +uuid
  email: &string
  name: string
}

Note {
  id: +u64
  title: string
}
"#;

// REGRESSION(#625): a create whose identity names a live row replaced it and returned 201.
#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn a_create_whose_id_already_exists_is_refused_on_every_surface() {
    let (out, proj) = common::generate_compile_run("createexisting", SCHEMA, DRIVER);
    common::assert_driver_ok(&out, &proj, "a create with an existing id was not refused");
}

const DRIVER: &str = r##"mod database;
use database::*;

mod api;

use axum::body::Body;
use axum::http::{Method, Request};
use forgedb_types::Uuid;
use std::sync::Arc;
use tokio::sync::RwLock;
use tower::ServiceExt;

static mut FAILURES: u32 = 0;

fn check(what: &str, ok: bool, detail: String) {
    if ok {
        println!("  ok   {what}");
    } else {
        println!("  FAIL {what}\n       {detail}");
        unsafe { FAILURES += 1 }
    }
}

fn eq<T: std::fmt::Debug + PartialEq>(what: &str, got: T, want: T) {
    let ok = got == want;
    check(what, ok, format!("got {got:?}, want {want:?}"));
}

fn note(id: u64, title: &str) -> Note {
    Note { id, title: title.to_string() }
}

fn is_id_conflict<T: std::fmt::Debug>(r: &Result<T, ValidationError>, model: &str) -> bool {
    matches!(r, Err(ValidationError::Unique { model: m, field: "id" }) if *m == model)
}

fn is_tx_id_conflict<T: std::fmt::Debug>(r: &Result<T, TxError>, model: &str) -> bool {
    matches!(r, Err(TxError::Validation(ValidationError::Unique { model: m, field: "id" })) if *m == model)
}

async fn call(
    router: axum::Router,
    method: Method,
    uri: &str,
    body: Option<&serde_json::Value>,
) -> (u16, serde_json::Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty))
        .unwrap();
    let resp = router.oneshot(req).await.expect("router call");
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.expect("read body");
    let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (status, json)
}

fn keys(v: &serde_json::Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
    k.sort();
    k
}

async fn rest(dir: std::path::PathBuf) {
    let db = Arc::new(RwLock::new(Database::open_at(dir)));
    let r = || api::create_router(db.clone());
    let id = Uuid::new_v4();
    let first = serde_json::json!({ "id": id.to_string(), "email": "a@x.io", "name": "first" });
    let second = serde_json::json!({ "id": id.to_string(), "email": "b@x.io", "name": "second" });

    let (s, _) = call(r(), Method::POST, "/api/user", Some(&first)).await;
    eq("REST: the first create is 201", s, 201);

    let (s, dup_body) = call(r(), Method::POST, "/api/user", Some(&second)).await;
    eq("REST: a create with an existing id is 409", s, 409);

    let (s, got) = call(r(), Method::GET, &format!("/api/user/{id}"), None).await;
    eq("REST: the existing row is still readable", s, 200);
    eq("REST: the existing row was not replaced", got["name"].clone(), serde_json::json!("first"));

    let unique = serde_json::json!({ "email": "a@x.io", "name": "other" });
    let (s, unique_body) = call(r(), Method::POST, "/api/user", Some(&unique)).await;
    eq("REST: a duplicate &unique value is 409", s, 409);
    eq("REST: the id conflict has the unique conflict's shape", keys(&dup_body), keys(&unique_body));
    check(
        "REST: the id conflict names the identity field",
        dup_body["error"].as_str().is_some_and(|e| e.contains("User.id")),
        format!("{dup_body}"),
    );

    let fresh = serde_json::json!({ "email": "c@x.io", "name": "assigned" });
    let (s, created) = call(r(), Method::POST, "/api/user", Some(&fresh)).await;
    eq("REST: a create without an id is 201", s, 201);
    check(
        "REST: the server assigned a fresh id",
        created["id"].as_str().is_some_and(|v| v != id.to_string() && v != Uuid::nil().to_string()),
        format!("{created}"),
    );

    let (s, _) = call(r(), Method::PUT, &format!("/api/user/{id}"), Some(&second)).await;
    eq("REST: PUT still replaces an existing row", s, 200);
    let (_, got) = call(r(), Method::GET, &format!("/api/user/{id}"), None).await;
    eq("REST: PUT replaced the row", got["name"].clone(), serde_json::json!("second"));

    let (s, _) = call(r(), Method::DELETE, &format!("/api/user/{id}"), None).await;
    eq("REST: delete is 204", s, 204);
    let (s, _) = call(r(), Method::POST, "/api/user", Some(&first)).await;
    eq("REST: a deleted id can be created again", s, 201);
}

fn direct(dir: std::path::PathBuf) {
    let mut db = Database::open_at(dir);
    eq("Rust: create with an explicit id", db.create_note(note(7, "seven")).unwrap(), 7u64);
    let dup = db.create_note(note(7, "imposter"));
    check("Rust: create_note with an existing id is Unique on `id`", is_id_conflict(&dup, "Note"), format!("{dup:?}"));
    eq("Rust: the existing row was not replaced", db.note.get(7).map(|n| n.title), Some("seven".to_string()));
    eq("Rust: no row was written", db.note.row_count(), 1);

    let raw = db.note.insert(note(7, "imposter"));
    check("Rust: storage insert with an existing id is Unique on `id`", is_id_conflict(&raw, "Note"), format!("{raw:?}"));

    let assigned = db.create_note(note(0, "assigned")).unwrap();
    check("Rust: a server-assigned id still works", assigned != 0 && assigned != 7, format!("{assigned}"));

    eq("Rust: update still replaces", db.update_note(7, note(7, "updated")), Ok(true));
    eq("Rust: the row was updated", db.note.get(7).map(|n| n.title), Some("updated".to_string()));

    assert!(db.delete_note(7).unwrap());
    eq("Rust: a deleted id can be created again", db.create_note(note(7, "again")), Ok(7u64));
}

fn transaction(dir: std::path::PathBuf) {
    let mut db = Database::open_at(dir);
    db.create_note(note(1, "committed")).unwrap();

    let r = db.transaction(|tx| tx.create_note(note(1, "imposter")));
    check("tx: create of a committed id is Unique on `id`", is_tx_id_conflict(&r, "Note"), format!("{r:?}"));
    eq("tx: the committed row was not replaced", db.note.get(1).map(|n| n.title), Some("committed".to_string()));

    let r = db.transaction(|tx| {
        tx.create_note(note(2, "first"))?;
        tx.create_note(note(2, "second"))
    });
    check("tx: two creates of one id are Unique on `id`", is_tx_id_conflict(&r, "Note"), format!("{r:?}"));
    eq("tx: the refused transaction wrote nothing", db.note.get(2).map(|n| n.title), None);

    let r = db.transaction(|tx| {
        tx.create_note(note(3, "first"))?;
        let second = tx.create_note(note(3, "second"));
        check("tx: the second create in one tx is refused", is_tx_id_conflict(&second, "Note"), format!("{second:?}"));
        Ok(())
    });
    eq("tx: a transaction that handles the refusal commits", r.is_ok(), true);
    eq("tx: the first staged create is what committed", db.note.get(3).map(|n| n.title), Some("first".to_string()));

    let r = db.transaction(|tx| {
        assert!(tx.delete_note(1));
        tx.create_note(note(1, "recreated"))
    });
    eq("tx: delete then create of one id in a tx is allowed", r.ok(), Some(1u64));
    eq("tx: the recreated row committed", db.note.get(1).map(|n| n.title), Some("recreated".to_string()));

    let r = db.transaction(|tx| tx.create_note(note(0, "assigned")));
    check("tx: a server-assigned id still works", r.as_ref().is_ok_and(|id| *id != 0), format!("{r:?}"));
}

fn concurrent(dir: std::path::PathBuf) {
    let mut db = Database::open_at(dir);
    db.create_note(note(1, "committed")).unwrap();
    let shared = db.shared();

    let r = shared.transaction_concurrent(4, |tx| tx.create_note(note(1, "imposter")));
    check("concurrent tx: create of a committed id is Unique on `id`", is_tx_id_conflict(&r, "Note"), format!("{r:?}"));

    let r = shared.transaction_concurrent(4, |tx| {
        tx.create_note(note(2, "first"))?;
        tx.create_note(note(2, "second"))
    });
    check("concurrent tx: two creates of one id are Unique on `id`", is_tx_id_conflict(&r, "Note"), format!("{r:?}"));

    let r = shared.transaction_concurrent(4, |tx| {
        assert!(tx.delete_note(1));
        tx.create_note(note(1, "recreated"))
    });
    eq("concurrent tx: delete then create of one id is allowed", r.ok(), Some(1u64));

    let r = shared.transaction_concurrent(4, |tx| tx.create_note(note(0, "assigned")));
    check("concurrent tx: a server-assigned id still works", r.as_ref().is_ok_and(|id| *id != 0), format!("{r:?}"));
}

#[tokio::main]
async fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("data dir arg"));
    let _ = std::fs::remove_dir_all(&dir);

    rest(dir.join("rest")).await;
    direct(dir.join("direct"));
    transaction(dir.join("tx"));
    concurrent(dir.join("concurrent"));

    let failures = unsafe { FAILURES };
    if failures > 0 {
        eprintln!("\n{failures} create-existing-id check(s) failed");
        std::process::exit(1);
    }
    println!("\nall create-existing-id checks passed");
}
"##;
