//! The HTML pages: data, layout engine, escaping and determinism.

use std::fs;
use std::path::{Path, PathBuf};

use chartedcode_core::{analyze, render_html, Analysis, Options, RenderOptions, View};
use serde_json::Value;
use sha2::{Digest, Sha256};

const VIEWS: [View; 3] = [View::Deps, View::Api, View::Flow];

fn manifest(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative)
}

fn analysis_of(path: &Path) -> Analysis {
    analyze(
        path,
        &Options {
            respect_gitignore: false,
            pyproject: None,
        },
    )
    .expect("analyses")
}

/// The JSON a page embeds under `id`.
fn embedded(page: &str, id: &str) -> Value {
    let open = format!("<script type=\"application/json\" id=\"{id}\">");
    let start = page.find(&open).expect("script block") + open.len();
    let end = page[start..].find("</script>").expect("end of block") + start;
    serde_json::from_str(&page[start..end]).expect("valid JSON")
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch directory");
    // Its own pyproject.toml, so the search for one stops here.
    fs::write(dir.join("pyproject.toml"), "").expect("write");
    dir
}

#[test]
fn each_page_embeds_only_its_own_data() {
    let a = analysis_of(&manifest("tests/fixtures/layered"));
    let elk = fs::read_to_string(manifest("assets/elk.bundled.js")).expect("elk");
    for view in VIEWS {
        let page = render_html(view, &a, &RenderOptions::default()).expect("renders");
        assert!(page.starts_with("<!doctype html>"), "{view:?}");
        assert!(
            !page.contains("@@TITLE@@")
                && !page.contains("@@DATA@@")
                && !page.contains("@@CONFIG@@"),
            "{view:?}"
        );
        let data = embedded(&page, "data");
        assert_eq!(data["root"], "layered");
        let keys: Vec<&str> = data
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        match view {
            View::Deps => {
                assert!(page.contains(&elk), "the layout engine is embedded whole");
                assert_eq!(
                    keys,
                    [
                        "contracts",
                        "deps",
                        "externals",
                        "files",
                        "imports",
                        "modules",
                        "root"
                    ]
                );
                assert_eq!(data["deps"].as_array().map(Vec::len), Some(a.deps.len()));
            }
            View::Api => {
                assert!(!page.contains(&elk), "a table needs no layout engine");
                assert_eq!(
                    keys,
                    ["config_sources", "files", "outbound", "root", "routes"]
                );
                assert_eq!(data["routes"].as_array().map(Vec::len), Some(3));
            }
            View::Flow => {
                assert!(page.contains(&elk));
                assert_eq!(
                    keys,
                    [
                        "calls",
                        "config_sources",
                        "config_uses",
                        "entry_points",
                        "files",
                        "functions",
                        "max_depth",
                        "root"
                    ]
                );
                assert_eq!(data["max_depth"], 3);
            }
        }
    }
}

#[test]
fn rendering_twice_gives_the_same_bytes() {
    let a = analysis_of(&manifest("tests/fixtures/layered"));
    for view in VIEWS {
        let first = render_html(view, &a, &RenderOptions::default()).expect("renders");
        let again = render_html(view, &a, &RenderOptions::default()).expect("renders");
        assert_eq!(first, again, "{view:?}");
    }
}

#[test]
fn source_text_cannot_break_out_of_the_page_or_fill_a_slot() {
    let root = scratch("render_hostile");
    fs::write(
        root.join("m.py"),
        "import os\n\ndef f():\n    return os.getenv(\"</script><b>@@ELK@@ @@TITLE@@ <!-- \")\n",
    )
    .expect("write");
    let a = analysis_of(&root);
    let elk = fs::read_to_string(manifest("assets/elk.bundled.js")).expect("elk");
    for (view, template, engines) in [
        (View::Api, "assets/api.html", 0),
        (View::Flow, "assets/flow.html", 1),
    ] {
        let template = fs::read_to_string(manifest(template)).expect("template");
        let page = render_html(view, &a, &RenderOptions::default()).expect("renders");
        assert_eq!(
            page.matches("</script>").count(),
            template.matches("</script>").count(),
            "{view:?}: the page has the template's script blocks and no more"
        );
        assert_eq!(
            page.matches(elk.as_str()).count(),
            engines,
            "{view:?}: the literal in the source fills no slot"
        );
        let data = embedded(&page, "data");
        assert_eq!(
            data["config_sources"][0]["name"], "</script><b>@@ELK@@ @@TITLE@@ <!-- ",
            "{view:?}: the text survives unchanged"
        );
    }
}

#[test]
fn the_title_is_escaped() {
    let root = scratch("render_a&b");
    fs::write(root.join("m.py"), "def f():\n    pass\n").expect("write");
    let page =
        render_html(View::Deps, &analysis_of(&root), &RenderOptions::default()).expect("renders");
    assert!(
        page.contains("<title>render_a&amp;b — dependencies</title>"),
        "{}",
        &page[..300]
    );
}

#[test]
fn the_standard_library_option_reaches_the_page() {
    let a = analysis_of(&manifest("tests/fixtures/layered"));
    let shown = render_html(View::Deps, &a, &RenderOptions { show_stdlib: true }).expect("renders");
    let hidden = render_html(View::Deps, &a, &RenderOptions::default()).expect("renders");
    assert_eq!(embedded(&shown, "config")["showStdlib"], true);
    assert_eq!(embedded(&hidden, "config")["showStdlib"], false);
}

#[test]
fn the_layout_engine_is_the_pinned_unmodified_file() {
    let bytes = fs::read(manifest("assets/elk.bundled.js")).expect("elk");
    let recorded = fs::read_to_string(manifest("assets/elk.bundled.js.sha256")).expect("checksum");
    let expected = recorded.split_whitespace().next().expect("hash");
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        actual, expected,
        "assets/elk.bundled.js changed; it must stay the unmodified elkjs 0.11.0"
    );
    let text = String::from_utf8(bytes).expect("utf-8");
    assert!(
        !text.contains("</script"),
        "the bundle must be safe to inline in a script element"
    );
    assert!(fs::read_to_string(manifest("assets/elkjs-LICENSE.md"))
        .expect("licence")
        .contains("Eclipse Public License"));
}
