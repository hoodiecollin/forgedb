mod common;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const SCHEMA: &str = r#"
User {
  id: +uuid
  email: &string
  name: string
}

Post {
  id: +uuid
  slug: &string
  author: *User
}

Team {
  id: +uuid
  name: string
}

Member {
  id: +uuid
  team: *Team @on_delete(cascade)
  name: string
}

Badge {
  id: +uuid
  holder: ?Member @on_delete(set_null)
  label: string
}

Board {
  id: +uuid
  name: string
}

Article {
  id: +uuid
  board: *Board @on_delete(cascade)
  title: string
  labels: [Label]
}

Label {
  id: +uuid
  name: string
  articles: [Article]
}
"#;

const CASES: usize = 6;

static BUILD: OnceLock<Result<(PathBuf, PathBuf), String>> = OnceLock::new();
static FINISHED: AtomicUsize = AtomicUsize::new(0);

fn run_case(case: &str) {
    let built = BUILD.get_or_init(|| {
        std::panic::catch_unwind(|| common::generate_compile("txnintegrity", SCHEMA, DRIVER))
            .map_err(|e| {
                e.downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default()
            })
    });
    let (bin, proj) = match built {
        Ok(b) => b,
        Err(e) => panic!("the driver did not build:\n{e}"),
    };
    let out = std::process::Command::new(bin)
        .arg(proj.join("data").join(case))
        .arg(case)
        .output()
        .expect("run driver");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    println!("{stdout}");
    if FINISHED.fetch_add(1, Ordering::SeqCst) + 1 == CASES {
        let _ = std::fs::remove_dir_all(proj);
    }
    assert!(out.status.success(), "{case} checks failed:\n{stdout}\n{stderr}");
}

// REGRESSION(#630): tx.delete_<model> must apply @on_delete to committed and staged children
#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn a_transaction_delete_applies_on_delete_policies() {
    run_case("on_delete");
}

// REGRESSION(#631): a transaction must release the unique values it deletes or renames
#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn a_transaction_releases_unique_values_it_frees() {
    run_case("unique_release");
}

// REGRESSION(#632): a concurrent delete of a referenced parent must make one of the two commits conflict
#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn a_concurrent_parent_delete_conflicts_with_a_child_that_references_it() {
    run_case("concurrent_parent");
}

// REGRESSION(#634): tx.update_<model> must write the row named by its id argument
#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn a_transaction_update_writes_the_row_named_by_its_id_argument() {
    run_case("update_id");
}

// REGRESSION(#640): tx.update_<model> must not bring back a row whose latest version is deleted
#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn a_transaction_update_of_a_deleted_row_returns_false() {
    run_case("update_deleted");
}

// REGRESSION(#644): a committed transaction delete must remove the row's many-to-many links
#[test]
#[ignore = "compiles a generated crate; run with --ignored"]
fn a_transaction_delete_removes_many_to_many_links_at_commit() {
    run_case("m2m_unlink");
}

const DRIVER: &str = r##"mod database;
use database::*;

mod api;

use forgedb_types::Uuid;
use std::path::Path;

static mut FAILURES: u32 = 0;

fn check(what: &str, ok: bool, detail: String) {
    if ok {
        println!("  ok   {what}");
    } else {
        println!("  FAIL {what}\n       {detail}");
        unsafe { FAILURES += 1 }
    }
}

fn user(email: &str, name: &str) -> User {
    User { id: Uuid::nil(), email: email.to_string(), name: name.to_string() }
}

fn post(slug: &str, author: Uuid) -> Post {
    Post { id: Uuid::nil(), slug: slug.to_string(), author }
}

fn team(name: &str) -> Team {
    Team { id: Uuid::nil(), name: name.to_string() }
}

fn member(team: Uuid, name: &str) -> Member {
    Member { id: Uuid::nil(), team, name: name.to_string() }
}

fn badge(holder: Option<Uuid>, label: &str) -> Badge {
    Badge { id: Uuid::nil(), holder, label: label.to_string() }
}

fn is_referenced<T>(r: &Result<T, TxError>, model: &str, field: &str) -> bool {
    matches!(
        r,
        Err(TxError::Validation(ValidationError::ReferencedByChildren { model: m, field: f })) if *m == model && *f == field
    )
}

fn is_unique<T>(r: &Result<T, TxError>, model: &str, field: &str) -> bool {
    matches!(
        r,
        Err(TxError::Validation(ValidationError::Unique { model: m, field: f })) if *m == model && *f == field
    )
}

fn is_dangling<T>(r: &Result<T, TxError>) -> bool {
    matches!(r, Err(TxError::Validation(ValidationError::DanglingReference { .. })))
}

fn on_delete(dir: &Path) {
    {
        let mut db = Database::open_at(dir.join("restrict_committed"));
        let u = db.create_user(user("a@x", "a")).unwrap();
        db.create_post(post("a", u)).unwrap();
        let out = db.transaction(|tx| {
            let deleted = tx.delete_user(u);
            check("a delete refused by restrict returns false", !deleted, String::new());
            check("and the parent stays visible in the transaction", tx.get_user(u).is_some(), String::new());
            Ok(deleted)
        });
        check("restrict fails the transaction that deletes a parent with a committed child", is_referenced(&out, "Post", "author"), format!("{out:?}"));
        check("and the parent is still there", db.user.get(u).is_some(), String::new());
        let other = db.create_user(user("a2@x", "a2")).unwrap();
        let out = db.transaction(|tx| {
            tx.update_user(other, User { id: other, email: "a2@x".into(), name: "renamed".into() })?;
            tx.delete_user(u);
            Ok(())
        });
        check("a refused delete fails the whole transaction", is_referenced(&out, "Post", "author"), format!("{out:?}"));
        check("and nothing else in it commits", db.user.get(other).is_some_and(|r| r.name == "a2"), format!("{:?}", db.user.get(other)));
        let out = db.transaction_optimistic(|tx| Ok(tx.delete_user(u)));
        check("transaction_optimistic: restrict fails the transaction", is_referenced(&out, "Post", "author"), format!("{out:?}"));
    }

    {
        let mut db = Database::open_at(dir.join("restrict_staged"));
        let out = db.transaction(|tx| {
            let u = tx.create_user(user("b@x", "b"))?;
            tx.create_post(post("b", u))?;
            Ok(tx.delete_user(u))
        });
        check("restrict refuses to delete a parent whose child is staged in the same transaction", is_referenced(&out, "Post", "author"), format!("{out:?}"));
        check("and the refused transaction left no rows", db.user.all().is_empty() && db.post.all().is_empty(), String::new());
    }

    {
        let mut db = Database::open_at(dir.join("restrict_child_gone"));
        let u = db.create_user(user("c@x", "c")).unwrap();
        let p = db.create_post(post("c", u)).unwrap();
        let out = db.transaction(|tx| {
            tx.delete_post(p);
            Ok(tx.delete_user(u))
        });
        check("restrict allows the delete once the transaction deleted the child", matches!(out, Ok(true)), format!("{out:?}"));
        check("and both rows are gone", db.user.get(u).is_none() && db.post.get(p).is_none(), String::new());
    }

    {
        let mut db = Database::open_at(dir.join("cascade"));
        let t = db.create_team(team("t")).unwrap();
        let m1 = db.create_member(member(t, "m1")).unwrap();
        let b1 = db.create_badge(badge(Some(m1), "b1")).unwrap();
        let rolled_back = db.transaction(|tx| {
            let m2 = tx.create_member(member(t, "m2"))?;
            let b2 = tx.create_badge(badge(Some(m2), "b2"))?;
            let deleted = tx.delete_team(t);
            check("cascade deletes the parent", deleted && tx.get_team(t).is_none(), String::new());
            check("and its committed child", tx.get_member(m1).is_none(), format!("{:?}", tx.get_member(m1)));
            check("and its child staged in the same transaction", tx.get_member(m2).is_none(), format!("{:?}", tx.get_member(m2)));
            check("and set_null clears a committed grandchild's reference", tx.get_badge(b1).is_some_and(|b| b.holder.is_none()), format!("{:?}", tx.get_badge(b1)));
            check("and a staged grandchild's reference", tx.get_badge(b2).is_some_and(|b| b.holder.is_none()), format!("{:?}", tx.get_badge(b2)));
            Err::<(), _>(TxError::Conflict)
        });
        check("the cascading transaction rolled back", rolled_back.is_err(), format!("{rolled_back:?}"));
        check("a rollback restores the parent", db.team.get(t).is_some(), String::new());
        check("and the cascaded child", db.member.get(m1).is_some_and(|m| m.team == t), format!("{:?}", db.member.get(m1)));
        check("and the nulled reference", db.badge.get(b1).is_some_and(|b| b.holder == Some(m1)), format!("{:?}", db.badge.get(b1)));
        check("and no staged child survives", db.member.all().len() == 1 && db.badge.all().len() == 1, String::new());

        let out = db.transaction(|tx| Ok(tx.delete_team(t)));
        check("a committed cascade succeeds", matches!(out, Ok(true)), format!("{out:?}"));
        check("and removes the parent and its child", db.team.get(t).is_none() && db.member.get(m1).is_none(), String::new());
        check("and nulls the grandchild's reference", db.badge.get(b1).is_some_and(|b| b.holder.is_none()), format!("{:?}", db.badge.get(b1)));
    }

    {
        let shared = Database::open_at(dir.join("concurrent")).shared();
        let u = shared.transaction_concurrent(0, |tx| tx.create_user(user("d@x", "d"))).unwrap();
        shared.transaction_concurrent(0, |tx| tx.create_post(post("d", u))).unwrap();
        let out = shared.transaction_concurrent(0, |tx| Ok(tx.delete_user(u)));
        check("transaction_concurrent: restrict refuses a parent with a committed child", is_referenced(&out, "Post", "author"), format!("{out:?}"));
        let staged = shared.transaction_concurrent(0, |tx| {
            let v = tx.create_user(user("e@x", "e"))?;
            tx.create_post(post("e", v))?;
            Ok(tx.delete_user(v))
        });
        check("transaction_concurrent: restrict refuses a parent with a staged child", is_referenced(&staged, "Post", "author"), format!("{staged:?}"));

        let t = shared.transaction_concurrent(0, |tx| tx.create_team(team("ct"))).unwrap();
        let m = shared.transaction_concurrent(0, |tx| tx.create_member(member(t, "cm"))).unwrap();
        let b = shared.transaction_concurrent(0, |tx| tx.create_badge(badge(Some(m), "cb"))).unwrap();
        let out = shared.transaction_concurrent(0, |tx| {
            let m2 = tx.create_member(member(t, "cm2"))?;
            let deleted = tx.delete_team(t);
            Ok((deleted, tx.get_member(m).is_none(), tx.get_member(m2).is_none(), tx.get_badge(b).map(|b| b.holder)))
        });
        check("transaction_concurrent: cascade deletes committed and staged children and nulls the grandchild", matches!(out, Ok((true, true, true, Some(None)))), format!("{out:?}"));
        let after = shared.transaction_concurrent(0, |tx| Ok((tx.get_team(t).is_none(), tx.get_member(m).is_none(), tx.all_member().is_empty(), tx.get_badge(b).map(|b| b.holder))));
        check("transaction_concurrent: and the cascade is committed", matches!(after, Ok((true, true, true, Some(None)))), format!("{after:?}"));
    }
}

fn unique_release(dir: &Path) {
    let mut db = Database::open_at(dir.join("tx"));

    let out = db.transaction(|tx| {
        let a = tx.create_user(user("one@x", "a"))?;
        tx.delete_user(a);
        tx.create_user(user("one@x", "b"))
    });
    check("a value freed by deleting a staged row can be claimed again", out.is_ok(), format!("{out:?}"));

    let out = db.transaction(|tx| {
        let a = tx.create_user(user("two@x", "a"))?;
        tx.update_user(a, User { id: a, email: "two-renamed@x".into(), name: "a".into() })?;
        tx.create_user(user("two@x", "b"))
    });
    check("a value freed by renaming a staged row can be claimed again", out.is_ok(), format!("{out:?}"));

    let c = db.create_user(user("three@x", "c")).unwrap();
    let out = db.transaction(|tx| {
        tx.delete_user(c);
        tx.create_user(user("three@x", "c2"))
    });
    check("a value freed by deleting a committed row can be claimed again", out.is_ok(), format!("{out:?}"));
    let holders: Vec<String> = db.user.all().into_iter().filter(|u| u.email == "three@x").map(|u| u.name).collect();
    check("and after commit exactly the new row holds it", holders == ["c2"], format!("{holders:?}"));

    let d = db.create_user(user("four@x", "d")).unwrap();
    let out = db.transaction(|tx| {
        tx.update_user(d, User { id: d, email: "four-renamed@x".into(), name: "d".into() })?;
        tx.create_user(user("four@x", "d2"))
    });
    check("a value freed by renaming a committed row can be claimed again", out.is_ok(), format!("{out:?}"));

    let out = db.transaction(|tx| {
        let a = tx.create_user(user("five@x", "a"))?;
        tx.update_user(a, User { id: a, email: "five@x".into(), name: "a2".into() })
    });
    check("a staged row can be updated without changing its unique value", matches!(out, Ok(true)), format!("{out:?}"));

    let out = db.transaction(|tx| {
        let refused = tx.create_post(post("six", Uuid::from_u128(0xdead)));
        check("a create with a dangling reference is refused", is_dangling(&refused), format!("{refused:?}"));
        let u = tx.create_user(user("six@x", "f"))?;
        tx.create_post(post("six", u))
    });
    check("and the refused create does not keep its unique claim", out.is_ok(), format!("{out:?}"));

    let e = db.create_user(user("seven@x", "e")).unwrap();
    let out = db.transaction(|tx| tx.create_user(user("seven@x", "e2")));
    check("a committed value is still refused", is_unique(&out, "User", "email"), format!("{out:?}"));
    let out = db.transaction(|tx| {
        tx.create_user(user("eight@x", "a"))?;
        tx.create_user(user("eight@x", "b"))
    });
    check("a value staged twice is still refused", is_unique(&out, "User", "email"), format!("{out:?}"));
    let out = db.transaction(|tx| {
        let a = tx.create_user(user("nine@x", "a"))?;
        tx.delete_user(a);
        tx.create_user(user("nine@x", "b"))?;
        tx.create_user(user("nine@x", "c"))
    });
    check("a freed value can be claimed only once", is_unique(&out, "User", "email"), format!("{out:?}"));
    let out = db.transaction(|tx| tx.update_user(e, User { id: e, email: "one@x".into(), name: "e".into() }));
    check("an update to a value another committed row holds is still refused", is_unique(&out, "User", "email"), format!("{out:?}"));

    let shared = Database::open_at(dir.join("concurrent")).shared();
    let out = shared.transaction_concurrent(0, |tx| {
        let a = tx.create_user(user("one@x", "a"))?;
        tx.delete_user(a);
        tx.create_user(user("one@x", "b"))
    });
    check("transaction_concurrent: a value freed by deleting a staged row can be claimed again", out.is_ok(), format!("{out:?}"));
    let out = shared.transaction_concurrent(0, |tx| {
        let a = tx.create_user(user("two@x", "a"))?;
        tx.update_user(a, User { id: a, email: "two-renamed@x".into(), name: "a".into() })?;
        tx.create_user(user("two@x", "b"))
    });
    check("transaction_concurrent: a value freed by renaming a staged row can be claimed again", out.is_ok(), format!("{out:?}"));
    let c = shared.transaction_concurrent(0, |tx| tx.create_user(user("three@x", "c"))).unwrap();
    let out = shared.transaction_concurrent(0, |tx| {
        tx.delete_user(c);
        tx.create_user(user("three@x", "c2"))
    });
    check("transaction_concurrent: a value freed by deleting a committed row can be claimed again", out.is_ok(), format!("{out:?}"));
    let out = shared.transaction_concurrent(0, |tx| tx.create_user(user("three@x", "c3")));
    check("transaction_concurrent: and the claimed value is then refused", is_unique(&out, "User", "email"), format!("{out:?}"));
}

fn concurrent_parent(dir: &Path) {
    let shared = Database::open_at(dir.join("child_first")).shared();
    let p = shared.transaction_concurrent(0, |tx| tx.create_user(user("p@x", "p"))).unwrap();
    let child = shared.transaction_concurrent(0, |tx| {
        let deleted = shared.transaction_concurrent(0, |other| Ok(other.delete_user(p)));
        check("a concurrent transaction deletes the parent and commits", matches!(deleted, Ok(true)), format!("{deleted:?}"));
        tx.create_post(post("orphan", p))
    });
    check("a child whose parent was deleted concurrently fails to commit", matches!(child, Err(TxError::Conflict)), format!("{child:?}"));
    let state = shared.transaction_concurrent(0, |tx| Ok((tx.get_user(p).is_none(), tx.all_post().len())));
    check("and no child points at the deleted parent", matches!(state, Ok((true, 0))), format!("{state:?}"));

    let shared = Database::open_at(dir.join("delete_first")).shared();
    let p = shared.transaction_concurrent(0, |tx| tx.create_user(user("q@x", "q"))).unwrap();
    let deleted = shared.transaction_concurrent(0, |tx| {
        let gone = tx.delete_user(p);
        let child = shared.transaction_concurrent(0, |other| other.create_post(post("kept", p)));
        check("a concurrent transaction creates a child of the parent and commits", child.is_ok(), format!("{child:?}"));
        Ok(gone)
    });
    check("a parent delete that raced a new child fails to commit", matches!(deleted, Err(TxError::Conflict)), format!("{deleted:?}"));
    let state = shared.transaction_concurrent(0, |tx| {
        let posts = tx.all_post();
        let dangling = posts.iter().filter(|c| tx.get_user(c.author).is_none()).count();
        Ok((tx.get_user(p).is_some(), posts.len(), dangling))
    });
    check("and the parent survives with its child", matches!(state, Ok((true, 1, 0))), format!("{state:?}"));

    let retried = shared.transaction_concurrent(0, |tx| Ok(tx.delete_user(p)));
    check("a later delete of that parent is refused by restrict", is_referenced(&retried, "Post", "author"), format!("{retried:?}"));
}

fn update_id(dir: &Path) {
    let path = dir.join("tx");
    let (a, b) = {
        let mut db = Database::open_at(path.clone());
        let a = db.create_user(user("a@x", "a")).unwrap();
        let b = db.create_user(user("b@x", "b")).unwrap();
        let out = db.transaction(|tx| {
            let updated = tx.update_user(a, User { id: b, email: "a@x".into(), name: "a2".into() })?;
            check("inside the transaction get reads the update under the id argument", tx.get_user(a).is_some_and(|r| r.name == "a2" && r.id == a), format!("{:?}", tx.get_user(a)));
            Ok(updated)
        });
        check("an update whose record id differs from the id argument succeeds", matches!(out, Ok(true)), format!("{out:?}"));
        check("it writes the row named by the id argument", db.user.get(a).is_some_and(|r| r.name == "a2" && r.id == a), format!("{:?}", db.user.get(a)));
        check("and leaves the row named by the record's id alone", db.user.get(b).is_some_and(|r| r.name == "b" && r.email == "b@x"), format!("{:?}", db.user.get(b)));
        db.commit().unwrap();
        (a, b)
    };
    let db = Database::open_at(path.clone());
    check("after reopening, the id argument's row holds the update", db.user.get(a).is_some_and(|r| r.name == "a2" && r.id == a), format!("{:?}", db.user.get(a)));
    check("and the record id's row is unchanged", db.user.get(b).is_some_and(|r| r.name == "b"), format!("{:?}", db.user.get(b)));
    drop(db);

    let shared = Database::open_at(dir.join("concurrent")).shared();
    let a = shared.transaction_concurrent(0, |tx| tx.create_user(user("a@x", "a"))).unwrap();
    let b = shared.transaction_concurrent(0, |tx| tx.create_user(user("b@x", "b"))).unwrap();
    let out = shared.transaction_concurrent(0, |tx| tx.update_user(a, User { id: b, email: "a@x".into(), name: "a2".into() }));
    check("transaction_concurrent: an update whose record id differs succeeds", matches!(out, Ok(true)), format!("{out:?}"));
    let state = shared.transaction_concurrent(0, |tx| Ok((tx.get_user(a), tx.get_user(b))));
    let ok = matches!(&state, Ok((Some(ra), Some(rb))) if ra.name == "a2" && ra.id == a && rb.name == "b");
    check("transaction_concurrent: it writes the id argument's row and leaves the other alone", ok, format!("{state:?}"));
}

fn update_deleted(dir: &Path) {
    let mut db = Database::open_at(dir.join("tx"));
    let a = db.create_user(user("a@x", "a")).unwrap();
    let deleted = db.transaction(|tx| Ok(tx.delete_user(a)));
    check("a transaction deletes a committed row", matches!(deleted, Ok(true)), format!("{deleted:?}"));
    let out = db.transaction(|tx| tx.update_user(a, User { id: a, email: "a@x".into(), name: "back".into() }));
    check("an update of a row deleted by a committed transaction returns false", matches!(out, Ok(false)), format!("{out:?}"));
    check("and the row stays deleted", db.user.get(a).is_none(), format!("{:?}", db.user.get(a)));

    let b = db.create_user(user("b@x", "b")).unwrap();
    db.delete_user(b).unwrap();
    let out = db.transaction(|tx| tx.update_user(b, User { id: b, email: "b@x".into(), name: "back".into() }));
    check("an update of a row deleted outside a transaction returns false", matches!(out, Ok(false)), format!("{out:?}"));
    check("and the row stays deleted", db.user.get(b).is_none(), format!("{:?}", db.user.get(b)));

    let c = db.create_user(user("c@x", "c")).unwrap();
    let out = db.transaction(|tx| {
        tx.delete_user(c);
        let updated = tx.update_user(c, User { id: c, email: "c@x".into(), name: "back".into() })?;
        Ok((updated, tx.get_user(c).is_none()))
    });
    check("an update of a row deleted earlier in the same transaction returns false", matches!(out, Ok((false, true))), format!("{out:?}"));
    check("and the row is deleted after commit", db.user.get(c).is_none(), format!("{:?}", db.user.get(c)));

    let out = db.transaction(|tx| {
        let d = tx.create_user(user("d@x", "d"))?;
        tx.delete_user(d);
        tx.update_user(d, User { id: d, email: "d@x".into(), name: "back".into() })
    });
    check("an update of a row created and deleted in the same transaction returns false", matches!(out, Ok(false)), format!("{out:?}"));

    let shared = Database::open_at(dir.join("concurrent")).shared();
    let a = shared.transaction_concurrent(0, |tx| tx.create_user(user("a@x", "a"))).unwrap();
    shared.transaction_concurrent(0, |tx| Ok(tx.delete_user(a))).unwrap();
    let out = shared.transaction_concurrent(0, |tx| tx.update_user(a, User { id: a, email: "a@x".into(), name: "back".into() }));
    check("transaction_concurrent: an update of a row deleted by a committed transaction returns false", matches!(out, Ok(false)), format!("{out:?}"));
    let c = shared.transaction_concurrent(0, |tx| tx.create_user(user("c@x", "c"))).unwrap();
    let out = shared.transaction_concurrent(0, |tx| {
        tx.delete_user(c);
        tx.update_user(c, User { id: c, email: "c@x".into(), name: "back".into() })
    });
    check("transaction_concurrent: an update of a row deleted earlier in the same transaction returns false", matches!(out, Ok(false)), format!("{out:?}"));
    let state = shared.transaction_concurrent(0, |tx| Ok((tx.get_user(a).is_none(), tx.get_user(c).is_none())));
    check("transaction_concurrent: and both rows stay deleted", matches!(state, Ok((true, true))), format!("{state:?}"));
}

fn board(name: &str) -> Board {
    Board { id: Uuid::nil(), name: name.to_string() }
}

fn article(board: Uuid, title: &str) -> Article {
    Article { id: Uuid::nil(), board, title: title.to_string(), labels: () }
}

fn label(name: &str) -> Label {
    Label { id: Uuid::nil(), name: name.to_string(), articles: () }
}

fn m2m_unlink(dir: &Path) {
    {
        let mut db = Database::open_at(dir.join("tx"));
        let b = db.create_board(board("b")).unwrap();
        let a1 = db.create_article(article(b, "a1")).unwrap();
        let a2 = db.create_article(article(b, "a2")).unwrap();
        let l1 = db.create_label(label("l1")).unwrap();
        let l2 = db.create_label(label("l2")).unwrap();
        let _ = db.link_article_label(a1, l1);
        let _ = db.link_article_label(a1, l2);
        let _ = db.link_article_label(a2, l2);

        let out = db.transaction(|tx| {
            check("a linked row is deleted inside the transaction", tx.delete_article(a1), String::new());
            Err::<(), _>(TxError::Conflict)
        });
        check("a transaction that deletes a linked row and rolls back fails", out.is_err(), format!("{out:?}"));
        check("and the rolled-back delete leaves the row's links", db.article_labels(a1).len() == 2, format!("{:?}", db.article_labels(a1)));
        check("and the other side's links", db.label_articles(l1).len() == 1, format!("{:?}", db.label_articles(l1)));

        let out = db.transaction(|tx| Ok(tx.delete_article(a1)));
        check("a transaction deletes a linked row", matches!(out, Ok(true)), format!("{out:?}"));
        check("and the commit removes its links", db.article_labels(a1).is_empty(), format!("{:?}", db.article_labels(a1)));
        check("and from the other side", db.label_articles(l1).is_empty(), format!("{:?}", db.label_articles(l1)));
        check("and leaves other rows' links", db.label_articles(l2).iter().map(|a| a.id).collect::<Vec<_>>() == [a2], format!("{:?}", db.label_articles(l2)));

        let out = db.transaction(|tx| Ok(tx.delete_label(l2)));
        check("a transaction deletes a row on the right side of a link", matches!(out, Ok(true)), format!("{out:?}"));
        check("and the commit removes its links", db.label_articles(l2).is_empty(), format!("{:?}", db.label_articles(l2)));
        check("and from the other side", db.article_labels(a2).is_empty(), format!("{:?}", db.article_labels(a2)));

        let l3 = db.create_label(label("l3")).unwrap();
        let _ = db.link_article_label(a2, l3);
        let out = db.transaction(|tx| Ok(tx.delete_board(b)));
        check("a transaction cascades a delete onto a linked row", matches!(out, Ok(true)) && db.article.get(a2).is_none(), format!("{out:?}"));
        check("and the commit removes the cascaded row's links", db.article_labels(a2).is_empty() && db.label_articles(l3).is_empty(), format!("{:?} {:?}", db.article_labels(a2), db.label_articles(l3)));
    }

    let path = dir.join("concurrent");
    let (a1, a2, l1, l2) = {
        let mut db = Database::open_at(path.clone());
        let b = db.create_board(board("b")).unwrap();
        let a1 = db.create_article(article(b, "a1")).unwrap();
        let a2 = db.create_article(article(b, "a2")).unwrap();
        let l1 = db.create_label(label("l1")).unwrap();
        let l2 = db.create_label(label("l2")).unwrap();
        let _ = db.link_article_label(a1, l1);
        let _ = db.link_article_label(a2, l2);
        db.commit().unwrap();
        let shared = db.shared();
        let rolled_back = shared.transaction_concurrent(0, |tx| {
            tx.delete_article(a1);
            Err::<(), _>(TxError::Conflict)
        });
        check("transaction_concurrent: a delete that rolls back fails", rolled_back.is_err(), format!("{rolled_back:?}"));
        let out = shared.transaction_concurrent(0, |tx| Ok(tx.delete_board(b)));
        check("transaction_concurrent: a cascading delete of linked rows commits", matches!(out, Ok(true)), format!("{out:?}"));
        (a1, a2, l1, l2)
    };
    let db = Database::open_at(path);
    check("transaction_concurrent: the commit removes the cascaded rows' links", db.article_labels(a1).is_empty() && db.article_labels(a2).is_empty(), format!("{:?} {:?}", db.article_labels(a1), db.article_labels(a2)));
    check("transaction_concurrent: and from the other side", db.label_articles(l1).is_empty() && db.label_articles(l2).is_empty(), format!("{:?} {:?}", db.label_articles(l1), db.label_articles(l2)));
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("data dir"));
    let case = std::env::args().nth(2).expect("case");
    match case.as_str() {
        "on_delete" => on_delete(&dir),
        "unique_release" => unique_release(&dir),
        "concurrent_parent" => concurrent_parent(&dir),
        "update_id" => update_id(&dir),
        "update_deleted" => update_deleted(&dir),
        "m2m_unlink" => m2m_unlink(&dir),
        other => panic!("unknown case {other}"),
    }
    let failures = unsafe { FAILURES };
    if failures > 0 {
        eprintln!("\n{failures} {case} check(s) failed");
        std::process::exit(1);
    }
    println!("\nall {case} checks passed");
}
"##;
