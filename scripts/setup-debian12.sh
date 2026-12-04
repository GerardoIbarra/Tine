#!/usr/bin/env bash
set -euo pipefail

echo "==> Instalando dependencias del sistema para Debian 12 (Bookworm)..."
sudo apt-get update
sudo apt-get install -y \
  build-essential \
  pkg-config \
  libssl-dev \
  libgtk-4-dev \
  libadwaita-1-dev \
  libgtksourceview-5-dev \
  libglib2.0-dev-bin \
  git \
  meson \
  ninja-build \
  python3-gi \
  gir1.2-gtk-4.0 \
  gir1.2-adw-1 \
  flatpak \
  flatpak-builder

if ! command -v blueprint-compiler >/dev/null 2>&1; then
  echo "==> Instalando blueprint-compiler (no viene empaquetado en Debian 12)..."
  TMP_DIR="$(mktemp -d)"
  trap 'rm -rf "$TMP_DIR"' EXIT
  git clone --depth 1 --branch v0.14.0 https://gitlab.gnome.org/jwestman/blueprint-compiler.git "$TMP_DIR/blueprint-compiler"
  meson setup "$TMP_DIR/blueprint-compiler/_build" "$TMP_DIR/blueprint-compiler" --prefix=/usr/local
  ninja -C "$TMP_DIR/blueprint-compiler/_build"
  sudo ninja -C "$TMP_DIR/blueprint-compiler/_build" install
else
  echo "==> blueprint-compiler ya está instalado: $(blueprint-compiler --version)"
fi

if ! command -v rustup >/dev/null 2>&1; then
  echo "==> Rustup no detectado. Instálalo con:"
  echo "    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
fi

echo "==> Listo. Revisa docs/DEV_DEBIAN12.md para compilar nativo o con Flatpak."
