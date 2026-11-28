//! Where configuration comes from, and which functions get it.
//!
//! Sources are environment variables, `.env` files, loaded configuration files, argparse arguments, click
//! and typer parameters, and pydantic settings classes. A value holding a source is followed through
//! assignments, into the parameters of the functions it is passed to, through attributes of `self`,
//! module-level names, constructors, and functions whose return annotation is a settings class. The
//! analysis ignores control flow, so a value assigned anywhere in a function counts everywhere in it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::ctx::Ctx;
use crate::entry::Command;
use crate::model::{unique_ids, Arg, Callee, ConfigSource, ConfigStats, ConfigUse, Ref, Target};
use crate::resolve::Res;

type Tags = BTreeSet<usize>;

struct Source {
    kind: &'static str,
    name: String,
    group: Option<usize>,
    file: String,
    line: usize,
    function: Option<usize>,
}

pub(crate) struct Config {
    pub(crate) sources: Vec<ConfigSource>,
    pub(crate) uses: Vec<ConfigUse>,
    pub(crate) stats: ConfigStats,
    /// For each function, the ids of the sources it gets.
    pub(crate) by_function: Vec<BTreeSet<String>>,
}

const ENV_CALLS: [&str; 3] = ["os.getenv", "os.environ.get", "os.environ.setdefault"];
const INI_PARSERS: [&str; 3] = [
    "configparser.ConfigParser",
    "configparser.RawConfigParser",
    "configparser.SafeConfigParser",
];
const FILE_LOADS: [&str; 10] = [
    "tomllib.load",
    "tomllib.loads",
    "tomli.load",
    "tomli.loads",
    "toml.load",
    "json.load",
    "yaml.safe_load",
    "yaml.load",
    "yaml.full_load",
    "yaml.unsafe_load",
];
const GETTERS: [&str; 5] = ["get", "getint", "getboolean", "getfloat", "getlist"];

fn positional(args: &[Arg], i: usize) -> Option<&Arg> {
    args.iter().filter(|a| a.keyword.is_none()).nth(i)
}

fn dest_of(option: &str) -> String {
    option
        .trim_start_matches('-')
        .replace('-', "_")
        .to_lowercase()
}

struct Builder<'c, 'a, 'b> {
    cx: &'c Ctx<'a, 'b>,
    sources: Vec<Source>,
    index: HashMap<(&'static str, String, Option<usize>), usize>,
    members: HashMap<(usize, String), usize>,
    call_source: HashMap<(usize, usize), usize>,
    parser_of_call: HashMap<(usize, usize), usize>,
    settings_class: HashMap<usize, usize>,
    direct: Vec<(usize, usize, usize, Option<String>)>,
    param_init: Vec<BTreeMap<String, Tags>>,
}

impl Builder<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        kind: &'static str,
        name: String,
        group: Option<usize>,
        file: String,
        line: usize,
        function: Option<usize>,
        field: Option<&str>,
    ) -> usize {
        let key = (kind, name.clone(), group);
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        let i = self.sources.len();
        self.sources.push(Source {
            kind,
            name,
            group,
            file,
            line,
            function,
        });
        self.index.insert(key, i);
        if let (Some(g), Some(f)) = (group, field) {
            self.members.entry((g, f.to_string())).or_insert(i);
        }
        i
    }

    fn file_name(&self, f: usize, arg: Option<&Arg>) -> String {
        let func = &self.cx.project.funcs[f];
        let Some(arg) = arg else {
            return "<unknown>".into();
        };
        if let Some(l) = &arg.literal {
            return l.clone();
        }
        let open_literal = |call: usize| -> Option<String> {
            let site = &func.calls[call];
            match &site.callee {
                Callee::Name(n) if n == "open" => positional(&site.args, 0)?.literal.clone(),
                _ => None,
            }
        };
        let from_ref = |r: &Ref| -> Option<String> {
            match r {
                Ref::Call(c) => open_literal(*c),
                Ref::Chain(ch) if ch.len() == 1 => {
                    func.assigns
                        .iter()
                        .find_map(|a| match (&a.target, a.refs.as_slice()) {
                            (Target::Name(n), [Ref::Call(c)]) if *n == ch[0] => open_literal(*c),
                            _ => None,
                        })
                }
                _ => None,
            }
        };
        arg.refs
            .iter()
            .find_map(from_ref)
            .unwrap_or_else(|| format!("<{}>", arg.text))
    }

    /// The argparse parser that `chain`, written in function `f`, names.
    fn parser_group(&self, f: usize, chain: &[String], depth: u8) -> Option<usize> {
        if depth > 4 {
            return None;
        }
        let func = &self.cx.project.funcs[f];
        let bound = |name: &str| {
            func.assigns
                .iter()
                .rev()
                .find_map(|a| match (&a.target, a.refs.as_slice()) {
                    (Target::Name(n), [Ref::Call(c)]) if n == name => Some(*c),
                    _ => None,
                })
        };
        if let [name] = chain {
            if let Some(c) = bound(name) {
                if let Some(&g) = self.parser_of_call.get(&(f, c)) {
                    return Some(g);
                }
                // `sub = parser.add_subparsers()`, then `p = sub.add_parser(...)`: the same parser's group.
                if let Callee::Dotted(parts) = &func.calls[c].callee {
                    if let Some((m, recv)) = parts.split_last() {
                        if m == "add_parser" || m == "add_subparsers" || m == "add_argument_group" {
                            return self.parser_group(f, recv, depth + 1);
                        }
                    }
                }
            }
        }
        let (gf, gc) = self.cx.global_call(f, chain)?;
        self.parser_of_call.get(&(gf, gc)).copied()
    }

    fn settings_groups(&mut self) {
        let cx = self.cx;
        for (ci, class) in cx.project.classes.iter().enumerate() {
            let is_settings = cx
                .classes
                .all_external_bases(ci)
                .iter()
                .any(|b| b.rsplit('.').next() == Some("BaseSettings"));
            if !is_settings {
                continue;
            }
            let file = format!("{}.py", cx.project.mods[class.module].rel);
            let g = self.add(
                "settings",
                class.name.clone(),
                None,
                file.clone(),
                class.line,
                None,
                None,
            );
            self.settings_class.insert(ci, g);
            let prefix = class.env_prefix.clone().unwrap_or_default();
            for a in &class.attrs {
                let env = format!("{prefix}{}", a.name).to_uppercase();
                self.add(
                    "settings-field",
                    env,
                    Some(g),
                    file.clone(),
                    a.line,
                    None,
                    Some(&a.name),
                );
            }
        }
    }

    fn call_sources(&mut self) {
        let cx = self.cx;
        for (fi, f) in cx.project.funcs.iter().enumerate() {
            let file = cx.file_of(fi);
            for (ci, site) in f.calls.iter().enumerate() {
                let Some(ext) = cx.callee_external(fi, ci) else {
                    continue;
                };
                let found = if ENV_CALLS.contains(&ext.as_str()) {
                    let name = positional(&site.args, 0).map_or_else(
                        || "<unknown>".into(),
                        |a| a.literal.clone().unwrap_or_else(|| format!("<{}>", a.text)),
                    );
                    Some(self.add("env", name, None, file.clone(), site.line, Some(fi), None))
                } else if ext.starts_with("dotenv.")
                    && (ext.ends_with(".load_dotenv") || ext.ends_with(".dotenv_values"))
                {
                    let name = positional(&site.args, 0)
                        .or_else(|| {
                            site.args
                                .iter()
                                .find(|a| a.keyword.as_deref() == Some("dotenv_path"))
                        })
                        .and_then(|a| a.literal.clone())
                        .unwrap_or_else(|| ".env".into());
                    Some(self.add(
                        "dotenv",
                        name,
                        None,
                        file.clone(),
                        site.line,
                        Some(fi),
                        None,
                    ))
                } else if FILE_LOADS.contains(&ext.as_str()) {
                    let name = self.file_name(fi, positional(&site.args, 0));
                    Some(self.add("file", name, None, file.clone(), site.line, Some(fi), None))
                } else if INI_PARSERS.contains(&ext.as_str()) {
                    // The parser object holds the settings; it is named by the file its `read` is given.
                    let var = f
                        .assigns
                        .iter()
                        .find_map(|a| match (&a.target, a.refs.as_slice()) {
                            (Target::Name(n), [Ref::Call(c)]) if *c == ci => Some(n.clone()),
                            _ => None,
                        });
                    let read = var.and_then(|v| {
                        f.calls.iter().find(|s| {
                            matches!(&s.callee, Callee::Dotted(p) if p.len() == 2 && p[0] == v && (p[1] == "read" || p[1] == "read_file"))
                        })
                    });
                    let name = read.map_or_else(
                        || "<ini>".to_string(),
                        |r| self.file_name(fi, positional(&r.args, 0)),
                    );
                    Some(self.add("file", name, None, file.clone(), site.line, Some(fi), None))
                } else if ext == "argparse.ArgumentParser" {
                    let name = site
                        .args
                        .iter()
                        .find(|a| a.keyword.as_deref() == Some("prog"))
                        .and_then(|a| a.literal.clone())
                        .unwrap_or_else(|| format!("parser in {}", cx.fid(fi)));
                    let g = self.add(
                        "argparse",
                        name,
                        None,
                        file.clone(),
                        site.line,
                        Some(fi),
                        None,
                    );
                    self.parser_of_call.insert((fi, ci), g);
                    None
                } else {
                    None
                };
                if let Some(s) = found {
                    self.call_source.insert((fi, ci), s);
                    self.direct.push((s, fi, site.line, None));
                }
            }
            for read in &f.reads {
                let (Some(key), Some(ext)) = (&read.key, cx.external(fi, &read.chain)) else {
                    continue;
                };
                if ext == "os.environ" {
                    let s = self.add(
                        "env",
                        key.clone(),
                        None,
                        file.clone(),
                        read.line,
                        Some(fi),
                        None,
                    );
                    self.direct.push((s, fi, read.line, None));
                }
            }
        }
    }

    fn argparse_members(&mut self) {
        let cx = self.cx;
        for (fi, f) in cx.project.funcs.iter().enumerate() {
            let file = cx.file_of(fi);
            for (ci, site) in f.calls.iter().enumerate() {
                let (method, recv): (&str, &[String]) = match (&site.callee, &site.on_call) {
                    (Callee::Dotted(parts), _) => match parts.split_last() {
                        Some((m, recv)) => (m.as_str(), recv),
                        None => continue,
                    },
                    (_, Some((_, m))) => (m.as_str(), &[]),
                    _ => continue,
                };
                match method {
                    "add_argument" => {
                        let Some(g) = self.parser_group(fi, recv, 0) else {
                            continue;
                        };
                        let names: Vec<&String> = site
                            .args
                            .iter()
                            .filter(|a| a.keyword.is_none())
                            .filter_map(|a| a.literal.as_ref())
                            .collect();
                        let Some(name) = names
                            .iter()
                            .find(|n| n.starts_with("--"))
                            .or_else(|| names.first())
                        else {
                            continue;
                        };
                        let dest = site
                            .args
                            .iter()
                            .find(|a| a.keyword.as_deref() == Some("dest"))
                            .and_then(|a| a.literal.clone())
                            .unwrap_or_else(|| dest_of(name));
                        self.add(
                            "cli-arg",
                            (*name).clone(),
                            Some(g),
                            file.clone(),
                            site.line,
                            Some(fi),
                            Some(&dest),
                        );
                    }
                    "parse_args" | "parse_known_args" | "parse_intermixed_args" => {
                        let group = if recv.is_empty() {
                            // `build_parser().parse_args()`: the parser the called function builds, if just one.
                            site.on_call.as_ref().and_then(|(j, _)| {
                                let built: Vec<usize> = cx.calls.sites[fi][*j]
                                    .funcs
                                    .iter()
                                    .flat_map(|(g, _)| {
                                        self.parser_of_call
                                            .iter()
                                            .filter(move |((pf, _), _)| pf == g)
                                            .map(|(_, &grp)| grp)
                                    })
                                    .collect::<BTreeSet<_>>()
                                    .into_iter()
                                    .collect();
                                (built.len() == 1).then(|| built[0])
                            })
                        } else {
                            self.parser_group(fi, recv, 0)
                        };
                        if let Some(g) = group {
                            self.call_source.insert((fi, ci), g);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn cli_params(&mut self, commands: &[Command]) {
        let cx = self.cx;
        for c in commands {
            let f = &cx.project.funcs[c.func];
            let file = cx.file_of(c.func);
            let g = self.add(
                "cli",
                c.name.clone(),
                None,
                file.clone(),
                c.line,
                Some(c.func),
                None,
            );
            if c.framework == "click" {
                for d in &f.decorators {
                    let ext = cx.external(c.func, &d.chain).unwrap_or_default();
                    let kind = if ext.ends_with(".option") {
                        "cli-option"
                    } else if ext.ends_with(".argument") {
                        "cli-arg"
                    } else {
                        continue;
                    };
                    let names: Vec<&String> = d
                        .args
                        .iter()
                        .filter(|a| a.keyword.is_none())
                        .filter_map(|a| a.literal.as_ref())
                        .collect();
                    let Some(name) = names
                        .iter()
                        .filter(|n| n.starts_with("--"))
                        .max_by_key(|n| n.len())
                        .or_else(|| names.first())
                    else {
                        continue;
                    };
                    let dest = names
                        .iter()
                        .find(|n| !n.starts_with('-'))
                        .map_or_else(|| dest_of(name), |n| (*n).clone());
                    let s = self.add(
                        kind,
                        (*name).clone(),
                        Some(g),
                        file.clone(),
                        d.line,
                        Some(c.func),
                        Some(&dest),
                    );
                    self.param_init[c.func].entry(dest).or_default().insert(s);
                }
            } else {
                for p in &f.params {
                    if p.refs.iter().any(|r| r.ends_with("Context")) {
                        continue;
                    }
                    let is_argument = p
                        .default_call
                        .as_ref()
                        .and_then(|d| cx.external(c.func, d))
                        .is_some_and(|e| e.ends_with(".Argument"));
                    let (kind, name) = if is_argument {
                        ("cli-arg", p.name.clone())
                    } else {
                        ("cli-option", format!("--{}", p.name.replace('_', "-")))
                    };
                    let s = self.add(
                        kind,
                        name,
                        Some(g),
                        file.clone(),
                        f.line,
                        Some(c.func),
                        Some(&p.name),
                    );
                    self.param_init[c.func]
                        .entry(p.name.clone())
                        .or_default()
                        .insert(s);
                }
            }
        }
    }

    fn settings_of(&self, module: usize, refs: &[String]) -> Tags {
        refs.iter()
            .filter_map(|r| match self.cx.r.resolve(module, r, None) {
                Res::Class(c) => self.settings_class.get(&c).copied(),
                _ => None,
            })
            .collect()
    }
}

/// The values held by names, parameters, attributes and module globals, grown until nothing changes.
struct Flow {
    params: Vec<BTreeMap<String, Tags>>,
    locals: Vec<BTreeMap<String, Tags>>,
    attrs: BTreeMap<(usize, String), Tags>,
    globals: BTreeMap<(usize, String), Tags>,
    returns: Vec<Tags>,
}

fn grow(into: &mut Tags, from: &Tags) -> bool {
    let before = into.len();
    into.extend(from.iter().copied());
    into.len() != before
}

struct Eval<'x, 'c, 'a, 'b> {
    b: &'x Builder<'c, 'a, 'b>,
    flow: &'x Flow,
    f: usize,
}

impl Eval<'_, '_, '_, '_> {
    /// The class of `self` in this function and its project ancestors.
    fn self_classes(&self) -> Vec<usize> {
        let mut out = vec![];
        let mut stack: Vec<usize> = self.b.cx.project.funcs[self.f].owner.into_iter().collect();
        while let Some(c) = stack.pop() {
            if !out.contains(&c) {
                out.push(c);
                stack.extend(&self.b.cx.classes.resolved_bases[c]);
            }
        }
        out
    }

    /// What the root of `chain` holds, and the rest of the chain after it.
    fn root<'s>(&self, chain: &'s [String]) -> (Tags, &'s [String], &'static str) {
        let cx = self.b.cx;
        let func = &cx.project.funcs[self.f];
        if chain.len() >= 2 && chain[0] == "self" {
            let mut tags = Tags::new();
            for c in self.self_classes() {
                if let Some(t) = self.flow.attrs.get(&(c, chain[1].clone())) {
                    tags.extend(t);
                }
            }
            return (tags, &chain[2..], "attribute");
        }
        let Some(head) = chain.first() else {
            return (Tags::new(), chain, "direct");
        };
        if let Some(t) = self.flow.params[self.f].get(head) {
            if !t.is_empty() {
                return (t.clone(), &chain[1..], "param");
            }
        }
        if let Some(t) = self.flow.locals[self.f].get(head) {
            return (t.clone(), &chain[1..], "direct");
        }
        let tags =
            cx.r.global_of(func.module, &[head.as_str()])
                .and_then(|key| self.flow.globals.get(&key))
                .cloned()
                .unwrap_or_default();
        (tags, &chain[1..], "direct")
    }

    /// A field of each tag: the member source of that name when the tag is a group that has one.
    fn field(&self, tags: &Tags, field: &str) -> Tags {
        tags.iter()
            .map(|&t| {
                self.b
                    .members
                    .get(&(t, field.to_string()))
                    .copied()
                    .unwrap_or(t)
            })
            .collect()
    }

    fn chain(&self, chain: &[String]) -> Tags {
        let (tags, rest, _) = self.root(chain);
        match rest.first() {
            Some(f) => self.field(&tags, f),
            None => tags,
        }
    }

    fn reference(&self, r: &Ref) -> Tags {
        let b = self.b;
        let cx = b.cx;
        let func = &cx.project.funcs[self.f];
        match r {
            Ref::Chain(c) => self.chain(c),
            Ref::Sub(c, key) => {
                if let (Some(k), Some("os.environ")) = (key, cx.external(self.f, c).as_deref()) {
                    return b
                        .index
                        .get(&("env", k.clone(), None))
                        .copied()
                        .into_iter()
                        .collect();
                }
                let tags = self.chain(c);
                match key {
                    Some(k) => self.field(&tags, k),
                    None => tags,
                }
            }
            Ref::Call(k) => {
                if let Some(&s) = b.call_source.get(&(self.f, *k)) {
                    return [s].into();
                }
                let site = &func.calls[*k];
                let info = &cx.calls.sites[self.f][*k];
                let mut out = Tags::new();
                if let Callee::Dotted(parts) = &site.callee {
                    if let Some((m, recv)) = parts.split_last() {
                        if GETTERS.contains(&m.as_str()) && !recv.is_empty() {
                            if let Some(key) =
                                positional(&site.args, 0).and_then(|a| a.literal.as_ref())
                            {
                                let tags = self.chain(recv);
                                out.extend(self.field(&tags, key));
                            }
                        }
                    }
                }
                for (g, kind) in &info.funcs {
                    out.extend(&self.flow.returns[*g]);
                    if *kind == "constructs" {
                        out.extend(self.args(&site.args));
                    }
                }
                // A class with no `__init__` of its own (a dataclass, a settings class) holds what it is built from.
                if info.traced && info.funcs.is_empty() && cx.callee_external(self.f, *k).is_none()
                {
                    out.extend(self.args(&site.args));
                    if let Callee::Name(_) | Callee::Dotted(_) = &site.callee {
                        let written = match &site.callee {
                            Callee::Name(n) => n.clone(),
                            Callee::Dotted(p) => p.join("."),
                            _ => String::new(),
                        };
                        out.extend(b.settings_of(func.module, &[written]));
                    }
                }
                out
            }
        }
    }

    fn refs(&self, refs: &[Ref]) -> Tags {
        refs.iter().flat_map(|r| self.reference(r)).collect()
    }

    fn args(&self, args: &[Arg]) -> Tags {
        args.iter().flat_map(|a| self.refs(&a.refs)).collect()
    }
}

/// The parameter of `g` that the argument `i` (or keyword) of a call lands in.
fn param_for(cx: &Ctx, g: usize, positional_index: usize, keyword: Option<&str>) -> Option<String> {
    let params = &cx.project.funcs[g].params;
    if let Some(k) = keyword {
        return params.iter().any(|p| p.name == k).then(|| k.to_string());
    }
    let skip = usize::from(
        cx.project.funcs[g].owner.is_some()
            && params
                .first()
                .is_some_and(|p| p.name == "self" || p.name == "cls"),
    );
    params.get(positional_index + skip).map(|p| p.name.clone())
}

fn propagate(b: &Builder) -> (Flow, usize) {
    let cx = b.cx;
    let funcs = &cx.project.funcs;
    let n = funcs.len();
    let mut flow = Flow {
        params: b.param_init.clone(),
        locals: vec![BTreeMap::new(); n],
        attrs: BTreeMap::new(),
        globals: BTreeMap::new(),
        returns: vec![Tags::new(); n],
    };
    for (fi, f) in funcs.iter().enumerate() {
        for p in &f.params {
            let t = b.settings_of(f.module, &p.refs);
            if !t.is_empty() {
                flow.params[fi].entry(p.name.clone()).or_default().extend(t);
            }
        }
        flow.returns[fi] = b.settings_of(f.module, &f.returns);
    }
    for (ci, class) in cx.project.classes.iter().enumerate() {
        for a in &class.attrs {
            let t = b.settings_of(class.module, &a.refs);
            if !t.is_empty() {
                flow.attrs
                    .entry((ci, a.name.clone()))
                    .or_default()
                    .extend(t);
            }
        }
    }
    let mut untraced = 0;
    for round in 0..30 {
        let mut changed = false;
        let last = round == 29;
        let mut lost = 0;
        for (fi, f) in funcs.iter().enumerate() {
            for _ in 0..2 {
                for a in &f.assigns {
                    let t = Eval {
                        b,
                        flow: &flow,
                        f: fi,
                    }
                    .refs(&a.refs);
                    if t.is_empty() {
                        continue;
                    }
                    match &a.target {
                        Target::Name(name) => {
                            changed |= grow(flow.locals[fi].entry(name.clone()).or_default(), &t);
                            if f.name == "<module>" {
                                changed |= grow(
                                    flow.globals.entry((f.module, name.clone())).or_default(),
                                    &t,
                                );
                            }
                        }
                        Target::SelfAttr(attr) => {
                            if let Some(c) = f.owner {
                                changed |=
                                    grow(flow.attrs.entry((c, attr.clone())).or_default(), &t);
                            }
                        }
                    }
                }
            }
            for (k, site) in f.calls.iter().enumerate() {
                let info = &cx.calls.sites[fi][k];
                let mut index = 0;
                for arg in &site.args {
                    let keyword = arg.keyword.as_deref();
                    let at = index;
                    if keyword.is_none() {
                        index += 1;
                    }
                    if matches!(keyword, Some("*" | "**")) {
                        continue;
                    }
                    let t = Eval {
                        b,
                        flow: &flow,
                        f: fi,
                    }
                    .refs(&arg.refs);
                    if t.is_empty() {
                        continue;
                    }
                    if info.untraced && !b.call_source.contains_key(&(fi, k)) {
                        lost += 1;
                    }
                    for (g, kind) in &info.funcs {
                        if *kind == "passes" {
                            continue;
                        }
                        if let Some(p) = param_for(cx, *g, at, keyword) {
                            changed |= grow(flow.params[*g].entry(p).or_default(), &t);
                        }
                    }
                }
            }
        }
        untraced = lost;
        if !changed || last {
            break;
        }
    }
    (flow, untraced)
}

pub(crate) fn build(cx: &Ctx, commands: &[Command]) -> Config {
    let n = cx.project.funcs.len();
    let mut b = Builder {
        cx,
        sources: vec![],
        index: HashMap::new(),
        members: HashMap::new(),
        call_source: HashMap::new(),
        parser_of_call: HashMap::new(),
        settings_class: HashMap::new(),
        direct: vec![],
        param_init: vec![BTreeMap::new(); n],
    };
    b.settings_groups();
    b.call_sources();
    b.argparse_members();
    b.cli_params(commands);
    let (flow, passed_to_untraced) = propagate(&b);

    // (source, function, how, field) to the first line it happens on.
    let mut uses: BTreeMap<(usize, usize, &'static str, Option<String>), usize> = BTreeMap::new();
    let mut note = |key: (usize, usize, &'static str, Option<String>), line: usize| {
        let at = uses.entry(key).or_insert(line);
        *at = (*at).min(line);
    };
    for &(s, f, line, ref field) in &b.direct {
        note((s, f, "direct", field.clone()), line);
    }
    for (fi, f) in cx.project.funcs.iter().enumerate() {
        for tags in flow.params[fi].values() {
            for &t in tags {
                note((t, fi, "param", None), f.line);
            }
        }
        let ev = Eval {
            b: &b,
            flow: &flow,
            f: fi,
        };
        let mut field_reads: Vec<(&[String], Option<&String>, usize)> = f
            .reads
            .iter()
            .map(|r| (r.chain.as_slice(), r.key.as_ref(), r.line))
            .collect();
        for site in &f.calls {
            if let Callee::Dotted(parts) = &site.callee {
                if let Some((m, recv)) = parts.split_last() {
                    if GETTERS.contains(&m.as_str()) && !recv.is_empty() {
                        if let Some(key) =
                            positional(&site.args, 0).and_then(|a| a.literal.as_ref())
                        {
                            field_reads.push((recv, Some(key), site.line));
                        }
                    }
                }
            }
        }
        for (chain, key, line) in field_reads {
            let (tags, rest, how) = ev.root(chain);
            if tags.is_empty() {
                continue;
            }
            let field = match (rest.first(), key) {
                (Some(f), _) => Some(f.clone()),
                (None, Some(k)) => Some(k.clone()),
                (None, None) => None,
            };
            let resolved = match &field {
                Some(fl) => ev.field(&tags, fl),
                None => tags,
            };
            for t in resolved {
                let shown = (b.sources[t].group.is_none())
                    .then(|| field.clone())
                    .flatten();
                note((t, fi, how, shown), line);
            }
        }
    }

    let ids = unique_ids(b.sources.iter().map(|s| match s.group {
        Some(g) => format!("{}:{}/{}", b.sources[g].kind, b.sources[g].name, s.name),
        None => format!("{}:{}", s.kind, s.name),
    }));
    let sources: Vec<ConfigSource> = b
        .sources
        .iter()
        .zip(&ids)
        .map(|(s, id)| ConfigSource {
            id: id.clone(),
            kind: s.kind.into(),
            name: s.name.clone(),
            group: s.group.map(|g| ids[g].clone()),
            file: s.file.clone(),
            line: s.line,
            function: s.function.map(|f| cx.fid(f).to_string()),
        })
        .collect();
    let mut by_function = vec![BTreeSet::new(); n];
    let uses: Vec<ConfigUse> = uses
        .into_iter()
        .map(|((s, f, how, field), line)| {
            by_function[f].insert(ids[s].clone());
            ConfigUse {
                source: ids[s].clone(),
                function: cx.fid(f).to_string(),
                how: how.into(),
                field,
                line,
            }
        })
        .collect();
    Config {
        stats: ConfigStats {
            sources: sources.len(),
            uses: uses.len(),
            passed_to_untraced,
        },
        sources,
        uses,
        by_function,
    }
}
