"""The front page: tabs over the other pages, a summary that opens functions, and links between views."""

from pathlib import Path
from typing import Any

import pytest

from chartedcode._binary import run_binary

from .ui_support import drive, requires_chrome

pytestmark = [pytest.mark.ui, requires_chrome]

LOADED_BY_THEN = 3  # classes, calls and flow have each been opened once


@pytest.fixture(scope="module")
def log(fixtures: Path, tmp_path_factory: pytest.TempPathFactory) -> dict[str, Any]:
    """What the page showed after each step of `js/hub.js`, run on the whole directory `all` writes."""
    out = tmp_path_factory.mktemp("hub") / "out"
    done = run_binary(["all", str(fixtures / "flow"), "--no-gitignore", "-o", str(out)], capture=True)
    assert done.returncode == 0, done.stderr
    script = (Path(__file__).parent / "js" / "hub.js").read_text(encoding="utf-8")
    return drive(out / "index.html", script)


def test_the_page_opens_on_the_summary_with_every_control_present(log: dict[str, Any]) -> None:
    """Four tabs, summary selected, nothing loaded yet, and the two links present but disabled (never absent)."""
    initial = log["initial"]
    assert initial["tabs"] == {"summary": "true", "classes": "false", "calls": "false", "flow": "false"}
    assert initial["frames"] == 0
    assert initial["flowDisabled"]
    assert initial["callsDisabled"]
    assert "Summary" in initial["status"]


def test_the_summary_lists_the_most_complex_first_and_shows_the_totals(log: dict[str, Any]) -> None:
    """Counts are present, and each list is sorted largest first."""
    assert dict(log["counts"])["Functions"].isdigit()
    complex_rows = log["rows"]["complex"][0]["rows"]
    values = [int(row["n"]) for row in complex_rows]
    assert complex_rows
    assert values == sorted(values, reverse=True)


def test_choosing_a_function_opens_its_flow_and_the_page_says_which(log: dict[str, Any]) -> None:
    """The flow tab is selected and sandboxed, and the page inside confirmed the function it is showing."""
    after = log["afterRow"]
    assert after["tabs"]["flow"] == "true"
    assert after["visible"] == ["Control flow"]
    assert after["summaryHidden"]
    assert after["sandbox"] == ["allow-scripts allow-same-origin"]
    reported = [m for m in after["messages"] if m["type"] == "state" and m["function"]]
    assert reported
    assert reported[-1]["label"] == after["name"]
    assert after["current"] == after["name"]
    assert not after["flowDisabled"]
    assert not after["callsDisabled"]


def test_the_other_view_of_the_same_function_is_one_click_away(log: dict[str, Any]) -> None:
    """Calls then focuses the function that was open in the flow, and back again."""
    calls = log["afterCalls"]
    assert calls["tabs"]["calls"] == "true"
    assert calls["visible"] == ["Calls"]
    assert any(
        m["type"] == "state" and m["function"] == log["afterRow"]["state"]["current"]["id"] for m in calls["messages"]
    )
    flow = log["afterFlow"]
    assert flow["tabs"]["flow"] == "true"
    assert flow["visible"] == ["Control flow"]
    assert flow["state"]["current"]["id"] == log["afterRow"]["state"]["current"]["id"]


def test_pages_stay_loaded_when_switching_tabs_and_the_summary_returns(log: dict[str, Any]) -> None:
    """Switching hides rather than destroys, and the summary comes back as it was."""
    assert log["classes"]["visible"] == ["Classes"]
    assert log["classes"]["frames"] == LOADED_BY_THEN
    back = log["back"]
    assert back["visible"] == []
    assert not back["summaryHidden"]
    assert back["frames"] == LOADED_BY_THEN


def test_a_request_for_an_unknown_function_changes_nothing(log: dict[str, Any]) -> None:
    """The pages check what they are asked for."""
    assert log["bogus"]["framesBefore"] == log["bogus"]["framesAfter"]
