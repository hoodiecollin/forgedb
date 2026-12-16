mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCHEMA: &str = r#"
Post {
  id: +u64
  title: string
  tags: [Tag]
}

Tag {
  id: +uuid
  name: string
  posts: [Post]
}
"#;

// REGRESSION(#633): link_<a>_<b> stored a link whose ends did not exist.
#[test]
#[ignore = "compiles a generated crate and the bindings, and runs node, python3 and go"]
fn a_link_to_a_missing_or_deleted_row_is_refused_on_every_surface() {
    let bindings = BindingsApp::build("linkmissing");
    bindings.run_all(&["link"]);
    drop(bindings);

    let (bin, proj) = common::generate_compile("linkmissing", SCHEMA, DRIVER);
    let out = Command::new(bin).arg(proj.join("data")).arg("link").output().expect("run driver");
    common::assert_driver_ok(&out, &proj, "a link to a missing row was not refused");
}

// REGRESSION(#635): the count methods returned stored row versions instead of live rows.
#[test]
#[ignore = "compiles a generated crate and the bindings, and runs node, python3 and go"]
fn count_returns_the_number_of_live_rows_on_every_surface() {
    let bindings = BindingsApp::build("countlive");
    bindings.run_all(&["count"]);
    drop(bindings);

    let (bin, proj) = common::generate_compile("countlive", SCHEMA, DRIVER);
    let out = Command::new(bin).arg(proj.join("data")).arg("count").output().expect("run driver");
    common::assert_driver_ok(&out, &proj, "a count did not return the live rows");
}

// REGRESSION(#640): an update of a deleted id wrote a live row and returned true.
#[test]
#[ignore = "compiles a generated crate and the bindings, and runs node, python3 and go"]
fn an_update_of_a_deleted_row_is_refused_on_every_surface() {
    let bindings = BindingsApp::build("updatedeleted");
    bindings.run_all(&["update"]);
    drop(bindings);

    let (bin, proj) = common::generate_compile("updatedeleted", SCHEMA, DRIVER);
    let out = Command::new(bin).arg(proj.join("data")).arg("update").output().expect("run driver");
    common::assert_driver_ok(&out, &proj, "an update of a deleted row was not refused");
}

// REGRESSION(#643): an update whose record carried another id wrote that id, and after a reopen it replaced the other row.
#[test]
#[ignore = "compiles a generated crate and the bindings, and runs node, python3 and go"]
fn an_update_keeps_the_id_it_was_called_with_across_a_reopen() {
    let bindings = BindingsApp::build("updateid");
    bindings.run_all(&["mismatch", "mismatch-reopen"]);
    drop(bindings);

    let (bin, proj) = common::generate_compile("updateid", SCHEMA, DRIVER);
    let out = Command::new(bin).arg(proj.join("data")).arg("mismatch").output().expect("run driver");
    common::assert_driver_ok(&out, &proj, "an update stored the record's id instead of the called id");
}

struct BindingsApp {
    dir: PathBuf,
}

impl Drop for BindingsApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl BindingsApp {
    fn build(tag: &str) -> Self {
        for (tool, arg) in [("node", "--version"), ("python3", "--version"), ("go", "version")] {
            assert!(
                Command::new(tool).arg(arg).output().is_ok(),
                "`{tool}` is not on PATH; run the test under `devbox run --`"
            );
        }
        let dir = std::env::temp_dir().join(format!("forgedb-{tag}-bindings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = BindingsApp { dir };
        let dir = &app.dir;
        common::write(&dir.join("schema.forge"), SCHEMA);
        common::write(
            &dir.join("forgedb.toml"),
            &format!(
                "[project]\nid = \"{tag}\"\n\n[generate]\ntargets = [\"rust\", \"node-runtime\", \"python-runtime\", \"go-runtime\"]\n\n[storage]\nfsync = \"never\"\n"
            ),
        );
        succeeded(&forgedb(dir, &["generate", "all"]), "forgedb generate all");
        succeeded(&forgedb(dir, &["build"]), "forgedb build");

        common::write(&dir.join("drive.js"), NODE_DRIVER);
        common::write(&dir.join("drive.py"), PYTHON_DRIVER);

        let go_dir = dir.join("generated/go");
        let _ = std::fs::remove_file(go_dir.join("forgedb_arrow.go"));
        common::write(&go_dir.join("go.mod"), "module forgedb\n\ngo 1.21\n");
        let drive = dir.join("generated/drive");
        common::write(
            &drive.join("go.mod"),
            "module drive\n\ngo 1.21\n\nrequire forgedb v0.0.0\n\nreplace forgedb => ../go\n",
        );
        common::write(&drive.join("main.go"), GO_DRIVER);
        let built = Command::new("go")
            .args(["build", "-o", "drive", "."])
            .current_dir(&drive)
            .env("CGO_ENABLED", "1")
            .output()
            .expect("run go build");
        succeeded(&built, "go build of the Go driver");
        app
    }

    fn run_all(&self, modes: &[&str]) {
        let dir = &self.dir;
        let data = |lang: &str| dir.join("data").join(format!("{}-{lang}", modes[0]));
        let mut failed = Vec::new();
        for mode in modes {
            let node = Command::new("node")
                .arg(dir.join("drive.js"))
                .arg(dir.join("generated/napi"))
                .arg(mode)
                .arg(data("node"))
                .output()
                .expect("run node");
            let python = Command::new("python3")
                .arg(dir.join("drive.py"))
                .arg(dir.join("generated/pyo3"))
                .arg(mode)
                .arg(data("python"))
                .output()
                .expect("run python3");
            let go = Command::new(dir.join("generated/drive/drive"))
                .arg(mode)
                .arg(data("go"))
                .output()
                .expect("run the Go driver");
            for (lang, out) in [("Node", &node), ("Python", &python), ("Go", &go)] {
                println!("{}", String::from_utf8_lossy(&out.stdout));
                if !out.status.success() {
                    failed.push(format!(
                        "{lang} ({mode}):\n{}\n{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    ));
                }
            }
        }
        assert!(failed.is_empty(), "binding checks failed:\n{}", failed.join("\n"));
    }
}

fn forgedb(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forgedb"))
        .args(args)
        .current_dir(dir)
        .env("FORGEDB_HOME", dir.join(".home"))
        .output()
        .expect("run forgedb")
}

fn succeeded(out: &Output, what: &str) {
    assert!(
        out.status.success(),
        "{what} failed:\n--- stdout ---\n{}\n--- stderr ---\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

const NODE_DRIVER: &str = r#"const [, , pkg, mode, data] = process.argv;
const { ForgeDb } = require(pkg);

let failures = 0;
function check(what, ok, detail) {
  if (ok) {
    console.log(`  ok   ${what}`);
  } else {
    console.log(`  FAIL ${what}\n       ${detail}`);
    failures += 1;
  }
}
function attempt(fn) {
  try {
    fn();
    return 'accepted';
  } catch (e) {
    return String(e && e.message);
  }
}

const db = ForgeDb.open(data);
const missingTag = '00000000-0000-4000-8000-0000000000aa';

if (mode === 'link') {
  const post = db.createPost({ id: 1, title: 'p', tags: null });
  const tag = db.createTag({ name: 't', posts: null });
  const gone = db.createTag({ name: 'gone', posts: null });
  db.createPost({ id: 2, title: 'gone', tags: null });
  db.deleteTag(gone);
  db.deletePost(2);

  let r = attempt(() => db.linkPostTag(post, tag));
  check('Node: a link between live rows is accepted', r === 'accepted', r);
  r = attempt(() => db.linkPostTag(99, tag));
  check('Node: a link from a missing Post is refused', r.includes('non-existent Post'), r);
  r = attempt(() => db.linkPostTag(post, missingTag));
  check('Node: a link to a missing Tag is refused', r.includes('non-existent Tag'), r);
  r = attempt(() => db.linkPostTag(post, gone));
  check('Node: a link to a deleted Tag is refused', r.includes('non-existent Tag'), r);
  r = attempt(() => db.linkPostTag(2, tag));
  check('Node: a link from a deleted Post is refused', r.includes('non-existent Post'), r);

  const linked = db.postTags(post).map((t) => t.id);
  check('Node: only the live link is stored', JSON.stringify(linked) === JSON.stringify([tag]), JSON.stringify(linked));
  const back = db.tagPosts(tag).map((p) => p.id);
  check('Node: the reverse side holds only the live link', JSON.stringify(back) === JSON.stringify([post]), JSON.stringify(back));
  check('Node: unlinking a missing link is a no-op', db.unlinkPostTag(99, missingTag) === false, 'returned true');
} else if (mode === 'count') {
  const counts = () => [db.countTag(), db.allTag().length];
  const a = db.createTag({ name: 'a', posts: null });
  const b = db.createTag({ name: 'b', posts: null });
  check('Node: countTag after two creates is 2', JSON.stringify(counts()) === '[2,2]', JSON.stringify(counts()));
  db.updateTag(a, { id: a, name: 'a2', posts: null });
  check('Node: countTag after an update is 2', JSON.stringify(counts()) === '[2,2]', JSON.stringify(counts()));
  db.deleteTag(b);
  check('Node: countTag after a delete is 1', JSON.stringify(counts()) === '[1,1]', JSON.stringify(counts()));
  db.createTag({ id: b, name: 'b again', posts: null });
  check('Node: countTag after a re-create is 2', JSON.stringify(counts()) === '[2,2]', JSON.stringify(counts()));
}

if (mode === 'mismatch') {
  db.createPost({ id: 10, title: 'a', tags: null });
  db.createPost({ id: 20, title: 'b', tags: null });
  const r = attempt(() => db.updatePost(10, { id: 20, title: 'x', tags: null }));
  check('Node: updatePost with another id in the record is accepted', r === 'accepted', r);
  const got = db.getPost(10);
  check('Node: the update keeps the id it was called with', got !== null && got.id === 10 && got.title === 'x', JSON.stringify(got));
}
if (mode === 'mismatch-reopen') {
  const rows = db.allPost().map((p) => `${p.id}:${p.title}`).sort();
  check('Node: after a reopen each id keeps its own row', JSON.stringify(rows) === JSON.stringify(['10:x', '20:b']), JSON.stringify(rows));
}

let pending = Promise.resolve();
if (mode === 'update') {
  const gone = db.createTag({ name: 'gone', posts: null });
  db.deleteTag(gone);
  check('Node: updateTag of a deleted id returns false', db.updateTag(gone, { id: gone, name: 'zombie', posts: null }) === false, 'returned true');
  check('Node: updateTag of a missing id returns false', db.updateTag(missingTag, { id: missingTag, name: 'never', posts: null }) === false, 'returned true');
  pending = db.updateTagAsync(gone, { id: gone, name: 'zombie', posts: null }).then(
    (r) => check('Node: updateTagAsync of a deleted id returns false', r === false, JSON.stringify(r)),
    (e) => check('Node: updateTagAsync of a deleted id returns false', false, String(e)),
  ).then(() => {
    check('Node: the deleted row stays deleted', db.getTag(gone) === null && db.countTag() === 0, JSON.stringify([db.getTag(gone), db.countTag()]));
    db.createTag({ id: gone, name: 'again', posts: null });
    check('Node: a re-created id updates again', db.updateTag(gone, { id: gone, name: 'renamed', posts: null }) === true, 'returned false');
  });
}

pending.then(() => {
  db.commit();
  if (failures > 0) {
    console.error(`${failures} Node check(s) failed`);
    process.exit(1);
  }
});
"#;

const PYTHON_DRIVER: &str = r#"import sys

pkg, mode, data = sys.argv[1], sys.argv[2], sys.argv[3]
sys.path.insert(0, pkg)
import forgedb

failures = 0


def check(what, ok, detail):
    global failures
    if ok:
        print(f"  ok   {what}")
    else:
        print(f"  FAIL {what}\n       {detail}")
        failures += 1


def attempt(fn):
    try:
        fn()
        return "accepted"
    except forgedb.ForgeDbError as e:
        return str(e)


db = forgedb.ForgeDb.open(data)
missing_tag = "00000000-0000-4000-8000-0000000000aa"

if mode == "link":
    post = db.create_post({"id": 1, "title": "p", "tags": None})
    tag = db.create_tag({"name": "t", "posts": None})
    gone = db.create_tag({"name": "gone", "posts": None})
    db.create_post({"id": 2, "title": "gone", "tags": None})
    db.delete_tag(gone)
    db.delete_post(2)

    r = attempt(lambda: db.link_post_tag(post, tag))
    check("Python: a link between live rows is accepted", r == "accepted", r)
    r = attempt(lambda: db.link_post_tag(99, tag))
    check("Python: a link from a missing Post is refused", "non-existent Post" in r, r)
    r = attempt(lambda: db.link_post_tag(post, missing_tag))
    check("Python: a link to a missing Tag is refused", "non-existent Tag" in r, r)
    r = attempt(lambda: db.link_post_tag(post, gone))
    check("Python: a link to a deleted Tag is refused", "non-existent Tag" in r, r)
    r = attempt(lambda: db.link_post_tag(2, tag))
    check("Python: a link from a deleted Post is refused", "non-existent Post" in r, r)

    linked = [t.id for t in db.post_tags(post)]
    check("Python: only the live link is stored", linked == [tag], linked)
    back = [p.id for p in db.tag_posts(tag)]
    check("Python: the reverse side holds only the live link", back == [post], back)
    check("Python: unlinking a missing link is a no-op", db.unlink_post_tag(99, missing_tag) is False, "returned True")
elif mode == "mismatch":
    db.create_post({"id": 10, "title": "a", "tags": None})
    db.create_post({"id": 20, "title": "b", "tags": None})
    r = attempt(lambda: db.update_post(10, {"id": 20, "title": "x", "tags": None}))
    check("Python: update_post with another id in the record is accepted", r == "accepted", r)
    got = db.get_post(10)
    check("Python: the update keeps the id it was called with", got is not None and (got.id, got.title) == (10, "x"), got and got.to_dict())
elif mode == "mismatch-reopen":
    rows = sorted(f"{p.id}:{p.title}" for p in db.all_post())
    check("Python: after a reopen each id keeps its own row", rows == ["10:x", "20:b"], rows)
elif mode == "update":
    gone = db.create_tag({"name": "gone", "posts": None})
    db.delete_tag(gone)
    r = db.update_tag(gone, {"id": gone, "name": "zombie", "posts": None})
    check("Python: update_tag of a deleted id returns False", r is False, r)
    r = db.update_tag(missing_tag, {"id": missing_tag, "name": "never", "posts": None})
    check("Python: update_tag of a missing id returns False", r is False, r)
    check("Python: the deleted row stays deleted", db.get_tag(gone) is None and db.count_tag() == 0, (db.get_tag(gone), db.count_tag()))
    db.create_tag({"id": gone, "name": "again", "posts": None})
    r = db.update_tag(gone, {"id": gone, "name": "renamed", "posts": None})
    check("Python: a re-created id updates again", r is True, r)
else:
    def counts():
        return (db.count_tag(), len(db.all_tag()))

    a = db.create_tag({"name": "a", "posts": None})
    b = db.create_tag({"name": "b", "posts": None})
    check("Python: count_tag after two creates is 2", counts() == (2, 2), counts())
    db.update_tag(a, {"id": a, "name": "a2", "posts": None})
    check("Python: count_tag after an update is 2", counts() == (2, 2), counts())
    db.delete_tag(b)
    check("Python: count_tag after a delete is 1", counts() == (1, 1), counts())
    db.create_tag({"id": b, "name": "b again", "posts": None})
    check("Python: count_tag after a re-create is 2", counts() == (2, 2), counts())

db.commit()
if failures:
    print(f"{failures} Python check(s) failed", file=sys.stderr)
    sys.exit(1)
"#;

const GO_DRIVER: &str = r#"package main

import (
	"fmt"
	"os"
	"sort"
	"strings"

	"forgedb"
)

var failures int

func check(what string, ok bool, detail string) {
	if ok {
		fmt.Printf("  ok   %s\n", what)
	} else {
		fmt.Printf("  FAIL %s\n       %s\n", what, detail)
		failures++
	}
}

func refused(err error, target string) bool {
	return err != nil && strings.Contains(err.Error(), "non-existent "+target)
}

const missingTag = "00000000-0000-4000-8000-0000000000aa"

func link(db *forgedb.DB) {
	post, _ := db.InsertPost(forgedb.Post{Id: 1, Title: "p"})
	tag, _ := db.InsertTag(forgedb.Tag{Name: "t"})
	gone, _ := db.InsertTag(forgedb.Tag{Name: "gone"})
	db.InsertPost(forgedb.Post{Id: 2, Title: "gone"})
	db.DeleteTag(gone)
	db.DeletePost(2)

	err := db.LinkPostTag(post, tag)
	check("Go: a link between live rows is accepted", err == nil, fmt.Sprint(err))
	err = db.LinkPostTag(99, tag)
	check("Go: a link from a missing Post is refused", refused(err, "Post"), fmt.Sprint(err))
	err = db.LinkPostTag(post, missingTag)
	check("Go: a link to a missing Tag is refused", refused(err, "Tag"), fmt.Sprint(err))
	err = db.LinkPostTag(post, gone)
	check("Go: a link to a deleted Tag is refused", refused(err, "Tag"), fmt.Sprint(err))
	err = db.LinkPostTag(2, tag)
	check("Go: a link from a deleted Post is refused", refused(err, "Post"), fmt.Sprint(err))

	tags, _ := db.PostTags(post)
	check("Go: only the live link is stored", len(tags) == 1 && tags[0].Id == tag, fmt.Sprint(tags))
	posts, _ := db.TagPosts(tag)
	check("Go: the reverse side holds only the live link", len(posts) == 1 && posts[0].Id == post, fmt.Sprint(posts))
	removed, err := db.UnlinkPostTag(99, missingTag)
	check("Go: unlinking a missing link is a no-op", !removed && err == nil, fmt.Sprint(removed, err))
}

func count(db *forgedb.DB) {
	counts := func() string {
		n, err := db.CountTag()
		async := <-db.CountTagAsync()
		all, _ := db.AllTag()
		return fmt.Sprintf("%d %d %d %v %v", n, async.Value, len(all), err, async.Err)
	}
	a, _ := db.InsertTag(forgedb.Tag{Name: "a"})
	b, _ := db.InsertTag(forgedb.Tag{Name: "b"})
	got := counts()
	check("Go: CountTag and CountTagAsync after two creates are 2", got == "2 2 2 <nil> <nil>", got)
	db.UpdateTag(a, forgedb.Tag{Id: a, Name: "a2"})
	got = counts()
	check("Go: CountTag and CountTagAsync after an update are 2", got == "2 2 2 <nil> <nil>", got)
	db.DeleteTag(b)
	got = counts()
	check("Go: CountTag and CountTagAsync after a delete are 1", got == "1 1 1 <nil> <nil>", got)
	db.InsertTag(forgedb.Tag{Id: b, Name: "b again"})
	got = counts()
	check("Go: CountTag and CountTagAsync after a re-create are 2", got == "2 2 2 <nil> <nil>", got)
}

func update(db *forgedb.DB) {
	gone, _ := db.InsertTag(forgedb.Tag{Name: "gone"})
	db.DeleteTag(gone)
	ok, err := db.UpdateTag(gone, forgedb.Tag{Id: gone, Name: "zombie"})
	check("Go: UpdateTag of a deleted id returns false", !ok && err == nil, fmt.Sprint(ok, err))
	async := <-db.UpdateTagAsync(gone, forgedb.Tag{Id: gone, Name: "zombie"})
	check("Go: UpdateTagAsync of a deleted id returns false", !async.Value && async.Err == nil, fmt.Sprint(async.Value, async.Err))
	ok, err = db.UpdateTag(missingTag, forgedb.Tag{Id: missingTag, Name: "never"})
	check("Go: UpdateTag of a missing id returns false", !ok && err == nil, fmt.Sprint(ok, err))
	row, _ := db.GetTag(gone)
	n, _ := db.CountTag()
	check("Go: the deleted row stays deleted", row == nil && n == 0, fmt.Sprint(row, n))
	db.InsertTag(forgedb.Tag{Id: gone, Name: "again"})
	ok, err = db.UpdateTag(gone, forgedb.Tag{Id: gone, Name: "renamed"})
	check("Go: a re-created id updates again", ok && err == nil, fmt.Sprint(ok, err))
}

func mismatch(db *forgedb.DB) {
	db.InsertPost(forgedb.Post{Id: 10, Title: "a"})
	db.InsertPost(forgedb.Post{Id: 20, Title: "b"})
	ok, err := db.UpdatePost(10, forgedb.Post{Id: 20, Title: "x"})
	check("Go: UpdatePost with another id in the record is accepted", ok && err == nil, fmt.Sprint(ok, err))
	got, _ := db.GetPost(10)
	check("Go: the update keeps the id it was called with", got != nil && got.Id == 10 && got.Title == "x", fmt.Sprint(got))
}

func mismatchReopen(db *forgedb.DB) {
	posts, _ := db.AllPost()
	rows := []string{}
	for _, p := range posts {
		rows = append(rows, fmt.Sprintf("%d:%s", p.Id, p.Title))
	}
	sort.Strings(rows)
	got := strings.Join(rows, ",")
	check("Go: after a reopen each id keeps its own row", got == "10:x,20:b", got)
}

func main() {
	mode, data := os.Args[1], os.Args[2]
	db, err := forgedb.Open(data)
	if err != nil {
		fmt.Fprintln(os.Stderr, "open:", err)
		os.Exit(1)
	}
	switch mode {
	case "link":
		link(db)
	case "count":
		count(db)
	case "update":
		update(db)
	case "mismatch":
		mismatch(db)
	case "mismatch-reopen":
		mismatchReopen(db)
	}
	db.Commit()
	db.Close()
	if failures > 0 {
		fmt.Fprintf(os.Stderr, "%d Go check(s) failed\n", failures)
		os.Exit(1)
	}
}
"#;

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

fn post(id: u64) -> Post {
    Post { id, title: format!("post {id}"), tags: () }
}

fn tag(id: Uuid, name: &str) -> Tag {
    Tag { id, name: name.to_string(), posts: () }
}

fn is_dangling(r: &Result<(), ValidationError>, target: &str) -> bool {
    matches!(r, Err(ValidationError::DanglingReference { target: t, .. }) if *t == target)
}

fn link(dir: std::path::PathBuf) {
    let mut db = Database::open_at(dir);
    let p = db.create_post(post(1)).unwrap();
    let t = db.create_tag(tag(Uuid::nil(), "t")).unwrap();
    let gone = db.create_tag(tag(Uuid::nil(), "gone")).unwrap();
    db.create_post(post(2)).unwrap();
    assert!(db.delete_tag(gone).unwrap());
    assert!(db.delete_post(2).unwrap());
    let missing = Uuid::new_v4();

    eq("Rust: a link between live rows is accepted", db.link_post_tag(p, t), Ok(()));
    let r = db.link_post_tag(99, t);
    check("Rust: a link from a missing Post is DanglingReference", is_dangling(&r, "Post"), format!("{r:?}"));
    let r = db.link_post_tag(p, missing);
    check("Rust: a link to a missing Tag is DanglingReference", is_dangling(&r, "Tag"), format!("{r:?}"));
    let r = db.link_post_tag(p, gone);
    check("Rust: a link to a deleted Tag is DanglingReference", is_dangling(&r, "Tag"), format!("{r:?}"));
    let r = db.link_post_tag(2, t);
    check("Rust: a link from a deleted Post is DanglingReference", is_dangling(&r, "Post"), format!("{r:?}"));
    check(
        "Rust: the refusal names the relation field",
        r.as_ref().err().is_some_and(|e| e.to_string().contains("Tag.posts")),
        format!("{r:?}"),
    );

    eq("Rust: only the live link is stored", db.post_tags(p).iter().map(|t| t.id).collect::<Vec<_>>(), vec![t]);
    eq("Rust: the reverse side holds only the live link", db.tag_posts(t).iter().map(|p| p.id).collect::<Vec<_>>(), vec![p]);
    eq("Rust: unlinking a missing link is a no-op", db.unlink_post_tag(99, missing), false);

    let doomed = db.create_tag(tag(Uuid::nil(), "doomed")).unwrap();
    db.link_post_tag(p, doomed).unwrap();
    assert!(db.delete_tag(doomed).unwrap());
    db.create_tag(tag(doomed, "reborn")).unwrap();
    eq(
        "Rust: deleting a row removes its links, so a re-created id starts unlinked",
        db.post_tags(p).iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t],
    );
}

async fn metrics(router: axum::Router) -> serde_json::Value {
    let req = Request::builder().method(Method::GET).uri("/metrics").body(Body::empty()).unwrap();
    let resp = router.oneshot(req).await.expect("router call");
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.expect("read body");
    serde_json::from_slice(&bytes).expect("metrics is JSON")
}

async fn count(dir: std::path::PathBuf) {
    let db = Arc::new(RwLock::new(Database::open_at(dir)));
    let r = || api::create_router(db.clone());
    let live = |db: &Database| (db.tag.live_count(), db.tag.all().len());

    let (a, b) = {
        let mut w = db.write().await;
        (w.create_tag(tag(Uuid::nil(), "a")).unwrap(), w.create_tag(tag(Uuid::nil(), "b")).unwrap())
    };
    eq("Rust: live_count after two creates is 2", live(&*db.read().await), (2, 2));

    db.write().await.update_tag(a, tag(a, "a2")).unwrap();
    eq("Rust: live_count after an update is 2", live(&*db.read().await), (2, 2));

    db.write().await.delete_tag(b).unwrap();
    eq("Rust: live_count after a delete is 1", live(&*db.read().await), (1, 1));
    let m = metrics(r()).await;
    eq("REST: /metrics counts live rows per model", m["rows_per_model"]["Tag"].clone(), serde_json::json!(1));
    eq("REST: /metrics total counts live rows", m["total_rows"].clone(), serde_json::json!(1));

    db.write().await.create_tag(tag(b, "b again")).unwrap();
    eq("Rust: live_count after a re-create is 2", live(&*db.read().await), (2, 2));
    let m = metrics(r()).await;
    eq("REST: /metrics after a re-create is 2", m["rows_per_model"]["Tag"].clone(), serde_json::json!(2));

    let watermark = db.read().await.tag.row_count();
    eq("Rust: row_count is still the row-version watermark", watermark, 5);
}

async fn call(router: axum::Router, method: Method, uri: &str, body: Option<serde_json::Value>) -> u16 {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty))
        .unwrap();
    router.oneshot(req).await.expect("router call").status().as_u16()
}

async fn update(dir: std::path::PathBuf) {
    let db = Arc::new(RwLock::new(Database::open_at(dir)));
    let r = || api::create_router(db.clone());

    let gone = db.write().await.create_tag(tag(Uuid::nil(), "gone")).unwrap();
    assert!(db.write().await.delete_tag(gone).unwrap());
    let missing = Uuid::new_v4();

    eq("Rust: update_tag of a deleted id is Ok(false)", db.write().await.update_tag(gone, tag(gone, "zombie")), Ok(false));
    eq("Rust: storage update of a deleted id is Ok(false)", db.write().await.tag.update(gone, tag(gone, "zombie")), Ok(false));
    eq("Rust: update_tag of a missing id is Ok(false)", db.write().await.update_tag(missing, tag(missing, "never")), Ok(false));

    let body = serde_json::json!({ "id": gone.to_string(), "name": "zombie" });
    let missing_body = serde_json::json!({ "id": missing.to_string(), "name": "never" });
    let missing_status = call(r(), Method::PUT, &format!("/api/tag/{missing}"), Some(missing_body)).await;
    eq("REST: PUT of a missing id is 404", missing_status, 404);
    let status = call(r(), Method::PUT, &format!("/api/tag/{gone}"), Some(body)).await;
    eq("REST: PUT of a deleted id is 404, like a missing id", status, missing_status);
    eq("REST: GET of the deleted id is still 404", call(r(), Method::GET, &format!("/api/tag/{gone}"), None).await, 404);

    {
        let db = db.read().await;
        eq("Rust: the deleted row stays deleted", (db.tag.get(gone).map(|t| t.name), db.tag.live_count()), (None, 0));
    }

    db.write().await.create_tag(tag(gone, "again")).unwrap();
    eq("Rust: a re-created id updates again", db.write().await.update_tag(gone, tag(gone, "renamed")), Ok(true));
}

fn titled(id: u64, title: &str) -> Post {
    Post { id, title: title.to_string(), tags: () }
}

fn rows(db: &Database) -> Vec<(u64, String)> {
    let mut rows: Vec<(u64, String)> = db.post.all().into_iter().map(|p| (p.id, p.title)).collect();
    rows.sort();
    rows
}

async fn mismatch(dir: std::path::PathBuf) {
    {
        let db = Arc::new(RwLock::new(Database::open_at(dir.clone())));
        {
            let mut w = db.write().await;
            for (id, title) in [(10, "a"), (20, "b"), (30, "c"), (40, "d"), (50, "e"), (60, "f")] {
                w.create_post(titled(id, title)).unwrap();
            }
            eq("Rust: update_post with another id in the record is Ok(true)", w.update_post(10, titled(20, "x")), Ok(true));
            eq("Rust: storage update with another id in the record is Ok(true)", w.post.update(50, titled(60, "z")), Ok(true));
            eq(
                "Rust: the updates keep the ids they were called with",
                (w.post.get(10).map(|p| (p.id, p.title)), w.post.get(50).map(|p| (p.id, p.title))),
                (Some((10, "x".to_string())), Some((50, "z".to_string()))),
            );
        }
        let body = serde_json::json!({ "id": 40, "title": "y" });
        let status = call(api::create_router(db.clone()), Method::PUT, "/api/post/30", Some(body)).await;
        eq("REST: PUT with another id in the body is 200", status, 200);
        eq(
            "REST: the PUT kept the id in the path",
            db.read().await.post.get(30).map(|p| (p.id, p.title)),
            Some((30, "y".to_string())),
        );
        let _ = db.write().await.commit();
    }

    let db = Database::open_at(dir);
    let want: Vec<(u64, String)> = [(10, "x"), (20, "b"), (30, "y"), (40, "d"), (50, "z"), (60, "f")]
        .into_iter()
        .map(|(id, t)| (id, t.to_string()))
        .collect();
    eq("Rust: after a reopen each id keeps its own row", rows(&db), want);
    eq("Rust: after a reopen no row was lost", db.post.live_count(), 6);
}

#[tokio::main]
async fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("data dir arg"));
    let mode = std::env::args().nth(2).expect("mode arg");
    let _ = std::fs::remove_dir_all(&dir);

    match mode.as_str() {
        "link" => link(dir),
        "count" => count(dir).await,
        "update" => update(dir).await,
        "mismatch" => mismatch(dir).await,
        other => panic!("unknown mode {other}"),
    }

    let failures = unsafe { FAILURES };
    if failures > 0 {
        eprintln!("\n{failures} {mode} check(s) failed");
        std::process::exit(1);
    }
    println!("\nall {mode} checks passed");
}
"##;
