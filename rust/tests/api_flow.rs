//! Routes, outbound requests, entry points and configuration on `tests/fixtures/{web,layered,clis}`.
//!
//! The expected values were written from the fixtures' source, not from the tool's output.

use std::collections::BTreeSet;
use std::path::PathBuf;

use chartedcode_core::{analyze, Analysis, Options};

fn analysis(name: &str) -> Analysis {
    analyze(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
        &Options {
            respect_gitignore: false,
            ..Options::default()
        },
    )
    .expect("fixture analyses")
}

type RouteRow = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    bool,
);

fn routes(a: &Analysis) -> Vec<(&str, &str, &str, Option<&str>, bool)> {
    a.routes
        .iter()
        .map(|r| {
            (
                r.framework.as_str(),
                r.method.as_str(),
                r.path.as_str(),
                r.handler.as_deref(),
                r.mounted,
            )
        })
        .collect()
}

#[test]
fn flask_django_and_grpc_routes_are_found_with_their_prefixes() {
    let a = analysis("web");
    let expected: [RouteRow; 8] = [
        ("django", "ANY", "/", Some("django_site/views::home"), true),
        (
            "grpc",
            "RPC",
            "/Greeter/SayHello",
            Some("rpc/server::Greeter.SayHello"),
            true,
        ),
        // `register_blueprint(url_prefix=...)` replaces the blueprint's own prefix.
        (
            "flask",
            "DELETE",
            "/api/items/<int:item_id>",
            Some("flaskapp/__init__::item"),
            true,
        ),
        (
            "flask",
            "GET",
            "/api/items/<int:item_id>",
            Some("flaskapp/__init__::item"),
            true,
        ),
        (
            "flask",
            "GET",
            "/ping",
            Some("flaskapp/__init__::ping"),
            true,
        ),
        // A class-based view gives one route per method it defines.
        (
            "django",
            "GET",
            "/shop/cart/",
            Some("django_site/views::CartView.get"),
            true,
        ),
        (
            "django",
            "POST",
            "/shop/cart/",
            Some("django_site/views::CartView.post"),
            true,
        ),
        (
            "django",
            "ANY",
            "/shop/checkout/",
            Some("django_site/views::checkout"),
            true,
        ),
    ];
    assert_eq!(routes(&a), expected);
}

#[test]
fn fastapi_routes_join_router_and_mount_prefixes() {
    let a = analysis("layered");
    let expected: [RouteRow; 3] = [
        (
            "fastapi",
            "GET",
            "/health",
            Some("shop/api/__init__::health"),
            true,
        ),
        (
            "fastapi",
            "POST",
            "/v1/orders/",
            Some("shop/api/routes::create_order"),
            true,
        ),
        (
            "fastapi",
            "GET",
            "/v1/orders/{order_id}",
            Some("shop/api/routes::read_order"),
            true,
        ),
    ];
    assert_eq!(routes(&a), expected);
    let read = &a.routes[2];
    assert_eq!(
        read.modules,
        [
            "shop.api.routes",
            "shop.core.db",
            "shop.core.settings",
            "shop.services.orders"
        ]
    );
    assert_eq!(read.outbound, [0], "fetch makes the GET");
    assert_eq!(
        read.config,
        ["settings:Settings", "settings:Settings/SHOP_DATABASE_URL"]
    );
}

#[test]
fn outbound_requests_are_found_through_modules_clients_and_sessions() {
    let rows = |a: &Analysis| -> Vec<(String, String, String, String)> {
        a.outbound
            .iter()
            .map(|o| {
                (
                    o.library.clone(),
                    o.method.clone(),
                    o.url.clone(),
                    o.url_kind.clone(),
                )
            })
            .collect()
    };
    let own = |r: [(&str, &str, &str, &str); 2]| -> Vec<(String, String, String, String)> {
        r.iter()
            .map(|(a, b, c, d)| ((*a).into(), (*b).into(), (*c).into(), (*d).into()))
            .collect()
    };
    // A module-level session, and one bound by `with`.
    assert_eq!(
        rows(&analysis("web")),
        own([
            (
                "requests",
                "GET",
                "https://inventory.example/items",
                "literal"
            ),
            ("requests", "POST", "https://audit.example/ping", "literal"),
        ])
    );
    assert_eq!(
        rows(&analysis("layered")),
        own([
            ("requests", "GET", "url", "dynamic"),
            (
                "httpx",
                "POST",
                "f\"https://pay.example/charge?t={self.token}\"",
                "template"
            ),
        ])
    );
}

#[test]
fn entry_points_come_from_scripts_guards_commands_and_routes() {
    let a = analysis("layered");
    let ids: Vec<(&str, Option<&str>)> = a
        .entry_points
        .iter()
        .map(|e| (e.id.as_str(), e.function.as_deref()))
        .collect();
    assert_eq!(
        ids,
        [
            ("script:shop", Some("shop/cli::main")),
            ("main-guard:shop.cli", Some("shop/cli::<module>")),
            ("route:GET /health", Some("shop/api/__init__::health")),
            (
                "route:POST /v1/orders/",
                Some("shop/api/routes::create_order")
            ),
            (
                "route:GET /v1/orders/{order_id}",
                Some("shop/api/routes::read_order")
            ),
        ]
    );
    // main → build_parser, serve, Processor.__init__, and Processor.process on the new object.
    let main = &a.entry_points[0];
    let reached: BTreeSet<&str> = main
        .reach
        .iter()
        .map(|&i| a.functions[i].id.as_str())
        .collect();
    assert_eq!(
        reached,
        BTreeSet::from([
            "shop/cli::main",
            "shop/cli::build_parser",
            "shop/cli::serve",
            "shop/services/orders::Processor.__init__",
            "shop/services/orders::Processor.process",
        ])
    );
    let c = analysis("clis");
    let commands: Vec<&str> = c.entry_points.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(commands, ["command:cli", "command:hello", "command:sync"]);
}

fn uses(a: &Analysis) -> BTreeSet<(&str, &str, &str, Option<&str>)> {
    a.config_uses
        .iter()
        .map(|u| {
            (
                u.source.as_str(),
                u.function.as_str(),
                u.how.as_str(),
                u.field.as_deref(),
            )
        })
        .collect()
}

#[test]
fn configuration_is_followed_from_its_source_to_the_functions_that_get_it() {
    let a = analysis("layered");
    let sources: BTreeSet<(&str, &str)> = a
        .config_sources
        .iter()
        .map(|s| (s.id.as_str(), s.kind.as_str()))
        .collect();
    assert_eq!(
        sources,
        BTreeSet::from([
            ("argparse:shop", "argparse"),
            ("argparse:shop/--dry-run", "cli-arg"),
            ("argparse:shop/--port", "cli-arg"),
            ("env:SHOP_TOKEN", "env"),
            ("settings:Settings", "settings"),
            ("settings:Settings/SHOP_DATABASE_URL", "settings-field"),
            ("settings:Settings/SHOP_DEBUG", "settings-field"),
        ])
    );
    assert_eq!(
        uses(&a),
        BTreeSet::from([
            // `args = build_parser().parse_args()`, then `args.port` and `args.dry_run`.
            ("argparse:shop/--port", "shop/cli::main", "direct", None),
            ("argparse:shop/--port", "shop/cli::serve", "param", None),
            ("argparse:shop/--dry-run", "shop/cli::main", "direct", None),
            (
                "argparse:shop/--dry-run",
                "shop/services/orders::Processor.process",
                "param",
                None
            ),
            // Into `__init__`, kept on `self`, read in another method.
            ("env:SHOP_TOKEN", "shop/cli::main", "direct", None),
            (
                "env:SHOP_TOKEN",
                "shop/services/orders::Processor.__init__",
                "param",
                None
            ),
            (
                "env:SHOP_TOKEN",
                "shop/services/orders::Processor.process",
                "attribute",
                None
            ),
            // A parameter typed as the settings class, and a function returning it.
            (
                "settings:Settings",
                "shop/api/__init__::health",
                "param",
                None
            ),
            (
                "settings:Settings/SHOP_DEBUG",
                "shop/api/__init__::health",
                "param",
                None
            ),
            (
                "settings:Settings",
                "shop/services/orders::get_order",
                "param",
                None
            ),
            (
                "settings:Settings/SHOP_DATABASE_URL",
                "shop/services/orders::get_order",
                "param",
                None
            ),
            (
                "settings:Settings/SHOP_DATABASE_URL",
                "shop/core/db::fetch",
                "param",
                None
            ),
        ])
    );
    assert_eq!(a.config_stats.passed_to_untraced, 0);
}

#[test]
fn cli_parameters_and_loaded_files_are_sources() {
    let a = analysis("clis");
    let sources: BTreeSet<(&str, &str)> = a
        .config_sources
        .iter()
        .map(|s| (s.id.as_str(), s.kind.as_str()))
        .collect();
    assert_eq!(
        sources,
        BTreeSet::from([
            ("cli:cli", "cli"),
            ("cli:hello", "cli"),
            ("cli:hello/--name", "cli-option"),
            ("cli:hello/count", "cli-arg"),
            ("cli:sync", "cli"),
            ("cli:sync/--verbose", "cli-option"),
            ("cli:sync/source", "cli-arg"),
            ("file:app.ini", "file"),
            ("file:config.yaml", "file"),
        ])
    );
    assert_eq!(
        uses(&a),
        BTreeSet::from([
            ("cli:hello/--name", "tool::hello", "param", None),
            ("cli:hello/--name", "tool::greet", "param", None),
            ("cli:hello/count", "tool::hello", "param", None),
            ("cli:sync/source", "tool::sync", "param", None),
            ("cli:sync/--verbose", "tool::sync", "param", None),
            ("file:config.yaml", "tool::load", "direct", None),
            ("file:config.yaml", "tool::load", "direct", Some("database")),
            // The parser object is the source, named by the file its `read` is given.
            ("file:app.ini", "tool::ini_value", "direct", None),
            ("file:app.ini", "tool::ini_value", "direct", Some("server")),
        ])
    );
}
