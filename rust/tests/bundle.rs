//! The set of files written by `write_bundle` and the `all` command, and the manifest that describes them.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chartedcode_core::cli::run_captured;
use chartedcode_core::{
    analyze, write_bundle, Analysis, Manifest, Options, RenderOptions, MANIFEST_VERSION,
};
use sha2::{Digest, Sha256};

const NAMES: [&str; 6] = [
    "analysis.json",
    "api.html",
    "deps.html",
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
        &fixture("layered"),
        &Options {
            respect_gitignore: false,
            pyproject: None,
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
    let listed: Vec<(&str, &str)> = manifest
        .files
        .iter()
        .map(|f| (f.name.as_str(), f.kind.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("index.html", "index"),
            ("deps.html", "deps"),
            ("api.html", "api"),
            ("flow.html", "flow"),
            ("analysis.json", "analysis")
        ]
    );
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
    assert_eq!(manifest.root, "layered");
}

#[test]
fn the_summary_agrees_with_the_analysis() {
    let dir = scratch("bundle_summary");
    let a = analysis();
    write_bundle(&a, &dir, &RenderOptions::default()).expect("writes");
    let s = read_manifest(&dir).summary;
    assert_eq!(s.files_analysed, a.files);
    assert_eq!(s.parse_failures, 0);
    assert_eq!(s.modules, 10);
    assert_eq!(s.top_level_packages, 1);
    assert_eq!(s.import_edges, a.imports.len());
    assert_eq!(s.module_cycles, 1);
    assert_eq!(s.rule_violations, Some(3));
    assert_eq!(s.routes, 3);
    assert_eq!(s.outbound_calls, 2);
    assert_eq!(s.entry_points, 5);
    assert_eq!(s.config_sources, a.config_sources.len());
}

#[test]
fn two_runs_write_byte_identical_directories() {
    let (one, two) = (scratch("bundle_det_a"), scratch("bundle_det_b"));
    write_bundle(&analysis(), &one, &RenderOptions::default()).expect("writes");
    write_bundle(&analysis(), &two, &RenderOptions::default()).expect("writes");
    assert_eq!(listing(&one), listing(&two));
}

#[test]
fn the_analysis_file_is_the_whole_analysis() {
    let dir = scratch("bundle_whole");
    let a = analysis();
    write_bundle(&a, &dir, &RenderOptions::default()).expect("writes");
    let saved: Analysis =
        serde_json::from_slice(&fs::read(dir.join("analysis.json")).expect("json")).expect("valid");
    assert_eq!(saved, a);
}

#[test]
fn existing_files_are_replaced_and_others_left_alone() {
    let dir = scratch("bundle_replace");
    fs::create_dir_all(&dir).expect("create");
    fs::write(dir.join("deps.html"), "old").expect("write");
    fs::write(dir.join("notes.txt"), "mine").expect("write");
    write_bundle(&analysis(), &dir, &RenderOptions::default()).expect("writes");
    assert!(fs::read_to_string(dir.join("deps.html"))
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
        &fixture("layered").to_string_lossy(),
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
        &fixture("calls").to_string_lossy(),
        "--no-gitignore",
        "--stdlib",
        "--pyproject",
        &fixture("layered/pyproject.toml").to_string_lossy(),
        "-o",
        &dir.to_string_lossy(),
    ]);
    assert_eq!(status, 0, "{err}");
    assert!(fs::read_to_string(dir.join("deps.html"))
        .expect("page")
        .contains("\"showStdlib\":true"));
    let saved: Analysis =
        serde_json::from_slice(&fs::read(dir.join("analysis.json")).expect("json")).expect("valid");
    let rules = saved.contracts.expect("the named pyproject's rules");
    assert!(rules.unmatched.contains(&"shop.cli".to_string()));
}

#[test]
fn the_all_command_reports_failures_with_status_1() {
    let (status, _, err) = run(&["all", "/definitely/not/here", "-o", "unused"]);
    assert_eq!(status, 1);
    assert!(err.starts_with("chartedcode: cannot read"), "{err}");
}

fn index_data(dir: &Path) -> serde_json::Value {
    let page = fs::read_to_string(dir.join("index.html")).expect("reads");
    let start = page.find("id=\"data\">").expect("data slot") + "id=\"data\">".len();
    let end = page[start..].find("</script>").expect("end") + start;
    serde_json::from_str(&page[start..end]).expect("json")
}

#[test]
fn the_front_page_carries_the_summary() {
    let dir = scratch("bundle_index");
    write_bundle(&analysis(), &dir, &RenderOptions::default()).expect("writes");
    let data = index_data(&dir);
    assert_eq!(data["root"], "layered");
    assert_eq!(data["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        data["summary"],
        serde_json::to_value(read_manifest(&dir).summary).expect("json")
    );
}

#[test]
fn the_front_page_names_the_project_without_letting_it_inject_markup() {
    let dir = scratch("bundle_index_title");
    let mut a = analysis();
    a.root = "</title><script>alert(1)</script>".to_owned();
    write_bundle(&a, &dir, &RenderOptions::default()).expect("writes");
    let page = fs::read_to_string(dir.join("index.html")).expect("reads");
    assert!(!page.contains("<script>alert(1)"));
    assert!(page.contains("&lt;/title&gt;"));
}

#[test]
fn a_bare_path_means_all() {
    let (named, bare) = (scratch("bundle_named"), scratch("bundle_bare"));
    let path = fixture("layered").to_string_lossy().into_owned();
    let (s1, ..) = run(&["all", &path, "-o", &named.to_string_lossy()]);
    let (s2, out, err) = run(&[&path, "-o", &bare.to_string_lossy()]);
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
    for command in ["deps", "api", "flow", "check", "all"] {
        assert!(out.contains(command), "{command}: {out}");
    }
    let (status, _, err) = run(&["dpes"]);
    assert_eq!(status, 2, "a mistyped subcommand is a usage error: {err}");
    let (status, _, err) = run(&["deps"]);
    assert_eq!(status, 2, "{err}");
    assert!(err.contains("PATH") || err.contains("path"), "{err}");
}

#[cfg(unix)]
#[test]
fn open_starts_the_browser_with_the_index_and_a_failure_to_start_is_only_a_warning() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("bundle_open");
    fs::create_dir_all(&dir).expect("dir");
    let record = dir.join("opened.txt");
    let script = dir.join("fake-browser.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\necho \"$1\" > '{}'\n", record.display()),
    )
    .expect("script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    let out_dir = dir.join("out");
    let path = fixture("layered").to_string_lossy().into_owned();
    let args = [path.as_str(), "--open", "-o", &out_dir.to_string_lossy()];
    std::env::set_var("BROWSER", &script);
    let (status, _, err) = run(&args);
    assert_eq!(status, 0, "{err}");
    for _ in 0..100 {
        if record.exists() && fs::metadata(&record).map(|m| m.len() > 0).unwrap_or(false) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let opened = fs::read_to_string(&record).expect("browser ran");
    assert_eq!(opened.trim(), out_dir.join("index.html").to_string_lossy());
    std::env::set_var("BROWSER", dir.join("does-not-exist"));
    let (status, out, err) = run(&args);
    std::env::remove_var("BROWSER");
    assert_eq!(status, 0, "the files were written, so this succeeds: {err}");
    assert!(out.contains("start at"), "{out}");
    assert!(err.contains("could not open"), "{err}");
}
