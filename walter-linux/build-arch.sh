#!/usr/bin/env bash
set -euo pipefail

# Собрать и установить Walter на Arch/CachyOS.
#   ./build-arch.sh              — тесты, пакет, установка
#   ./build-arch.sh --no-install — только тесты и пакет в dist/
cd "$(dirname "$(readlink -f "$0")")"
[[ -d "$HOME/.cargo/bin" ]] && export PATH="$HOME/.cargo/bin:$PATH"
[[ -d "$HOME/.local/lib/pkgconfig" ]] && export PKG_CONFIG_PATH="$HOME/.local/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
[[ -d "$HOME/.local/lib" ]] && export LD_LIBRARY_PATH="$HOME/.local/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"

VERSION=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n1)
if [[ -z "$VERSION" ]]; then
  echo "Не удалось прочитать version из Cargo.toml" >&2
  exit 1
fi
sed -i "s/^pkgver=.*/pkgver=$VERSION/" PKGBUILD

run_root() {
  if sudo -n true 2>/dev/null; then
    sudo -n "$@"
  elif command -v pkexec >/dev/null 2>&1; then
    pkexec "$@"
  else
    sudo "$@"
  fi
}

if [[ "${1:-}" != "--no-install" ]]; then
  DEPS=(base-devel rust pkgconf gtk4 openssl sqlite libjxl vte4 webkitgtk-6.0 tesseract tesseract-data-rus tesseract-data-eng
        leptonica poppler poppler-glib chromium gst-plugins-base gst-plugins-good gst-plugins-bad
        gst-plugins-ugly gst-libav gst-plugin-va)
  MISSING=()
  for dep in "${DEPS[@]}"; do
    pacman -Q "$dep" >/dev/null 2>&1 || MISSING+=("$dep")
  done
  if [[ ${#MISSING[@]} -gt 0 ]]; then
    echo "==> Установка недостающих зависимостей: ${MISSING[*]}"
    run_root pacman -Sy --needed --noconfirm "${MISSING[@]}"
  else
    echo "==> Зависимости уже установлены — пропускаем pacman"
  fi
fi

export CARGO_TARGET_DIR="$PWD/target"
cargo test --locked

echo "==> makepkg walter-linux + walter-linux-tools $VERSION"
# Никогда не используем --clean: $srcdir совпадает с каталогом исходников Rust.
if [[ "${1:-}" == "--no-install" ]]; then
  makepkg -f --noconfirm -d
else
  makepkg -f --noconfirm
fi

mkdir -p dist
CORE_PACKAGE=$(ls -t walter-linux-"$VERSION"-*-x86_64.pkg.tar.zst | head -n1)
TOOLS_PACKAGE=$(ls -t walter-linux-tools-"$VERSION"-*-x86_64.pkg.tar.zst | head -n1)
mv -f "$CORE_PACKAGE" "$TOOLS_PACKAGE" dist/
CORE_PACKAGE="$PWD/dist/$CORE_PACKAGE"
TOOLS_PACKAGE="$PWD/dist/$TOOLS_PACKAGE"
echo "==> Core: $CORE_PACKAGE"
echo "==> Tools: $TOOLS_PACKAGE"

if [[ "${1:-}" != "--no-install" ]]; then
  run_root pacman -U --noconfirm "$CORE_PACKAGE" "$TOOLS_PACKAGE"
  update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
  systemctl --user daemon-reload || true
  systemctl --user enable --now walterd.service || true
  systemctl --user restart walterd.service || true
  echo "==> Walter и walterd установлены. Команда: walter-linux"
fi
