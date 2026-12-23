#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

mkdir -p dist

TARGET="x86_64-unknown-linux-gnu"

echo "==> Compilando Kiru v3.0 portable para ${TARGET}..."
cargo build --release --target "$TARGET"

BIN_SRC="target/${TARGET}/release/kiru"
BIN_DST="dist/kiru"
cp "$BIN_SRC" "$BIN_DST"
chmod +x "$BIN_DST"

echo "==> Binario listo: ${BIN_DST}"
ls -lh "$BIN_DST"
if command -v ldd >/dev/null 2>&1; then
    echo "==> Dependencias dinámicas (ldd):"
    ldd "$BIN_DST" || true
fi
