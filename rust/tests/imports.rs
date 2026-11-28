//! The import graph on `tests/fixtures/imports` and the package graph on `tests/fixtures/layered`.
//!
//! The expected edges were written from the fixtures' source, not from the tool's output. `imports` holds
//! relative imports from a sub-package, aliases, a re-export through `__init__`, a star import,
//! `TYPE_CHECKING`, a second copy of the whole package under another root, and a test module outside any
//! package that imports a name both copies define.

use std::collections::BTreeSet;
use std::path::PathBuf;

use chartedcode_core::{analyze, Analysis, DepLevel, Options};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn analysis(name: &str) -> Analysis {
    analyze(
        &fixture(name),
        &Options {
            respect_gitignore: false,
            ..Options::default()
        },
    )
    .expect("fixture analyses")
}

#[test]
fn modules_are_named_by_package_with_roots_told_apart() {
    let a = analysis("imports");
    let ids: Vec<&str> = a.modules.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "app",
            "app.base",
            "app.core",
            "app.models",
            "app.other",
            "app.services",
            "app.sub",
            "app.sub.deep",
            "app.sub.helper",
            "app.sub.stars",
            "copy2/app",
            "copy2/app.base",
            "copy2/app.core",
            "copy2/app.models",
            "copy2/app.other",
            "copy2/app.services",
            "tests_dir.test_fakes",
            "uniq_pkg",
            "uniq_pkg.ports",
        ]
    );
    let packages: Vec<&str> = a
        .modules
        .iter()
        .filter(|m| m.package)
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(packages, ["app", "app.sub", "copy2/app", "uniq_pkg"]);
}

type Row = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

#[test]
fn every_import_goes_to_the_module_it_names() {
    let a = analysis("imports");
    let got: BTreeSet<(String, String, String, Vec<String>)> = a
        .imports
        .iter()
        .map(|e| {
            (
                e.from.clone(),
                e.to.clone(),
                e.kind.clone(),
                e.names.clone(),
            )
        })
        .collect();
    let rows: [Row; 23] = [
        ("app", "app.core", "runtime", &["Engine"]),
        ("app.models", "app.base", "runtime", &["Base"]),
        (
            "app.services",
            "ext:typing",
            "runtime",
            &["Protocol", "TYPE_CHECKING"],
        ),
        // `import app.base as b`: the whole module, no names.
        ("app.services", "app.base", "runtime", &[]),
        // `from app import Engine` names a re-export of the package; `from app import other` a module.
        ("app.services", "app", "runtime", &["Engine"]),
        ("app.services", "app.other", "runtime", &["other"]),
        ("app.services", "app.models", "runtime", &["User"]),
        ("app.services", "app.core", "type-checking", &["Engine"]),
        ("app.sub.deep", "app.models", "runtime", &["models"]),
        ("app.sub.deep", "app.base", "runtime", &["Base"]),
        ("app.sub.deep", "app.sub.helper", "runtime", &["helper"]),
        ("app.sub.stars", "app.base", "runtime", &["*"]),
        // The copy's absolute imports stay within its own root.
        ("copy2/app", "copy2/app.core", "runtime", &["Engine"]),
        ("copy2/app.models", "copy2/app.base", "runtime", &["Base"]),
        (
            "copy2/app.services",
            "ext:typing",
            "runtime",
            &["Protocol", "TYPE_CHECKING"],
        ),
        ("copy2/app.services", "copy2/app.base", "runtime", &[]),
        ("copy2/app.services", "copy2/app", "runtime", &["Engine"]),
        (
            "copy2/app.services",
            "copy2/app.other",
            "runtime",
            &["other"],
        ),
        (
            "copy2/app.services",
            "copy2/app.models",
            "runtime",
            &["User"],
        ),
        (
            "copy2/app.services",
            "copy2/app.core",
            "type-checking",
            &["Engine"],
        ),
        (
            "tests_dir.test_fakes",
            "uniq_pkg.ports",
            "runtime",
            &["Port"],
        ),
        // Under two roots and neither its own: the first in path order, as on `sys.path`.
        (
            "tests_dir.test_fakes",
            "app.services",
            "runtime",
            &["Reader"],
        ),
        ("uniq_pkg.ports", "ext:typing", "runtime", &["Protocol"]),
    ];
    let expected: BTreeSet<(String, String, String, Vec<String>)> = rows
        .iter()
        .map(|(f, t, k, n)| {
            (
                (*f).into(),
                (*t).into(),
                (*k).into(),
                n.iter().map(|x| (*x).to_string()).collect(),
            )
        })
        .collect();
    let missing: Vec<_> = expected.difference(&got).collect();
    let extra: Vec<_> = got.difference(&expected).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "expected but not got: {missing:#?}\ngot but not expected: {extra:#?}"
    );
    let line_of = |from: &str, to: &str| {
        a.imports
            .iter()
            .find(|e| e.from == from && e.to == to)
            .map(|e| (e.file.clone(), e.lines.clone()))
    };
    assert_eq!(
        line_of("app.services", "app.core"),
        Some(("app/services.py".into(), vec![11]))
    );
    assert_eq!(a.externals.len(), 1);
    assert_eq!(a.externals[0].kind, "stdlib");
}

#[test]
fn imports_inside_functions_are_deferred_and_future_imports_are_dropped() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("imports_deferred");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("pkg")).expect("create");
    // Its own pyproject.toml, so the search for one stops here.
    std::fs::write(dir.join("pyproject.toml"), "").expect("write");
    std::fs::write(dir.join("pkg/__init__.py"), "").expect("write");
    std::fs::write(dir.join("pkg/b.py"), "X = 1\n").expect("write");
    std::fs::write(
        dir.join("pkg/a.py"),
        "from __future__ import annotations\nimport numpy.linalg\n\ndef f():\n    from pkg import b\n    return b.X\n",
    )
    .expect("write");
    let a = analyze(&dir, &Options::default()).expect("analyses");
    let rows: Vec<(&str, &str, &str)> = a
        .imports
        .iter()
        .map(|e| (e.from.as_str(), e.to.as_str(), e.kind.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("pkg.a", "ext:numpy", "runtime"),
            ("pkg.a", "pkg.b", "deferred")
        ]
    );
    assert_eq!(a.externals[0].kind, "third-party");
}

fn level(a: &Analysis, depth: usize) -> &DepLevel {
    a.deps.iter().find(|l| l.depth == depth).expect("level")
}

fn edge_flags(l: &DepLevel) -> BTreeSet<(&str, &str, bool, bool)> {
    l.edges
        .iter()
        .filter(|e| !e.to.starts_with("ext:"))
        .map(|e| (e.from.as_str(), e.to.as_str(), e.back, e.violation))
        .collect()
}

#[test]
fn packages_are_layered_with_the_cycle_broken_at_its_lightest_import() {
    let a = analysis("layered");
    assert_eq!(a.deps.len(), 3, "shop, shop.x, shop.x.y");
    let top = level(&a, 1);
    assert_eq!(top.nodes.iter().filter(|n| n.external.is_none()).count(), 1);
    assert!(top.cycles.is_empty());

    let l2 = level(&a, 2);
    assert_eq!(l2.cycles, [["shop.core", "shop.services"]]);
    let layer = |id: &str| l2.nodes.iter().find(|n| n.id == id).map(|n| n.layer);
    assert_eq!(layer("shop.core"), Some(0));
    assert_eq!(layer("shop.services"), Some(1));
    assert_eq!(layer("shop.api"), Some(2));
    assert_eq!(layer("shop.cli"), Some(3));
    assert_eq!(layer("shop.worker"), Some(3));
    // services imports core twice, core imports services once: the single import is the one that points up.
    // The type-checking import of the top layer points up too, and breaks no rule since those are ignored.
    assert_eq!(
        edge_flags(l2),
        BTreeSet::from([
            ("shop.api", "shop.core", false, false),
            ("shop.api", "shop.services", false, false),
            ("shop.cli", "shop.api", false, false),
            ("shop.cli", "shop.services", false, false),
            ("shop.core", "shop.cli", true, false),
            ("shop.core", "shop.services", true, true),
            ("shop.services", "shop.core", false, false),
            ("shop.worker", "shop.api", false, true),
        ])
    );
    let tc = l2
        .edges
        .iter()
        .find(|e| e.from == "shop.core" && e.to == "shop.cli")
        .expect("type-checking edge");
    assert_eq!(tc.kinds, ["type-checking"]);

    // One import each way between the modules: the tie goes the way the package level already chose.
    let l3 = level(&a, 3);
    assert_eq!(l3.cycles, [["shop.core.db", "shop.services.orders"]]);
    let back: Vec<(&str, &str)> = l3
        .edges
        .iter()
        .filter(|e| e.back && e.kinds.contains(&"runtime".to_string()))
        .map(|e| (e.from.as_str(), e.to.as_str()))
        .collect();
    assert_eq!(back, [("shop.core.db", "shop.services.orders")]);
}

#[test]
fn edges_point_at_the_module_level_imports_behind_them() {
    let a = analysis("layered");
    let l2 = level(&a, 2);
    let e = l2
        .edges
        .iter()
        .find(|e| e.from == "shop.services" && e.to == "shop.core")
        .expect("edge");
    assert_eq!(e.statements, 2);
    assert_eq!(e.names, ["Settings", "db"]);
    let files: Vec<(&str, &[usize])> = e
        .via
        .iter()
        .map(|&i| (a.imports[i].file.as_str(), a.imports[i].lines.as_slice()))
        .collect();
    assert_eq!(
        files,
        [
            ("shop/services/orders.py", &[3][..]),
            ("shop/services/orders.py", &[4][..])
        ]
    );
}

#[test]
fn the_rules_report_names_each_breaking_line() {
    let a = analysis("layered");
    let r = a.contracts.expect("rules declared");
    assert_eq!(r.config_file, "pyproject.toml");
    assert!(r.ignore_type_checking);
    assert!(r.unmatched.is_empty());
    let got: Vec<(&str, &str, usize, &str)> = r
        .violations
        .iter()
        .map(|v| (v.rule.as_str(), v.file.as_str(), v.line, v.to.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("forbidden", "shop/core/db.py", 3, "ext:requests"),
            ("layers", "shop/core/db.py", 5, "shop.services.orders"),
            ("layers", "shop/worker.py", 1, "shop.api"),
        ]
    );
}
