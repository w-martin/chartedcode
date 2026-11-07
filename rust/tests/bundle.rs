//! The set of files written by `write_bundle` and the `all` command, and the manifest that describes them.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chartedcode_core::cli::run_captured;
use chartedcode_core::{
    analyze, write_bundle, Analysis, Manifest, Options, RenderOptions, MANIFEST_VERSION,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

const NAMES: [&str; 6] = [
    "analysis.json",
    "calls.html",
    "classes.html",
    "flow.html",
    "index.html",
    "manifest.json",
];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn analysis() -> Analysis {
    analyze(
        &fixture("calls"),
        &Options {
            respect_gitignore: false,
            control_flow: true,
            include_source: true,
        },
    )
    .expect("fixture analyses")
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn listing(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(dir)
        .expect("directory")
        .map(|e| e.expect("entry").path())
        .map(|p| {
            (
                p.file_name().expect("name").to_string_lossy().into_owned(),
                fs::read(&p).expect("read"),
            )
        })
        .collect()
}

fn read_manifest(dir: &Path) -> Manifest {
    serde_json::from_slice(&fs::read(dir.join("manifest.json")).expect("manifest"))
        .expect("valid manifest")
}

fn run(args: &[&str]) -> (u8, String, String) {
    let argv = std::iter::once("chartedcode")
        .chain(args.iter().copied())
        .map(String::from)
        .collect();
    let (status, out, err) = run_captured(argv);
    (
        status,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

#[test]
fn the_directory_holds_exactly_the_six_files_with_stable_names() {
    let dir = scratch("bundle_names");
    let manifest = write_bundle(&analysis(), &dir, &RenderOptions::default()).expect("writes");
    assert_eq!(
        listing(&dir).keys().map(String::as_str).collect::<Vec<_>>(),
        NAMES
    );
    let listed: Vec<&str> = manifest.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        listed,
        [
            "index.html",
            "classes.html",
            "calls.html",
            "flow.html",
            "analysis.json"
        ]
    );
    let kinds: Vec<&str> = manifest.files.iter().map(|f| f.kind.as_str()).collect();
    assert_eq!(kinds, ["index", "classes", "calls", "flow", "analysis"]);
}

#[test]
fn every_size_and_hash_in_the_manifest_matches_the_file() {
    let dir = scratch("bundle_hashes");
    write_bundle(&analysis(), &dir, &RenderOptions::default()).expect("writes");
    let manifest = read_manifest(&dir);
    assert!(manifest.files.len() == 5 && manifest.files.iter().all(|f| f.name != "manifest.json"));
    for file in &manifest.files {
        let bytes = fs::read(dir.join(&file.name)).expect("file");
        assert_eq!(file.bytes, bytes.len(), "{}: size", file.name);
        assert_eq!(file.sha256, hash(&bytes), "{}: hash", file.name);
    }
}

#[test]
fn the_manifest_names_the_tool_versions_and_project() {
    let dir = scratch("bundle_meta");
    let a = analysis();
    write_bundle(&a, &dir, &RenderOptions::default()).expect("writes");
    let manifest = read_manifest(&dir);
    assert_eq!(manifest.schema_version, MANIFEST_VERSION);
    assert_eq!(manifest.tool, "chartedcode");
    assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(manifest.analysis_schema_version, a.schema_version);
    assert_eq!(manifest.root, "calls");
}

#[test]
fn the_summary_agrees_with_the_analysis() {
    let dir = scratch("bundle_summary");
    let a = analysis();
    write_bundle(&a, &dir, &RenderOptions::default()).expect("writes");
    let s = read_manifest(&dir).summary;
    assert_eq!(s.files_analysed, a.files);
    assert_eq!(s.parse_failures, 0);
    assert_eq!(s.classes, a.nodes.iter().filter(|n| !n.external).count());
    assert_eq!(s.class_relationships, a.edges.len());
    assert_eq!(
        s.functions,
        a.functions.iter().filter(|f| !f.synthetic).count()
    );
    assert_eq!(s.call_edges, a.calls.len());
    assert_eq!(s.untraced_calls, a.call_stats.unresolved);
    assert_eq!(s.functions_with_flow, a.cfgs.len());
    assert_eq!(
        Some(s.max_complexity),
        a.cfgs.iter().map(|g| g.complexity).max()
    );
    assert!(s.classes > 0 && s.functions > 0 && s.call_edges > 0);
}

#[test]
fn two_runs_write_byte_identical_directories() {
    let (one, two) = (scratch("bundle_det_a"), scratch("bundle_det_b"));
    write_bundle(&analysis(), &one, &RenderOptions::default()).expect("writes");
    write_bundle(&analysis(), &two, &RenderOptions::default()).expect("writes");
    assert_eq!(listing(&one), listing(&two));
}

#[test]
fn the_analysis_file_is_the_whole_analysis_even_when_the_flow_page_is_filtered() {
    let dir = scratch("bundle_filter");
    let a = analysis();
    write_bundle(
        &a,
        &dir,
        &RenderOptions {
            min_complexity: 2,
            ..RenderOptions::default()
        },
    )
    .expect("writes");
    let saved: Analysis =
        serde_json::from_slice(&fs::read(dir.join("analysis.json")).expect("json")).expect("valid");
    assert_eq!(saved, a);
    let page = fs::read_to_string(dir.join("flow.html")).expect("page");
    let open = "<script type=\"application/json\" id=\"data\">";
    let start = page.find(open).expect("data") + open.len();
    let data: Value =
        serde_json::from_str(&page[start..start + page[start..].find("</script>").expect("end")])
            .expect("json");
    let drawn = data["cfgs"].as_array().expect("cfgs").len();
    assert!(drawn > 0 && drawn < a.cfgs.len());
}

#[test]
fn existing_files_are_replaced_and_others_left_alone() {
    let dir = scratch("bundle_replace");
    fs::create_dir_all(&dir).expect("create");
    fs::write(dir.join("calls.html"), "old").expect("write");
    fs::write(dir.join("notes.txt"), "mine").expect("write");
    write_bundle(&analysis(), &dir, &RenderOptions::default()).expect("writes");
    assert!(fs::read_to_string(dir.join("calls.html"))
        .expect("page")
        .starts_with("<!doctype html>"));
    assert_eq!(
        fs::read_to_string(dir.join("notes.txt")).expect("notes"),
        "mine"
    );
}

#[test]
fn an_output_path_that_is_a_file_is_an_error_naming_it() {
    let dir = scratch("bundle_file");
    fs::create_dir_all(&dir).expect("create");
    let blocker = dir.join("blocker");
    fs::write(&blocker, "x").expect("write");
    let message = write_bundle(&analysis(), &blocker.join("sub"), &RenderOptions::default())
        .expect_err("fails");
    assert!(message.starts_with("cannot create"), "{message}");
}

#[test]
fn the_all_command_writes_the_set_and_says_where() {
    let dir = scratch("bundle_cli");
    let (status, out, err) = run(&[
        "all",
        &fixture("calls").to_string_lossy(),
        "--no-gitignore",
        "-o",
        &dir.to_string_lossy(),
    ]);
    assert_eq!(status, 0, "{err}");
    assert!(
        out.starts_with("wrote 5 files and manifest.json to "),
        "{out}"
    );
    assert_eq!(
        listing(&dir).keys().map(String::as_str).collect::<Vec<_>>(),
        NAMES
    );
}

#[test]
fn the_all_options_reach_the_files() {
    let dir = scratch("bundle_cli_options");
    let (status, _, err) = run(&[
        "all",
        &fixture("flow").to_string_lossy(),
        "--no-gitignore",
        "--no-source",
        "--include-private",
        "--min-complexity",
        "3",
        "-o",
        &dir.to_string_lossy(),
    ]);
    assert_eq!(status, 0, "{err}");
    let saved: Analysis =
        serde_json::from_slice(&fs::read(dir.join("analysis.json")).expect("json")).expect("valid");
    assert!(
        saved
            .cfgs
            .iter()
            .flat_map(|g| &g.blocks)
            .flat_map(|b| &b.lines)
            .all(|l| l.text.is_empty()),
        "--no-source"
    );
    assert!(
        fs::read_to_string(dir.join("calls.html"))
            .expect("page")
            .contains("\"showPrivate\":true"),
        "--include-private"
    );
}

#[test]
fn the_all_command_reports_failures_with_status_1() {
    let (status, _, err) = run(&["all", "/definitely/not/here", "-o", "unused"]);
    assert_eq!(status, 1);
    assert!(err.starts_with("chartedcode: cannot read"), "{err}");
}

fn hub_data(dir: &Path) -> serde_json::Value {
    let page = std::fs::read_to_string(dir.join("index.html")).expect("reads");
    let start = page.find("id=\"data\">").expect("data slot") + "id=\"data\">".len();
    let end = page[start..].find("</script>").expect("end") + start;
    serde_json::from_str(&page[start..end]).expect("json")
}

#[test]
fn the_front_page_lists_the_largest_functions_and_never_the_private_ones() {
    let dir = scratch("bundle_hub");
    let a = analysis();
    write_bundle(&a, &dir, &RenderOptions::default()).expect("writes");
    let data = hub_data(&dir);
    let values = |key: &str| -> Vec<u64> {
        data[key]
            .as_array()
            .expect("list")
            .iter()
            .map(|e| e["value"].as_u64().expect("value"))
            .collect()
    };
    let top = data["complex"].as_array().expect("list");
    assert!(!top.is_empty() && top.len() <= 10);
    let complexity = values("complex");
    assert!(complexity.windows(2).all(|w| w[0] >= w[1]));
    let public: std::collections::HashSet<&str> = a
        .functions
        .iter()
        .filter(|f| {
            !f.synthetic
                && !f
                    .name
                    .split('.')
                    .chain(f.module.split('.'))
                    .any(|p| p.starts_with('_') && !(p.starts_with("__") && p.ends_with("__")))
        })
        .map(|f| f.id.as_str())
        .collect();
    let expected = a
        .cfgs
        .iter()
        .filter(|g| public.contains(g.function.as_str()))
        .map(|g| g.complexity)
        .max();
    assert_eq!(Some(complexity[0] as usize), expected);
    for key in ["complex", "busiest", "untraced"] {
        for entry in data[key].as_array().expect("list") {
            let name = entry["name"].as_str().expect("name");
            assert!(
                !name
                    .split('.')
                    .any(|p| p.starts_with('_') && !p.starts_with("__")),
                "{key}: {name}"
            );
            assert!(entry["value"].as_u64().expect("value") > 0);
        }
    }
    assert!(!data["busiest"].as_array().expect("list").is_empty());
}

#[test]
fn the_front_page_shows_private_names_when_asked() {
    let (shown, hidden) = (scratch("bundle_hub_shown"), scratch("bundle_hub_hidden"));
    let a = analysis();
    write_bundle(
        &a,
        &shown,
        &RenderOptions {
            show_private: true,
            ..RenderOptions::default()
        },
    )
    .expect("writes");
    write_bundle(&a, &hidden, &RenderOptions::default()).expect("writes");
    let names = |dir: &Path| -> usize {
        ["complex", "busiest", "untraced"]
            .iter()
            .flat_map(|k| hub_data(dir)[k].as_array().expect("list").clone())
            .filter(|e| e["name"].as_str().expect("name").starts_with('_'))
            .count()
    };
    assert_eq!(names(&hidden), 0);
    assert!(names(&shown) >= names(&hidden));
}

#[test]
fn the_front_page_names_the_project_without_letting_it_inject_markup() {
    let dir = scratch("bundle_hub_title");
    let mut a = analysis();
    a.root = "</title><script>alert(1)</script>".to_owned();
    write_bundle(&a, &dir, &RenderOptions::default()).expect("writes");
    let page = std::fs::read_to_string(dir.join("index.html")).expect("reads");
    assert!(!page.contains("<script>alert(1)"));
    assert!(page.contains("&lt;/title&gt;"));
}

#[test]
fn a_bare_path_means_all() {
    let (named, bare) = (scratch("bundle_named"), scratch("bundle_bare"));
    let path = fixture("calls").to_string_lossy().into_owned();
    let (s1, ..) = run(&[
        "all",
        &path,
        "--no-gitignore",
        "-o",
        &named.to_string_lossy(),
    ]);
    let (s2, out, err) = run(&[&path, "--no-gitignore", "-o", &bare.to_string_lossy()]);
    assert_eq!((s1, s2), (0, 0), "{err}");
    assert_eq!(listing(&named), listing(&bare));
    assert!(
        out.contains(&format!("start at {}", bare.join("index.html").display())),
        "{out}"
    );
}

#[test]
fn a_subcommand_name_is_not_taken_for_a_path_and_help_still_works() {
    let (status, out, _) = run(&["--help"]);
    assert_eq!(status, 0);
    assert!(out.contains("classes") && out.contains("all"));
    let (status, _, err) = run(&["clases"]);
    assert_eq!(status, 2, "a mistyped subcommand is a usage error: {err}");
    let (status, _, err) = run(&["calls"]);
    assert_eq!(status, 2, "{err}");
    assert!(err.contains("PATH") || err.contains("path"), "{err}");
}

#[cfg(unix)]
#[test]
fn open_starts_the_browser_with_the_index_and_a_failure_to_start_is_only_a_warning() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("bundle_open");
    std::fs::create_dir_all(&dir).expect("dir");
    let record = dir.join("opened.txt");
    let script = dir.join("fake-browser.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho \"$1\" > '{}'\n", record.display()),
    )
    .expect("script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let out_dir = dir.join("out");
    let path = fixture("calls").to_string_lossy().into_owned();
    let args = [
        path.as_str(),
        "--no-gitignore",
        "--open",
        "-o",
        &out_dir.to_string_lossy(),
    ];
    std::env::set_var("BROWSER", &script);
    let (status, _, err) = run(&args);
    assert_eq!(status, 0, "{err}");
    for _ in 0..100 {
        if record.exists()
            && std::fs::metadata(&record)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let opened = std::fs::read_to_string(&record).expect("browser ran");
    assert_eq!(opened.trim(), out_dir.join("index.html").to_string_lossy());
    std::env::set_var("BROWSER", dir.join("does-not-exist"));
    let (status, out, err) = run(&args);
    std::env::remove_var("BROWSER");
    assert_eq!(status, 0, "the files were written, so this succeeds: {err}");
    assert!(out.contains("start at"), "{out}");
    assert!(err.contains("could not open"), "{err}");
}
