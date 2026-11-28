"""The flow page in a real browser: entry points, the packages their calls reach in order, and configuration."""

from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

from .ui_support import drive, requires_chrome

pytestmark = [pytest.mark.ui, requires_chrome]

SCRIPT = (Path(__file__).parent / "js" / "calls.js").read_text(encoding="utf-8")


@pytest.fixture(scope="module")
def steps(render_page: Callable[[str, str], Path]) -> dict[str, dict[str, Any]]:
    """The page's state after each action, by label."""
    recorded = drive(render_page("flow", "layered"), SCRIPT)
    return {entry["label"]: entry for entry in recorded}


def test_entry_points_are_listed_by_kind_with_the_whole_project_last(steps: dict[str, dict[str, Any]]) -> None:
    """Scripts, guards and routes, then a choice that covers everything."""
    listing = steps["list"]
    assert listing["groups"] == ["Scripts (pyproject)", 'if __name__ == "__main__"', "Routes", "Everything"]
    assert listing["entries"] == [
        "shop",
        "shop.cli",
        "GET /health",
        "POST /v1/orders/",
        "GET /v1/orders/{order_id}",
        "Whole project",
    ]


def test_the_script_reaches_its_packages_and_its_command_line_arguments(steps: dict[str, dict[str, Any]]) -> None:
    """`shop` runs main: the cli and services packages, fed by `--port`, `--dry-run` and `$SHOP_TOKEN`."""
    start = steps["start"]
    assert start["entry"] == "script:shop"
    assert start["order"] == {"p:shop.cli": 1, "p:shop.services": 2}
    assert {
        "entry",
        "p:shop.cli",
        "p:shop.services",
        "s:argparse:shop/--port",
        "s:argparse:shop/--dry-run",
        "s:env:SHOP_TOKEN",
    } == set(start["nodes"])
    assert "entry=script%3Ashop" in start["hash"]


def test_a_route_reaches_packages_in_call_order_with_its_settings(steps: dict[str, dict[str, Any]]) -> None:
    """`get_settings()` is evaluated as an argument, so core is reached before services."""
    route = steps["route"]
    assert route["order"] == {"p:shop.api": 1, "p:shop.core": 2, "p:shop.services": 3}
    assert "s:settings:Settings/SHOP_DATABASE_URL" in route["nodes"]
    assert not any(n.startswith("s:") for n in steps["no config"]["nodes"])


def test_deeper_levels_and_a_package_show_the_functions_run(steps: dict[str, dict[str, Any]]) -> None:
    """At depth 3 the modules appear; a module lists its functions and the settings they get."""
    assert {"p:shop.api.routes", "p:shop.core.db", "p:shop.services.orders"} <= set(steps["modules"]["nodes"])
    package = steps["package"]["side"]
    assert "fetch shop/core/db.py:11" in package
    assert "Settings \u203a SHOP_DATABASE_URL \u2192 fetch \u00b7 param" in package


def test_the_whole_project_covers_every_package(steps: dict[str, dict[str, Any]]) -> None:
    """Without an entry function nothing is numbered, but every module with code appears (still at depth 3)."""
    everything = steps["everything"]
    assert everything["entry"] == "*"
    assert everything["order"] == {}
    assert {
        "p:shop.api",
        "p:shop.api.routes",
        "p:shop.cli",
        "p:shop.core.db",
        "p:shop.core.settings",
        "p:shop.services.orders",
        "p:shop.worker",
    } <= set(everything["nodes"])
