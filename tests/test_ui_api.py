"""The API page in a real browser: the routes table, its filters, and what a route reaches."""

from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

from .ui_support import drive, requires_chrome

pytestmark = [pytest.mark.ui, requires_chrome]

SCRIPT = (Path(__file__).parent / "js" / "api.js").read_text(encoding="utf-8")


@pytest.fixture(scope="module")
def log(render_page: Callable[[str, str], Path]) -> dict[str, Any]:
    """The table after each action."""
    return drive(render_page("api", "web"), SCRIPT)


def test_every_route_is_a_row_with_method_path_and_handler(log: dict[str, Any]) -> None:
    """Eight routes across Django, gRPC and Flask, in path order."""
    rows = log["start"]
    assert [(r[0], r[1]) for r in rows] == [
        ("ANY", "/"),
        ("RPC", "/Greeter/SayHello"),
        ("DELETE", "/api/items/<int:item_id>"),
        ("GET", "/api/items/<int:item_id>"),
        ("GET", "/ping"),
        ("GET", "/shop/cart/"),
        ("POST", "/shop/cart/"),
        ("ANY", "/shop/checkout/"),
    ]
    assert rows[1][2].startswith("rpc/server::Greeter.SayHello\ngrpc · rpc/server.py")


def test_the_filters_narrow_the_rows(log: dict[str, Any]) -> None:
    """Text matches path, handler or package; the framework list matches exactly."""
    assert [r[1] for r in log["filtered"]] == ["/shop/cart/", "/shop/cart/"]
    assert [r[1] for r in log["grpc"]] == ["/Greeter/SayHello"]


def test_a_route_opens_to_show_what_it_reaches_and_requests(log: dict[str, Any]) -> None:
    """The DELETE route's handler makes the inventory request."""
    detail = log["detail"]
    assert detail is not None
    assert "Modules reached\nflaskapp" in detail
    assert "https://inventory.example/items" in detail


def test_requests_made_are_listed_with_where_they_are_made(log: dict[str, Any]) -> None:
    """Both outbound calls, with their URLs."""
    assert [(r[0], r[1], r[2]) for r in log["outbound"]] == [
        ("GET", "https://inventory.example/items", "requests"),
        ("POST", "https://audit.example/ping", "requests"),
    ]
