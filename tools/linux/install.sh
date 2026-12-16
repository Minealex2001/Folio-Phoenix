#!/bin/sh
# Installs Folio for this user on Linux: the binary in ~/.local/bin, its launcher (.desktop) and the
# .foliobackup file type, so the desktop lists Folio and opens backups with it. No root needed.
#   tools/linux/install.sh [path/to/folio]     (default: target/release/folio)
set -eu
cd "$(dirname "$0")/../.."
BIN="${1:-target/release/folio}"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$HOME/.local/bin" "$DATA/applications" "$DATA/mime/packages"
install -m 755 "$BIN" "$HOME/.local/bin/folio"
if [ -f "$(dirname "$BIN")/folio-meeting-worker" ]; then
    install -m 755 "$(dirname "$BIN")/folio-meeting-worker" "$HOME/.local/bin/"
    # its sherpa-onnx libraries go next to it (it looks for them in its own folder)
    for l in libsherpa-onnx-c-api.so libonnxruntime.so; do
        if [ -f "$(dirname "$BIN")/$l" ]; then install -m 644 "$(dirname "$BIN")/$l" "$HOME/.local/bin/"; fi
    done
fi
sed "s|^Exec=folio|Exec=$HOME/.local/bin/folio|" tools/linux/folio.desktop > "$DATA/applications/folio.desktop"
cp tools/linux/folio-mime.xml "$DATA/mime/packages/folio.xml"
# The icon (Icon=folio in the launcher), rendered from assets/icon/folio.svg when cargo is at hand.
if command -v cargo >/dev/null && cargo run -q -p folio-icons -- target/icons; then
    mkdir -p "$DATA/icons"
    cp -R target/icons/hicolor "$DATA/icons/"
    command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$DATA/icons/hicolor" || true
fi
command -v update-mime-database >/dev/null && update-mime-database "$DATA/mime"
command -v update-desktop-database >/dev/null && update-desktop-database "$DATA/applications"
echo "Folio installed in $HOME/.local/bin/folio"
