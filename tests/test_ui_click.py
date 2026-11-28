"""The dependency page in a real browser: selecting packages and imports, depth, and what is shown."""

from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

from .ui_support import drive, requires_chrome

pytestmark = [pytest.mark.ui, requires_chrome]

SCRIPT = (Path(__file__).parent / "js" / "click.js").read_text(encoding="utf-8")
PACKAGES = {"shop", "shop.api", "shop.cli", "shop.core", "shop.services", "shop.worker"}


@pytest.fixture(scope="module")
def steps(render_page: Callable[[str, str], Path]) -> dict[str, dict[str, Any]]:
    """The page's state after each action, by label."""
    recorded = drive(render_page("deps", "layered"), SCRIPT)
    return {entry["label"]: entry for entry in recorded}


def test_it_opens_at_the_first_depth_with_more_than_one_package(steps: dict[str, dict[str, Any]]) -> None:
    """Depth 1 holds only `shop`, so the page starts at depth 2; the standard library starts hidden."""
    start = steps["start"]
    assert start["depth"] == 2  # noqa: PLR2004
    assert {n for n in start["nodes"] if not n.startswith("ext:")} == PACKAGES
    assert {n for n in start["nodes"] if n.startswith("ext:")} == {
        "ext:fastapi",
        "ext:httpx",
        "ext:pydantic_settings",
        "ext:requests",
    }
    assert "3 rule violations" in start["stats"]
    assert "Cycle 1: shop.core, shop.services" in start["side"]
    assert "break at shop.core → shop.services" in start["side"]


def test_selecting_a_package_lists_its_imports_both_ways_and_dims_the_rest(steps: dict[str, dict[str, Any]]) -> None:
    """The panel shows imports and importers; unrelated boxes fade."""
    package = steps["package"]
    assert package["selected"] == "shop.core"
    assert package["dimmed"] > 0
    assert "Imports (5)" in package["side"]
    assert "Imported by (2)" in package["side"]
    assert "shop/core/db.py" in package["side"]


def test_selecting_an_import_lists_its_statements(steps: dict[str, dict[str, Any]]) -> None:
    """The arrow that points up says so, and names the line."""
    chosen = steps["import"]
    assert chosen["selected"] == "shop.core>shop.services"
    assert "Breaks a rule in pyproject.toml." in chosen["side"]
    assert "shop/core/db.py:5 shop.core.db → shop.services.orders (orders)" in chosen["side"]


def test_clicking_the_background_clears_the_selection(steps: dict[str, dict[str, Any]]) -> None:
    """Back to the summary, nothing dimmed."""
    cleared = steps["background"]
    assert cleared["selected"] is None
    assert cleared["dimmed"] == 0
    assert cleared["side"].startswith("Layers, top first")


def test_implied_imports_are_hidden_until_asked_for(steps: dict[str, dict[str, Any]]) -> None:
    """`shop.cli → shop.services` is implied by `shop.cli → shop.api → shop.services`."""
    assert "shop.cli>shop.services" not in steps["start"]["edges"]
    assert "shop.cli>shop.services" in steps["every import"]["edges"]
    assert set(steps["start"]["edges"]) < set(steps["every import"]["edges"])


def test_the_standard_library_and_deeper_levels_can_be_shown(steps: dict[str, dict[str, Any]]) -> None:
    """The standard library adds its packages; depth 3 shows modules."""
    assert {"ext:argparse", "ext:os", "ext:typing"} <= set(steps["stdlib"]["nodes"])
    modules = steps["modules"]
    assert modules["depth"] == 3  # noqa: PLR2004
    assert {"shop.core.db", "shop.services.orders", "shop.api.routes"} <= set(modules["nodes"])
