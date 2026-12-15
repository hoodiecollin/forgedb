mod common;

const SCHEMA: &str = r#"
Instrument {
  id: +uuid
  symbol: string
  venue: string
  lot_size: u64
  meta: json
  created_at: +timestamp

  @projection(card: symbol)
}

Tick {
  id: u64
  price: u64
}

Slot {
  id: u64
  sort: u64
}

Rank {
  id: u64
  order: u64
}
"#;

const LENIENT_CONFIG: &str = r#"
[generate]
targets = ["all"]

[server]
allow_unknown_query_params = true
"#;

// REGRESSION(#508): an unknown query key, sort field or sort order is refused with 400 on lists and streams.
#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn a_list_query_naming_no_field_is_refused_not_answered() {
    let driver = format!("{PRELUDE}{STRICT_MAIN}");
    let (out, proj) = common::generate_compile_run("listunknown", SCHEMA, &driver);
    common::assert_driver_ok(&out, &proj, "a list query naming no field was not refused");
}

#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn allow_unknown_query_params_ignores_unknown_keys_but_not_bad_sorts() {
    let driver = format!("{PRELUDE}{LENIENT_MAIN}");
    let (out, proj) =
        common::generate_compile_run_configured("listlenient", SCHEMA, LENIENT_CONFIG, &driver);
    common::assert_driver_ok(
        &out,
        &proj,
        "allow_unknown_query_params did not ignore unknown keys, or stopped refusing bad sorts",
    );
}

const PRELUDE: &str = r##"mod database;
use database::*;

mod api;

use axum::body::Body;
use axum::http::Request;
use forgedb_types::{Timestamp, Uuid};
use std::sync::Arc;
use tokio::sync::RwLock;
use tower::ServiceExt;

static mut FAILURES: u32 = 0;

fn fail(what: &str, detail: String) {
    println!("  FAIL {what}");
    for line in detail.lines() {
        println!("    {line}");
    }
    unsafe { FAILURES += 1 }
}

async fn call(router: axum::Router, uri: &str) -> (u16, String) {
    let resp = router
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .expect("router call");
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("read body");
    (status, String::from_utf8(bytes.to_vec()).expect("utf8 body"))
}

async fn expect(state: &Arc<RwLock<Database>>, uri: &str, status: u16, needle: &str) {
    let (got, body) = call(api::create_router(state.clone()), uri).await;
    report(uri, status, needle, got, body);
}

fn report(uri: &str, status: u16, needle: &str, got: u16, body: String) {
    if got == status && body.contains(needle) {
        println!("  ok   {uri} -> {got}");
    } else {
        fail(
            uri,
            format!("expected {status} with body containing {needle:?}\ngot {got} {body}"),
        );
    }
}

fn handshake(addr: std::net::SocketAddr, uri: &str) -> (u16, String) {
    use std::io::{Read, Write};

    let mut sock = std::net::TcpStream::connect(addr).expect("connect");
    let req = format!(
        "GET {uri} HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Connection: Upgrade\r\n\
         Upgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    sock.write_all(req.as_bytes()).expect("write handshake");
    sock.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        let text = String::from_utf8_lossy(&raw).to_string();
        if let Some(end) = text.find("\r\n\r\n") {
            let head = &text[..end];
            let status = head
                .split_whitespace()
                .nth(1)
                .and_then(|c| c.parse::<u16>().ok())
                .unwrap_or(0);
            let length = head
                .lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let body = &text[end + 4..];
            if status == 101 || body.len() >= length {
                return (status, body.to_string());
            }
        }
        match sock.read(&mut buf) {
            Ok(0) | Err(_) => {
                let text = String::from_utf8_lossy(&raw).to_string();
                return (0, text);
            }
            Ok(n) => raw.extend_from_slice(&buf[..n]),
        }
    }
}

async fn expect_ws(state: &Arc<RwLock<Database>>, uri: &str, status: u16, needle: &str) {
    let router = api::create_router(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let target = uri.to_string();
    let (got, body) = tokio::task::spawn_blocking(move || handshake(addr, &target))
        .await
        .expect("handshake task");
    server.abort();
    report(uri, status, needle, got, body);
}

fn seed(dir: &str) -> Arc<RwLock<Database>> {
    let mut db = Database::open_at(std::path::PathBuf::from(dir));
    db.transaction(|tx| {
        for (i, symbol) in ["ZZZ", "AAA", "MMM"].iter().enumerate() {
            tx.create_instrument(Instrument {
                id: Uuid::new_v4(),
                symbol: symbol.to_string(),
                venue: "X".into(),
                lot_size: i as u64,
                meta: serde_json::json!({}),
                created_at: Timestamp::from_micros(1_700_000_000_000_000 + i as i64),
            })?;
            tx.create_tick(Tick { id: i as u64 + 1, price: i as u64 })?;
            tx.create_slot(Slot { id: i as u64 + 1, sort: i as u64 })?;
            tx.create_rank(Rank { id: i as u64 + 1, order: i as u64 })?;
        }
        Ok(())
    })
    .expect("seed");
    Arc::new(RwLock::new(db))
}

fn finish() {
    let failures = unsafe { FAILURES };
    if failures > 0 {
        eprintln!("{failures} check(s) failed");
        std::process::exit(1);
    }
    println!("all checks passed");
}
"##;

const STRICT_MAIN: &str = r##"
#[tokio::main]
async fn main() {
    let dir = std::env::args().nth(1).expect("data dir as argv[1]");
    let state = seed(&dir);

    expect(&state, "/api/instrument?limit=1", 200, "\"total\":3").await;
    expect(&state, "/api/instrument?symbol=AAA", 200, "\"total\":1").await;
    expect(&state, "/api/instrument?sort=symbol&order=asc", 200, "\"total\":3").await;
    expect(&state, "/api/instrument?limit=2&offset=1&sort=lot_size&order=desc", 200, "\"total\":3").await;
    expect(&state, "/api/instrument?sort=symbol&order=DESC&limit=1", 200, "\"symbol\":\"ZZZ\"").await;
    expect(&state, "/api/instrument?sort=symbol&order=descending&limit=1", 200, "\"symbol\":\"ZZZ\"").await;
    expect(&state, "/api/instrument?sort=symbol&order=asc&limit=1", 200, "\"symbol\":\"AAA\"").await;
    expect(&state, "/api/instrument?projection=card", 200, "\"total\":3").await;
    expect(&state, "/api/instrument?as_of=3&symbol=AAA", 200, "\"total\":1").await;
    expect(&state, "/api/tick?price=1&sort=price", 200, "\"total\":1").await;
    expect(&state, "/api/slot?sort=2", 200, "\"total\":1").await;
    expect(&state, "/api/rank?order=2", 200, "\"total\":1").await;
    expect(&state, "/api/rank?sort=order&order=1", 200, "\"total\":1").await;

    expect(&state, "/api/instrument?not_a_field=xyz&limit=1", 400, "not_a_field").await;
    expect(&state, "/api/instrument?symbl=AAA", 400, "symbl").await;
    expect(&state, "/api/instrument?created_at__gte=2000-01-01T00:00:00Z", 400, "created_at__gte").await;
    expect(&state, "/api/instrument?lot_size__gt=0", 400, "lot_size__gt").await;
    expect(&state, "/api/instrument?meta=x", 400, "meta").await;
    expect(&state, "/api/instrument?as_of=3&knid=x", 400, "knid").await;
    expect(&state, "/api/instrument?projection=card&knid=x", 400, "knid").await;
    expect(&state, "/api/tick?prce=1", 400, "prce").await;
    expect(&state, "/api/slot?srt=2", 400, "srt").await;

    expect(&state, "/api/instrument?sort=no_such_field", 400, "no_such_field").await;
    expect(&state, "/api/instrument?sort=meta", 400, "meta").await;
    expect(&state, "/api/instrument?sort=venue,symbol", 400, "one field").await;
    expect(&state, "/api/tick?sort=prce", 400, "prce").await;

    expect(&state, "/api/instrument?sort=symbol&order=sideways", 400, "`sideways`").await;
    expect(&state, "/api/instrument?order=up", 400, "`up`").await;
    expect(&state, "/api/instrument?sort=symbol&order=", 400, "unknown order").await;
    expect(&state, "/api/slot?sort=1&order=sideways", 400, "`sideways`").await;

    expect_ws(&state, "/subscribe/instrument", 101, "").await;
    expect_ws(&state, "/subscribe/instrument?symbol=AAA", 101, "").await;
    expect_ws(&state, "/live-query/instrument?symbol=AAA&lot_size=1", 101, "").await;
    expect_ws(&state, "/subscribe/rank?order=1", 101, "").await;

    expect_ws(&state, "/subscribe/instrument?symbl=AAA", 400, "symbl").await;
    expect_ws(&state, "/subscribe/instrument?symbl=AAA", 400, "accepted parameters: id, symbol, venue, lot_size, created_at").await;
    expect_ws(&state, "/subscribe/tick?prce=1", 400, "prce").await;
    expect_ws(&state, "/subscribe/instrument?meta=x", 400, "meta").await;
    expect_ws(&state, "/subscribe/instrument?limit=1", 400, "limit").await;
    expect_ws(&state, "/live-query/instrument?symbl=AAA", 400, "symbl").await;
    expect_ws(&state, "/live-query/instrument?sort=symbol", 400, "sort").await;
    expect_ws(&state, "/live-query/instrument?as_of=1", 400, "as_of").await;
    expect_ws(&state, "/live-query/rank?ordr=1", 400, "accepted parameters: id, order").await;

    finish();
}
"##;

const LENIENT_MAIN: &str = r##"
#[tokio::main]
async fn main() {
    let dir = std::env::args().nth(1).expect("data dir as argv[1]");
    let state = seed(&dir);

    expect(&state, "/api/instrument?utm_source=feed&limit=1", 200, "\"total\":3").await;
    expect(&state, "/api/instrument?symbol=AAA&cb=1712", 200, "\"total\":1").await;
    expect(&state, "/api/instrument?as_of=3&symbol=AAA&cb=1712", 200, "\"total\":1").await;
    expect(&state, "/api/instrument?projection=card&cb=1712", 200, "\"total\":3").await;
    expect(&state, "/api/tick?prce=1", 200, "\"total\":3").await;

    expect(&state, "/api/instrument?sort=no_such_field&cb=1712", 400, "no_such_field").await;
    expect(&state, "/api/instrument?sort=venue,symbol", 400, "one field").await;
    expect(&state, "/api/instrument?sort=symbol&order=sideways", 400, "`sideways`").await;
    expect(&state, "/api/instrument?as_of=x", 400, "as_of").await;

    expect_ws(&state, "/subscribe/instrument?utm_source=feed", 101, "").await;
    expect_ws(&state, "/live-query/instrument?symbol=AAA&cb=1712", 101, "").await;
    expect_ws(&state, "/live-query/rank?ordr=1", 101, "").await;

    finish();
}
"##;
