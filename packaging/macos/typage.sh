#!/usr/bin/env bash
# Typage pour Mac (puces Apple et Intel, macOS 11 ou plus récent) : dist/Typage-macOS.dmg.
# À lancer sur un Mac, après outils/preparer-reserve.ps1 et outils/licences.ps1. GitHub s'en charge
# (.github/workflows/release.yml).
# Signature « ad hoc », sans compte Apple payant : au premier lancement, macOS demande de passer par
# Réglages ▸ Confidentialité et sécurité ▸ Ouvrir quand même.
set -euo pipefail
RACINE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$RACINE"
export CARGO_HOME="$RACINE/.deps/cargo"
export MACOSX_DEPLOYMENT_TARGET=11.0 # comme LSMinimumSystemVersion dans Info.plist.in
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --offline --locked -p pdfcraft --target aarch64-apple-darwin --target x86_64-apple-darwin

# Un dossier neuf à chaque fois : rien à effacer.
TRAVAIL="$(mktemp -d "$RACINE/target/paquet-mac.XXXXXX")"
APP="$TRAVAIL/dmg/Typage.app"
mkdir -p dist "$APP/Contents/MacOS" "$APP/Contents/Resources/models"
lipo -create -output "$APP/Contents/MacOS/Typage" \
  target/aarch64-apple-darwin/release/pdfcraft target/x86_64-apple-darwin/release/pdfcraft
strip -x "$APP/Contents/MacOS/Typage"
lipo -info "$APP/Contents/MacOS/Typage"

# L'icône, dans toutes les tailles que macOS demande.
ICONES="$TRAVAIL/Typage.iconset"
mkdir -p "$ICONES"
for t in 16 32 128 256 512; do
  sips -z $t $t assets/app-icon/pdfcraft-1024.png --out "$ICONES/icon_${t}x${t}.png" >/dev/null
  sips -z $((t * 2)) $((t * 2)) assets/app-icon/pdfcraft-1024.png --out "$ICONES/icon_${t}x${t}@2x.png" >/dev/null
done
iconutil -c icns -o "$APP/Contents/Resources/Typage.icns" "$ICONES"

cp .deps/models/* "$APP/Contents/Resources/models/"
cp packaging/macos/Credits.rtf LICENSE-MIT LICENSE-APACHE NOTICE ATTRIBUTION.md dist/LICENCES-TIERCES.txt "$APP/Contents/Resources/"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHORT_VERSION@/$VERSION/g" -e "s/@BUILD_SHA@/$(git rev-parse HEAD)/g" \
  packaging/macos/Info.plist.in >"$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
printf 'APPL????' >"$APP/Contents/PkgInfo"
codesign --force --sign - --timestamp=none --entitlements packaging/macos/entitlements.plist "$APP"
codesign --verify --strict --deep --verbose=2 "$APP"

ln -s /Applications "$TRAVAIL/dmg/Applications"
# « create » échoue parfois (disque occupé) sur les machines de GitHub.
for essai in 1 2 3 4 5; do
  hdiutil create -srcfolder "$TRAVAIL/dmg" -volname Typage -fs HFS+ -format UDZO -imagekey zlib-level=9 -ov dist/Typage-macOS.dmg && break
  [[ $essai = 5 ]] && exit 1
  sleep $((essai * 10))
done
ls -lh dist
