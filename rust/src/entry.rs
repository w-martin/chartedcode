//! Where a program starts: `[project.scripts]`, `__main__` modules and guards, click and typer commands,
//! and route handlers.

use std::collections::BTreeSet;

use crate::ctx::Ctx;
use crate::http::RawRoute;
use crate::model::{Ref, Target};
use crate::resolve::{Sym, SymRes};

/// A function a CLI framework runs as a command.
pub(crate) struct Command {
    pub(crate) func: usize,
    pub(crate) framework: &'static str,
    pub(crate) name: String,
    pub(crate) line: usize,
}

pub(crate) struct RawEntry {
    pub(crate) kind: &'static str,
    pub(crate) name: String,
    pub(crate) func: Option<usize>,
    pub(crate) file: String,
    pub(crate) line: usize,
}

fn is_typer_app(cx: &Ctx, f: usize, chain: &[String]) -> bool {
    let local =
        match chain {
            [name] => cx.project.funcs[f].assigns.iter().find_map(|a| {
                match (&a.target, a.refs.as_slice()) {
                    (Target::Name(n), [Ref::Call(c)]) if n == name => Some((f, *c)),
                    _ => None,
                }
            }),
            _ => None,
        };
    local
        .or_else(|| cx.global_call(f, chain))
        .and_then(|(gf, gc)| cx.callee_external(gf, gc))
        .is_some_and(|n| n == "typer.Typer" || n == "typer.main.Typer")
}

/// The click and typer commands and groups.
pub(crate) fn commands(cx: &Ctx) -> Vec<Command> {
    let project = cx.project;
    let mut found: Vec<Command> = vec![];
    let mut groups: BTreeSet<usize> = BTreeSet::new();
    // Twice: `@cli.command()` names a group found on the first pass.
    for _ in 0..2 {
        found.clear();
        for (fi, f) in project.funcs.iter().enumerate() {
            for d in &f.decorators {
                let Some((attr, head)) = d.chain.split_last() else {
                    continue;
                };
                if head.is_empty() || !matches!(attr.as_str(), "command" | "group" | "callback") {
                    continue;
                }
                let external = cx.external(fi, head).unwrap_or_default();
                let top = external.split('.').next().unwrap_or_default();
                let framework =
                    if attr != "callback" && matches!(top, "click" | "asyncclick" | "rich_click") {
                        "click"
                    } else if top == "typer" || is_typer_app(cx, fi, head) {
                        "typer"
                    } else {
                        let parts: Vec<&str> = head.iter().map(String::as_str).collect();
                        match cx.r.resolve_symbol_path(f.module, &parts) {
                            SymRes::Sym(s, n) if n == parts.len() && attr != "callback" => {
                                match s.sym {
                                    Sym::Func(g) if groups.contains(&g) => "click",
                                    _ => continue,
                                }
                            }
                            _ => continue,
                        }
                    };
                if attr == "group" {
                    groups.insert(fi);
                }
                let name = d
                    .args
                    .iter()
                    .find(|a| a.keyword.is_none() || a.keyword.as_deref() == Some("name"))
                    .and_then(|a| a.literal.clone())
                    .unwrap_or_else(|| f.name.replace('_', "-"));
                found.push(Command {
                    func: fi,
                    framework,
                    name,
                    line: d.line,
                });
            }
        }
    }
    found
}

fn script_target(cx: &Ctx, target: &str) -> Option<usize> {
    let target = target.split_whitespace().next()?;
    let (module, object) = target.split_once(':')?;
    let m = *cx.r.by_dotted.get(module)?.first()?;
    let parts: Vec<&str> = object.split('.').collect();
    match cx.r.resolve_symbol_path(m, &parts) {
        SymRes::Sym(s, n) if n == parts.len() => match s.sym {
            Sym::Func(f) => Some(f),
            Sym::Class(_) => None,
        },
        SymRes::Sym(s, 1) if parts.len() == 2 => match s.sym {
            Sym::Class(c) => cx
                .project
                .funcs
                .iter()
                .position(|f| f.owner == Some(c) && f.name == parts[1]),
            Sym::Func(_) => None,
        },
        _ => None,
    }
}

pub(crate) fn build(
    cx: &Ctx,
    scripts: &[(String, String)],
    config_file: &str,
    routes: &[RawRoute],
    commands: &[Command],
) -> Vec<RawEntry> {
    let project = cx.project;
    let mut out = vec![];
    for (name, target) in scripts {
        let func = script_target(cx, target);
        out.push(RawEntry {
            kind: "script",
            name: name.clone(),
            func,
            file: func.map_or_else(|| config_file.to_string(), |f| cx.file_of(f)),
            line: func.map_or(0, |f| project.funcs[f].line),
        });
    }
    for (fi, f) in project.funcs.iter().enumerate() {
        if f.name != "<module>" {
            continue;
        }
        let key = &cx.keys[f.module];
        let is_main_module = project.mods[f.module].dotted.rsplit('.').next() == Some("__main__");
        if is_main_module || f.main_guard {
            out.push(RawEntry {
                kind: if is_main_module { "main" } else { "main-guard" },
                name: key.clone(),
                func: Some(fi),
                file: cx.file_of(fi),
                line: f.line,
            });
        }
    }
    for c in commands {
        out.push(RawEntry {
            kind: "command",
            name: c.name.clone(),
            func: Some(c.func),
            file: cx.file_of(c.func),
            line: c.line,
        });
    }
    for r in routes {
        out.push(RawEntry {
            kind: "route",
            name: format!("{} {}", r.method, r.path),
            func: r.handler,
            file: r.file.clone(),
            line: r.line,
        });
    }
    out
}
