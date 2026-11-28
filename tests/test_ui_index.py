"""The front page in a real browser: its totals, and tabs that load each page once and keep it."""

import json
from pathlib import Path
from typing import Any

import pytest

from chartedcode._binary import run_binary

from .conftest import FIXTURES
from .ui_support import drive, requires_chrome

pytestmark = [pytest.mark.ui, requires_chrome]

SCRIPT = (Path(__file__).parent / "js" / "index.js").read_text(encoding="utf-8")


def visit(tmp_path: Path, fragment: str) -> dict[str, dict[str, Any]]:
    """Write the whole set for the layered fixture and drive its front page."""
    done = run_binary(["all", str(FIXTURES / "layered"), "-o", str(tmp_path)], capture=True)
    assert done.returncode == 0, done.stderr
    return {entry["label"]: entry for entry in drive(tmp_path / "index.html", SCRIPT, fragment)}


@pytest.fixture(scope="module")
def steps(tmp_path_factory: pytest.TempPathFactory) -> dict[str, dict[str, Any]]:
    """The front page after each tab is chosen, opened with no fragment."""
    return visit(tmp_path_factory.mktemp("index"), "")


def test_the_totals_say_what_the_project_holds(steps: dict[str, dict[str, Any]]) -> None:
    """The line under the title gives the manifest's totals."""
    totals = steps["start"]["totals"]
    for part in ("1 package", "10 modules", "1 import cycle", "3 routes", "5 entry points", "3 rule violations"):
        assert part in totals, totals


def test_the_dependencies_open_first_and_each_tab_loads_once(steps: dict[str, dict[str, Any]]) -> None:
    """One frame per page, made when first chosen, kept and hidden after."""
    assert steps["start"]["frames"] == ["deps"]
    assert steps["start"]["selected"] == ["deps"]
    assert steps["api"]["frames"] == ["deps", "api"]
    assert steps["api"]["visible"] == ["api.html#embed=1"]
    assert steps["flow"]["frames"] == ["deps", "api", "flow"]
    assert steps["back"]["frames"] == ["deps", "api", "flow"]
    assert steps["back"]["selected"] == ["deps"]
    assert steps["back"]["hash"] == "#view=deps"


def test_the_fragment_picks_the_tab_and_passes_its_options_on(tmp_path: Path) -> None:
    """`view=flow&entry=...` opens the flow page at that entry point."""
    opened = visit(tmp_path, "view=flow&entry=route%3AGET%20%2Fhealth")["start"]
    assert opened["frames"] == ["flow"]
    assert opened["visible"] == ["flow.html#embed=1&entry=route%3AGET+%2Fhealth"]
    manifest = json.loads((tmp_path / "manifest.json").read_text(encoding="utf-8"))
    assert manifest["summary"]["routes"] == 3  # noqa: PLR2004
