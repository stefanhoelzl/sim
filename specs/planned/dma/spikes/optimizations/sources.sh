#!/bin/bash
# new.sh NAME PATCH...: src/NAME, the base's crates with the patches applied
S=$(dirname "$0"); N=$1; shift; rm -rf "$S/src/$N"; cp -r "$S/src/base" "$S/src/$N"
for p in "$@"; do patch -s -F3 -d "$S/src/$N" -p2 < "$S/patches/$p.patch" || echo "FAILED $p"; done
