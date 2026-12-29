use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Map, Value as Json};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::rpc::{closest, status_paths, Files};
use super::*;
use crate::notifications::tests::{connect, private_bus};
use crate::portal::dialog::{BoxFuture, Dialogs, Placer};
use crate::state::StateHub;
use crate::store::Store;

/// A choice as the call sends it: `(ssa(ss)s)`.
type RawChoice = (String, String, Vec<(String, String)>, String);

fn owned(v: Value<'_>) -> OwnedValue {
    OwnedValue::try_from(v).unwrap()
}

fn bytes(s: &str) -> OwnedValue {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    owned(Value::from(b))
}

fn options(pairs: Vec<(&str, OwnedValue)>) -> HashMap<String, OwnedValue> {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

fn filter(name: &str, rules: &[(u32, &str)]) -> (String, Vec<(u32, String)>) {
    (
        name.to_owned(),
        rules.iter().map(|(k, p)| (*k, (*p).to_owned())).collect(),
    )
}

fn images_and_text() -> Vec<(String, Vec<(u32, String)>)> {
    vec![
        filter("Images", &[(0, "*.png"), (1, "image/jpeg")]),
        filter("Text", &[(0, "*.txt")]),
    ]
}

fn results(v: Json) -> Map<String, Json> {
    v.as_object().unwrap().clone()
}

fn answer(response: u32, v: Json) -> Answer {
    Answer {
        response,
        results: results(v),
    }
}

// --- the call's options --------------------------------------------------

#[test]
fn an_open_reads_every_option_it_has() {
    let choices: Vec<RawChoice> = vec![
        (
            "doc".into(),
            "Send as document".into(),
            vec![],
            "true".into(),
        ),
        (
            "enc".into(),
            "Encoding".into(),
            vec![
                ("utf8".into(), "UTF-8".into()),
                ("latin1".into(), "Latin-1".into()),
            ],
            "nope".into(),
        ),
    ];
    let o = options(vec![
        ("accept_label", owned(Value::from("_Attach"))),
        ("modal", owned(Value::from(true))),
        ("multiple", owned(Value::from(true))),
        ("directory", owned(Value::from(false))),
        ("filters", owned(Value::from(images_and_text()))),
        (
            "current_filter",
            owned(Value::from(filter("Text", &[(0, "*.txt")]))),
        ),
        ("choices", owned(Value::from(choices))),
        ("current_folder", bytes("/home/me/./Downloads/")),
        // Save-only options are not an open's.
        ("current_name", owned(Value::from("x.txt"))),
        ("current_file", bytes("/home/me/x.txt")),
    ]);
    let r = Request::new(Method::Open, "Attach".into(), &o).unwrap();
    assert_eq!(r.accept_label, "Attach");
    assert!(r.multiple);
    assert!(!r.directory);
    assert_eq!(r.filters.len(), 2);
    assert_eq!(
        r.filters[0].rules,
        vec![Rule::Glob("*.png".into()), Rule::Mime("image/jpeg".into())]
    );
    assert_eq!(r.current_filter, Some(1));
    assert_eq!(r.choices.len(), 2);
    // An initial value not among the options: the first.
    assert_eq!(r.choices[1].initial, "utf8");
    assert_eq!(r.current_folder, Some(PathBuf::from("/home/me/Downloads")));
    assert_eq!(r.current_name, "");
    assert_eq!(r.current_file, None);

    let view = r.view("/home/me");
    assert_eq!(view["method"], "open");
    assert_eq!(view["title"], "Attach");
    assert_eq!(view["acceptLabel"], "Attach");
    assert_eq!(
        view["filters"][0],
        json!({"name": "Images", "patterns": ["*.png", "image/jpeg"]})
    );
    assert_eq!(view["currentFilter"], 1);
    assert_eq!(view["choices"][0]["initial"], "true");
    assert_eq!(view["currentFolder"], "/home/me/Downloads");
    assert_eq!(view["home"], "/home/me");
}

#[test]
fn a_save_reads_its_name_and_file() {
    let o = options(vec![
        ("current_name", owned(Value::from("../../evil/report.pdf"))),
        ("current_file", bytes("/home/me/report.pdf")),
        ("current_folder", bytes("relative/is/ignored")),
        ("multiple", owned(Value::from(true))),
    ]);
    let r = Request::new(Method::Save, "Save".into(), &o).unwrap();
    // A name, never a path.
    assert_eq!(r.current_name, "report.pdf");
    assert_eq!(r.current_file, Some(PathBuf::from("/home/me/report.pdf")));
    assert_eq!(r.current_folder, None);
    // Open-only.
    assert!(!r.multiple);
}

#[test]
fn a_current_filter_not_in_the_list_is_still_offered() {
    // Alone.
    let o = options(vec![(
        "current_filter",
        owned(Value::from(filter("PDF", &[(1, "application/pdf")]))),
    )]);
    let r = Request::new(Method::Open, String::new(), &o).unwrap();
    assert_eq!(r.filters.len(), 1);
    assert_eq!(r.current_filter, Some(0));
    // By name when its patterns differ, else added.
    let o = options(vec![
        ("filters", owned(Value::from(images_and_text()))),
        (
            "current_filter",
            owned(Value::from(filter("Images", &[(0, "*.gif")]))),
        ),
    ]);
    assert_eq!(
        Request::new(Method::Open, String::new(), &o)
            .unwrap()
            .current_filter,
        Some(0)
    );
    let o = options(vec![
        ("filters", owned(Value::from(images_and_text()))),
        (
            "current_filter",
            owned(Value::from(filter("Audio", &[(1, "audio/*")]))),
        ),
    ]);
    let r = Request::new(Method::Open, String::new(), &o).unwrap();
    assert_eq!(r.current_filter, Some(2));
    assert_eq!(r.filters[2].name, "Audio");
}

#[test]
fn save_files_refuses_names_that_leave_the_folder() {
    let names = |list: &[&str]| -> OwnedValue {
        let raw: Vec<Vec<u8>> = list
            .iter()
            .map(|n| {
                let mut b = n.as_bytes().to_vec();
                b.push(0);
                b
            })
            .collect();
        owned(Value::from(raw))
    };
    let ok = Request::new(
        Method::SaveFiles,
        String::new(),
        &options(vec![("files", names(&["a.pdf", "b.pdf"]))]),
    )
    .unwrap();
    assert_eq!(ok.files, vec!["a.pdf", "b.pdf"]);
    // SaveFiles has no filters.
    let with_filters = options(vec![
        ("files", names(&["a"])),
        ("filters", owned(Value::from(images_and_text()))),
    ]);
    assert!(
        Request::new(Method::SaveFiles, String::new(), &with_filters)
            .unwrap()
            .filters
            .is_empty()
    );
    for bad in [&["../x"][..], &["a/b"], &[".."], &[""]] {
        assert!(
            Request::new(
                Method::SaveFiles,
                String::new(),
                &options(vec![("files", names(bad))])
            )
            .is_err(),
            "{bad:?}"
        );
    }
}

#[test]
fn options_of_the_wrong_type_are_ignored() {
    let o = options(vec![
        ("filters", owned(Value::from("not filters"))),
        ("multiple", owned(Value::from("yes"))),
        ("current_folder", owned(Value::from("/a/string/not/bytes"))),
        ("accept_label", owned(Value::from(3u32))),
    ]);
    let r = Request::new(Method::Open, String::new(), &o).unwrap();
    assert!(r.filters.is_empty());
    assert!(!r.multiple);
    assert_eq!(r.current_folder, None);
    assert_eq!(r.accept_label, "");
}

#[test]
fn mnemonics_names_and_paths() {
    assert_eq!(without_mnemonic("_Open"), "Open");
    assert_eq!(without_mnemonic("Save__as"), "Save_as");
    assert_eq!(without_mnemonic(""), "");
    assert!(valid_name("a.txt"));
    assert!(valid_name(".hidden"));
    assert!(!valid_name("a/b"));
    assert!(!valid_name("."));
    assert_eq!(
        normalize(Path::new("/a/./b/../c/")),
        Some(PathBuf::from("/a/c"))
    );
    assert_eq!(normalize(Path::new("/../..")), Some(PathBuf::from("/")));
    assert_eq!(normalize(Path::new("a/b")), None);
}

#[test]
fn uris_are_percent_encoded() {
    assert_eq!(
        uri(Path::new("/home/me/a b#c?.png")),
        "file:///home/me/a%20b%23c%3F.png"
    );
    assert_eq!(uri(Path::new("/tmp/é")), "file:///tmp/%C3%A9");
    assert_eq!(uri(Path::new("/x/~y_z-1.txt")), "file:///x/~y_z-1.txt");
}

// --- the answer -----------------------------------------------------------

fn open(multiple: bool, directory: bool) -> Request {
    let o = options(vec![
        ("multiple", owned(Value::from(multiple))),
        ("directory", owned(Value::from(directory))),
        ("filters", owned(Value::from(images_and_text()))),
        (
            "choices",
            owned(Value::from(vec![(
                "doc".to_owned(),
                "Send as document".to_owned(),
                Vec::<(String, String)>::new(),
                "false".to_owned(),
            )])),
        ),
    ]);
    Request::new(Method::Open, String::new(), &o).unwrap()
}

fn uris(r: &Response) -> Vec<String> {
    match r {
        Response::Success(results) => results["uris"].try_clone().unwrap().try_into().unwrap(),
        _ => panic!("not a success: {r:?}"),
    }
}

#[test]
fn an_open_answer_must_name_files_that_exist() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.png");
    let b = dir.path().join("b c.png");
    std::fs::write(&a, b"x").unwrap();
    std::fs::write(&b, b"x").unwrap();
    let one = open(false, false);
    let (r, paths) = one.response(&answer(
        0,
        json!({"paths": [a], "choices": {"doc": "true"}, "filter": 1}),
    ));
    assert_eq!(paths, vec![a.clone()]);
    assert_eq!(uris(&r), vec![uri(&a)]);
    let Response::Success(res) = &r else {
        unreachable!()
    };
    let choices: Vec<(String, String)> = res["choices"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(choices, vec![("doc".to_owned(), "true".to_owned())]);
    let current: (String, Vec<(u32, String)>) = res["current_filter"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(current.0, "Text");

    // Two for one, a folder, a file that is not there, a relative path.
    for bad in [
        json!({"paths": [a, b]}),
        json!({"paths": [dir.path()]}),
        json!({"paths": [dir.path().join("gone.png")]}),
        json!({"paths": ["a.png"]}),
        json!({"paths": []}),
        json!({}),
    ] {
        assert_eq!(
            one.response(&answer(0, bad.clone())).0,
            Response::Other,
            "{bad}"
        );
    }
    // Several when allowed.
    let (r, _) = open(true, false).response(&answer(0, json!({"paths": [a, b]})));
    assert_eq!(uris(&r).len(), 2);
    // A folder chooser takes folders only.
    let folders = open(false, true);
    let (r, _) = folders.response(&answer(0, json!({"paths": [dir.path()]})));
    assert_eq!(uris(&r), vec![uri(dir.path())]);
    assert_eq!(
        folders.response(&answer(0, json!({"paths": [a]}))).0,
        Response::Other
    );
    // Cancelled, and anything else.
    assert_eq!(one.response(&answer(1, json!({}))).0, Response::Cancelled);
    assert_eq!(one.response(&answer(2, json!({}))).0, Response::Other);
}

#[test]
fn a_save_answer_needs_a_folder_and_a_name() {
    let dir = tempfile::tempdir().unwrap();
    let save = Request::new(Method::Save, String::new(), &HashMap::new()).unwrap();
    let new = dir.path().join("new.pdf");
    let (r, paths) = save.response(&answer(0, json!({"path": new})));
    assert_eq!(uris(&r), vec![uri(&new)]);
    assert_eq!(paths, vec![new]);
    // Over an existing file: allowed (the palette asked first).
    let old = dir.path().join("old.pdf");
    std::fs::write(&old, b"x").unwrap();
    assert!(matches!(
        save.response(&answer(0, json!({"path": old}))).0,
        Response::Success(_)
    ));
    for bad in [
        json!({"path": dir.path().join("no-such-folder/x.pdf")}),
        json!({"path": dir.path()}),
        json!({"path": "/"}),
        json!({"path": "x.pdf"}),
    ] {
        assert_eq!(
            save.response(&answer(0, bad.clone())).0,
            Response::Other,
            "{bad}"
        );
    }
}

#[test]
fn a_save_files_answer_is_the_folder_with_each_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut save = Request::new(Method::SaveFiles, String::new(), &HashMap::new()).unwrap();
    save.files = vec!["a.pdf".into(), "b.pdf".into()];
    let (r, _) = save.response(&answer(0, json!({"folder": dir.path()})));
    assert_eq!(
        uris(&r),
        vec![
            uri(&dir.path().join("a.pdf")),
            uri(&dir.path().join("b.pdf"))
        ]
    );
    // Not a folder; one of the names is a folder there.
    assert_eq!(
        save.response(&answer(0, json!({"folder": dir.path().join("x")})))
            .0,
        Response::Other
    );
    std::fs::create_dir(dir.path().join("b.pdf")).unwrap();
    assert_eq!(
        save.response(&answer(0, json!({"folder": dir.path()}))).0,
        Response::Other
    );
}

// --- git status, roots -----------------------------------------------------

#[test]
fn git_status_paths() {
    let out = b" M src/a.rs\0?? new.txt\0?? build/\0 D gone.rs\0R  new-name.rs\0old-name.rs\0A  added.rs\0";
    assert_eq!(
        status_paths(out),
        vec!["src/a.rs", "new.txt", "new-name.rs", "added.rs"]
    );
}

#[test]
fn a_path_belongs_to_its_closest_root() {
    let roots = vec![
        PathBuf::from("/home/me"),
        PathBuf::from("/home/me/git/strata"),
        PathBuf::from("/home/me/git/strata/sub"),
    ];
    assert_eq!(
        closest(&roots, Path::new("/home/me/git/strata/a.rs")),
        Some(&roots[1])
    );
    assert_eq!(
        closest(&roots, Path::new("/home/me/git/strata/sub/b.rs")),
        Some(&roots[2])
    );
    assert_eq!(
        closest(&roots, Path::new("/home/me/notes.txt")),
        Some(&roots[0])
    );
    assert_eq!(closest(&roots, Path::new("/etc/hosts")), None);
    // A root is not in itself.
    assert_eq!(
        closest(&roots, Path::new("/home/me/git/strata")),
        Some(&roots[0])
    );
}

// --- the disk, through the methods ----------------------------------------

struct Fixed;

impl Placer for Fixed {
    fn monitor<'a>(&'a self, _app_id: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { Some("DP-1".to_owned()) })
    }
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

struct Fixture {
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    files: Arc<Files>,
    registry: crate::rpc::Registry,
    dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Fixed));
    let dir = tempfile::tempdir().unwrap();
    // A tiny shared-mime-info.
    let mime = dir.path().join("share/mime");
    std::fs::create_dir_all(&mime).unwrap();
    std::fs::write(
        mime.join("globs2"),
        "50:image/png:*.png\n50:text/plain:*.txt\n50:text/rust:*.rs\n",
    )
    .unwrap();
    std::fs::write(mime.join("subclasses"), "text/rust text/plain\n").unwrap();
    let files = Files::new(
        dialogs.clone(),
        hub.clone(),
        Store::open_in_memory().unwrap(),
        "git".into(),
        vec![dir.path().join("share")],
    );
    let mut registry = crate::rpc::Registry::new();
    rpc::register(&mut registry, files.clone());
    Fixture {
        hub,
        dialogs,
        files,
        registry,
        dir,
    }
}

impl Fixture {
    async fn call(&self, method: &str, params: Json) -> Result<Json, strata_ipc::RpcError> {
        self.registry.call(method, params).await
    }
}

fn opening(filters: bool, directory: bool) -> Arc<Request> {
    let mut pairs = vec![("directory", owned(Value::from(directory)))];
    if filters {
        pairs.push((
            "filters",
            owned(Value::from(vec![
                filter("Images", &[(0, "*.png")]),
                filter("Text", &[(1, "text/plain")]),
            ])),
        ));
    }
    Arc::new(Request::new(Method::Open, String::new(), &options(pairs)).unwrap())
}

/// `<tmp>/proj`: a repository with a commit, an ignored folder, and a
/// file changed since.
fn project(f: &Fixture) -> PathBuf {
    let root = f.dir.path().canonicalize().unwrap().join("proj");
    std::fs::create_dir_all(root.join("docs/shots")).unwrap();
    std::fs::create_dir_all(root.join("target")).unwrap();
    std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
    std::fs::write(root.join("README.txt"), "hi").unwrap();
    std::fs::write(root.join("docs/design.txt"), "x").unwrap();
    std::fs::write(root.join("docs/shots/palette.png"), "x").unwrap();
    std::fs::write(root.join("main.rs"), "fn main() {}").unwrap();
    std::fs::write(root.join("target/junk.png"), "x").unwrap();
    std::fs::write(root.join(".env"), "SECRET=1").unwrap();
    run_git(&root, &["init", "-q", "-b", "main"]);
    run_git(&root, &["add", "-A"]);
    run_git(&root, &["commit", "-q", "-m", "init"]);
    std::fs::write(root.join("main.rs"), "fn main() { changed() }").unwrap();
    std::fs::write(root.join("docs/new-shot.png"), "x").unwrap();
    root
}

fn names(listing: &Json) -> Vec<String> {
    listing["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn listing_a_folder_applies_the_dialogs_filter() {
    let f = fixture();
    let root = project(&f);
    f.files.begin(7, opening(true, false));
    let all = f
        .call("portal.files.list", json!({"dialog": 7, "folder": root}))
        .await
        .unwrap();
    // Folders first, by name; no hidden files.
    assert_eq!(names(&all), vec!["docs", "target", "main.rs", "README.txt"]);
    assert_eq!(all["entries"][0]["dir"], true);
    assert_eq!(all["entries"][2]["size"], 23);
    let hidden = f
        .call(
            "portal.files.list",
            json!({"dialog": 7, "folder": root, "hidden": true}),
        )
        .await
        .unwrap();
    assert!(names(&hidden).contains(&".env".to_owned()));
    // Images: only folders and PNGs; text/plain: its subclasses too.
    let images = f
        .call(
            "portal.files.list",
            json!({"dialog": 7, "folder": root.join("docs"), "filter": 0}),
        )
        .await
        .unwrap();
    assert_eq!(names(&images), vec!["shots", "new-shot.png"]);
    assert_eq!(images["entries"][1]["image"], true);
    let text = f
        .call(
            "portal.files.list",
            json!({"dialog": 7, "folder": root, "filter": 1}),
        )
        .await
        .unwrap();
    assert_eq!(
        names(&text),
        vec!["docs", "target", "main.rs", "README.txt"]
    );
    // `..` and `~` are worked out.
    let up = f
        .call(
            "portal.files.list",
            json!({"dialog": 7, "folder": format!("{}/docs/..", root.display())}),
        )
        .await
        .unwrap();
    assert_eq!(up["folder"], json!(root));
    // A folder chooser lists folders.
    f.files.begin(8, opening(false, true));
    let dirs = f
        .call("portal.files.list", json!({"dialog": 8, "folder": root}))
        .await
        .unwrap();
    assert_eq!(names(&dirs), vec!["docs", "target"]);
    // Errors.
    assert!(f
        .call(
            "portal.files.list",
            json!({"dialog": 7, "folder": "relative"})
        )
        .await
        .is_err());
    assert!(f
        .call(
            "portal.files.list",
            json!({"dialog": 7, "folder": root.join("nope")})
        )
        .await
        .is_err());
    // Only while the dialog waits.
    f.files.end(7);
    let gone = f
        .call("portal.files.list", json!({"dialog": 7, "folder": root}))
        .await
        .unwrap_err();
    assert_eq!(gone.code, strata_ipc::codes::NOT_FOUND);
}

#[tokio::test]
async fn searching_a_project_finds_its_files_not_the_ignored_ones() {
    let f = fixture();
    let root = project(&f);
    f.files.begin(1, opening(true, false));
    let hits = f
        .call(
            "portal.files.search",
            json!({"dialog": 1, "root": root, "query": "png"}),
        )
        .await
        .unwrap();
    let found: Vec<&str> = hits["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["name"].as_str().unwrap())
        .collect();
    assert!(found.contains(&"palette.png"));
    assert!(
        found.contains(&"new-shot.png"),
        "untracked files are searched: {found:?}"
    );
    assert!(
        !found.contains(&"junk.png"),
        "ignored files are not: {found:?}"
    );
    let palette = hits["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["name"] == "palette.png")
        .unwrap();
    assert_eq!(palette["folder"], "docs/shots");
    assert_eq!(palette["path"], json!(root.join("docs/shots/palette.png")));
    // The filter applies.
    let images = f
        .call(
            "portal.files.search",
            json!({"dialog": 1, "root": root, "query": "d", "filter": 0}),
        )
        .await
        .unwrap();
    assert!(images["hits"]
        .as_array()
        .unwrap()
        .iter()
        .all(|h| h["name"].as_str().unwrap().ends_with(".png")));
    // A folder chooser finds folders.
    f.files.begin(2, opening(false, true));
    let dirs = f
        .call(
            "portal.files.search",
            json!({"dialog": 2, "root": root, "query": "shots"}),
        )
        .await
        .unwrap();
    assert_eq!(dirs["hits"][0]["path"], json!(root.join("docs/shots")));
    assert_eq!(dirs["hits"][0]["dir"], true);
    // Outside a repository: nothing, and no error.
    let outside = f.dir.path().join("share");
    let none = f
        .call(
            "portal.files.search",
            json!({"dialog": 1, "root": outside, "query": "globs"}),
        )
        .await
        .unwrap();
    assert_eq!(none["hits"], json!([]));
}

#[tokio::test]
async fn recent_files_are_the_chosen_then_the_changed() {
    let f = fixture();
    let root = project(&f);
    // Another project inside this one owns its own files.
    let inner = root.join("docs");
    f.hub
        .set("projects", json!([{"path": root}, {"path": inner}]));
    f.files.chosen(&[
        root.join("README.txt"),
        root.join("README.txt"),
        inner.join("design.txt"),
        root.join("gone.txt"),
    ]);
    f.files.begin(3, opening(true, false));
    let recent = f
        .call("portal.files.recent", json!({"dialog": 3, "root": root}))
        .await
        .unwrap();
    let chosen: Vec<&str> = recent["chosen"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["name"].as_str().unwrap())
        .collect();
    assert_eq!(chosen, vec!["README.txt"]);
    let changed: Vec<&str> = recent["changed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["name"].as_str().unwrap())
        .collect();
    // main.rs and the untracked PNG (in docs/, but git status is the root's).
    assert_eq!(changed.len(), 2, "{changed:?}");
    assert!(changed.contains(&"main.rs") && changed.contains(&"new-shot.png"));
    // The filter applies to both.
    let images = f
        .call(
            "portal.files.recent",
            json!({"dialog": 3, "root": root, "filter": 0}),
        )
        .await
        .unwrap();
    assert_eq!(images["chosen"], json!([]));
    assert_eq!(images["changed"].as_array().unwrap().len(), 1);
    // Saving and choosing folders have none.
    let save = Arc::new(Request::new(Method::Save, String::new(), &HashMap::new()).unwrap());
    f.files.begin(4, save);
    let none = f
        .call("portal.files.recent", json!({"dialog": 4, "root": root}))
        .await
        .unwrap();
    assert_eq!(none, json!({"chosen": [], "changed": []}));
}

#[tokio::test]
async fn at_most_five_chosen_and_three_changed() {
    let f = fixture();
    let root = f.dir.path().canonicalize().unwrap().join("many");
    std::fs::create_dir_all(&root).unwrap();
    run_git(&root, &["init", "-q", "-b", "main"]);
    let mut paths = Vec::new();
    for i in 0..9 {
        let p = root.join(format!("f{i}.txt"));
        std::fs::write(&p, "x").unwrap();
        paths.push(p);
    }
    f.files.chosen(&paths[..7]);
    f.files.begin(5, opening(false, false));
    let recent = f
        .call("portal.files.recent", json!({"dialog": 5, "root": root}))
        .await
        .unwrap();
    assert_eq!(recent["chosen"].as_array().unwrap().len(), rpc::MAX_CHOSEN);
    // Untracked and not chosen: f7, f8, and the two chosen past the cap
    // are not repeated... only the five shown are left out.
    assert_eq!(
        recent["changed"].as_array().unwrap().len(),
        rpc::MAX_CHANGED
    );
    let shown: Vec<&Json> = recent["chosen"]
        .as_array()
        .unwrap()
        .iter()
        .chain(recent["changed"].as_array().unwrap())
        .collect();
    let mut seen = std::collections::HashSet::new();
    assert!(
        shown.iter().all(|h| seen.insert(h["path"].to_string())),
        "no file twice"
    );
}

#[tokio::test]
async fn stat_sees_what_the_listing_hides() {
    let f = fixture();
    let root = project(&f);
    f.files.begin(6, opening(true, false));
    // .env is hidden and README.txt is not an image: the listing with the
    // Images filter shows neither, the stat sees both.
    let listed = f
        .call(
            "portal.files.list",
            json!({"dialog": 6, "folder": root, "filter": 0}),
        )
        .await
        .unwrap();
    assert!(!names(&listed).contains(&".env".to_owned()));
    let env = root.join(".env").to_string_lossy().into_owned();
    let readme = root.join("README.txt").to_string_lossy().into_owned();
    let docs = root.join("docs").to_string_lossy().into_owned();
    let gone = root.join("gone.pdf").to_string_lossy().into_owned();
    let stats = f
        .call(
            "portal.files.stat",
            json!({"dialog": 6, "paths": [env, readme, docs, gone, "~/x/../y"]}),
        )
        .await
        .unwrap();
    let s = stats["stats"].as_array().unwrap();
    assert_eq!(
        s[0],
        json!({"path": env, "exists": true, "dir": false, "size": 8})
    );
    assert_eq!(s[1]["exists"], true);
    assert_eq!(
        s[2],
        json!({"path": docs, "exists": true, "dir": true, "size": null})
    );
    assert_eq!(
        s[3],
        json!({"path": gone, "exists": false, "dir": false, "size": null})
    );
    assert_eq!(s[4]["path"], "~/x/../y");
    // A broken link is something there.
    let link = root.join("dangling");
    std::os::unix::fs::symlink(root.join("nowhere"), &link).unwrap();
    let st = f
        .call("portal.files.stat", json!({"dialog": 6, "paths": [link]}))
        .await
        .unwrap();
    assert_eq!(st["stats"][0]["exists"], true);
    // Bounded, absolute, and only while the dialog waits.
    let many: Vec<String> = (0..=rpc::MAX_STAT).map(|i| format!("/tmp/{i}")).collect();
    assert!(f
        .call("portal.files.stat", json!({"dialog": 6, "paths": many}))
        .await
        .is_err());
    assert!(f
        .call(
            "portal.files.stat",
            json!({"dialog": 6, "paths": ["relative"]})
        )
        .await
        .is_err());
    assert!(f
        .call("portal.files.stat", json!({"dialog": 60, "paths": []}))
        .await
        .is_err());
}

#[tokio::test]
async fn changed_files_in_a_folder_inside_a_repository() {
    let f = fixture();
    let root = project(&f);
    // The place is docs/, not the repository's top: git status names
    // `docs/new-shot.png` from the top, and main.rs is outside the place.
    let docs = root.join("docs");
    f.files.begin(9, opening(false, false));
    let recent = f
        .call("portal.files.recent", json!({"dialog": 9, "root": docs}))
        .await
        .unwrap();
    let changed: Vec<&str> = recent["changed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["path"].as_str().unwrap())
        .collect();
    let shot = docs.join("new-shot.png");
    assert_eq!(changed, vec![shot.to_str().unwrap()]);
    assert_eq!(recent["changed"][0]["folder"], "");
}

// --- over a private bus ----------------------------------------------------

type Reply = (u32, HashMap<String, OwnedValue>);

async fn backend(address: &str, f: &Fixture) -> crate::portal::Backend {
    crate::portal::start(
        zbus::connection::Builder::address(address).unwrap(),
        f.hub.clone(),
        f.dialogs.clone(),
        crate::portal::settings::Settings::new(PathBuf::new()),
        None,
        crate::portal::tests::FakeCapture::new(),
        None,
        None,
        None,
        Arc::new(crate::portal::chooser::Defaults { mimeapps: None }),
        Some(f.files.clone()),
        crate::portal::tests::sandboxes(),
        Default::default(),
    )
    .await
    .unwrap()
}

async fn listed(hub: &StateHub) -> (u64, Json) {
    for _ in 0..400 {
        let part = hub
            .snapshot()
            .parts
            .get("portalDialogs")
            .cloned()
            .unwrap_or(Json::Null);
        if let Some(id) = part[0]["id"].as_u64() {
            return (id, part[0].clone());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no dialog listed");
}

async fn ask(
    client: zbus::Connection,
    method: &'static str,
    handle: &'static str,
    options: HashMap<String, OwnedValue>,
) -> Reply {
    let proxy = zbus::Proxy::new_owned(
        client,
        crate::portal::NAME,
        crate::portal::PATH,
        "org.freedesktop.impl.portal.FileChooser",
    )
    .await
    .unwrap();
    proxy
        .call(
            method,
            &(
                OwnedObjectPath::try_from(handle).unwrap(),
                "org.chromium.Chromium",
                "wayland:abc",
                "Upload file",
                options,
            ),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn an_upload_is_chosen_in_the_palette() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let f = fixture();
    let backend = backend(&address, &f).await;
    let root = project(&f);
    let client = connect(&address).await;
    let frontend = client.unique_name().unwrap().to_string();
    let o = options(vec![
        ("multiple", owned(Value::from(true))),
        ("accept_label", owned(Value::from("_Upload"))),
        (
            "filters",
            owned(Value::from(vec![filter("Images", &[(0, "*.png")])])),
        ),
    ]);
    let call = tokio::spawn(ask(
        client,
        "OpenFile",
        "/org/freedesktop/portal/desktop/request/1_1/up",
        o,
    ));
    let (id, view) = listed(&f.hub).await;
    assert_eq!(view["kind"], KIND);
    assert_eq!(view["appId"], "org.chromium.Chromium");
    assert_eq!(view["monitor"], "DP-1");
    assert_eq!(view["body"]["method"], "open");
    assert_eq!(view["body"]["title"], "Upload file");
    assert_eq!(view["body"]["acceptLabel"], "Upload");
    assert_eq!(
        backend.callers.get(&frontend, ":1.1").as_deref(),
        Some("org.chromium.Chromium")
    );
    assert_eq!(view["body"]["multiple"], true);
    // Its methods work while it waits.
    let docs = f
        .call(
            "portal.files.list",
            json!({"dialog": id, "folder": root.join("docs"), "filter": 0}),
        )
        .await
        .unwrap();
    assert_eq!(names(&docs), vec!["shots", "new-shot.png"]);
    f.dialogs.shown(id).unwrap();
    let a = root.join("docs/new-shot.png");
    let b = root.join("docs/shots/palette.png");
    assert!(f
        .dialogs
        .answer(id, 0, results(json!({"paths": [a, b], "filter": 0})))
        .unwrap());
    let reply = call.await.unwrap();
    assert_eq!(reply.0, 0);
    let got: Vec<String> = reply.1["uris"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(got, vec![uri(&a), uri(&b)]);
    assert!(reply.1.contains_key("current_filter"));
    // Gone with the dialog, and the files are recent now.
    assert!(f
        .call("portal.files.list", json!({"dialog": id, "folder": root}))
        .await
        .is_err());
    f.files.begin(99, opening(false, false));
    let recent = f
        .call("portal.files.recent", json!({"dialog": 99, "root": root}))
        .await
        .unwrap();
    assert_eq!(recent["chosen"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_save_and_a_save_files_over_the_bus() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let f = fixture();
    let _backend = backend(&address, &f).await;
    let folder = f.dir.path().canonicalize().unwrap();
    let client = connect(&address).await;

    let o = options(vec![
        ("current_name", owned(Value::from("invoice.pdf"))),
        ("current_folder", bytes(folder.to_str().unwrap())),
    ]);
    let call = tokio::spawn(ask(
        client.clone(),
        "SaveFile",
        "/org/freedesktop/portal/desktop/request/1_1/save",
        o,
    ));
    let (id, view) = listed(&f.hub).await;
    assert_eq!(view["body"]["method"], "save");
    assert_eq!(view["body"]["currentName"], "invoice.pdf");
    assert_eq!(view["body"]["currentFolder"], json!(folder));
    f.dialogs.shown(id).unwrap();
    let target = folder.join("invoice.pdf");
    f.dialogs
        .answer(id, 0, results(json!({"path": target})))
        .unwrap();
    let reply = call.await.unwrap();
    assert_eq!(reply.0, 0);
    let got: Vec<String> = reply.1["uris"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(got, vec![uri(&target)]);

    let raw: Vec<Vec<u8>> = vec![b"a.pdf\0".to_vec(), b"b.pdf\0".to_vec()];
    let o = options(vec![("files", owned(Value::from(raw)))]);
    let call = tokio::spawn(ask(
        client.clone(),
        "SaveFiles",
        "/org/freedesktop/portal/desktop/request/1_1/many",
        o,
    ));
    let (id, view) = listed(&f.hub).await;
    assert_eq!(view["body"]["method"], "saveFiles");
    assert_eq!(view["body"]["files"], json!(["a.pdf", "b.pdf"]));
    f.dialogs.shown(id).unwrap();
    f.dialogs
        .answer(id, 0, results(json!({"folder": folder})))
        .unwrap();
    let reply = call.await.unwrap();
    let got: Vec<String> = reply.1["uris"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(
        got,
        vec![uri(&folder.join("a.pdf")), uri(&folder.join("b.pdf"))]
    );

    // A bad name refuses the call before any dialog.
    let raw: Vec<Vec<u8>> = vec![b"../escape\0".to_vec()];
    let reply = ask(
        client.clone(),
        "SaveFiles",
        "/org/freedesktop/portal/desktop/request/1_1/bad",
        options(vec![("files", owned(Value::from(raw)))]),
    )
    .await;
    assert_eq!(reply.0, 2);
    // Cancelled.
    let call = tokio::spawn(ask(
        client,
        "OpenFile",
        "/org/freedesktop/portal/desktop/request/1_1/no",
        HashMap::new(),
    ));
    let (id, _) = listed(&f.hub).await;
    f.dialogs.shown(id).unwrap();
    f.dialogs.answer(id, 1, Map::new()).unwrap();
    assert_eq!(call.await.unwrap().0, 1);
}
