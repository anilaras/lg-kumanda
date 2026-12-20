#!/bin/sh
# LG Kumanda'yı kullanıcı dizinine kurar ve uygulama menüsüne ekler (sudo gerekmez).
# Installs LG Kumanda for the current user and adds it to the app menu (no sudo needed).
set -e
cd "$(dirname "$0")"
BIN="$HOME/.local/bin"
APPS="$HOME/.local/share/applications"
ICONS="$HOME/.local/share/icons/hicolor/512x512/apps"
mkdir -p "$BIN" "$APPS" "$ICONS"
install -m 755 lg-kumanda "$BIN/lg-kumanda"
install -m 644 icon.png "$ICONS/lg-kumanda.png"
sed "s|^Exec=.*|Exec=$BIN/lg-kumanda|" lg-kumanda.desktop > "$APPS/lg-kumanda.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
echo "Kuruldu / Installed: $BIN/lg-kumanda"
echo "Uygulama menüsünde 'LG Kumanda' olarak görünür. / Look for 'LG Kumanda' in your app menu."
