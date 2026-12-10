#!/usr/bin/env python3
"""Download every [[download]] in env/versions.toml, or those the arguments name, into the download cache and verify
SHA-256, through the tool modules' shared fetch (tools/tool/fetch.py).

Each artifact lands in its own directory: <cache>/dl/<name>-<version>/<file>. Nothing is executed here.
"""
import pathlib, sys

sys.dont_write_bytecode = True  # -I ignores PYTHONDONTWRITEBYTECODE: no __pycache__ in tools/tool
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "tools"))  # for the package tool, under -I too
from tool import fetch  # noqa: E402


def main():
    names = sys.argv[1:]
    known = [item["name"] for item in fetch.downloads()]
    if unknown := sorted(set(names) - set(known)):
        sys.exit(f"fetch: no download {unknown[0]} in versions.toml")
    try:
        for name in known:
            if not names or name in names:
                fetch.fetch(name)
    except fetch.ToolError as e:
        sys.exit(f"fetch: {e}")
    print(fetch.CACHE / "dl")


if __name__ == "__main__":
    main()
