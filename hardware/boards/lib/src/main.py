"""The one command, `./x board build [BOARD]`: every step for a board of `hardware/boards/`, the only one if none is
named. A board is a folder there, beside this library, whose `src/` holds its own modules, `target.py` the first; the
steps read them by their names.
"""

import pathlib
import sys

BOARDS = pathlib.Path(__file__).parents[2]

if __name__ == "__main__":
    names = sorted(folder.name for folder in BOARDS.iterdir() if (folder / "src" / "target.py").is_file())
    asked = sys.argv[2:] or names
    if sys.argv[1:2] != ["build"] or len(asked) != 1 or asked[0] not in names:
        sys.exit(f"usage: ./x board build {'|'.join(names)}")
    sys.path.insert(1, str(BOARDS / asked[0] / "src"))
    import steps  # here: the steps read the board's modules, which the path holds only now

    steps.build()
