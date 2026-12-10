#!/usr/bin/env bash
# Essaie Typage tel qu'il sera téléchargé : l'installe, ouvre un PDF et garde une image de l'écran
# dans dist/essai. Échoue si le programme ne s'ouvre pas ou se ferme tout seul.
# Appelé par GitHub :  bash packaging/essai.sh linux|mac
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
SYSTEME="$1"
ESSAI="$PWD/dist/essai"
mkdir -p "$ESSAI"
# Le fichier de commande à distance contient un mot de passe : il reste hors du dossier publié.
PRIVE="$(mktemp -d)"
PDF="$PWD/crates/ui-egui/tests/data/form.pdf"

# Le message s'affiche aussi en haut de la page de l'exécution, avec ce que Typage a écrit.
rater() { # nom, raison
  echo "::error::$1 : $2%0A$(tail -c 3000 "$ESSAI/$1.txt" | tr '\n' '~' | sed 's/~/%0A/g')"
  exit 1
}

# nom, puis la commande à lancer
ouvrir() {
  local nom="$1"
  shift
  "$@" --new-window --control "$PRIVE/$nom.json" "$PDF" >"$ESSAI/$nom.txt" 2>&1 &
  local processus=$!
  for _ in $(seq 60); do
    [[ -f "$PRIVE/$nom.json" ]] && break
    sleep 1
  done
  sleep 15
  if [[ "$SYSTEME" = mac ]]; then screencapture -x "$ESSAI/$nom.png" || true; else import -window root "$ESSAI/$nom.png" || rater "$nom" "pas d'image de l'écran"; fi
  cat "$ESSAI/$nom.txt"
  [[ -f "$PRIVE/$nom.json" ]] || rater "$nom" "Typage ne s'est pas ouvert"
  kill -0 "$processus" || rater "$nom" "Typage s'est fermé tout seul"
  kill "$processus"
  wait "$processus" 2>/dev/null || true
  echo "OK : $nom"
}

if [[ "$SYSTEME" = linux ]]; then
  desktop-file-validate packaging/linux/typage.desktop
  sudo apt-get install -y ./dist/Typage-Linux.deb
  Xvfb :99 -screen 0 1600x1000x24 &
  export DISPLAY=:99
  sleep 2
  ouvrir deb typage
  sudo apt-get remove -y typage
  test ! -e /usr/lib/typage/typage
  chmod +x dist/Typage-Linux.AppImage
  ouvrir appimage env APPIMAGE_EXTRACT_AND_RUN=1 ./dist/Typage-Linux.AppImage
else
  DISQUE="$PRIVE/disque"
  mkdir "$DISQUE"
  hdiutil attach -nobrowse -readonly -mountpoint "$DISQUE" dist/Typage-macOS.dmg
  cp -R "$DISQUE/Typage.app" "$PRIVE/Typage.app"
  hdiutil detach "$DISQUE"
  codesign --verify --strict --deep "$PRIVE/Typage.app"
  ouvrir mac "$PRIVE/Typage.app/Contents/MacOS/Typage"
fi
