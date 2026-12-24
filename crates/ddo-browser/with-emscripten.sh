#!/usr/bin/env bash
set -euo pipefail

emscripten_version=7.0.5
emsdk_commit=5ae2b4675db7bf3f066f9b2c74f6e45837e2c0dd
emsdk_directory="$HOME/.cache/ddo-data/emsdk-$emscripten_version"

if [ $# -eq 0 ]; then
  echo "usage: with-emscripten.sh COMMAND [ARGUMENT]..." >&2
  exit 2
fi

find_python() {
  local candidate
  for candidate in "$emsdk_directory"/python/*/bin/python3 python3 "$(uv python find '>=3.10' 2>/dev/null || true)"; do
    if "$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 10))' 2>/dev/null; then
      command -v "$candidate"
      return
    fi
  done
  echo "Emscripten needs Python 3.10 or newer: install one as python3, or install uv and run 'uv python install'" >&2
  return 1
}

install_emsdk() {
  local downloaded_commit
  mkdir -p "$(dirname "$emsdk_directory")"
  partial_directory=$(mktemp -d "$emsdk_directory.partial.XXXXXX")
  trap 'rm -rf "$partial_directory"' EXIT
  git -c advice.detachedHead=false clone --quiet --depth 1 --branch "$emscripten_version" \
    https://github.com/emscripten-core/emsdk.git "$partial_directory"
  downloaded_commit=$(git -C "$partial_directory" rev-parse HEAD)
  if [ "$downloaded_commit" != "$emsdk_commit" ]; then
    echo "emsdk $emscripten_version is commit $downloaded_commit, expected $emsdk_commit" >&2
    return 1
  fi
  "$partial_directory/emsdk" install "$emscripten_version" >&2
  "$partial_directory/emsdk" activate "$emscripten_version" >&2
  mv "$partial_directory" "$emsdk_directory"
  trap - EXIT
}

EMSDK_PYTHON=$(find_python)
export EMSDK_PYTHON
if [ ! -d "$emsdk_directory" ]; then
  install_emsdk
  EMSDK_PYTHON=$(find_python)
fi

export EM_CONFIG="$emsdk_directory/.emscripten"
export EMCC_LOGGING=0
export PATH="$emsdk_directory/upstream/emscripten:$PATH"
rustup --quiet target add wasm32-unknown-emscripten
exec "$@"
