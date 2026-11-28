//! What the call graph and the configuration pass need to know about classes: their resolved bases, the
//! classes outside the project they derive from, and which classes satisfy each Protocol.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::model::{Binding, Project};
use crate::resolve::{Res, Resolver};

pub(crate) struct ClassGraph {
    /// For each class, the project classes its bases resolve to.
    pub(crate) resolved_bases: Vec<Vec<usize>>,
    /// For each class, the dotted names outside the project that its bases are (`pydantic_settings.BaseSettings`).
    pub(crate) external_bases: Vec<Vec<String>>,
    /// For each Protocol, the classes whose method names satisfy it.
    pub(crate) implementers: BTreeMap<usize, Vec<usize>>,
}

pub(crate) fn build(project: &Project, r: &Resolver) -> ClassGraph {
    let Project { classes, .. } = project;
    let mut graph = ClassGraph {
        resolved_bases: vec![vec![]; classes.len()],
        external_bases: vec![vec![]; classes.len()],
        implementers: BTreeMap::new(),
    };
    let mut protocols: BTreeSet<usize> = BTreeSet::new();
    for (i, c) in classes.iter().enumerate() {
        for b in &c.bases {
            if let Res::Class(j) = r.resolve(c.module, b, Some(i)) {
                graph.resolved_bases[i].push(j);
                continue;
            }
            let parts: Vec<&str> = b.split('.').collect();
            let name = r
                .external_name(c.module, &parts)
                .unwrap_or_else(|| b.clone());
            if name.rsplit('.').next() == Some("Protocol") {
                protocols.insert(i);
            }
            graph.external_bases[i].push(name);
        }
    }
    implements(project, r, &protocols, &mut graph);
    graph
}

impl ClassGraph {
    /// Every external base of `class` and of its project ancestors.
    pub(crate) fn all_external_bases(&self, class: usize) -> BTreeSet<&str> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![class];
        let mut out = BTreeSet::new();
        while let Some(k) = stack.pop() {
            if seen.insert(k) {
                out.extend(self.external_bases[k].iter().map(String::as_str));
                stack.extend(&self.resolved_bases[k]);
            }
        }
        out
    }
}

/// Protocol conformance by method names; signatures are not compared.
fn implements(
    project: &Project,
    r: &Resolver,
    protocols: &BTreeSet<usize>,
    graph: &mut ClassGraph,
) {
    let Project { mods, classes, .. } = project;
    let all_methods = |start: usize| -> BTreeSet<&str> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![start];
        let mut out = BTreeSet::new();
        while let Some(k) = stack.pop() {
            if seen.insert(k) {
                out.extend(classes[k].methods.iter().map(String::as_str));
                stack.extend(&graph.resolved_bases[k]);
            }
        }
        out
    };
    let ancestors = |start: usize| -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        let mut stack = graph.resolved_bases[start].clone();
        while let Some(k) = stack.pop() {
            if out.insert(k) {
                stack.extend(&graph.resolved_bases[k]);
            }
        }
        out
    };
    // The source roots a module imports from: a class may satisfy a Protocol from another root (test fakes).
    let imported_scopes: Vec<BTreeSet<PathBuf>> = mods
        .iter()
        .map(|m| {
            let targets = m
                .bindings
                .values()
                .map(|b| match b {
                    Binding::Mod(x) | Binding::Sym(x, _) => x.as_str(),
                })
                .chain(m.stars.iter().map(String::as_str));
            targets
                .filter_map(|t| r.find_module(&m.scope, t))
                .map(|(i, _)| mods[i].scope.clone())
                .collect()
        })
        .collect();
    let mut implementers: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &p in protocols {
        let need: BTreeSet<&str> = classes[p]
            .methods
            .iter()
            .map(String::as_str)
            .filter(|m| !m.starts_with("__"))
            .collect();
        if need.is_empty() {
            continue;
        }
        let protocol_scope = &mods[classes[p].module].scope;
        for (i, c) in classes.iter().enumerate() {
            let visible = mods[c.module].scope == *protocol_scope
                || imported_scopes[c.module].contains(protocol_scope);
            if i == p || protocols.contains(&i) || !visible || ancestors(i).contains(&p) {
                continue;
            }
            if need.is_subset(&all_methods(i)) {
                implementers.entry(p).or_default().push(i);
            }
        }
    }
    graph.implementers = implementers;
}
