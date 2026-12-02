#!/bin/sh
gwae="${GWAE_BIN:-gwae}"
if [ -n "$GWAE_PANE" ] && command -v "$gwae" >/dev/null 2>&1; then
  last=""
  for a in "$@"; do last="$a"; done
  dir=$(dirname -- "$last")
  [ -d "$dir" ] && cd -- "$dir"
  "$gwae" spawn --focus ${GWAE_WIDTH:+--width "$GWAE_WIDTH"} -- "$@" >/dev/null 2>&1 && exit 0
fi
exec "$@"
