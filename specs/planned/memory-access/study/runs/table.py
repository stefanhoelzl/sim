"""The table of the runs' counts (README.md), from runs.py's summaries in target/memory-access-runs/<opt>/<program>/.

  uv run --no-project python -I specs/planned/memory-access/study/runs/table.py [--groups]
"""
import json, pathlib, sys

ROOT = pathlib.Path(__file__).resolve().parents[5]
OUT = ROOT / "target/memory-access-runs"

groups = "--groups" in sys.argv[1:]
print("opt program window: accesses | SP-relative | switch code (other) | stacked words | frames and saves "
      "(share; with stacking) | checks: identical runs, sites, libmem")
for path in sorted(OUT.glob("*/*/summary.json")):
    s = json.loads(path.read_text())
    whole = s["whole_run"]
    for name, w in s["windows"].items():
        check = w["site_check"].split(": ", 1)[1]
        print(f"{s['opt']} {s['program']} {name}: {w['accesses']} | {w['sp_relative']} | {w['switch_code']['other']} | "
              f"{w['stacked_words']} | {w['frames_and_saves']} ({100 * w['frames_and_saves_share']:.1f} %; "
              f"{100 * w['with_stacking']['share']:.1f} %) | {w['identical_runs']}, {check}, "
              f"{whole['access_counts']} = {whole['libmem']}: {whole['agree']}")
        if groups:
            for g, c in w["groups"].items():
                print(f"    {g:10} {c['accesses']:>11} {100 * c['accesses'] / w['accesses']:5.1f} %  "
                      f"SP-relative {c['sp_relative']}")
