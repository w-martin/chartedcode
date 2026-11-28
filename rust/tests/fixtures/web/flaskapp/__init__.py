import requests
from flask import Blueprint, Flask

bp = Blueprint("items", __name__, url_prefix="/items")
session = requests.Session()


@bp.route("/<int:item_id>", methods=["GET", "DELETE"])
def item(item_id):
    return session.get("https://inventory.example/items")


def create_app():
    app = Flask(__name__)
    app.register_blueprint(bp, url_prefix="/api/items")
    return app


standalone = Flask(__name__)


@standalone.route("/ping")
def ping():
    with requests.Session() as s:
        s.post("https://audit.example/ping", json={})
    return "pong"
