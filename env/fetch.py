#!/usr/bin/env python3
"""Download every [[download]] in env/versions.toml, or those the arguments name, into the download cache and verify
SHA-256.

Each artifact lands in its own directory: <cache>/dl/<name>-<version>/<file>. Nothing is executed here.
"""
import hashlib, pathlib, sys, tomllib, urllib.request

ROOT = pathlib.Path(__file__).resolve().parent
CACHE = pathlib.Path.home() / ".cache" / "sim-dev" / "dl"


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def fetch(item):
    dest_dir = CACHE / f"{item['name']}-{item['version']}"
    dest = dest_dir / item["url"].rsplit("/", 1)[1]
    if dest.exists() and sha256(dest) == item["sha256"]:
        return dest
    dest_dir.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_suffix(dest.suffix + ".part")
    print(f"fetch {item['name']} {item['version']}", file=sys.stderr)
    req = urllib.request.Request(item["url"], headers={"User-Agent": "sim-dev-fetch"})
    with urllib.request.urlopen(req) as r, open(tmp, "wb") as f:
        while chunk := r.read(1 << 20):
            f.write(chunk)
    got = sha256(tmp)
    if got != item["sha256"]:
        tmp.unlink()
        sys.exit(f"ERROR sha256 mismatch for {item['name']}: expected {item['sha256']} got {got}")
    tmp.rename(dest)
    return dest


def main():
    versions = tomllib.loads((ROOT / "versions.toml").read_text())
    names = sys.argv[1:]
    if unknown := sorted(set(names) - {item["name"] for item in versions["download"]}):
        sys.exit(f"fetch: no download {unknown[0]} in versions.toml")
    for item in versions["download"]:
        if not names or item["name"] in names:
            fetch(item)
    print(CACHE)


if __name__ == "__main__":
    main()
