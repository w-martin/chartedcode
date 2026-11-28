import configparser

import click
import typer
import yaml

app = typer.Typer()


@click.group()
def cli():
    pass


@cli.command()
@click.option("--name", "-n", default="world")
@click.argument("count")
def hello(name, count):
    greet(name)


def greet(who):
    print(who)


@app.command()
def sync(source: str = typer.Argument(...), verbose: bool = typer.Option(False)):
    print(source, verbose)


def load():
    with open("config.yaml") as fh:
        cfg = yaml.safe_load(fh)
    return cfg["database"]["url"]


def ini_value():
    parser = configparser.ConfigParser()
    parser.read("app.ini")
    return parser["server"]["port"]
