"""The tool cache: `sim-dev` in the user's cache directory, which holds the pinned tools, their downloads, the bench
ELFs, the container's cache volume, and the source documents (env/README.md, "Tool cache"). tools/linker/cc-mold
computes the same in shell. Standard library only."""
import os, pathlib


def root():
    """`$XDG_CACHE_HOME/sim-dev` when XDG_CACHE_HOME is set to an absolute path, else `~/.cache/sim-dev`."""
    base = os.environ.get("XDG_CACHE_HOME", "")
    return (pathlib.Path(base) if os.path.isabs(base) else pathlib.Path.home() / ".cache") / "sim-dev"
