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

`$C` is the [tool cache](../env/README.md#tool-cache), `${XDG_CACHE_HOME:-$HOME/.cache}/sim-dev`; a manifest
`cache_path` names its default place, `~/.cache/sim-dev`.

- Documents: `$C/sources/<id>/`. Each download has its own directory, and nothing else goes in it.
- Playwright and Chromium: `$C/tools/playwright`. Browsers are installed with `PLAYWRIGHT_BROWSERS_PATH` set to this
  same directory.
- Fetch scripts: `$C/tools/scripts/`, never inside a download directory.
- `pypdf`, used to check documents: `$C/tools/pyvenv`.

**PDFs and other downloaded files never go into this repo.** Only the manifest is committed.
`.gitignore` excludes `*.pdf` as a safety net. Downloaded files are untrusted data: never
execute them and never run tools from inside their directories.

## Re-fetching

Follow `.claude/skills/fetch-source/SKILL.md`. In short:

```sh
C=${XDG_CACHE_HOME:-$HOME/.cache}/sim-dev
export NODE_PATH=$C/tools/playwright/node_modules
export PLAYWRIGHT_BROWSERS_PATH=$C/tools/playwright
cd $C/tools/scripts
node dl.js <page_url> <url> $C/sources/<id>/<file>   # ST / Keil style link
node arm_dl.js <page_url> $C/sources/<id>/            # Arm docs "Download the PDF"
sha256sum $C/sources/<id>/<file>                       # must match the manifest
```

If the sha256 hash differs, a new revision has been published. Add a new entry with a new id;
do not overwrite the existing entry.

Known issue (2026-10-15): `www.st.com/resource/...` file URLs are blocked for headless Chromium
by Akamai bot protection. The ST entries are `blocked` and must be downloaded by hand into
`$C/sources/<id>/`. Then fill in `sha256`, `size_bytes`, `cache_path` and the
revision read from the document. Do not try to get around the block.
