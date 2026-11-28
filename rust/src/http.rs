//! HTTP and RPC: the routes a project serves (FastAPI, Flask, Django, gRPC) and the requests it makes
//! (`requests`, `httpx`, `aiohttp`).

use std::collections::{BTreeMap, BTreeSet};

use crate::ctx::Ctx;
use crate::model::{Arg, Callee, OutboundCall, Ref, Target};
use crate::resolve::{Sym, SymRes};

/// A route before its reach is known.
pub(crate) struct RawRoute {
    pub(crate) framework: String,
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) handler: Option<usize>,
    pub(crate) handler_text: String,
    pub(crate) file: String,
    pub(crate) line: usize,
    pub(crate) mounted: bool,
}

pub(crate) struct Http {
    pub(crate) routes: Vec<RawRoute>,
    pub(crate) outbound: Vec<OutboundCall>,
    /// For each entry of `outbound`, the function that makes it.
    pub(crate) outbound_func: Vec<usize>,
}

const HTTP_METHODS: [&str; 8] = [
    "get", "post", "put", "patch", "delete", "head", "options", "trace",
];

/// A router or application object, identified by the call that made it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct RouterId(usize, usize);

struct Router {
    framework: &'static str,
    is_app: bool,
    prefix: String,
}

fn router_kind(name: &str) -> Option<(&'static str, bool)> {
    match name {
        "fastapi.FastAPI" | "fastapi.applications.FastAPI" => Some(("fastapi", true)),
        "fastapi.APIRouter" | "fastapi.routing.APIRouter" => Some(("fastapi", false)),
        "flask.Flask" | "flask.app.Flask" => Some(("flask", true)),
        "flask.Blueprint" | "flask.blueprints.Blueprint" => Some(("flask", false)),
        _ => None,
    }
}

fn kw<'a>(args: &'a [Arg], name: &str) -> Option<&'a Arg> {
    args.iter().find(|a| a.keyword.as_deref() == Some(name))
}

fn positional(args: &[Arg], i: usize) -> Option<&Arg> {
    args.iter().filter(|a| a.keyword.is_none()).nth(i)
}

/// The text of a string argument: its value, or the source of an f-string.
fn text_of(a: &Arg) -> Option<String> {
    a.literal
        .clone()
        .or_else(|| a.is_fstring.then(|| a.text.clone()))
}

pub(crate) fn join_path(prefix: &str, path: &str) -> String {
    let head = prefix.trim_end_matches('/');
    let tail = path.trim_start_matches('/');
    let mut out = if tail.is_empty() {
        head.to_string()
    } else {
        format!("{head}/{tail}")
    };
    if !out.starts_with('/') {
        out.insert(0, '/');
    }
    if path.ends_with('/') && !out.ends_with('/') {
        out.push('/');
    }
    out
}

struct Finder<'c, 'a, 'b> {
    cx: &'c Ctx<'a, 'b>,
    routers: BTreeMap<RouterId, Router>,
}

impl Finder<'_, '_, '_> {
    fn router_call(&self, f: usize, c: usize) -> Option<RouterId> {
        let id = RouterId(f, c);
        self.routers.contains_key(&id).then_some(id)
    }

    /// The router that `chain`, written in function `f`, names: a local bound in `f`, or a module-level one.
    fn router_of(&self, f: usize, chain: &[String]) -> Option<RouterId> {
        if let [name] = chain {
            let local = self.cx.project.funcs[f].assigns.iter().rev().find_map(|a| {
                match (&a.target, a.refs.as_slice()) {
                    (Target::Name(n), [Ref::Call(c)]) if n == name => Some(*c),
                    _ => None,
                }
            });
            if let Some(id) = local.and_then(|c| self.router_call(f, c)) {
                return Some(id);
            }
        }
        let (gf, gc) = self.cx.global_call(f, chain)?;
        self.router_call(gf, gc)
    }
}

fn find_routers(cx: &Ctx) -> BTreeMap<RouterId, Router> {
    let mut out = BTreeMap::new();
    for (fi, f) in cx.project.funcs.iter().enumerate() {
        for a in &f.assigns {
            let (Target::Name(_), [Ref::Call(c)]) = (&a.target, a.refs.as_slice()) else {
                continue;
            };
            let Some((framework, is_app)) =
                cx.callee_external(fi, *c).as_deref().and_then(router_kind)
            else {
                continue;
            };
            let args = &f.calls[*c].args;
            let prefix = kw(args, "prefix")
                .or_else(|| kw(args, "url_prefix"))
                .and_then(text_of)
                .unwrap_or_default();
            out.insert(
                RouterId(fi, *c),
                Router {
                    framework,
                    is_app,
                    prefix,
                },
            );
        }
    }
    out
}

/// The full prefixes a router is served under, and whether it was seen mounted at all.
fn prefixes(
    id: RouterId,
    routers: &BTreeMap<RouterId, Router>,
    mounts: &[(RouterId, Option<RouterId>, Option<String>)],
    depth: u8,
) -> (Vec<String>, bool) {
    let r = &routers[&id];
    if r.is_app {
        return (vec![r.prefix.clone()], true);
    }
    let mut out = vec![];
    for (child, parent, prefix) in mounts {
        if *child != id || depth > 8 {
            continue;
        }
        let parents = match parent {
            Some(p) => prefixes(*p, routers, mounts, depth + 1).0,
            None => vec![String::new()],
        };
        // Flask's `register_blueprint(url_prefix=...)` replaces the blueprint's own prefix; FastAPI adds to it.
        let own = match (r.framework, prefix) {
            ("flask", Some(p)) => p.clone(),
            (_, Some(p)) => join_path(p, &r.prefix),
            (_, None) => r.prefix.clone(),
        };
        out.extend(parents.iter().map(|pp| join_path(pp, &own)));
    }
    if out.is_empty() {
        (vec![r.prefix.clone()], false)
    } else {
        out.sort();
        out.dedup();
        (out, true)
    }
}

fn decorator_routes(finder: &Finder, out: &mut Vec<RawRoute>) {
    let cx = finder.cx;
    let mut mounts = vec![];
    for (fi, f) in cx.project.funcs.iter().enumerate() {
        for site in &f.calls {
            let Callee::Dotted(parts) = &site.callee else {
                continue;
            };
            let Some((method, receiver)) = parts.split_last() else {
                continue;
            };
            if method != "include_router" && method != "register_blueprint" {
                continue;
            }
            let Some(child) = positional(&site.args, 0)
                .and_then(|a| a.chain.as_ref())
                .and_then(|c| finder.router_of(fi, c))
            else {
                continue;
            };
            let prefix = kw(&site.args, "prefix")
                .or_else(|| kw(&site.args, "url_prefix"))
                .and_then(text_of);
            mounts.push((child, finder.router_of(fi, receiver), prefix));
        }
    }
    for (fi, f) in cx.project.funcs.iter().enumerate() {
        for d in &f.decorators {
            let Some((attr, receiver)) = d.chain.split_last() else {
                continue;
            };
            if !d.is_call || receiver.is_empty() {
                continue;
            }
            let methods: Vec<String> = match attr.as_str() {
                m if HTTP_METHODS.contains(&m) => vec![m.to_uppercase()],
                "route" | "api_route" => {
                    let listed = kw(&d.args, "methods")
                        .map(|a| a.list.clone())
                        .unwrap_or_default();
                    if listed.is_empty() {
                        vec!["GET".into()]
                    } else {
                        listed.iter().map(|m| m.to_uppercase()).collect()
                    }
                }
                "websocket" | "websocket_route" => vec!["WS".into()],
                _ => continue,
            };
            let Some(path) = positional(&d.args, 0)
                .or_else(|| kw(&d.args, "path"))
                .or_else(|| kw(&d.args, "rule"))
                .and_then(text_of)
            else {
                continue;
            };
            let router = finder.router_of(fi, receiver);
            // Without a known router, only a path that looks like one counts, so `@cache.get("key")` does not.
            if router.is_none() && !path.starts_with('/') {
                continue;
            }
            let (framework, full, mounted) = match router {
                Some(id) => {
                    let (ps, mounted) = prefixes(id, &finder.routers, &mounts, 0);
                    let full: Vec<String> = ps.iter().map(|p| join_path(p, &path)).collect();
                    (finder.routers[&id].framework, full, mounted)
                }
                None => ("unknown", vec![join_path("", &path)], false),
            };
            for p in &full {
                for m in &methods {
                    out.push(RawRoute {
                        framework: framework.into(),
                        method: m.clone(),
                        path: p.clone(),
                        handler: Some(fi),
                        handler_text: cx.fid(fi).to_string(),
                        file: cx.file_of(fi),
                        line: d.line,
                        mounted,
                    });
                }
            }
        }
    }
}

enum UrlTarget {
    View(Vec<(String, usize)>, String),
    Include(usize),
}

/// The handler methods of a class-based view, or the class itself when it has none of them.
fn view_methods(cx: &Ctx, class: usize) -> Vec<(String, usize)> {
    cx.project
        .funcs
        .iter()
        .enumerate()
        .filter(|(_, f)| f.owner == Some(class) && HTTP_METHODS.contains(&f.name.as_str()))
        .map(|(i, f)| (f.name.to_uppercase(), i))
        .collect()
}

fn django_routes(cx: &Ctx, out: &mut Vec<RawRoute>) {
    let mods = &cx.project.mods;
    // For each module with `urlpatterns`: (route, target, line, the function holding it).
    let mut confs: BTreeMap<usize, Vec<(String, UrlTarget, usize, usize)>> = BTreeMap::new();
    for (fi, f) in cx.project.funcs.iter().enumerate() {
        if f.name != "<module>" {
            continue;
        }
        for a in &f.assigns {
            if a.target != Target::Name("urlpatterns".into()) {
                continue;
            }
            for r in &a.refs {
                let Ref::Call(ci) = r else { continue };
                let site = &f.calls[*ci];
                let name = match &site.callee {
                    Callee::Name(n) => n.as_str(),
                    Callee::Dotted(p) => p.last().map_or("", String::as_str),
                    _ => continue,
                };
                if !matches!(name, "path" | "re_path" | "url") {
                    continue;
                }
                let Some(route) = positional(&site.args, 0).and_then(|a| a.literal.clone()) else {
                    continue;
                };
                let route = route
                    .trim_start_matches('^')
                    .trim_end_matches('$')
                    .to_string();
                let Some(view) = positional(&site.args, 1) else {
                    continue;
                };
                let target = match (view.refs.as_slice(), &view.chain) {
                    ([Ref::Call(vj)], _) => {
                        let inner = &f.calls[*vj];
                        let parts: Vec<String> = match &inner.callee {
                            Callee::Name(n) => vec![n.clone()],
                            Callee::Dotted(p) => p.clone(),
                            _ => continue,
                        };
                        match parts.last().map(String::as_str) {
                            Some("include") => {
                                let module = positional(&inner.args, 0).and_then(|a| {
                                    let dotted = a.literal.clone().or_else(|| {
                                        a.chain.as_ref().and_then(|c| {
                                            cx.external(fi, c).or_else(|| {
                                                let parts: Vec<&str> =
                                                    c.iter().map(String::as_str).collect();
                                                cx.r.global_of(f.module, &parts).map(|(m, n)| {
                                                    crate::modules::join(&mods[m].dotted, &n)
                                                })
                                            })
                                        })
                                    })?;
                                    cx.r.find_module(&mods[f.module].scope, &dotted)
                                        .map(|(i, _)| i)
                                });
                                match module {
                                    Some(m) => UrlTarget::Include(m),
                                    None => continue,
                                }
                            }
                            Some("as_view") => {
                                let class_parts: Vec<&str> = parts[..parts.len() - 1]
                                    .iter()
                                    .map(String::as_str)
                                    .collect();
                                let text = class_parts.join(".");
                                match cx.r.resolve_symbol_path(f.module, &class_parts) {
                                    SymRes::Sym(found, n) if n == class_parts.len() => match found
                                        .sym
                                    {
                                        Sym::Class(c) => UrlTarget::View(view_methods(cx, c), text),
                                        Sym::Func(g) => {
                                            UrlTarget::View(vec![("ANY".into(), g)], text)
                                        }
                                    },
                                    _ => UrlTarget::View(vec![], text),
                                }
                            }
                            _ => continue,
                        }
                    }
                    (_, Some(chain)) => {
                        let parts: Vec<&str> = chain.iter().map(String::as_str).collect();
                        let handlers = match cx.r.resolve_symbol_path(f.module, &parts) {
                            SymRes::Sym(found, n) if n == parts.len() => match found.sym {
                                Sym::Func(g) => vec![("ANY".into(), g)],
                                Sym::Class(c) => view_methods(cx, c),
                            },
                            _ => vec![],
                        };
                        UrlTarget::View(handlers, chain.join("."))
                    }
                    _ => continue,
                };
                confs
                    .entry(f.module)
                    .or_default()
                    .push((route, target, site.line, fi));
            }
        }
    }
    let included: BTreeSet<usize> = confs
        .values()
        .flatten()
        .filter_map(|(_, t, _, _)| match t {
            UrlTarget::Include(m) => Some(*m),
            UrlTarget::View(..) => None,
        })
        .collect();
    fn expand(
        cx: &Ctx,
        confs: &BTreeMap<usize, Vec<(String, UrlTarget, usize, usize)>>,
        module: usize,
        prefix: &str,
        mounted: bool,
        depth: u8,
        out: &mut Vec<RawRoute>,
    ) {
        let Some(entries) = confs.get(&module) else {
            return;
        };
        for (route, target, line, fi) in entries {
            let path = join_path(prefix, route);
            match target {
                UrlTarget::Include(m) if depth < 8 => {
                    expand(cx, confs, *m, &path, true, depth + 1, out);
                }
                UrlTarget::Include(_) => {}
                UrlTarget::View(handlers, text) => {
                    let rows: Vec<(String, Option<usize>)> = if handlers.is_empty() {
                        vec![("ANY".into(), None)]
                    } else {
                        handlers
                            .iter()
                            .map(|(m, g)| (m.clone(), Some(*g)))
                            .collect()
                    };
                    for (method, handler) in rows {
                        out.push(RawRoute {
                            framework: "django".into(),
                            method,
                            path: path.clone(),
                            handler,
                            handler_text: handler
                                .map_or_else(|| text.clone(), |g| cx.fid(g).to_string()),
                            file: cx.file_of(*fi),
                            line: *line,
                            mounted,
                        });
                    }
                }
            }
        }
    }
    let roots: Vec<usize> = confs
        .keys()
        .copied()
        .filter(|m| !included.contains(m))
        .collect();
    for &m in &roots {
        // The project's root URLconf is named in settings, which is not read; a lone root, or one that
        // includes others, is taken to be it.
        let mounted = roots.len() == 1
            || confs[&m]
                .iter()
                .any(|(_, t, _, _)| matches!(t, UrlTarget::Include(_)));
        expand(cx, &confs, m, "", mounted, 0, out);
    }
}

fn grpc_routes(cx: &Ctx, out: &mut Vec<RawRoute>) {
    let project = cx.project;
    let mut registered: BTreeSet<String> = BTreeSet::new();
    for f in &project.funcs {
        for site in &f.calls {
            let name = match &site.callee {
                Callee::Dotted(p) => p.last(),
                Callee::Name(n) => Some(n),
                _ => None,
            };
            if let Some(service) = name
                .and_then(|n| n.strip_prefix("add_"))
                .and_then(|n| n.strip_suffix("Servicer_to_server"))
            {
                registered.insert(service.to_string());
            }
        }
    }
    for ci in 0..project.classes.len() {
        let from_project = cx.classes.resolved_bases[ci].iter().filter_map(|&b| {
            let base = &project.classes[b];
            project.mods[base.module]
                .dotted
                .ends_with("_pb2_grpc")
                .then(|| base.name.clone())
        });
        let from_outside = cx.classes.external_bases[ci].iter().filter_map(|b| {
            let (module, name) = b.rsplit_once('.')?;
            module.ends_with("_pb2_grpc").then(|| name.to_string())
        });
        let services: Vec<String> = from_project
            .chain(from_outside)
            .filter_map(|n| n.strip_suffix("Servicer").map(str::to_string))
            .collect();
        for service in services {
            for (fi, f) in project.funcs.iter().enumerate() {
                if f.owner != Some(ci) || f.name.starts_with('_') {
                    continue;
                }
                out.push(RawRoute {
                    framework: "grpc".into(),
                    method: "RPC".into(),
                    path: format!("/{service}/{}", f.name),
                    handler: Some(fi),
                    handler_text: cx.fid(fi).to_string(),
                    file: cx.file_of(fi),
                    line: f.line,
                    mounted: registered.contains(&service),
                });
            }
        }
    }
}

const CLIENTS: [&str; 6] = [
    "requests.Session",
    "requests.session",
    "httpx.Client",
    "httpx.AsyncClient",
    "aiohttp.ClientSession",
    "requests.sessions.Session",
];

fn outbound(cx: &Ctx) -> (Vec<OutboundCall>, Vec<usize>) {
    let project = cx.project;
    let mut out = vec![];
    let mut funcs = vec![];
    let canonical_chain = |module: usize, text: &str| -> Option<String> {
        let parts: Vec<&str> = text.split('.').collect();
        cx.r.external_name(module, &parts)
    };
    for (fi, f) in project.funcs.iter().enumerate() {
        for (ci, site) in f.calls.iter().enumerate() {
            let Callee::Dotted(parts) = &site.callee else {
                continue;
            };
            let Some((method, receiver)) = parts.split_last() else {
                continue;
            };
            let library = match cx.callee_external(fi, ci) {
                Some(name)
                    if receiver.len() == 1
                        && ["requests", "httpx"]
                            .contains(&name.split('.').next().unwrap_or(""))
                        && name.matches('.').count() == 1 =>
                {
                    name.split('.').next().unwrap_or_default().to_string()
                }
                _ => {
                    // A method on a client object: a local bound to one, or an attribute of `self` set to one.
                    let client = match receiver {
                        [name] => f
                            .locals
                            .get(name)
                            .and_then(|kinds| {
                                kinds.iter().find_map(|k| canonical_chain(f.module, k))
                            })
                            .or_else(|| {
                                let (gf, gc) = cx.global_call(fi, receiver)?;
                                cx.callee_external(gf, gc)
                            }),
                        [s, attr] if s == "self" => f.owner.and_then(|c| {
                            let class = &project.classes[c];
                            class
                                .ctor_attrs
                                .iter()
                                .find(|(n, _)| n == attr)
                                .and_then(|(_, k)| canonical_chain(class.module, k))
                        }),
                        _ => None,
                    };
                    match client {
                        Some(k) if CLIENTS.contains(&k.as_str()) => {
                            k.split('.').next().unwrap_or_default().to_string()
                        }
                        _ => continue,
                    }
                }
            };
            let (verb, url) = match method.as_str() {
                m if HTTP_METHODS.contains(&m) => (
                    m.to_uppercase(),
                    positional(&site.args, 0).or_else(|| kw(&site.args, "url")),
                ),
                "request" | "stream" => (
                    positional(&site.args, 0)
                        .and_then(|a| a.literal.clone())
                        .map_or_else(|| "?".into(), |m| m.to_uppercase()),
                    positional(&site.args, 1).or_else(|| kw(&site.args, "url")),
                ),
                _ => continue,
            };
            let (url, url_kind) = match url {
                Some(a) if a.literal.is_some() => {
                    (a.literal.clone().unwrap_or_default(), "literal")
                }
                Some(a) if a.is_fstring => (a.text.clone(), "template"),
                Some(a) => (a.text.clone(), "dynamic"),
                None => (String::new(), "dynamic"),
            };
            out.push(OutboundCall {
                library,
                method: verb,
                url,
                url_kind: url_kind.into(),
                function: cx.fid(fi).to_string(),
                file: cx.file_of(fi),
                line: site.line,
            });
            funcs.push(fi);
        }
    }
    (out, funcs)
}

pub(crate) fn build(cx: &Ctx) -> Http {
    let finder = Finder {
        cx,
        routers: find_routers(cx),
    };
    let mut routes = vec![];
    decorator_routes(&finder, &mut routes);
    django_routes(cx, &mut routes);
    grpc_routes(cx, &mut routes);
    routes.sort_by(|a, b| {
        (&a.path, &a.method, &a.file, a.line).cmp(&(&b.path, &b.method, &b.file, b.line))
    });
    let (outbound, outbound_func) = outbound(cx);
    Http {
        routes,
        outbound,
        outbound_func,
    }
}
