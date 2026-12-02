#!/bin/sh
if [ -n "$GWAE_PANE" ] && command -v gwae >/dev/null 2>&1; then
  last=""
  for a in "$@"; do last="$a"; done
  dir=$(dirname -- "$last")
  [ -d "$dir" ] && cd -- "$dir"
  gwae spawn -- "$@" >/dev/null 2>&1 && exit 0
fi
exec "$@"
