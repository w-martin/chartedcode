//! Reading Python source with the ruff parser: imports, classes, functions, and the facts about each
//! function the later passes need (calls with their arguments, assignments, attribute reads, decorators).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use ruff_python_ast::visitor::{walk_expr, walk_stmt, Visitor};
use ruff_python_ast::{Expr, ExprContext, Stmt};
use ruff_source_file::LineIndex;
use ruff_text_size::Ranged;

use crate::model::{
    Arg, Assign, Attr, Binding, CallSite, Callee, Class, Decorator, Func, ImportKind, ImportStmt,
    Module, Param, Project, Read, Ref, Target,
};
use crate::modules::{module_of, relative_base};

/// The text of one file and its line index.
pub(crate) struct Src<'a> {
    pub(crate) text: &'a str,
    pub(crate) index: &'a LineIndex,
}

impl Src<'_> {
    pub(crate) fn line(&self, node: &impl Ranged) -> usize {
        self.index.line_index(node.range().start()).get()
    }

    pub(crate) fn slice(&self, node: &impl Ranged) -> &str {
        let r = node.range();
        &self.text[r.start().to_usize()..r.end().to_usize()]
    }
}

pub(crate) fn chain(e: &Expr) -> Option<Vec<String>> {
    match e {
        Expr::Name(n) => Some(vec![n.id.as_str().to_string()]),
        Expr::Attribute(a) => {
            let mut v = chain(&a.value)?;
            v.push(a.attr.as_str().to_string());
            Some(v)
        }
        _ => None,
    }
}

pub(crate) fn callee_of(e: &Expr) -> Callee {
    match e {
        Expr::Name(n) => Callee::Name(n.id.as_str().to_string()),
        Expr::Attribute(a) => {
            if let Expr::Call(c) = &*a.value {
                if matches!(&*c.func, Expr::Name(n) if n.id.as_str() == "super") {
                    return Callee::Super(a.attr.as_str().to_string());
                }
            }
            match chain(e) {
                Some(v) => Callee::Dotted(v),
                None => Callee::Other,
            }
        }
        _ => Callee::Other,
    }
}

fn literal(e: &Expr) -> Option<String> {
    match e {
        Expr::StringLiteral(s) => Some(s.value.to_str().to_string()),
        _ => None,
    }
}

fn literal_list(e: &Expr) -> Vec<String> {
    match e {
        Expr::List(l) => l.elts.iter().filter_map(literal).collect(),
        Expr::Tuple(t) => t.elts.iter().filter_map(literal).collect(),
        Expr::Set(s) => s.elts.iter().filter_map(literal).collect(),
        _ => vec![],
    }
}

fn self_attr(e: &Expr) -> Option<String> {
    if let Expr::Attribute(a) = e {
        if matches!(&*a.value, Expr::Name(n) if n.id.as_str() == "self") {
            return Some(a.attr.as_str().to_string());
        }
    }
    None
}

fn target_of(e: &Expr) -> Option<Target> {
    match e {
        Expr::Name(n) => Some(Target::Name(n.id.as_str().to_string())),
        _ => self_attr(e).map(Target::SelfAttr),
    }
}

/// The arguments of a call or decorator; `refs` resolves the calls inside each one.
fn args_of(
    call: &ruff_python_ast::ExprCall,
    src: &Src,
    refs: &dyn Fn(&Expr) -> Vec<Ref>,
) -> Vec<Arg> {
    let make = |e: &Expr, keyword: Option<String>| Arg {
        keyword,
        literal: literal(e),
        text: src.slice(e).to_string(),
        is_fstring: matches!(e, Expr::FString(_)),
        chain: chain(e),
        refs: refs(e),
        list: literal_list(e),
    };
    let mut out: Vec<Arg> = call
        .arguments
        .args
        .iter()
        .map(|a| match a {
            Expr::Starred(s) => make(&s.value, Some("*".into())),
            _ => make(a, None),
        })
        .collect();
    out.extend(call.arguments.keywords.iter().map(|k| {
        let name = k
            .arg
            .as_ref()
            .map_or_else(|| "**".to_string(), |a| a.as_str().to_string());
        make(&k.value, Some(name))
    }));
    out
}

fn is_main_guard(test: &Expr) -> bool {
    let Expr::Compare(c) = test else {
        return false;
    };
    let is_name = |e: &Expr| matches!(e, Expr::Name(n) if n.id.as_str() == "__name__");
    let is_main = |e: &Expr| literal(e).as_deref() == Some("__main__");
    c.comparators.len() == 1
        && ((is_name(&c.left) && is_main(&c.comparators[0]))
            || (is_main(&c.left) && is_name(&c.comparators[0])))
}

fn is_type_checking(test: &Expr) -> bool {
    chain(test).is_some_and(|c| c.last().is_some_and(|l| l == "TYPE_CHECKING"))
}

pub(crate) struct Collector<'s, 'a> {
    src: &'s Src<'a>,
    calls: Vec<CallSite>,
    call_at: HashMap<(u32, u32), usize>,
    locals: HashMap<String, Vec<String>>,
    assigns: Vec<Assign>,
    reads: Vec<Read>,
    skip_defs: bool,
    main_guard: bool,
}

impl<'s, 'a> Collector<'s, 'a> {
    fn new(src: &'s Src<'a>, skip_defs: bool) -> Self {
        Self {
            src,
            calls: vec![],
            call_at: HashMap::new(),
            locals: HashMap::new(),
            assigns: vec![],
            reads: vec![],
            skip_defs,
            main_guard: false,
        }
    }

    fn top_refs(&self, e: &Expr) -> Vec<Ref> {
        let mut out = vec![];
        self.refs_into(e, &mut out);
        out
    }

    fn refs_into(&self, e: &Expr, out: &mut Vec<Ref>) {
        match e {
            Expr::Name(_) | Expr::Attribute(_) => {
                if let Some(c) = chain(e) {
                    out.push(Ref::Chain(c));
                }
            }
            Expr::Call(_) => {
                let r = e.range();
                if let Some(&i) = self.call_at.get(&(r.start().to_u32(), r.end().to_u32())) {
                    out.push(Ref::Call(i));
                }
            }
            Expr::Subscript(s) => match chain(&s.value) {
                Some(c) => out.push(Ref::Sub(c, literal(&s.slice))),
                None => self.refs_into(&s.value, out),
            },
            Expr::List(l) => l.elts.iter().for_each(|x| self.refs_into(x, out)),
            Expr::Tuple(t) => t.elts.iter().for_each(|x| self.refs_into(x, out)),
            Expr::Set(t) => t.elts.iter().for_each(|x| self.refs_into(x, out)),
            Expr::Dict(d) => d.items.iter().for_each(|i| self.refs_into(&i.value, out)),
            Expr::BinOp(b) => {
                self.refs_into(&b.left, out);
                self.refs_into(&b.right, out);
            }
            Expr::BoolOp(b) => b.values.iter().for_each(|x| self.refs_into(x, out)),
            Expr::If(i) => {
                self.refs_into(&i.body, out);
                self.refs_into(&i.orelse, out);
            }
            Expr::Await(a) => self.refs_into(&a.value, out),
            Expr::Starred(s) => self.refs_into(&s.value, out),
            Expr::Named(n) => self.refs_into(&n.value, out),
            _ => {}
        }
    }

    fn assign(&mut self, target: Target, value: &Expr) {
        let refs = self.top_refs(value);
        if !refs.is_empty() {
            self.assigns.push(Assign { target, refs });
        }
    }
}

impl<'b> Visitor<'b> for Collector<'_, '_> {
    fn visit_stmt(&mut self, s: &'b Stmt) {
        if self.skip_defs && matches!(s, Stmt::FunctionDef(_) | Stmt::ClassDef(_)) {
            return;
        }
        walk_stmt(self, s);
        match s {
            Stmt::Assign(a) => {
                if let (1, Expr::Name(t), Expr::Call(c)) =
                    (a.targets.len(), &a.targets[0], &*a.value)
                {
                    if let Some(ch) = chain(&c.func) {
                        self.locals
                            .entry(t.id.as_str().to_string())
                            .or_default()
                            .push(ch.join("."));
                    }
                }
                for t in &a.targets {
                    if let Some(target) = target_of(t) {
                        self.assign(target, &a.value);
                    }
                }
            }
            Stmt::AnnAssign(a) => {
                if let Expr::Name(t) = &*a.target {
                    let mut rs = vec![];
                    annotation_refs(&a.annotation, &mut rs);
                    self.locals
                        .entry(t.id.as_str().to_string())
                        .or_default()
                        .extend(rs);
                }
                if let (Some(target), Some(v)) = (target_of(&a.target), &a.value) {
                    self.assign(target, v);
                }
            }
            Stmt::AugAssign(a) => {
                if let Some(target) = target_of(&a.target) {
                    self.assign(target, &a.value);
                }
            }
            Stmt::With(w) => {
                for item in &w.items {
                    let Some(Expr::Name(n)) = item.optional_vars.as_deref() else {
                        continue;
                    };
                    if let Expr::Call(c) = &item.context_expr {
                        if let Some(ch) = chain(&c.func) {
                            self.locals
                                .entry(n.id.as_str().to_string())
                                .or_default()
                                .push(ch.join("."));
                        }
                    }
                    self.assign(Target::Name(n.id.as_str().to_string()), &item.context_expr);
                }
            }
            Stmt::If(i) if is_main_guard(&i.test) => self.main_guard = true,
            _ => {}
        }
    }

    // Children first: arguments and the callee expression are evaluated before the call itself. The callee's
    // own attribute is not a read; its receiver is.
    fn visit_expr(&mut self, e: &'b Expr) {
        match e {
            Expr::Call(c) => {
                match &*c.func {
                    Expr::Attribute(a) => self.visit_expr(&a.value),
                    other => self.visit_expr(other),
                }
                for a in &c.arguments.args {
                    self.visit_expr(a);
                }
                for k in &c.arguments.keywords {
                    self.visit_expr(&k.value);
                }
                let args = args_of(c, self.src, &|x| self.top_refs(x));
                let passed = c
                    .arguments
                    .args
                    .iter()
                    .chain(c.arguments.keywords.iter().map(|k| &k.value))
                    .filter(|a| matches!(a, Expr::Name(_) | Expr::Attribute(_)))
                    .filter_map(|a| match callee_of(a) {
                        c @ (Callee::Name(_) | Callee::Dotted(_)) => Some(c),
                        _ => None,
                    })
                    .collect();
                let on_call = match &*c.func {
                    Expr::Attribute(a) if matches!(&*a.value, Expr::Call(_)) => {
                        match self.top_refs(&a.value).first() {
                            Some(Ref::Call(i)) => Some((*i, a.attr.as_str().to_string())),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                let r = e.range();
                self.call_at
                    .insert((r.start().to_u32(), r.end().to_u32()), self.calls.len());
                self.calls.push(CallSite {
                    callee: callee_of(&c.func),
                    passed,
                    args,
                    line: self.src.line(e),
                    on_call,
                });
            }
            Expr::Attribute(a) => {
                walk_expr(self, e);
                if let (ExprContext::Load, Some(ch)) = (a.ctx, chain(e)) {
                    self.reads.push(Read {
                        chain: ch,
                        key: None,
                        line: self.src.line(e),
                    });
                }
            }
            Expr::Subscript(s) => {
                walk_expr(self, e);
                if let (ExprContext::Load, Some(ch)) = (s.ctx, chain(&s.value)) {
                    self.reads.push(Read {
                        chain: ch,
                        key: literal(&s.slice),
                        line: self.src.line(e),
                    });
                }
            }
            _ => walk_expr(self, e),
        }
    }
}

pub(crate) fn dotted(e: &Expr) -> Option<String> {
    match e {
        Expr::Name(n) => Some(n.id.as_str().to_string()),
        Expr::Attribute(a) => Some(format!("{}.{}", dotted(&a.value)?, a.attr.as_str())),
        Expr::Subscript(s) => dotted(&s.value),
        _ => None,
    }
}

pub(crate) fn tokens(s: &str, out: &mut Vec<String>) {
    for t in s.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')) {
        let t = t.trim_matches('.');
        if t.chars().next().is_some_and(|c| !c.is_ascii_digit()) {
            out.push(t.to_string());
        }
    }
}

/// The names an annotation mentions, including those inside string annotations.
pub(crate) fn annotation_refs(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Name(_) | Expr::Attribute(_) => out.extend(dotted(e)),
        Expr::Subscript(s) => {
            annotation_refs(&s.value, out);
            annotation_refs(&s.slice, out);
        }
        Expr::BinOp(b) => {
            annotation_refs(&b.left, out);
            annotation_refs(&b.right, out);
        }
        Expr::Tuple(t) => t.elts.iter().for_each(|x| annotation_refs(x, out)),
        Expr::List(t) => t.elts.iter().for_each(|x| annotation_refs(x, out)),
        Expr::StringLiteral(s) => tokens(s.value.to_str(), out),
        _ => {}
    }
}

fn decorators_of(list: &[ruff_python_ast::Decorator], src: &Src) -> Vec<Decorator> {
    list.iter()
        .filter_map(|d| {
            let line = src.line(d);
            match &d.expression {
                Expr::Call(c) => Some(Decorator {
                    chain: chain(&c.func)?,
                    is_call: true,
                    args: args_of(c, src, &|_| vec![]),
                    line,
                }),
                e => Some(Decorator {
                    chain: chain(e)?,
                    is_call: false,
                    args: vec![],
                    line,
                }),
            }
        })
        .collect()
}

pub(crate) fn make_func(
    f: &ruff_python_ast::StmtFunctionDef,
    module: usize,
    owner: Option<usize>,
    src: &Src,
) -> Func {
    let params = f
        .parameters
        .posonlyargs
        .iter()
        .chain(&f.parameters.args)
        .chain(&f.parameters.kwonlyargs)
        .map(|p| {
            let mut refs = vec![];
            if let Some(a) = &p.parameter.annotation {
                annotation_refs(a, &mut refs);
            }
            let default_call = match p.default.as_deref() {
                Some(Expr::Call(c)) => chain(&c.func),
                _ => None,
            };
            Param {
                name: p.parameter.name.as_str().to_string(),
                refs,
                default_call,
            }
        })
        .collect();
    let mut returns = vec![];
    if let Some(r) = &f.returns {
        annotation_refs(r, &mut returns);
    }
    let mut col = Collector::new(src, false);
    for s in &f.body {
        col.visit_stmt(s);
    }
    Func {
        module,
        owner,
        name: f.name.as_str().to_string(),
        line: src.line(&f.name),
        params,
        returns,
        decorators: decorators_of(&f.decorator_list, src),
        calls: col.calls,
        locals: col.locals,
        assigns: col.assigns,
        reads: col.reads,
        main_guard: false,
    }
}

fn attr_of(name: &str, ann: &Expr, src: &Src) -> Attr {
    let mut rs = vec![];
    annotation_refs(ann, &mut rs);
    Attr {
        name: name.into(),
        refs: rs,
        line: src.line(ann),
    }
}

/// `env_prefix` of a pydantic settings class, from `model_config = SettingsConfigDict(env_prefix=...)` or an
/// inner `class Config: env_prefix = ...`.
fn env_prefix(c: &ruff_python_ast::StmtClassDef) -> Option<String> {
    for b in &c.body {
        match b {
            Stmt::Assign(a) => {
                let is_config = a
                    .targets
                    .iter()
                    .any(|t| matches!(t, Expr::Name(n) if n.id.as_str() == "model_config"));
                if let (true, Expr::Call(call)) = (is_config, &*a.value) {
                    for k in &call.arguments.keywords {
                        if k.arg.as_ref().is_some_and(|x| x.as_str() == "env_prefix") {
                            return literal(&k.value);
                        }
                    }
                }
            }
            Stmt::ClassDef(inner) if inner.name.as_str() == "Config" => {
                for s in &inner.body {
                    if let Stmt::Assign(a) = s {
                        let named = a
                            .targets
                            .iter()
                            .any(|t| matches!(t, Expr::Name(n) if n.id.as_str() == "env_prefix"));
                        if named {
                            return literal(&a.value);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn class_members(
    c: &ruff_python_ast::StmtClassDef,
    src: &Src,
) -> (Vec<String>, Vec<Attr>, Vec<(String, String)>) {
    let mut methods = vec![];
    let mut attrs: Vec<Attr> = vec![];
    let mut ctor_attrs: Vec<(String, String)> = vec![];
    let add = |a: Attr, attrs: &mut Vec<Attr>| {
        if !attrs.iter().any(|x| x.name == a.name) {
            attrs.push(a);
        }
    };
    for b in &c.body {
        match b {
            Stmt::FunctionDef(f) => {
                methods.push(f.name.as_str().to_string());
                if f.name.as_str() != "__init__" {
                    continue;
                }
                let mut ann: BTreeMap<String, &Expr> = BTreeMap::new();
                for p in f
                    .parameters
                    .posonlyargs
                    .iter()
                    .chain(&f.parameters.args)
                    .chain(&f.parameters.kwonlyargs)
                {
                    if let Some(a) = &p.parameter.annotation {
                        ann.insert(p.parameter.name.as_str().to_string(), a);
                    }
                }
                for s in &f.body {
                    match s {
                        Stmt::AnnAssign(a) => {
                            if let Some(n) = self_attr(&a.target) {
                                add(attr_of(&n, &a.annotation, src), &mut attrs);
                            }
                        }
                        Stmt::Assign(a) => {
                            let Some(t) = a.targets.first().and_then(self_attr) else {
                                continue;
                            };
                            match &*a.value {
                                Expr::Name(v) => {
                                    if let Some(an) = ann.get(v.id.as_str()) {
                                        add(attr_of(&t, an, src), &mut attrs);
                                    }
                                }
                                Expr::Call(call) => {
                                    if let Some(ch) = chain(&call.func) {
                                        ctor_attrs.push((t, ch.join(".")));
                                    }
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
            }
            Stmt::AnnAssign(a) => {
                if let Expr::Name(n) = &*a.target {
                    add(attr_of(n.id.as_str(), &a.annotation, src), &mut attrs);
                }
            }
            _ => {}
        }
    }
    (methods, attrs, ctor_attrs)
}

fn collect_items(
    body: &[Stmt],
    module: usize,
    src: &Src,
    out: &mut Vec<Class>,
    funcs: &mut Vec<Func>,
) {
    for s in body {
        match s {
            Stmt::ClassDef(c) => {
                let bases = c
                    .arguments
                    .as_ref()
                    .map(|a| a.args.iter().filter_map(dotted).collect())
                    .unwrap_or_default();
                let (methods, attrs, ctor_attrs) = class_members(c, src);
                let idx = out.len();
                out.push(Class {
                    module,
                    name: c.name.as_str().into(),
                    line: src.line(&c.name),
                    bases,
                    methods,
                    attrs,
                    ctor_attrs,
                    env_prefix: env_prefix(c),
                });
                for b in &c.body {
                    match b {
                        Stmt::FunctionDef(f) => funcs.push(make_func(f, module, Some(idx), src)),
                        Stmt::ClassDef(_) => {
                            collect_items(std::slice::from_ref(b), module, src, out, funcs);
                        }
                        _ => {}
                    }
                }
            }
            Stmt::FunctionDef(f) => funcs.push(make_func(f, module, None, src)),
            Stmt::If(i) => {
                collect_items(&i.body, module, src, out, funcs);
                for cl in &i.elif_else_clauses {
                    collect_items(&cl.body, module, src, out, funcs);
                }
            }
            Stmt::Try(t) => collect_items(&t.body, module, src, out, funcs),
            _ => {}
        }
    }
}

/// The module-level names imports bind, for resolving names used in the module.
fn collect_bindings(body: &[Stmt], pkg: &str, m: &mut Module) {
    for s in body {
        match s {
            Stmt::Import(i) => {
                for a in &i.names {
                    let full = a.name.as_str().to_string();
                    match &a.asname {
                        Some(n) => m.bindings.insert(n.as_str().into(), Binding::Mod(full)),
                        None => {
                            let head = full.split('.').next().unwrap_or_default().to_string();
                            m.bindings.insert(head.clone(), Binding::Mod(head))
                        }
                    };
                }
            }
            Stmt::ImportFrom(f) => {
                let Some(base) = relative_base(pkg, f.level, f.module.as_ref().map(|x| x.as_str()))
                else {
                    continue;
                };
                for a in &f.names {
                    if a.name.as_str() == "*" {
                        m.stars.push(base.clone());
                    } else {
                        let local = a.asname.as_ref().unwrap_or(&a.name).as_str().to_string();
                        m.bindings
                            .insert(local, Binding::Sym(base.clone(), a.name.as_str().into()));
                    }
                }
            }
            Stmt::If(i) => {
                collect_bindings(&i.body, pkg, m);
                for cl in &i.elif_else_clauses {
                    collect_bindings(&cl.body, pkg, m);
                }
            }
            Stmt::Try(t) => collect_bindings(&t.body, pkg, m),
            _ => {}
        }
    }
}

/// Every import statement in a module, wherever it is, and whether it runs at import time.
struct ImportScan<'s, 'a> {
    pkg: &'s str,
    src: &'s Src<'a>,
    in_function: usize,
    in_type_checking: usize,
    out: Vec<ImportStmt>,
}

impl ImportScan<'_, '_> {
    fn kind(&self) -> ImportKind {
        if self.in_function > 0 {
            ImportKind::Deferred
        } else if self.in_type_checking > 0 {
            ImportKind::TypeChecking
        } else {
            ImportKind::Runtime
        }
    }
}

impl<'b> Visitor<'b> for ImportScan<'_, '_> {
    fn visit_stmt(&mut self, s: &'b Stmt) {
        match s {
            Stmt::Import(i) => {
                for a in &i.names {
                    self.out.push(ImportStmt {
                        base: a.name.as_str().to_string(),
                        names: vec![],
                        is_from: false,
                        line: self.src.line(s),
                        kind: self.kind(),
                    });
                }
            }
            Stmt::ImportFrom(f) => {
                if let Some(base) =
                    relative_base(self.pkg, f.level, f.module.as_ref().map(|x| x.as_str()))
                {
                    self.out.push(ImportStmt {
                        names: f
                            .names
                            .iter()
                            .map(|a| a.name.as_str().to_string())
                            .collect(),
                        base,
                        is_from: true,
                        line: self.src.line(s),
                        kind: self.kind(),
                    });
                }
            }
            Stmt::FunctionDef(_) => {
                self.in_function += 1;
                walk_stmt(self, s);
                self.in_function -= 1;
            }
            Stmt::If(i) if is_type_checking(&i.test) => {
                self.in_type_checking += 1;
                for b in &i.body {
                    self.visit_stmt(b);
                }
                self.in_type_checking -= 1;
                for cl in &i.elif_else_clauses {
                    for b in &cl.body {
                        self.visit_stmt(b);
                    }
                }
            }
            _ => walk_stmt(self, s),
        }
    }

    fn visit_expr(&mut self, _: &'b Expr) {}
}

/// Read `files` (reported relative to `root_dir`) into modules, classes and functions.
///
/// Files that are not valid Python are listed in `parse_failures`; files that cannot be read are skipped.
pub(crate) fn load_project(root_dir: &Path, files: &[PathBuf]) -> Project {
    let mut project = Project {
        mods: vec![],
        classes: vec![],
        funcs: vec![],
        parse_failures: vec![],
        files: files.len(),
    };
    for path in files {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let rel = path
            .strip_prefix(root_dir)
            .unwrap_or(path)
            .with_extension("")
            .to_string_lossy()
            .replace('\\', "/");
        let Ok(parsed) = ruff_python_parser::parse_module(&text) else {
            project.parse_failures.push(rel);
            continue;
        };
        let (scope, dotted_name, is_init) = module_of(path);
        let package = if is_init {
            dotted_name.clone()
        } else {
            dotted_name
                .rsplit_once('.')
                .map(|(head, _)| head.to_string())
                .unwrap_or_default()
        };
        let index = LineIndex::from_source_text(&text);
        let src = Src {
            text: &text,
            index: &index,
        };
        let body = &parsed.syntax().body;
        let mut scan = ImportScan {
            pkg: &package,
            src: &src,
            in_function: 0,
            in_type_checking: 0,
            out: vec![],
        };
        for s in body {
            scan.visit_stmt(s);
        }
        let mut module = Module {
            rel,
            scope,
            dotted: dotted_name,
            is_init,
            bindings: HashMap::new(),
            stars: vec![],
            imports: scan.out,
        };
        collect_bindings(body, &package, &mut module);
        let module_index = project.mods.len();
        project.mods.push(module);
        collect_items(
            body,
            module_index,
            &src,
            &mut project.classes,
            &mut project.funcs,
        );
        // Top-level statements outside any function or class become a function of their own.
        let mut top = Collector::new(&src, true);
        for statement in body {
            top.visit_stmt(statement);
        }
        if !top.calls.is_empty() || !top.reads.is_empty() || top.main_guard {
            project.funcs.push(Func {
                module: module_index,
                owner: None,
                name: "<module>".into(),
                line: 1,
                params: vec![],
                returns: vec![],
                decorators: vec![],
                calls: top.calls,
                locals: top.locals,
                assigns: top.assigns,
                reads: top.reads,
                main_guard: top.main_guard,
            });
        }
    }
    project
}
