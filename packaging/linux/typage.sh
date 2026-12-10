#!/usr/bin/env bash
# Typage pour Linux (processeurs Intel et AMD, 64 bits). Fabrique dans dist/ :
#   Typage-Linux.AppImage   un seul fichier, pour toutes les distributions récentes
#   Typage-Linux.deb        pour Debian, Ubuntu, Mint…
# À lancer sur Linux, après outils/preparer-reserve.ps1 et outils/licences.ps1. GitHub s'en charge
# (.github/workflows/release.yml), sur Ubuntu 22.04 : le programme marche sur les systèmes aussi
# récents ou plus récents.
set -euo pipefail
RACINE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$RACINE"
export CARGO_HOME="$RACINE/.deps/cargo"
ID=io.github.amaurywailliez2005.typage
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

cargo build --release --offline --locked -p pdfcraft

# Un dossier neuf à chaque fois : rien à effacer.
TRAVAIL="$(mktemp -d "$RACINE/target/paquet-linux.XXXXXX")"
ARBRE="$TRAVAIL/arbre"
APPDIR="$TRAVAIL/Typage.AppDir"
PROGRAMME="$ARBRE/usr/lib/typage"
mkdir -p dist "$PROGRAMME/models" "$ARBRE/usr/bin" "$ARBRE/usr/share/applications" "$ARBRE/usr/share/icons" "$ARBRE/usr/share/doc/typage"
chmod 755 "$TRAVAIL" "$ARBRE"
install -m755 target/release/pdfcraft "$PROGRAMME/typage"
strip "$PROGRAMME/typage"
# Les modèles de reconnaissance de texte : l'application les cherche à côté d'elle.
install -m644 .deps/models/* "$PROGRAMME/models/"
ln -s ../lib/typage/typage "$ARBRE/usr/bin/typage"
install -m644 packaging/linux/typage.desktop "$ARBRE/usr/share/applications/$ID.desktop"
cp -R assets/app-icon/hicolor "$ARBRE/usr/share/icons/"
find "$ARBRE/usr/share/icons" -name 'ai.storyteller.pdfcraft.*' | while read -r icone; do
  mv "$icone" "$(dirname "$icone")/$ID.${icone##*.}"
done
install -m644 LICENSE-MIT LICENSE-APACHE NOTICE ATTRIBUTION.md dist/LICENCES-TIERCES.txt "$ARBRE/usr/share/doc/typage/"
cp LICENSE-MIT "$ARBRE/usr/share/doc/typage/copyright"

# ---- .AppImage : les outils sont pris à une version fixe et vérifiés -------------------------------
telecharger() { # adresse, empreinte, fichier
  curl --proto '=https' -fsSL -o "$3" "$1"
  printf '%s  %s\n' "$2" "$3" | sha256sum -c -
}
cp -R "$ARBRE" "$APPDIR"
ln -s usr/bin/typage "$APPDIR/AppRun"
cp packaging/linux/typage.desktop "$APPDIR/$ID.desktop"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/$ID.png" "$APPDIR/$ID.png"
ln -s "$ID.png" "$APPDIR/.DirIcon"
telecharger https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
  ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 "$TRAVAIL/appimagetool"
telecharger https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
  2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d "$TRAVAIL/runtime"
chmod 755 "$TRAVAIL/appimagetool"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TRAVAIL/appimagetool" --no-appstream --runtime-file "$TRAVAIL/runtime" \
  "$APPDIR" "$RACINE/dist/Typage-Linux.AppImage"

# ---- .deb ------------------------------------------------------------------------------------------
# Fenêtres, carte graphique et impression sont chargées au lancement : elles sont nommées ici.
mkdir -p "$ARBRE/DEBIAN"
cat >"$ARBRE/DEBIAN/control" <<FIN
Package: typage
Version: $VERSION
Architecture: amd64
Maintainer: Typage <https://github.com/amaurywailliez2005/typage/issues>
Installed-Size: $(du -sk "$ARBRE/usr" | cut -f1)
Section: graphics
Priority: optional
Homepage: https://github.com/amaurywailliez2005/typage
Depends: libc6 (>= 2.35), libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, libvulkan1 | libegl1
Recommends: cups-client, mesa-vulkan-drivers, xdg-desktop-portal
Description: Éditeur de PDF avec annotations Typst
 Lire, annoter, remplir, signer, organiser et modifier des PDF, sans internet.
 Les formules, tableaux et encadrés s'écrivent en Typst.
FIN
install -m755 packaging/linux/postinst.sh "$ARBRE/DEBIAN/postinst"
install -m755 packaging/linux/postinst.sh "$ARBRE/DEBIAN/postrm"
dpkg-deb --build --root-owner-group -Zxz "$ARBRE" dist/Typage-Linux.deb
ls -lh dist
