#!/usr/bin/env bash
# rule34.5 — установщик для Linux и macOS.
# Ставит Rust (если нет), собирает релиз, ставит бинарник и ярлык,
# опционально сразу запускает приложение:  ./setup.sh --run
set -euo pipefail
cd "$(dirname "$0")"

RUN=0
[ "${1:-}" == "--run" ] && RUN=1

echo "==> rule34.5: установка"
UNAME="$(uname -s)"

# --- Системные зависимости (только Debian/Ubuntu, best-effort) ---
if [ "$UNAME" = "Linux" ] && command -v apt-get >/dev/null 2>&1; then
  if [ "$(id -u)" -eq 0 ]; then SUDO=""; elif command -v sudo >/dev/null 2>&1; then SUDO="sudo"; else SUDO=""; fi
  echo "==> Системные пакеты (нужны для сборки графического интерфейса)..."
  # shellcheck disable=SC2086
  $SUDO apt-get update -qq \
    && $SUDO apt-get install -y -qq build-essential pkg-config libssl-dev \
       libwayland-dev libxkbcommon-dev libgl1-mesa-dev \
    || echo "    (пропускаю пакеты — если сборка упадёт, поставьте их вручную выше)"
fi

# --- Rust ---
if ! command -v cargo >/dev/null 2>&1; then
  echo "==> Rust не найден, устанавливаю через rustup..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
fi
export PATH="$HOME/.cargo/bin:$PATH"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"

# --- Сборка ---
echo "==> Собираю release (первый раз может занять несколько минут)..."
cargo build --release
BIN="target/release/rule34-5"

# --- Установка бинарника ---
INSTALL_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
mkdir -p "$INSTALL_DIR"
cp "$BIN" "$INSTALL_DIR/rule34-5"
chmod +x "$INSTALL_DIR/rule34-5"
echo "==> Бинарник: $INSTALL_DIR/rule34-5"

# --- Ярлыки ---
if [ "$UNAME" = "Linux" ]; then
  APPS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
  ICON_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
  mkdir -p "$APPS_DIR" "$ICON_DIR"
  [ -f "assets/rule34-5.svg" ] && cp "assets/rule34-5.svg" "$ICON_DIR/rule34-5.svg"
  cat > "$APPS_DIR/rule34-5.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=rule34.5
Comment=Fast local Rule34 client
Exec=$INSTALL_DIR/rule34-5
Icon=rule34-5
Terminal=false
Categories=Network;Graphics;
EOF
  echo "==> Ярлык в меню приложений Linux создан"
elif [ "$UNAME" = "Darwin" ]; then
  APP_DIR="$HOME/Applications/rule34.5.app"
  mkdir -p "$APP_DIR/Contents/MacOS"
  cp "$BIN" "$APP_DIR/Contents/MacOS/rule34-5"
  cat > "$APP_DIR/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>rule34.5</string>
  <key>CFBundleDisplayName</key><string>rule34.5</string>
  <key>CFBundleExecutable</key><string>rule34-5</string>
  <key>CFBundleIdentifier</key><string>local.rule34-5</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>10.13</string>
</dict>
</plist>
PLIST
  echo "==> Приложение: $APP_DIR (открывается из Launchpad/программ)"
fi

echo ""
echo "Готово! Запуск:"
echo "  $INSTALL_DIR/rule34-5"
echo "  или просто ./run.sh"
echo ""

if [ "$RUN" -eq 1 ]; then
  exec "$INSTALL_DIR/rule34-5"
fi
