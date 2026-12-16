mod common;

const SCHEMA: &str = r#"
User {
  id: +uuid
  name: string
}

Post {
  id: +uuid
  title: string
  author: *User
  editor: ?User
}

Ticket {
  id: +u64
  title: string
}

Note {
  id: +u64
  ticket: *Ticket
  body: string
}
"#;

// REGRESSION(#626): a transaction's foreign-key check must see the parent rows it staged itself
#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn a_transaction_can_reference_a_parent_it_created() {
    let (out, proj) = common::generate_compile_run("txnstagedref", SCHEMA, DRIVER);
    common::assert_driver_ok(&out, &proj, "driver reported a staged-reference defect");
}

const DRIVER: &str = r##"mod database;
use database::*;

mod api;

use forgedb_types::Uuid;

static mut FAILURES: u32 = 0;

fn check(what: &str, ok: bool, detail: String) {
    if ok {
        println!("  ok   {what}");
    } else {
        println!("  FAIL {what}\n       {detail}");
        unsafe { FAILURES += 1 }
    }
}

fn user(name: &str) -> User {
    User { id: Uuid::nil(), name: name.to_string() }
}

fn post(title: &str, author: Uuid, editor: Option<Uuid>) -> Post {
    Post { id: Uuid::nil(), title: title.to_string(), author, editor }
}

fn is_dangling<T: std::fmt::Debug>(r: &Result<T, TxError>, field: &str) -> bool {
    matches!(
        r,
        Err(TxError::Validation(ValidationError::DanglingReference { model: "Post", field: f, target: "User" })) if *f == field
    )
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("data dir"));

    {
        let mut db = Database::open_at(dir.join("staged_parent"));
        let out = db.transaction(|tx| {
            let u = tx.create_user(user("ada"))?;
            let p = tx.create_post(post("hello", u, Some(u)))?;
            Ok((u, p))
        });
        check("a child may reference a parent staged in the same transaction", out.is_ok(), format!("{out:?}"));
        if let Ok((u, p)) = out {
            let row = db.post.get(p);
            check(
                "and the child is committed pointing at that parent",
                row.as_ref().is_some_and(|r| r.author == u && r.editor == Some(u)),
                format!("{row:?}"),
            );
            check("and the parent is committed", db.user.get(u).is_some(), String::new());
        }
    }

    {
        let mut db = Database::open_at(dir.join("staged_reads"));
        let committed = db.create_user(user("old")).unwrap();
        let out = db.transaction(|tx| {
            let u = tx.create_user(user("new"))?;
            check("get sees a row staged in the same transaction", tx.get_user(u).is_some_and(|r| r.name == "new"), String::new());
            let renamed = tx.update_user(u, User { id: u, name: "renamed".into() })?;
            check("update finds a row staged in the same transaction", renamed, String::new());
            check("and get then returns the staged update", tx.get_user(u).is_some_and(|r| r.name == "renamed"), String::new());
            let mut names: Vec<String> = tx.all_user().into_iter().map(|r| r.name).collect();
            names.sort();
            check("all lists committed and staged rows once each", names == ["old", "renamed"], format!("{names:?}"));
            tx.delete_user(committed);
            let names: Vec<String> = tx.all_user().into_iter().map(|r| r.name).collect();
            check("all drops a row deleted in the same transaction", names == ["renamed"], format!("{names:?}"));
            Ok(())
        });
        check("the read-your-writes transaction commits", out.is_ok(), format!("{out:?}"));
    }

    {
        let mut db = Database::open_at(dir.join("same_id_other_model"));
        let t = db.create_ticket(Ticket { id: 0, title: "t".into() }).unwrap();
        let out = db.transaction(|tx| {
            let n = tx.create_note(Note { id: 0, ticket: t, body: "first".into() })?;
            check("a staged row of another model with the same id does not hide the parent", tx.get_ticket(t).is_some(), format!("note {n}, ticket {t}"));
            tx.create_note(Note { id: 0, ticket: t, body: "second".into() })
        });
        check("a second child of a committed parent commits", out.is_ok(), format!("{out:?}"));
    }

    {
        let mut db = Database::open_at(dir.join("staged_update"));
        let out = db.transaction(|tx| {
            let a = tx.create_user(user("a"))?;
            let p = tx.create_post(post("p", a, None))?;
            let b = tx.create_user(user("b"))?;
            tx.update_post(p, Post { id: p, ..post("p", b, Some(b)) })?;
            Ok((p, b))
        });
        check("an update may point a child at a parent staged in the same transaction", out.is_ok(), format!("{out:?}"));
        if let Ok((p, b)) = out {
            let row = db.post.get(p);
            check("and the update is committed", row.as_ref().is_some_and(|r| r.author == b), format!("{row:?}"));
        }
    }

    {
        let mut db = Database::open_at(dir.join("retrying"));
        let out = db.transaction_optimistic(|tx| {
            let u = tx.create_user(user("opt"))?;
            tx.create_post(post("opt", u, None))
        });
        check("transaction_optimistic sees its own staged parent", out.is_ok(), format!("{out:?}"));
    }

    {
        let mut db = Database::open_at(dir.join("dangling"));
        let ghost = Uuid::from_u128(0xdead_beef);
        let required = db.transaction(|tx| tx.create_post(post("orphan", ghost, None)));
        check("a reference to an id that exists nowhere still fails", is_dangling(&required, "author"), format!("{required:?}"));
        let optional = db.transaction(|tx| {
            let u = tx.create_user(user("real"))?;
            tx.create_post(post("orphan", u, Some(ghost)))
        });
        check("an optional reference to an id that exists nowhere still fails", is_dangling(&optional, "editor"), format!("{optional:?}"));
        check("and the failed transaction left no rows", db.user.all().is_empty() && db.post.all().is_empty(), String::new());
    }

    {
        let mut db = Database::open_at(dir.join("staged_then_deleted"));
        let out = db.transaction(|tx| {
            let u = tx.create_user(user("gone"))?;
            let deleted = tx.delete_user(u);
            check("a staged parent can be deleted in the same transaction", deleted, String::new());
            check("and is then invisible to get", tx.get_user(u).is_none(), String::new());
            tx.create_post(post("orphan", u, None))
        });
        check("a parent staged and then deleted is not a valid reference", is_dangling(&out, "author"), format!("{out:?}"));
    }

    {
        let mut db = Database::open_at(dir.join("rolled_back"));
        let mut staged = None;
        let _ = db.transaction(|tx| {
            staged = Some(tx.create_user(user("doomed"))?);
            Err::<(), _>(TxError::Conflict)
        });
        let u = staged.expect("the first transaction staged a user");
        let out = db.transaction(|tx| tx.create_post(post("orphan", u, None)));
        check("a parent from a rolled-back transaction is not a valid reference", is_dangling(&out, "author"), format!("{out:?}"));
    }

    {
        let shared = Database::open_at(dir.join("concurrent")).shared();
        let out = shared.transaction_concurrent(4, |tx| {
            let u = tx.create_user(user("conc"))?;
            tx.create_post(post("conc", u, Some(u)))
        });
        check("transaction_concurrent sees its own staged parent", out.is_ok(), format!("{out:?}"));
        let ghost = Uuid::from_u128(0xfeed);
        let dangling = shared.transaction_concurrent(4, |tx| tx.create_post(post("orphan", ghost, None)));
        check("transaction_concurrent still refuses a dangling reference", is_dangling(&dangling, "author"), format!("{dangling:?}"));
        let deleted = shared.transaction_concurrent(4, |tx| {
            let u = tx.create_user(user("gone"))?;
            tx.delete_user(u);
            tx.create_post(post("orphan", u, None))
        });
        check("transaction_concurrent refuses a parent it staged and deleted", is_dangling(&deleted, "author"), format!("{deleted:?}"));
    }

    {
        let mut db = Database::open_at(dir.join("concurrent_same_id"));
        let t = db.create_ticket(Ticket { id: 0, title: "t".into() }).unwrap();
        db.commit().unwrap();
        let shared = db.shared();
        let out = shared.transaction_concurrent(4, |tx| {
            let n = tx.create_note(Note { id: 0, ticket: t, body: "first".into() })?;
            check(
                "transaction_concurrent: a staged row of another model with the same id does not hide the parent",
                tx.get_ticket(t).is_some(),
                format!("note {n}, ticket {t}"),
            );
            check(
                "transaction_concurrent: all lists only rows of its own model",
                tx.all_ticket().len() == 1,
                format!("{:?}", tx.all_ticket()),
            );
            tx.create_note(Note { id: 0, ticket: t, body: "second".into() })
        });
        check("transaction_concurrent: a second child of a committed parent commits", out.is_ok(), format!("{out:?}"));
    }

    let failures = unsafe { FAILURES };
    if failures > 0 {
        eprintln!("\n{failures} staged-reference check(s) failed");
        std::process::exit(1);
    }
    println!("\nall staged-reference checks passed");
}
"##;
