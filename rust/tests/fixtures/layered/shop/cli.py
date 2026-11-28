import argparse
import os

from shop.api import app
from shop.services.orders import Processor


def build_parser():
    parser = argparse.ArgumentParser(prog="shop")
    parser.add_argument("--port", type=int, default=8000)
    parser.add_argument("--dry-run", action="store_true")
    return parser


def serve(port):
    print(port, app)


def main():
    args = build_parser().parse_args()
    token = os.environ["SHOP_TOKEN"]
    serve(args.port)
    Processor(token).process(args.dry_run)


if __name__ == "__main__":
    main()
