No agent checks: every check of this repository is a command, and CI runs them all, `./x gate --full` on every pull
request (`.github/workflows/gate.yml`; specs/process/README.md, "The gate"). Its light part, which `/ship` calls before
a pull request exists, is `./x check --full`: formatting, clippy, and the unit tests.
