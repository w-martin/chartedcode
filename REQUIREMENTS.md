# chartedcode — requirements

Deterministic, single-binary Rust tool that reads Python source and shows how the project fits together. It answers three questions:

- how packages depend on each other, and in which direction;
- what the project serves and calls over HTTP and RPC;
- how processing and configuration flow from the places the program starts.

The output is self-contained HTML. Purpose: understanding and reviewing structure, and keeping it from drifting.

## Problem

- Class, call and control-flow diagrams of a whole project are too detailed to show its structure. The questions a reader brings are coarser: which package depends on which, where the cycles are, where a request goes, and where a setting comes from.
- Import-graph tools draw the graph but do not say which direction is intended or which imports go against it.
- Configuration is spread across environment variables, CLI parsers, settings classes and files, and is passed around through parameters and attributes. Its path is not visible in any one place.

## Goals

1. Input: a local path to a Python project, plus the nearest `pyproject.toml` within its checkout.
2. Pages:
   - the package dependency DAG at any depth, with layers, cycles, back edges and declared rules;
   - the HTTP and RPC surface;
   - the flow from each entry point, with configuration sources and the functions that get them.
3. A `check` command that enforces declared layers and forbidden imports in CI.
4. Output: self-contained files; no Graphviz or other renderer.
5. Deterministic: same input gives byte-identical output.
6. Honest: anything that could not be followed is counted or flagged, never guessed or silently dropped.

## Design

- **Parse**: the ruff Python parser (git-tag pinned). Each function is reduced to facts:
  - calls with their arguments;
  - assignments, including `with` targets;
  - attribute and literal-key subscript reads;
  - decorators, parameters with their annotations and default calls, and the return annotation.
- **Imports**: every import statement, wherever it is, tagged runtime, type-checking or deferred. Relative imports are made absolute.
- **Names**: resolved through imports, re-exports and star imports. Calls are resolved as before (by name, import, `self`, `super`, declared types, Protocol dispatch, and methods called on a newly constructed object).
- **Dependency levels**: modules merged into packages at every depth. Cycles come from Tarjan's algorithm. Back edges come from a weighted greedy feedback-arc ordering (Eades, Lin and Smyth), with ties following declared rules, then the coarser depth. Layers are longest paths to a sink once back edges are set aside.
- **Routes**: FastAPI, Flask, Django and gRPC, recognised by the classes and functions they are made from, through imports. Prefixes are followed through every mount.
- **Configuration**: sources found by their external names. A flow-insensitive fixpoint follows them through locals, parameters, attributes of `self`, module globals, constructors and annotated returns.
- **Layout + render**: elkjs embedded in the dependency and flow pages, laid out in layers. The API page is a table.

## Non-goals

- Perfect call or data-flow resolution for dynamic Python.
- Class diagrams and per-function control-flow graphs (removed in 0.3.0).
- Any language other than Python.

## Open

- Return types other than annotations, dispatch through subclass overrides, decorators that wrap functions, `**kwargs`.
- Names imported inside functions are not used for resolution.
- DRF routers and Starlette `Route` lists; GraphQL schemas; message queues as entry points.
- Declared independence between sibling packages beyond peers in one layer.

## Prior art

| Tool | Relevance |
|---|---|
| [pyreverse](https://pylint.pycqa.org/en/stable/additional_tools/pyreverse/index.html) | Python class/package UML; DOT, PlantUML, Mermaid; Graphviz for images |
| [code2flow](https://pypi.org/project/code2flow) | Heuristic call graphs; documented dynamic-language limits |
| [LikeC4](https://github.com/likec4/likec4), [Structurizr](https://docs.structurizr.com/ai), [D2](https://d2lang.com/tour/layouts/) | Architecture-as-code renderers; no extraction |
| [SCIP](https://sourcegraph.com/blog/announcing-scip) | Code index format; Go and Rust bindings; indexers for many languages |

Not verified in detail: import-linter (layer and forbidden-import contracts for Python), pydeps (import graphs drawn with Graphviz).
