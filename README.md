# chartedcode

How a Python project fits together, drawn as self-contained HTML by a small, deterministic Rust program:

- **`deps`**: which package imports which, and in which direction. Packages are ranked into layers, cycles are found, and the imports that point back up are marked. Rules you declare in `pyproject.toml` are checked.
- **`api`**: the HTTP and RPC routes the project serves and the requests it makes, with the packages and settings each route reaches.
- **`flow`**: from each entry point (scripts, `__main__`, CLI commands, routes), the packages its calls reach, in order, and where its configuration comes from.

Point it at a file or a directory. It reads the source (it never runs it) and writes HTML pages that hold their data, the layout engine and the viewer, so they open in any browser, work offline, and need nothing else installed.

```console
$ chartedcode src/ --open         # every page, in one directory, opened at its front page
$ chartedcode deps src/           # the dependency graph
$ chartedcode api src/            # routes served and requests made
$ chartedcode flow src/           # entry points, what they reach, and their configuration
wrote src-flow.chartedcode.html
$ chartedcode check src/          # check imports against the rules in pyproject.toml; exits 1 on a violation
$ chartedcode all src/ -o out/    # the same as the first line, with a chosen directory
```

`chartedcode PATH` is short for `chartedcode all PATH`. (A path named `deps`, `api`, `flow`, `check`, `all` or `help` needs a `./` in front.)

## Install

```console
$ pip install chartedcode        # or: uvx chartedcode deps src/
```

The wheel carries the compiled program; there is nothing else to install. Python 3.11 or later.

## Dependencies: `deps`

A module is named by its dotted name. A module outside any package, in a subdirectory, takes that directory as its package (`tests.test_x`). A name found under two source roots is prefixed with the second root (`copy2/app.core`). Every `import` and `from ... import` is followed, wherever it is, and tagged by when it runs:

- **runtime**: at import time.
- **type-checking**: inside `if TYPE_CHECKING:`. These never run, so they never make a cycle. They are drawn dashed.
- **deferred**: inside a function body. These run only when the function does, and are drawn dotted.

`from a import b` goes to the module `a.b` when there is one, and to `a` otherwise. `__future__` imports are dropped.

The page shows packages at any depth, from top-level packages down to single modules. At each depth:

- **Cycles**: groups of packages that import each other at runtime, directly or through others. Each cycle is outlined.
- **Back edges**: inside each cycle, the imports to remove to break it, drawn red. They are chosen so they carry as few import statements as possible. On a tie, the choice prefers an import that breaks a declared rule, then one that agrees with the choice made one depth up.
- **Layers**: with the back edges set aside, layer 0 imports no other package of the project, and every other package sits one layer above the highest layer it imports. Importers are drawn above what they import. A type-checking import of a higher layer is also drawn red.
- **Implied imports** are hidden by default: `A → C` is left out when `A` already reaches `C` through other imports shown. Red arrows are never hidden.

Click a package to see what it imports and what imports it, and its modules. Click an arrow to see the import statements behind it, with file, line and the names imported.

### Rules: `check`

```toml
[tool.chartedcode]
# Top layer first. A layer may import the layers below it, never one above.
# Names in one entry are peers, which may not import each other.
layers = ["shop.cli", ["shop.api", "shop.worker"], "shop.services", "shop.core"]
# Imports that are never allowed. `to` may be a package outside the project.
forbidden = [{ from = "shop.core", to = "requests" }]
# Imports under TYPE_CHECKING do not count (the default).
ignore_type_checking = true
```

A name covers that package and everything inside it; the most specific name decides a module's layer. Modules in no layer are not checked against the layers.

```console
$ chartedcode check .
shop/core/db.py:3: shop.core.db imports requests: `shop.core` may not import `requests`
shop/core/db.py:5: shop.core.db imports shop.services.orders: layer `shop.core` may not import `shop.services`, which is above it
shop/worker.py:1: shop.worker imports shop.api: `shop.worker` and `shop.api` are peers in one layer
3 violations in 18 import statements checked against 4 layers and 1 forbidden import from pyproject.toml
```

`check` exits with 0 when every import follows the rules, and with 1 when one does not or when a name in the rules matches no module or imported package (so a typo cannot switch a rule off). It exits with 2 when there are no rules. `--format json` prints the report instead.

The `pyproject.toml` is the nearest one at or above the analysed path, without leaving its git checkout, or the one given with `--pyproject`. The `deps` page shows the rules and draws the imports that break them thick red.

## API: `api`

Routes served:

- **FastAPI**: `@app.get(...)`, `@router.post(...)`, `api_route` and `websocket`, with `APIRouter(prefix=...)` joined to the `prefix` of every `include_router` that mounts it, through as many levels as there are.
- **Flask**: `@app.route(..., methods=[...])` and the method shortcuts, on the application or a `Blueprint`. A `url_prefix` given to `register_blueprint` replaces the blueprint's own.
- **Django**: `urlpatterns` built from `path`, `re_path` and `url`, following `include("app.urls")`. A class-based view (`View.as_view()`) gives one route per HTTP method it defines.
- **gRPC**: each public method of a class deriving from a `*Servicer` of a `*_pb2_grpc` module, as `/Service/Method`.

Routers, applications and blueprints are recognised by the class they are made from, through imports. A decorator on an object that could not be recognised still counts when its path starts with `/`. A route whose router is never seen being mounted is flagged, since its path may lack a prefix.

Requests made: `get`, `post`, `put`, `patch`, `delete`, `head`, `options`, `request` and `stream` from `requests` and `httpx`. These count when called on the module, or on a client or session (`requests.Session`, `httpx.Client`, `httpx.AsyncClient`, `aiohttp.ClientSession`) held in a local, a `with` target, a module-level name or an attribute of `self`. The URL is shown as written, marked as a literal, an f-string or computed at run time.

For each route the page lists the modules its handler reaches through traced calls, the requests made on the way and the configuration read on the way.

## Flow: `flow`

Entry points:

- the scripts of `[project.scripts]` and `[project.gui-scripts]`;
- `__main__` modules and modules with `if __name__ == "__main__":`;
- click commands and groups, and typer commands;
- every route.

Choose one and the page draws the packages its calls reach, at a chosen depth. Each package is numbered by when the entry point first reaches it, following each function's calls in order. A "whole project" choice draws every traced call.

Configuration sources:

- environment variables: `os.getenv`, `os.environ.get`, `os.environ[...]`;
- `.env` files: `dotenv.load_dotenv` and `dotenv_values`;
- loaded files: `tomllib`, `json`, `yaml` and `configparser`, named by the path given to `open(...)` when it is a literal;
- argparse parsers and their arguments, including subparsers and a parser built in another function (`build_parser().parse_args()`);
- click options and arguments, and typer parameters;
- pydantic `BaseSettings` classes, whose fields are named by their environment variable, with `env_prefix`.

A value holding a setting is followed:

- through assignments;
- into the parameters of the functions it is passed to;
- into attributes of `self` and the other methods that read them;
- through module-level names;
- through objects built from it;
- through functions whose return annotation is a settings class, and parameters annotated with one.

Reading a field of a parser's result or a settings object (`args.port`, `settings.database_url`) links to that field's source. Each function that gets a setting is listed with how it got it: it reads it (`direct`), it is passed it (`param`), or it reads it from `self` (`attribute`). Settings passed to a call that could not be followed are counted.

## What it does not follow

Static analysis of a dynamic language has limits. The tool does not infer return types other than from annotations, so a call on a variable whose type is not declared is **untraced**: counted, never drawn, and the trail of calls and settings stops there. It also does not follow dispatch through subclass overrides (only Protocols dispatch), decorators that wrap functions, `getattr` and other dynamic calls, `__all__`, or settings read through `**kwargs`. Imports inside a function are drawn in the dependency graph but are not used to resolve the names that function calls. The configuration pass ignores control flow: a value assigned anywhere in a function counts everywhere in it.

## Every page at once, for CI

```console
$ chartedcode all src/ -o out/
wrote 5 files and manifest.json to out/
start at out/index.html
```

`out/` holds `index.html`, `deps.html`, `api.html`, `flow.html`, `analysis.json` and `manifest.json`. The names are fixed, so whatever collects them does not need to know the project.

- The manifest lists each file with its size and SHA-256, the tool and schema versions, and the totals: modules, top-level packages, import edges, module cycles, rule violations, routes, outbound calls, entry points and settings.
- The manifest has no timestamps, so the same input gives a byte-identical directory.
- `analysis.json` is the complete analysis (`schema_version` 2).

`index.html` offers **Dependencies**, **API** and **Flow** tabs. Each page loads the first time its tab is chosen. The front page reads `theme=light|dark` and `view=deps|api|flow` from its URL fragment, and passes any other options on to the page it opens. `--open` uses `$BROWSER` if it is set, and otherwise the system's opener; if it cannot start, the files are still written and the command says so.

## Embedding the pages

Each page is one file with no external requests, no cookies and no browser storage. When served over HTTP it renders inside `<iframe sandbox="allow-scripts">`. (The front page needs `allow-same-origin` as well for the pages beside it, because Chrome will not load a `file:` page into an opaque-origin frame.)

A host chooses how a page opens through the URL fragment (`page.html#embed=1&theme=dark`). `embed` and `theme` are read again if the fragment changes after load; the other options are read once.

| Option | Pages | Effect |
| --- | --- | --- |
| `embed=1` | all | hide the header and legend (the API page keeps its filters) |
| `theme=light` or `theme=dark` | all | use these colours whatever the system setting is |
| `depth=N` | deps, flow, api | how many dotted segments make a package |
| `tc=0`, `deferred=0`, `ext=0`, `stdlib=1`, `reduce=0` | deps | hide type-checking imports, hide imports in functions, hide third-party packages, show the standard library, show implied imports |
| `entry=<id>` | flow | the entry point to show, an `id` from `entry_points` in `analysis.json` such as `script:shop` |
| `q=<text>` | api | the initial filter |

## Options

| Option | Effect |
| --- | --- |
| `-o, --output FILE` | where to write the result; by default `<name>-<view>.chartedcode.html` in the current directory, or standard output for JSON |
| `--format html\|json` | the page, or the whole analysis as JSON (`check` takes `text\|json`) |
| `--pyproject FILE` | the `pyproject.toml` to read rules and scripts from |
| `--stdlib` | start the dependency graph with standard-library packages shown |
| `--no-gitignore` | also analyse files matched by `.gitignore` (by default they and hidden directories are skipped; the global ignore file is never read, so a checkout gives the same result everywhere) |

The same input always gives byte-identical output.

## From Python

```console
$ python -m chartedcode deps src/
$ chartedcode-py deps src/            # always inside this process
$ CHARTEDCODE_INPROC=1 python -m chartedcode deps src/
```

`python -m chartedcode` starts the executable that came with the package. `chartedcode-py` (or `CHARTEDCODE_INPROC=1`) runs the same program inside the interpreter, through an extension module, for environments where the interpreter may run code but no other program may be started. The output is identical. `chartedcode._binary.run_binary(["check", "src/", "--format", "json"], capture=True)` runs it from code.

## Development

```console
$ uv sync
$ uv run inv build          # build the executable and the extension, and install them
$ uv run inv all            # format, lint, test (Rust and Python), verify licences
```

- `uv run inv test` builds first. Run bare `pytest` as `uv run --no-sync pytest` after `uv run inv build`: a plain `uv run` re-syncs the project and can put an older cached build over the one just installed. The test session refuses to run against an executable older than the Rust sources.
- The browser tests drive a headless Chrome and are skipped when none is found (set `CHROME` to its path).
- Build wheels from the working tree after staging the extension (`uv run inv build` does that), with `maturin build --profile cli`. `uv build` builds the wheel from the source distribution, which does not contain the compiled extension.

## Licence

MIT (see `LICENSE`). The dependency and flow pages embed [elkjs](https://github.com/kieler/elkjs) 0.11.0, unmodified, which is licensed under the Eclipse Public License 2.0; see `NOTICE` and `rust/assets/elkjs-LICENSE.md`.
