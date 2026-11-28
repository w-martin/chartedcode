//! The command line, run in-process.

use std::fs;
use std::path::PathBuf;

use chartedcode_core::cli::run_captured;
use serde_json::Value;

fn manifest(relative: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(relative)
        .to_string_lossy()
        .into_owned()
}

fn scratch_file(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join(name);
    let _ = fs::remove_file(&path);
    path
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
fn version_is_the_crates_version() {
    let (status, out, _) = run(&["--version"]);
    assert_eq!(status, 0);
    assert_eq!(
        out.trim(),
        format!("chartedcode {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn a_usage_error_exits_2_and_says_what_is_wrong() {
    let (status, out, err) = run(&["nonsense"]);
    assert_eq!(status, 2);
    assert!(out.is_empty());
    assert!(err.contains("nonsense"), "{err}");
}

#[test]
fn the_old_views_are_gone() {
    for old in ["classes", "calls"] {
        let (status, _, err) = run(&[old, &manifest("tests/fixtures/calls")]);
        assert_eq!(status, 2, "{old}");
        assert!(err.contains("unrecognized subcommand"), "{err}");
    }
}

#[test]
fn help_goes_to_standard_output() {
    let (status, out, err) = run(&["deps", "--help"]);
    assert_eq!(status, 0);
    assert!(err.is_empty());
    assert!(
        out.contains("--pyproject") && out.contains("--stdlib"),
        "{out}"
    );
}

#[test]
fn a_missing_path_exits_1_with_a_message() {
    let (status, out, err) = run(&["deps", "/definitely/not/here", "--format", "json"]);
    assert_eq!(status, 1);
    assert!(out.is_empty());
    assert!(
        err.starts_with("chartedcode: cannot read /definitely/not/here"),
        "{err}"
    );
}

#[test]
fn a_directory_without_python_exits_1() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli_empty");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create");
    let (status, _, err) = run(&["deps", &dir.to_string_lossy(), "--format", "json"]);
    assert_eq!(status, 1);
    assert!(err.contains("no Python files found"), "{err}");
}

#[test]
fn json_goes_to_standard_output_by_default() {
    let (status, out, err) = run(&[
        "api",
        &manifest("tests/fixtures/layered"),
        "--format",
        "json",
    ]);
    assert_eq!(status, 0, "{err}");
    let data: Value = serde_json::from_str(&out).expect("one JSON document");
    assert_eq!(data["schema_version"], 2);
    assert!(data["routes"].as_array().is_some_and(|r| !r.is_empty()));
    assert!(data["deps"].as_array().is_some_and(|d| !d.is_empty()));
}

#[test]
fn output_goes_to_the_named_file_and_nothing_to_standard_output() {
    let path = scratch_file("cli_out.json");
    let (status, out, _) = run(&[
        "deps",
        &manifest("tests/fixtures/imports"),
        "--format",
        "json",
        "--no-gitignore",
        "-o",
        &path.to_string_lossy(),
    ]);
    assert_eq!(status, 0);
    assert!(out.is_empty());
    let data: Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("file written")).expect("JSON");
    assert!(data["imports"].as_array().is_some_and(|e| !e.is_empty()));
}

#[test]
fn each_view_writes_its_page() {
    for view in ["deps", "api", "flow"] {
        let path = scratch_file(&format!("cli_{view}.html"));
        let (status, out, err) = run(&[
            view,
            &manifest("tests/fixtures/layered"),
            "-o",
            &path.to_string_lossy(),
        ]);
        assert_eq!(status, 0, "{view}: {err}");
        assert!(out.is_empty());
        let page = fs::read_to_string(&path).expect("file written");
        assert!(page.starts_with("<!doctype html>"), "{view}");
        assert!(page.contains(&format!(
            "— {}",
            if view == "deps" {
                "dependencies"
            } else if view == "api" {
                "API"
            } else {
                "flow"
            }
        )));
    }
}

#[test]
fn the_standard_library_can_start_shown() {
    let path = scratch_file("cli_stdlib.html");
    let (status, _, _) = run(&[
        "deps",
        &manifest("tests/fixtures/layered"),
        "--stdlib",
        "-o",
        &path.to_string_lossy(),
    ]);
    assert_eq!(status, 0);
    assert!(fs::read_to_string(&path)
        .expect("file written")
        .contains("\"showStdlib\":true"));
}

#[test]
fn an_unwritable_output_path_exits_1() {
    let (status, _, err) = run(&[
        "deps",
        &manifest("tests/fixtures/calls"),
        "-o",
        "/definitely/not/here/out.html",
    ]);
    assert_eq!(status, 1);
    assert!(err.contains("cannot write"), "{err}");
}

#[test]
fn check_lists_each_violation_with_its_line_and_exits_1() {
    let (status, out, err) = run(&["check", &manifest("tests/fixtures/layered")]);
    assert_eq!(status, 1, "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "shop/core/db.py:3: shop.core.db imports requests: `shop.core` may not import `requests`",
            "shop/core/db.py:5: shop.core.db imports shop.services.orders: layer `shop.core` may not import \
             `shop.services`, which is above it",
            "shop/worker.py:1: shop.worker imports shop.api: `shop.worker` and `shop.api` are peers in one layer",
            "3 violations in 18 import statements checked against 4 layers and 1 forbidden import from \
             pyproject.toml",
        ]
    );
}

#[test]
fn check_as_json_is_the_report() {
    let (status, out, _) = run(&[
        "check",
        &manifest("tests/fixtures/layered"),
        "--format",
        "json",
    ]);
    assert_eq!(status, 1);
    let report: Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(report["violations"].as_array().map(Vec::len), Some(3));
    assert_eq!(report["ignore_type_checking"], true);
}

#[test]
fn check_passes_when_the_rules_hold_and_fails_on_a_rule_naming_nothing() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli_rules");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("app")).expect("create");
    fs::write(dir.join("app/__init__.py"), "").expect("write");
    fs::write(dir.join("app/top.py"), "from app import low\n").expect("write");
    fs::write(dir.join("app/low.py"), "import json\n").expect("write");
    let rules = |text: &str| {
        fs::write(
            dir.join("pyproject.toml"),
            format!("[tool.chartedcode]\n{text}\n"),
        )
        .expect("write");
        run(&["check", &dir.to_string_lossy()])
    };
    let (status, out, _) = rules(r#"layers = ["app.top", "app.low"]"#);
    assert_eq!(status, 0, "{out}");
    assert!(out.starts_with("0 violations"), "{out}");
    let (status, out, _) = rules(r#"layers = ["app.top", "app.lowe"]"#);
    assert_eq!(status, 1);
    assert!(out.contains("`app.lowe` matches no module"), "{out}");
    let (status, _, err) = rules(r#"layers = "app.top""#);
    assert_eq!(status, 1);
    assert!(err.contains("layers: expected a list"), "{err}");
    let (status, _, err) = rules(r#"layer = ["app.top"]"#);
    assert_eq!(status, 1);
    assert!(err.contains("unknown key `layer`"), "{err}");
}

#[test]
fn check_without_rules_exits_2() {
    let (status, _, err) = run(&["check", &manifest("tests/fixtures/calls")]);
    assert_eq!(status, 2);
    assert!(err.contains("no [tool.chartedcode] rules found"), "{err}");
}

#[test]
fn a_named_pyproject_is_used_instead_of_the_nearest() {
    let (status, out, err) = run(&[
        "check",
        &manifest("tests/fixtures/calls"),
        "--pyproject",
        &manifest("tests/fixtures/layered/pyproject.toml"),
    ]);
    assert_eq!(status, 1, "{err}");
    assert!(out.contains("`shop.cli` matches no module"), "{out}");
}
