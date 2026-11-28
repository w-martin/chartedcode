import httpx

from shop.core import db
from shop.core.settings import Settings


class Processor:
    def __init__(self, token):
        self.token = token

    def process(self, dry_run):
        if not dry_run:
            httpx.post(f"https://pay.example/charge?t={self.token}")


def get_order(order_id: int, settings: Settings):
    return db.fetch(settings.database_url, order_id)
