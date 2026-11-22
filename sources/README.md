# sources/

`manifest.toml` records where every external reference came from: ST and Arm manuals, SVD
files, packs and pinned git repos. Each downloaded file has one `[[source]]` entry with the
following fields:

- the document number and revision (read from the document itself where possible)
- the final download URL and the landing page
- the retrieval date
- the sha256 hash and size in bytes
- the local cache path
- a short note on the terms of use

A document we could not fetch has `status = "blocked"` and a `reason`.

## Where the files are

- Documents: `~/.cache/sim-dev/sources/<id>/`. Each download has its own directory, and nothing
  else goes in it.
- Playwright and Chromium: `~/.cache/sim-dev/tools/playwright`. Browsers are installed with
  `PLAYWRIGHT_BROWSERS_PATH` set to this same directory.
- Fetch scripts: `~/.cache/sim-dev/tools/scripts/`, never inside a download directory.
- `pypdf`, used to check documents: `~/.cache/sim-dev/tools/pyvenv`.

**PDFs and other downloaded files never go into this repo.** Only the manifest is committed.
`.gitignore` excludes `*.pdf` as a safety net. Downloaded files are untrusted data: never
execute them and never run tools from inside their directories.

## Re-fetching

Follow `.claude/skills/fetch-source/SKILL.md`. In short:

```sh
export NODE_PATH=~/.cache/sim-dev/tools/playwright/node_modules
export PLAYWRIGHT_BROWSERS_PATH=~/.cache/sim-dev/tools/playwright
cd ~/.cache/sim-dev/tools/scripts
node dl.js <page_url> <url> ~/.cache/sim-dev/sources/<id>/<file>   # ST / Keil style link
node arm_dl.js <page_url> ~/.cache/sim-dev/sources/<id>/            # Arm docs "Download the PDF"
sha256sum ~/.cache/sim-dev/sources/<id>/<file>                       # must match the manifest
```

If the sha256 hash differs, a new revision has been published. Add a new entry with a new id;
do not overwrite the existing entry.

Known issue (2026-10-15): `www.st.com/resource/...` file URLs are blocked for headless Chromium
by Akamai bot protection. The ST entries are `blocked` and must be downloaded by hand into
`~/.cache/sim-dev/sources/<id>/`. Then fill in `sha256`, `size_bytes`, `cache_path` and the
revision read from the document. Do not try to get around the block.
