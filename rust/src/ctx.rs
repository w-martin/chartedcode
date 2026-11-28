//! What the route, entry-point and configuration passes share: the project, its resolved names and calls.

use std::collections::{BTreeSet, HashMap};

use crate::calls::CallGraph;
use crate::classes::ClassGraph;
use crate::model::{Callee, Project, Ref, Target};
use crate::resolve::Resolver;

pub(crate) struct Ctx<'a, 'b> {
    pub(crate) project: &'a Project,
    pub(crate) r: &'a Resolver<'b>,
    pub(crate) classes: &'a ClassGraph,
    pub(crate) calls: &'a CallGraph,
    pub(crate) keys: &'a [String],
    /// Module-level names bound to the result of a call: `(module, name)` to `(function, call index)`.
    pub(crate) globals: HashMap<(usize, String), (usize, usize)>,
    succ: Vec<BTreeSet<usize>>,
}

impl<'a, 'b> Ctx<'a, 'b> {
    pub(crate) fn new(
        project: &'a Project,
        r: &'a Resolver<'b>,
        classes: &'a ClassGraph,
        calls: &'a CallGraph,
        keys: &'a [String],
    ) -> Self {
        let mut globals = HashMap::new();
        for (fi, f) in project.funcs.iter().enumerate() {
            if f.name != "<module>" {
                continue;
            }
            for a in &f.assigns {
                if let (Target::Name(n), [Ref::Call(c)]) = (&a.target, a.refs.as_slice()) {
                    globals.entry((f.module, n.clone())).or_insert((fi, *c));
                }
            }
        }
        let mut succ = vec![BTreeSet::new(); project.funcs.len()];
        for (fi, sites) in calls.sites.iter().enumerate() {
            for s in sites {
                succ[fi].extend(s.funcs.iter().map(|(t, _)| *t));
            }
        }
        for &(from, to) in &calls.dispatch {
            succ[from].insert(to);
        }
        Self {
            project,
            r,
            classes,
            calls,
            keys,
            globals,
            succ,
        }
    }

    pub(crate) fn fid(&self, f: usize) -> &str {
        &self.calls.ids[f]
    }

    pub(crate) fn file_of(&self, f: usize) -> String {
        format!("{}.py", self.project.mods[self.project.funcs[f].module].rel)
    }

    /// The dotted name outside the project that `chain`, written in function `f`, refers to.
    pub(crate) fn external(&self, f: usize, chain: &[String]) -> Option<String> {
        let parts: Vec<&str> = chain.iter().map(String::as_str).collect();
        self.r.external_name(self.project.funcs[f].module, &parts)
    }

    /// The external dotted name a call site's callee refers to.
    pub(crate) fn callee_external(&self, f: usize, call: usize) -> Option<String> {
        match &self.project.funcs[f].calls[call].callee {
            Callee::Name(n) => self.external(f, std::slice::from_ref(n)),
            Callee::Dotted(parts) => self.external(f, parts),
            _ => None,
        }
    }

    /// The call that the module-level variable `chain`, used in function `f`, was bound to.
    pub(crate) fn global_call(&self, f: usize, chain: &[String]) -> Option<(usize, usize)> {
        let parts: Vec<&str> = chain.iter().map(String::as_str).collect();
        let (m, name) = self.r.global_of(self.project.funcs[f].module, &parts)?;
        self.globals.get(&(m, name)).copied()
    }

    /// The functions reachable from `start` through traced calls and Protocol dispatch, `start` included.
    pub(crate) fn reach(&self, start: usize) -> BTreeSet<usize> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(f) = stack.pop() {
            if seen.insert(f) {
                stack.extend(self.succ[f].iter().copied());
            }
        }
        seen
    }

    /// The module ids of `funcs`, sorted.
    pub(crate) fn modules_of(&self, funcs: &BTreeSet<usize>) -> Vec<String> {
        funcs
            .iter()
            .map(|&f| self.keys[self.project.funcs[f].module].clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}
