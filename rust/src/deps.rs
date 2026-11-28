//! Which module imports which, and the same graph merged into packages at every depth, with its cycles,
//! the imports that point up against the layering, and the layer of each package.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::model::{
    DepEdge, DepLevel, DepNode, ExternalPackage, ImportEdge, ImportKind, ModuleNode, Project,
};
use crate::modules::join;
use crate::resolve::Resolver;
use crate::stdlib::is_stdlib;

pub(crate) struct Deps {
    /// The id of each module of the project, by index.
    pub(crate) keys: Vec<String>,
    pub(crate) modules: Vec<ModuleNode>,
    pub(crate) imports: Vec<ImportEdge>,
    pub(crate) externals: Vec<ExternalPackage>,
}

/// The id each module is shown under. Modules outside a package that sit in a subdirectory take the
/// directory's name as a package; a top-level name found under more than one source root is prefixed with
/// the root for every root after the first.
fn module_keys(project: &Project, root_dir: &Path) -> Vec<String> {
    let label = |scope: &Path| -> String {
        let rel = scope
            .strip_prefix(root_dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if rel.is_empty() {
            root_dir
                .file_name()
                .map_or_else(|| "root".into(), |n| n.to_string_lossy().into_owned())
        } else {
            rel
        }
        .replace('.', "_")
    };
    let base: Vec<String> = project
        .mods
        .iter()
        .map(|m| {
            let loose = !m.is_init && !m.dotted.contains('.');
            match (loose, m.scope.as_path() != root_dir, m.scope.file_name()) {
                (true, true, Some(dir)) => {
                    format!("{}.{}", dir.to_string_lossy().replace('.', "_"), m.dotted)
                }
                _ => m.dotted.clone(),
            }
        })
        .collect();
    let mut first_scope: BTreeMap<String, &Path> = BTreeMap::new();
    for (m, key) in project.mods.iter().zip(&base) {
        let top = key.split('.').next().unwrap_or_default().to_string();
        first_scope.entry(top).or_insert(&m.scope);
    }
    project
        .mods
        .iter()
        .zip(base)
        .map(|(m, key)| {
            let top = key.split('.').next().unwrap_or_default();
            if first_scope
                .get(top)
                .is_some_and(|s| *s != m.scope.as_path())
            {
                format!("{}/{key}", label(&m.scope))
            } else {
                key
            }
        })
        .collect()
}

/// Where an import goes: a module of the project, or an external package by its top-level name.
enum To {
    Module(usize),
    External(String),
}

/// The module `dotted` names from `scope`; when it is under several source roots and none is `scope`'s own,
/// the first in path order, as the first root on `sys.path` would win.
fn module_named(r: &Resolver, scope: &Path, dotted: &str) -> Option<usize> {
    r.find_module(scope, dotted)
        .map(|(i, _)| i)
        .or_else(|| r.by_dotted.get(dotted).and_then(|v| v.first().copied()))
}

/// The longest prefix of `dotted` that is a module of the project, seen from `scope`.
fn longest_module(r: &Resolver, scope: &Path, dotted: &str) -> Option<usize> {
    let parts: Vec<&str> = dotted.split('.').collect();
    (1..=parts.len())
        .rev()
        .find_map(|n| module_named(r, scope, &parts[..n].join(".")))
}

fn target(r: &Resolver, scope: &Path, dotted: &str) -> Option<To> {
    if dotted.is_empty() {
        return None;
    }
    if let Some(i) = longest_module(r, scope, dotted) {
        return Some(To::Module(i));
    }
    let top = dotted.split('.').next().unwrap_or_default();
    (top != "__future__").then(|| To::External(top.to_string()))
}

type EdgeKey = (String, String, ImportKind);

pub(crate) fn build(project: &Project, r: &Resolver, root_dir: &Path) -> Deps {
    let keys = module_keys(project, root_dir);
    let mut agg: BTreeMap<EdgeKey, (BTreeSet<String>, BTreeSet<usize>, String)> = BTreeMap::new();
    let mut externals: BTreeSet<String> = BTreeSet::new();
    for (mi, m) in project.mods.iter().enumerate() {
        let file = format!("{}.py", m.rel);
        for stmt in &m.imports {
            // `from a import b` imports the module `a.b` when there is one, and the name `b` from `a` otherwise.
            let mut hits: Vec<(To, Option<&str>)> = vec![];
            if stmt.is_from {
                for name in &stmt.names {
                    let sub = join(&stmt.base, name);
                    let as_module = (name != "*")
                        .then(|| module_named(r, &m.scope, &sub))
                        .flatten();
                    match as_module {
                        Some(i) => hits.push((To::Module(i), Some(name))),
                        None => {
                            if let Some(t) = target(r, &m.scope, &stmt.base) {
                                hits.push((t, Some(name)));
                            }
                        }
                    }
                }
            } else if let Some(t) = target(r, &m.scope, &stmt.base) {
                hits.push((t, None));
            }
            for (to, name) in hits {
                let to_key = match to {
                    To::Module(i) if i == mi => continue,
                    To::Module(i) => keys[i].clone(),
                    To::External(top) => {
                        externals.insert(top.clone());
                        format!("ext:{top}")
                    }
                };
                let entry = agg
                    .entry((keys[mi].clone(), to_key, stmt.kind))
                    .or_insert_with(|| (BTreeSet::new(), BTreeSet::new(), file.clone()));
                if let Some(n) = name {
                    entry.0.insert(n.to_string());
                }
                entry.1.insert(stmt.line);
            }
        }
    }
    let imports = agg
        .into_iter()
        .map(|((from, to, kind), (names, lines, file))| ImportEdge {
            from,
            to,
            kind: kind.name().into(),
            names: names.into_iter().collect(),
            file,
            lines: lines.into_iter().collect(),
        })
        .collect();
    let modules = project
        .mods
        .iter()
        .zip(&keys)
        .map(|(m, k)| ModuleNode {
            id: k.clone(),
            file: format!("{}.py", m.rel),
            package: m.is_init,
        })
        .collect();
    let externals = externals
        .into_iter()
        .map(|name| ExternalPackage {
            id: format!("ext:{name}"),
            kind: if is_stdlib(&name) {
                "stdlib"
            } else {
                "third-party"
            }
            .into(),
            name,
        })
        .collect();
    Deps {
        keys,
        modules,
        imports,
        externals,
    }
}

/// The first `depth` dotted segments of `key`.
pub(crate) fn package_at(key: &str, depth: usize) -> String {
    key.split('.').take(depth).collect::<Vec<_>>().join(".")
}

/// The strongly connected components of a graph over `0..n`, each sorted, in order of their smallest member.
fn components(n: usize, succ: &[Vec<usize>]) -> Vec<Vec<usize>> {
    // Iterative Tarjan, so a deep import chain cannot overflow the stack.
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut on_stack = vec![false; n];
    let mut stack = vec![];
    let mut out = vec![];
    let mut next = 0;
    for start in 0..n {
        if index[start] != usize::MAX {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(start, 0)];
        while let Some(&mut (v, ref mut child)) = work.last_mut() {
            if *child == 0 {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v);
                on_stack[v] = true;
            }
            if let Some(&w) = succ[v].get(*child) {
                *child += 1;
                if index[w] == usize::MAX {
                    work.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[v]);
            }
            if low[v] == index[v] {
                let mut comp = vec![];
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    comp.push(w);
                    if w == v {
                        break;
                    }
                }
                comp.sort_unstable();
                out.push(comp);
            }
        }
    }
    out.sort();
    out
}

/// An order of the nodes of one cycle, importers first, chosen so the imports that go against it carry as
/// few statements as possible (the greedy heuristic of Eades, Lin and Smyth, ties broken by position).
fn order_within(nodes: &[usize], weight: &BTreeMap<(usize, usize), usize>) -> Vec<usize> {
    let mut left: BTreeSet<usize> = nodes.iter().copied().collect();
    let (mut head, mut tail) = (vec![], vec![]);
    let w_in = |v: usize, left: &BTreeSet<usize>| -> usize {
        left.iter().filter_map(|&u| weight.get(&(u, v))).sum()
    };
    let w_out = |v: usize, left: &BTreeSet<usize>| -> usize {
        left.iter().filter_map(|&u| weight.get(&(v, u))).sum()
    };
    while !left.is_empty() {
        if let Some(&v) = left.iter().find(|&&v| w_out(v, &left) == 0) {
            left.remove(&v);
            tail.push(v);
            continue;
        }
        if let Some(&v) = left.iter().find(|&&v| w_in(v, &left) == 0) {
            left.remove(&v);
            head.push(v);
            continue;
        }
        let best = left
            .iter()
            .copied()
            .max_by_key(|&v| {
                (
                    w_out(v, &left) as i64 - w_in(v, &left) as i64,
                    std::cmp::Reverse(v),
                )
            })
            .unwrap_or_default();
        left.remove(&best);
        head.push(best);
    }
    tail.reverse();
    head.extend(tail);
    head
}

fn counts_for_layering(kind: &str) -> bool {
    kind != ImportKind::TypeChecking.name()
}

/// The dependency graph at `depth`; `violating` holds the indices of `imports` that break a declared rule,
/// and `coarser_back` the back edges one depth up, which the choice of back edges here follows on a tie.
fn level(
    depth: usize,
    deps: &Deps,
    external_kind: &BTreeMap<&str, &str>,
    violating: &BTreeSet<usize>,
    coarser_back: &BTreeSet<(String, String)>,
) -> DepLevel {
    let mut module_count: BTreeMap<String, usize> = BTreeMap::new();
    for k in &deps.keys {
        *module_count.entry(package_at(k, depth)).or_default() += 1;
    }
    let node_of = |key: &str| -> String {
        if key.starts_with("ext:") {
            key.to_string()
        } else {
            package_at(key, depth)
        }
    };
    #[derive(Default)]
    struct Agg {
        statements: usize,
        kinds: BTreeSet<String>,
        names: BTreeSet<String>,
        via: Vec<usize>,
        layering: usize,
        violation: bool,
    }
    let mut edges: BTreeMap<(String, String), Agg> = BTreeMap::new();
    for (i, e) in deps.imports.iter().enumerate() {
        let (from, to) = (node_of(&e.from), node_of(&e.to));
        if from == to {
            continue;
        }
        let a = edges.entry((from, to)).or_default();
        a.statements += e.lines.len();
        a.kinds.insert(e.kind.clone());
        a.names.extend(e.names.iter().cloned());
        a.via.push(i);
        if counts_for_layering(&e.kind) {
            a.layering += e.lines.len();
        }
        a.violation |= violating.contains(&i);
    }
    let internal: Vec<String> = module_count.keys().cloned().collect();
    let pos: BTreeMap<&str, usize> = internal
        .iter()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();
    let n = internal.len();
    // Statements count most; on a tie, an import that breaks a rule, or whose packages one depth up were
    // already joined by a back edge, is the one set aside.
    let mut weight: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for ((from, to), a) in &edges {
        if let (Some(&u), Some(&v), true) =
            (pos.get(from.as_str()), pos.get(to.as_str()), a.layering > 0)
        {
            let up = (package_at(from, depth - 1), package_at(to, depth - 1));
            let keep = 2 * usize::from(!a.violation) + usize::from(!coarser_back.contains(&up));
            weight.insert((u, v), a.layering * 4 + keep);
        }
    }
    let mut succ = vec![vec![]; n];
    for &(u, v) in weight.keys() {
        succ[u].push(v);
    }
    let comps: Vec<Vec<usize>> = components(n, &succ)
        .into_iter()
        .filter(|c| c.len() > 1)
        .collect();
    let mut cycle_of = vec![None; n];
    let mut back: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (ci, comp) in comps.iter().enumerate() {
        for &v in comp {
            cycle_of[v] = Some(ci);
        }
        let order = order_within(comp, &weight);
        let rank: BTreeMap<usize, usize> = order.iter().enumerate().map(|(i, &v)| (v, i)).collect();
        for &(u, v) in weight.keys() {
            if let (Some(ru), Some(rv)) = (rank.get(&u), rank.get(&v)) {
                if ru > rv {
                    back.insert((u, v));
                }
            }
        }
    }
    // Longest path to a package that imports nothing of the project, once back edges are set aside.
    let mut layer = vec![0usize; n];
    let forward: Vec<Vec<usize>> = (0..n)
        .map(|u| {
            succ[u]
                .iter()
                .copied()
                .filter(|&v| !back.contains(&(u, v)))
                .collect()
        })
        .collect();
    let mut indegree = vec![0usize; n];
    for vs in &forward {
        for &v in vs {
            indegree[v] += 1;
        }
    }
    let mut queue: Vec<usize> = (0..n).filter(|&v| indegree[v] == 0).collect();
    let mut topo = vec![];
    while let Some(u) = queue.pop() {
        topo.push(u);
        for &v in &forward[u] {
            indegree[v] -= 1;
            if indegree[v] == 0 {
                queue.push(v);
            }
        }
    }
    for &u in topo.iter().rev() {
        layer[u] = forward[u].iter().map(|&v| layer[v] + 1).max().unwrap_or(0);
    }
    let mut nodes: Vec<DepNode> = internal
        .iter()
        .enumerate()
        .map(|(i, id)| DepNode {
            id: id.clone(),
            modules: module_count[id],
            layer: layer[i],
            cycle: cycle_of[i],
            external: None,
        })
        .collect();
    let used_external: BTreeSet<&str> = edges
        .keys()
        .filter(|(_, to)| to.starts_with("ext:"))
        .map(|(_, to)| to.as_str())
        .collect();
    nodes.extend(used_external.into_iter().map(|id| DepNode {
        id: id.to_string(),
        modules: 0,
        layer: 0,
        cycle: None,
        external: external_kind.get(id).map(|k| (*k).to_string()),
    }));
    let edges = edges
        .into_iter()
        .map(|((from, to), a)| {
            let (u, v) = (
                pos.get(from.as_str()).copied(),
                pos.get(to.as_str()).copied(),
            );
            let is_back = match (u, v) {
                (Some(u), Some(v)) if a.layering > 0 => back.contains(&(u, v)),
                (Some(u), Some(v)) => layer[u] < layer[v],
                _ => false,
            };
            DepEdge {
                from,
                to,
                statements: a.statements,
                kinds: a.kinds.into_iter().collect(),
                names: a.names.into_iter().collect(),
                back: is_back,
                violation: a.violation,
                via: a.via,
            }
        })
        .collect();
    DepLevel {
        depth,
        nodes,
        edges,
        cycles: comps
            .iter()
            .map(|c| c.iter().map(|&i| internal[i].clone()).collect())
            .collect(),
    }
}

/// The graph at every depth from top-level packages down to single modules.
pub(crate) fn levels(deps: &Deps, violating: &BTreeSet<usize>) -> Vec<DepLevel> {
    let max_depth = deps
        .keys
        .iter()
        .map(|k| k.split('.').count())
        .max()
        .unwrap_or(1);
    let external_kind: BTreeMap<&str, &str> = deps
        .externals
        .iter()
        .map(|e| (e.id.as_str(), e.kind.as_str()))
        .collect();
    let mut out: Vec<DepLevel> = vec![];
    for d in 1..=max_depth {
        let coarser_back = out
            .last()
            .map(|l| {
                l.edges
                    .iter()
                    .filter(|e| e.back)
                    .map(|e| (e.from.clone(), e.to.clone()))
                    .collect()
            })
            .unwrap_or_default();
        out.push(level(d, deps, &external_kind, violating, &coarser_back));
    }
    out
}
