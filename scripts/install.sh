#!/usr/bin/env bash
set -euo pipefail

REPO="hongnoul/gwae"

if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-}" != "dumb" ]; then
  C_BOLD=$'\033[1m' C_DIM=$'\033[2m' C_GREEN=$'\033[32m' C_RED=$'\033[31m' C_RESET=$'\033[0m'
else
  C_BOLD='' C_DIM='' C_GREEN='' C_RED='' C_RESET=''
fi

logo_row=0
gutter() {
  logo_row=$((logo_row + 1))
  case $(( (logo_row - 1) % 5 + 1 )) in
    1) G='  ▄▄▄▄ ▄ ▄' ;;
    2) G='   ▄ █ █▄█' ;;
    3) G='   █ █ █ █' ;;
    4) G='   █ ▀ █ █' ;;
    5) G='  ▀▀▀▀ ▀ ▀' ;;
  esac
}

say()  { gutter; printf '%s%s%s   %s>%s %s\n' "$C_BOLD" "$G" "$C_RESET" "$C_DIM" "$C_RESET" "$*"; }
ok()   { gutter; printf '%s%s%s   %s>%s %s\n' "$C_BOLD" "$G" "$C_RESET" "$C_GREEN" "$C_RESET" "$*"; }
die()  {
  gutter
  printf '%s%s%s   %s> %s%s\n' "$C_BOLD" "$G" "$C_RESET" "$C_RED" "$*" "$C_RESET" >&2
  while [ $(( logo_row % 5 )) -ne 0 ]; do
    gutter
    printf '%s%s%s\n' "$C_BOLD" "$G" "$C_RESET" >&2
  done
  exit 1
}

banner() { printf '\n'; }

if [ -n "${GWAE_INSTALL_DIR:-}" ]; then
  INSTALL_DIR="$GWAE_INSTALL_DIR"
else
  INSTALL_DIR=""
  case ":$PATH:" in
    *":$HOME/.local/bin:"*) INSTALL_DIR="$HOME/.local/bin" ;;
  esac
  if [ -z "$INSTALL_DIR" ]; then
    _rest="$PATH"
    while [ -n "$_rest" ]; do
      _d="${_rest%%:*}"
      if [ "$_rest" = "$_d" ]; then _rest=""; else _rest="${_rest#*:}"; fi
      case "$_d" in *bin) ;; *) continue ;; esac
      case "$_d" in /usr/bin|/bin|/usr/sbin|/sbin|/System/*) continue ;; esac
      if [ -d "$_d" ] && [ -w "$_d" ]; then INSTALL_DIR="$_d"; break; fi
    done
    unset _rest _d
  fi
  [ -n "$INSTALL_DIR" ] || INSTALL_DIR="$HOME/.local/bin"
fi

banner
case "$(uname -s)" in
  Darwin) os=macos ;;
  Linux)  os=linux ;;
  MINGW* | MSYS* | CYGWIN*)
    die "on Windows, use PowerShell: irm https://hongnoul.github.io/gwae/install.ps1 | iex" ;;
  *) die "unsupported OS $(uname -s)" ;;
esac

case "$(uname -m)" in
  x86_64)          arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) die "unsupported architecture $(uname -m)" ;;
esac
ok "detected ${os}/${arch}"
if [ "$os" = macos ]; then
  target="${arch}-apple-darwin"
else
  target="${arch}-unknown-linux-gnu"
fi
artifact="gwae-${target}"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if [ -n "${GWAE_LOCAL_BIN:-}" ]; then
  [ -f "$GWAE_LOCAL_BIN" ] || die "GWAE_LOCAL_BIN not found: $GWAE_LOCAL_BIN"
  say "using local binary ${GWAE_LOCAL_BIN}..."
  cp "$GWAE_LOCAL_BIN" "$tmp/gwae"
else
  url="https://github.com/${REPO}/releases/latest/download/${artifact}.tar.gz"
  manifest_ver=$(curl -fsSL "https://github.com/${REPO}/releases/latest" -o /dev/null -w '%{url_effective}' 2>/dev/null | grep -o '[^/]*$' || true)

  say "downloading ${manifest_ver:-latest release}..."
  curl -fsSL -o "$tmp/pkg.tar.gz" "$url" \
    || die "download failed: $url"

  sha_tool="shasum -a 256"
  command -v shasum >/dev/null 2>&1 || sha_tool="sha256sum"
  if curl -fsSL "https://github.com/${REPO}/releases/latest/download/${artifact}.tar.gz.sha256" \
      -o "$tmp/pkg.sha256" 2>/dev/null; then
    expected=$(awk '{print $1}' "$tmp/pkg.sha256")
    actual=$($sha_tool "$tmp/pkg.tar.gz" | awk '{print $1}')
    [ "$expected" = "$actual" ] || die "checksum verification failed"
    ok "checksum verified"
  else
    die "could not fetch ${artifact}.tar.gz.sha256; refusing to install without verification"
  fi

  tar xzf "$tmp/pkg.tar.gz" -C "$tmp"
fi
[ -f "$tmp/gwae" ] || die "archive did not contain a gwae binary"
mkdir -p "$INSTALL_DIR"
tmp_bin="$INSTALL_DIR/gwae.new.$$"
trap "rm -rf \"\$tmp\" \"$tmp_bin\"" EXIT
cp "$tmp/gwae" "$tmp_bin"
chmod 755 "$tmp_bin"
if command -v codesign >/dev/null 2>&1; then
  codesign -f -s - "$tmp_bin" >/dev/null 2>&1 || true
fi
mv -f "$tmp_bin" "$INSTALL_DIR/gwae"
trap 'rm -rf "$tmp"' EXIT

version=$("$INSTALL_DIR/gwae" --version 2>/dev/null) \
  || die "installed binary at ${INSTALL_DIR}/gwae does not run on this machine"
ok "installed ${version##* } to ${INSTALL_DIR}/gwae"

if command -v brew >/dev/null 2>&1 && brew list gwae >/dev/null 2>&1; then
  case ":$PATH:" in
    *":$INSTALL_DIR:"*)
      first_gwae="$(command -v gwae 2>/dev/null || true)"
      if [ -n "$first_gwae" ] && [ "$first_gwae" != "$INSTALL_DIR/gwae" ]; then
        say "note: Homebrew also provides gwae, and ${first_gwae} wins on your current PATH."
        say "this install (${INSTALL_DIR}/gwae) takes effect in terminals where ${INSTALL_DIR} comes first."
      fi
      ;;
  esac
fi

state_dir="${XDG_STATE_HOME:-$HOME/.local/state}/gwae"
if mkdir -p "$state_dir" 2>/dev/null; then
  cat > "$state_dir/install.toml" <<EOF
# Written by gwae's install.sh; read by \`gwae upgrade\`. Safe to delete.
source = "install.sh"
dir = "${INSTALL_DIR}"
version = "${version##* }"
EOF
fi

add_to_path() {
  case ":$PATH:" in
    *":$INSTALL_DIR:"*)
      return 0
      ;;
  esac
  if [ -n "${GWAE_NO_MODIFY_PATH:-}" ]; then
    say "${INSTALL_DIR} is not on your PATH. Add it to your shell profile:"
    say "  export PATH=\"${INSTALL_DIR}:\$PATH\""
    return 0
  fi

  own_mark="added by gwae installer"
  esc_dir="$(printf '%s' "$INSTALL_DIR" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/\$/\\$/g' -e 's/`/\\`/g')"
  snippet="case \":\$PATH:\" in *\":$esc_dir:\"*) ;; *) export PATH=\"$esc_dir:\$PATH\" ;; esac  # $own_mark"

  touched=""
  ensure_block() {
    f="$1"
    [ -n "$f" ] && [ -d "$(dirname "$f")" ] || return 0
    touch "$f" 2>/dev/null || return 0
    if grep -q "$own_mark" "$f" 2>/dev/null; then
      grep -v "$own_mark" "$f" > "$f.gwae-tmp" 2>/dev/null && mv "$f.gwae-tmp" "$f"
    fi
    if grep -qF "$INSTALL_DIR" "$f" 2>/dev/null; then
      touched="$touched $f(already)"
      return 0
    fi
    printf '\n# %s\n%s\n' "$own_mark" "$snippet" >> "$f"
    touched="$touched $f"
  }

  shell_name="$(basename "${SHELL:-sh}")"
  case "$shell_name" in
    *fish*) : ;;
    *zsh*) ensure_block "$HOME/.zshrc" ;;
    *bash*)
      ensure_block "$HOME/.bashrc"
      ensure_block "$HOME/.bash_profile"
      ensure_block "$HOME/.profile"
      ;;
    *) ensure_block "$HOME/.profile" ;;
  esac
  fish_shell=0
  case "$shell_name" in *fish*) fish_shell=1 ;; esac
  if [ "$fish_shell" = 1 ] || command -v fish >/dev/null 2>&1; then
    if mkdir -p "$HOME/.config/fish/conf.d" 2>/dev/null; then
      printf '# %s\nfish_add_path "%s"\n' "$own_mark" "$INSTALL_DIR" \
        > "$HOME/.config/fish/conf.d/gwae.fish"
      touched="$touched $HOME/.config/fish/conf.d/gwae.fish"
    fi
  fi

  if [ -n "$touched" ]; then
    ok "added ${INSTALL_DIR} to PATH in:${touched}"
    say "use it in this terminal now with:"
    say "  ${C_BOLD}export PATH=\"${INSTALL_DIR}:\$PATH\"${C_RESET}"
    say "${C_DIM}(fresh terminals pick it up automatically)${C_RESET}"
  else
    say "${INSTALL_DIR} is not on your PATH and no shell profile was writable. Add it by hand:"
    say "  ${C_BOLD}export PATH=\"${INSTALL_DIR}:\$PATH\"${C_RESET}"
  fi
}

add_to_path

ok "ready. run ${C_BOLD}gwae${C_RESET} to get started."
printf '\n'
