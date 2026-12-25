"""Refresh static help and bundled resources from a verified upstream install."""
import json
import os
from importlib.metadata import version
from pathlib import Path

from colab_cli import cli
from typer.main import get_command

out = Path(__file__).resolve().parents[1] / "assets"
assert version("google-colab-cli") == "0.8.1"
root = get_command(cli.app)
root.rich_markup_mode = None
ctx = root.make_context("fastcolab", [], resilient_parsing=True, terminal_width=92)
pages = {"": root.get_help(ctx)}
for name, cmd in root.commands.items():
    cmd.rich_markup_mode = None
    child = cmd.make_context(name, [], parent=ctx, resilient_parsing=True)
    pages[name] = cmd.get_help(child)
pages = {k: v.replace(os.path.expanduser("~"), "~") for k, v in pages.items()}
(out / "help.json").write_text(json.dumps(pages, indent=2, ensure_ascii=False), encoding="utf-8")
for name in ("README.md", "SKILL.md"):
    contents = Path(cli.__file__).with_name(name).read_text(encoding="utf-8")
    (out / (name + ".txt")).write_text(contents, encoding="utf-8", newline="\n")
