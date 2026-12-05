#!/usr/bin/env bash
# Install or upgrade Juno on Linux or macOS.
set -euo pipefail

REPO="AsterLabsOS/Juno"
UPGRADE=0
SELF_UPDATE=0
FORCE=0
NO_PATH=0
VERSION="${JUNO_VERSION:-}"
INSTALL_DIR="${JUNO_HOME:+$JUNO_HOME/bin}"
INSTALL_DIR="${INSTALL_DIR:-}"

die() {
  printf 'juno install: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Juno installer for Linux and macOS

Usage:
  ./install.sh [options]

Options:
  --upgrade            Upgrade an existing installation (the default behavior).
  --self-update        Download the latest installer and run it.
  --version <tag>      Install a specific release, for example v1.0.0.
  --dir <dir>          Install the binary into a custom directory.
  --no-path            Do not modify shell profiles.
  --force              Reinstall even when the requested version is installed.
  -h, --help           Show this help.

Environment:
  JUNO_HOME            Install root; the binary is placed in <JUNO_HOME>/bin.
  JUNO_VERSION         Default release tag when --version is not supplied.
EOF
}

download() {
  url="$1"
  out="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fL --retry 3 --retry-delay 1 -o "$out" "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$out" "$url"
  else
    die "curl or wget is required"
  fi
}

download_stdout() {
  url="$1"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO- "$url"
  else
    die "curl or wget is required"
  fi
}

latest_tag() {
  response="$(download_stdout "https://api.github.com/repos/$REPO/releases/latest" 2>/dev/null)" || return 1
  printf '%s' "$response" |
    sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' |
    head -n 1
}

resolve_tag() {
  requested="$1"
  if [ -z "$requested" ] || [ "$requested" = "latest" ]; then
    tag="$(latest_tag || true)"
    if [ -n "$tag" ]; then
      printf '%s\n' "$tag"
    else
      printf 'latest\n'
    fi
    return
  fi
  case "$requested" in
    v*) printf '%s\n' "$requested" ;;
    *) printf 'v%s\n' "$requested" ;;
  esac
}

installed_version() {
  exe="$INSTALL_DIR/juno"
  if [ -x "$exe" ]; then
    "$exe" --version 2>/dev/null | awk '{print $2}' | head -n 1 || true
  fi
}

hash_file() {
  file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print $1}'
  else
    return 1
  fi
}

add_path_block() {
  rc="$1"
  marker_start="# >>> juno >>>"
  marker_end="# <<< juno <<<"
  mkdir -p "$(dirname "$rc")"
  touch "$rc"

  awk -v start="$marker_start" -v end="$marker_end" '
    $0 == start { skip=1; next }
    $0 == end { skip=0; next }
    !skip { print }
  ' "$rc" > "$rc.juno.tmp"
  mv "$rc.juno.tmp" "$rc"

  {
    printf '\n%s\n' "$marker_start"
    if [ "$(basename "${SHELL:-}")" = "fish" ]; then
      printf 'fish_add_path "%s"\n' "$INSTALL_DIR"
    else
      printf 'if [ -d "%s" ]; then\n' "$INSTALL_DIR"
      printf '  case ":$PATH:" in\n'
      printf '    *":%s:"*) ;;\n' "$INSTALL_DIR"
      printf '    *) export PATH="%s:$PATH" ;;\n' "$INSTALL_DIR"
      printf '  esac\n'
      printf 'fi\n'
    fi
    printf '%s\n' "$marker_end"
  } >> "$rc"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --upgrade) UPGRADE=1; shift ;;
    --self-update) SELF_UPDATE=1; shift ;;
    --force) FORCE=1; shift ;;
    --no-path) NO_PATH=1; shift ;;
    --version)
      [ $# -ge 2 ] || die "--version needs a tag"
      VERSION="$2"
      shift 2
      ;;
    --version=*)
      VERSION="${1#*=}"
      shift
      ;;
    --dir|--install-dir)
      [ $# -ge 2 ] || die "$1 needs a directory"
      INSTALL_DIR="$2"
      shift 2
      ;;
    --dir=*|--install-dir=*)
      INSTALL_DIR="${1#*=}"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "unknown option: $1"
      ;;
  esac
done

OS="$(uname -s)"
ARCH="$(uname -m)"
case "$OS" in
  Linux)
    case "$ARCH" in
      x86_64|amd64) ASSET="juno-linux-x86_64.tar.gz" ;;
      *) die "unsupported Linux architecture: $ARCH" ;;
    esac
    ;;
  Darwin)
    case "$ARCH" in
      x86_64|amd64) ASSET="juno-macos-x86_64.tar.gz" ;;
      arm64|aarch64) ASSET="juno-macos-aarch64.tar.gz" ;;
      *) die "unsupported macOS architecture: $ARCH" ;;
    esac
    ;;
  *)
    die "unsupported operating system: $OS"
    ;;
esac

if [ -z "$INSTALL_DIR" ]; then
  INSTALL_DIR="$HOME/.juno/bin"
fi
mkdir -p "$INSTALL_DIR"
INSTALL_DIR="$(cd "$INSTALL_DIR" && pwd)"
BINARY="$INSTALL_DIR/juno"

if [ "$SELF_UPDATE" -eq 1 ]; then
  temp="$(mktemp -d)"
  trap 'rm -rf "$temp"' EXIT
  if ! download "https://github.com/$REPO/releases/latest/download/install.sh" "$temp/install.sh" 2>/dev/null; then
    download "https://raw.githubusercontent.com/$REPO/master/install.sh" "$temp/install.sh" ||
      die "could not download the latest installer"
  fi
  args=(--upgrade --force)
  [ -n "$VERSION" ] && args+=(--version "$VERSION")
  [ -n "$INSTALL_DIR" ] && args+=(--dir "$INSTALL_DIR")
  [ "$NO_PATH" -eq 1 ] && args+=(--no-path)
  bash "$temp/install.sh" "${args[@]}"
  exit $?
fi

TAG="$(resolve_tag "$VERSION")"
CURRENT="$(installed_version)"

if [ "$FORCE" -eq 0 ] && [ -n "$CURRENT" ] && [ "$TAG" != "latest" ] && [ "$CURRENT" = "$TAG" ]; then
  printf 'juno %s is already installed.\n' "$TAG"
  if [ "$NO_PATH" -eq 0 ]; then
    case "$(basename "${SHELL:-}")" in
      zsh) add_path_block "$HOME/.zshrc"; add_path_block "$HOME/.profile" ;;
      bash) add_path_block "$HOME/.bashrc"; add_path_block "$HOME/.profile" ;;
      fish) add_path_block "$HOME/.config/fish/config.fish" ;;
      *) add_path_block "$HOME/.profile" ;;
    esac
    export PATH="$INSTALL_DIR:$PATH"
  fi
  printf 'binary: %s\n' "$BINARY"
  exit 0
fi

if [ "$TAG" = "latest" ]; then
  BASE="https://github.com/$REPO/releases/latest/download"
else
  BASE="https://github.com/$REPO/releases/download/$TAG"
fi

temp="$(mktemp -d)"
trap 'rm -rf "$temp"' EXIT
ARCHIVE="$temp/$ASSET"

printf 'Downloading juno %s...\n' "$TAG"
download "$BASE/$ASSET" "$ARCHIVE" || die "could not download $ASSET for $OS/$ARCH"

VERIFIED=0
if download "$BASE/SHA256SUMS" "$temp/SHA256SUMS" 2>/dev/null; then
  EXPECTED="$(awk -v f="$ASSET" '$2 == f || $2 == ("*" f) { print $1; exit }' "$temp/SHA256SUMS")"
  if [ -n "$EXPECTED" ]; then
    ACTUAL="$(hash_file "$ARCHIVE" || true)"
    if [ -z "$ACTUAL" ]; then
      die "a SHA-256 tool (sha256sum or shasum) is required to verify the download"
    fi
    if [ "$ACTUAL" != "$EXPECTED" ]; then
      die "checksum mismatch for $ASSET (expected $EXPECTED, got $ACTUAL)"
    fi
    VERIFIED=1
    printf 'Verified SHA-256 digest.\n'
  fi
else
  printf 'warning: SHA256SUMS is unavailable for this release; continuing without digest verification.\n' >&2
fi

mkdir -p "$temp/extract"
tar -xzf "$ARCHIVE" -C "$temp/extract" || die "could not extract $ASSET"
[ -f "$temp/extract/juno" ] || die "the downloaded archive does not contain a juno binary"

cp "$temp/extract/juno" "$BINARY.new"
chmod 755 "$BINARY.new"
mv -f "$BINARY.new" "$BINARY"
if [ "$OS" = "Darwin" ]; then
  xattr -d com.apple.quarantine "$BINARY" 2>/dev/null || true
fi

if [ "$NO_PATH" -eq 0 ]; then
  case "$(basename "${SHELL:-}")" in
    zsh) add_path_block "$HOME/.zshrc"; add_path_block "$HOME/.profile" ;;
    bash) add_path_block "$HOME/.bashrc"; add_path_block "$HOME/.profile" ;;
    fish) add_path_block "$HOME/.config/fish/config.fish" ;;
    *) add_path_block "$HOME/.profile" ;;
  esac
  export PATH="$INSTALL_DIR:$PATH"
fi

printf '\nJuno %s installed.\n' "$TAG"
printf '  binary: %s\n' "$BINARY"
if [ "$VERIFIED" -eq 0 ]; then
  printf '  note:   this release did not provide a SHA256SUMS asset\n'
fi
printf '\nRestart your shell, then run:\n'
printf '  juno --version\n'
printf '  juno init my-app\n'
