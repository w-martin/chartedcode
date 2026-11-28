from typing import TYPE_CHECKING

import requests

from shop.services import orders

if TYPE_CHECKING:
    from shop.cli import main


def fetch(url, order_id):
    return requests.get(url, params={"id": order_id})


def audit():
    return orders.Processor("x")
