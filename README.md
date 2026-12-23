<p align="center"><img src="assets/brand/pdf_best-mark.svg" width="96" height="96" alt="Logo Typage"></p>

<h1 align="center">Typage</h1>

<p align="center">Éditeur de PDF de bureau, local et gratuit, écrit en Rust. Il marche sans internet ;<br>
seule la recherche de mises à jour s’en sert, et elle se coupe dans les préférences.<br>
Annotations en <b>Typst</b> : formules, tableaux, encadrés, dessinés en vectoriel.</p>

## Installer

### Windows 10 ou 11 (64 bits)

Téléchargez
**[Typage-Setup.exe](https://github.com/amaurywailliez2005/typage/releases/latest/download/Typage-Setup.exe)**
et ouvrez-le. Aucun droit d'administrateur n'est nécessaire.

Windows peut afficher « Windows a protégé votre ordinateur », parce que le programme n'a pas de
signature payante : cliquez sur **Informations complémentaires**, puis **Exécuter quand même**.

Pour le retirer : Paramètres ▸ Applications installées ▸ Typage. Les réglages et les PDF restent.

### Mac (macOS 11 ou plus récent, puces Apple et Intel)

Téléchargez **[Typage-macOS.dmg](https://github.com/amaurywailliez2005/typage/releases/latest/download/Typage-macOS.dmg)**, ouvrez-le et glissez Typage dans **Applications**.

Au premier lancement, macOS refuse d'ouvrir Typage, parce qu'il n'a pas de signature Apple payante.
Fermez le message, puis allez dans **Réglages Système ▸ Confidentialité et sécurité** et cliquez sur
**Ouvrir quand même**. C'est à faire une seule fois.

### Linux (64 bits, Intel ou AMD)

- Ubuntu 22.04, Debian 12, Mint 21 ou plus récents : **[Typage-Linux.deb](https://github.com/amaurywailliez2005/typage/releases/latest/download/Typage-Linux.deb)**,
  à ouvrir avec le gestionnaire de logiciels ou `sudo apt install ./Typage-Linux.deb`.
- Autres distributions : **[Typage-Linux.AppImage](https://github.com/amaurywailliez2005/typage/releases/latest/download/Typage-Linux.AppImage)**. Rendez le fichier
  exécutable (clic droit ▸ Propriétés), puis ouvrez-le.

Sur Mac et Linux, Typage annonce les nouvelles versions et ouvre la page de téléchargement ; il ne
les installe pas lui-même comme sur Windows. Ces deux versions n'ont été essayées que sur les
machines de GitHub : signalez ce qui ne va pas dans les
[Issues](https://github.com/amaurywailliez2005/typage/issues).

## D'où vient le code

Typage est une copie indépendante (« fork ») de **PDFCraft v0.22.0**
(<https://github.com/storytold/pdfcraft>, tag `v0.22.0`, commit `ac140f8`), sous licence
**MIT OU Apache-2.0** au choix. Le premier commit de ce dépôt est ce code, sans aucune modification ;
chaque changement fait ensuite est visible dans l'historique.

- Les mentions de licence et d'auteurs sont gardées : [LICENSE-MIT](LICENSE-MIT),
  [LICENSE-APACHE](LICENSE-APACHE), [NOTICE](NOTICE), [ATTRIBUTION.md](ATTRIBUTION.md).
- Le nom et les logos **ArtCraft** sont des marques qui ne sont pas libres : ils ont été retirés
  (dossier `docs/brand/`, bouton Discord, liens vers les sites ArtCraft). Typage a son propre nom
  et son propre logo ([assets/brand/pdf_best-mark.svg](assets/brand/pdf_best-mark.svg)).
- Les noms internes du code (`pdfcraft-cos`, `pdfcraft-engine`…) sont gardés tels quels, pour ne pas
  risquer de casser quoi que ce soit ; l'utilisateur voit « Typage » partout.
- La **mise à jour automatique** ne propose que les versions de Typage, jamais celles de PDFCraft.
- Typage s'appelait d'abord « Pdf_best ». Le dossier du projet et les dossiers où le programme
  range ses réglages (`%LOCALAPPDATA%\Pdf_best`, `%APPDATA%\Pdf_best`) gardent ce nom, pour que
  réglages, raccourcis, couleurs et modèles soient conservés.
- Le document d'origine de PDFCraft (liste détaillée des fonctions) est gardé dans
  [docs/README-PDFCraft-origine.md](docs/README-PDFCraft-origine.md).

## Annotations Typst

1. Ouvrez un PDF, puis **Commenter ▸ Annotation Typst** (ou cherchez « Typst » dans la palette
   de commandes).
2. Cliquez sur la page à l'endroit voulu : la fenêtre Typst s'ouvre.
3. Écrivez le code (par exemple `$ a^2 + b^2 = c^2 $`). L'aperçu se met à jour pendant la frappe ;
   les erreurs s'affichent avec leur numéro de ligne.
4. **Valider** (ou Entrée ; Maj+Entrée passe à la ligne) : le dessin est posé sur la page comme un vrai tampon PDF, visible
   dans tous les lecteurs. Le code reste caché dans l'annotation.

Ensuite : **double-clic** sur l'annotation (ou clic droit ▸ **Modifier le code Typst…**) pour
changer son code, clic droit ▸ **Exporter en SVG…** pour l'enregistrer en SVG. Avec l'outil
Sélection, on la déplace, l’agrandit ou la supprime comme un tampon. Les poignées des **coins**,
du **haut** et du **bas** agrandissent tout (texte compris) en gardant les proportions. Les
poignées de **gauche** et de **droite** changent seulement la largeur : le texte garde sa taille
et passe à la ligne tout seul quand on lâche, la hauteur suit. Modifier le code garde cette largeur.

Le bouton **Sans fond** insère du texte simple, sans cadre. Les encadrés n’ont pas de fond
coloré par défaut (seulement un trait de couleur) ; `filled: true` leur en donne un. Le code
(`#code-box`) garde son fond gris.

Encadrés prêts à l'emploi, sans import, reconnaissables à leur couleur (pas de symbole ni de
titre automatique) : `#warning-box[…]`, `#danger-box[…]`, `#info-box[…]`, `#note-box[…]`,
`#tip-box[…]`, `#success-box[…]`, `#important-box[…]`, `#example-box[…]`,
`#definition-box[…]`, `#theorem-box[…]`, avec un titre si on veut :
`#warning-box(title: "Mon titre")[$x != 0$]`. Pour du code informatique, `#code-box[…]`
(police à chasse fixe, coloration avec ```` ```python … ``` ````). Leur définition est dans
[crates/typst/src/modeles.typ](crates/typst/src/modeles.typ).

**Personnaliser…** (dans la fenêtre Typst) :
- **Couleurs des encadrés** : un nuancier par encadré (avertissement, danger, info…) ; **Par défaut**
  remet sa couleur d’origine. Le trait, le titre et le fond pâle (`filled: true`) prennent la couleur.
- **Mes fonctions Typst** : vos propres fonctions, disponibles dans toutes les annotations. Une
  fonction qui porte le nom d’un encadré le remplace.

Couleurs et fonctions sont gardées avec les réglages du programme. Les annotations déjà posées
gardent leur dessin ; elles prennent les nouvelles couleurs quand on modifie leur code.

**Mes modèles** : **Enregistrer comme modèle…** garde le code écrit sous un nom ; la liste
**Mes modèles** le réinsère en un clic (× pour en retirer un).

**Symboles et formules** (sous les boutons d’insertion) : lettres grecques, ≤, ≠, →, ∞… et des
morceaux de formule (fraction, racine, intégrale, somme, limite, vecteur, matrice, système…),
mis là où se trouve le curseur. Hors d’une formule, un morceau de formule est mis entre `$`.

Raccourcis clavier : **Aide ▸ Raccourcis clavier**. Chaque fonction peut recevoir le raccourci
de votre choix (cliquez sur le raccourci, puis appuyez sur les nouvelles touches, ensemble ou
l’une après l’autre : Ctrl, puis T, donne Ctrl+T) ; **Par défaut**
et **Tout remettre par défaut** reviennent aux raccourcis d'origine.

Typst est intégré au programme (version 0.15.1, avec ses polices) : aucun paquet n'est
téléchargé, aucun fichier n'est lu. Les paquets `@preview/…` ne sont donc pas disponibles.

En ligne de commande : outils `typst_add`, `typst_edit`, `typst_wrap`, `typst_source` et `typst_svg` de
`pdfcraft-cli run`.

## Modifier un PDF : choisir ce qu’on sélectionne

Dans **Modifier un PDF**, des cases à cocher choisissent ce que prennent le clic, le rectangle
et **Tout sélectionner**, chacune à part : **Texte**, **Images** (cochées par défaut),
**Lignes et fonds** (traits, cadres et fonds de la page) et **Commentaires et annotations Typst**.
Tout ce qui est sélectionné se déplace ensemble, d’un seul glissement, et s’annule en une fois.
Les traits et fonds se prennent avec le rectangle, Maj+clic ou Tout sélectionner, pas avec un
simple clic. Si un déplacement est refusé, le message en donne la raison.

Le vérificateur d'accessibilité est mis de côté pour le moment (les outils de balisage restent).

## Construire sans internet (robuste dans le temps)

Toutes les pièces nécessaires sont gardées **dans le projet**, pour que la construction ne dépende
d'aucun site extérieur :

| Quoi | Où |
|---|---|
| Version de Rust figée (1.100.1) | [rust-toolchain.toml](rust-toolchain.toml) |
| Versions exactes de toutes les bibliothèques | `Cargo.lock` |
| Code source de toutes les bibliothèques (≈ 830, 2,5 Go) | `.deps/cargo/` (hors git) |
| Traductions de l'interface (dont français et allemand) | [i18n/](i18n/) |

Une seule fois, avec internet (si `.deps/` n'existe pas encore) :

```powershell
.\outils\preparer-reserve.ps1
```

Ensuite, à chaque fois, même sans internet :

```powershell
.\outils\construire.ps1
```

Le programme est alors dans `dist\Typage.exe`. Conseil : gardez une copie du dossier `.deps\` sur
un disque externe.

## Publier une nouvelle version

Les Typage installés regardent au démarrage s'il existe une version plus récente dans les
[versions publiées](https://github.com/amaurywailliez2005/typage/releases), et proposent de
l'installer. Rien n'est installé sans accord, et les modifications non enregistrées sont demandées avant.

1. Envoyer le travail sur GitHub, puis poser une étiquette : `git tag v1.1.0` et
   `git push origin v1.1.0`.
2. GitHub construit Typage pour Windows, Mac et Linux (une à deux heures) et prépare une version « brouillon ».
3. Relire le brouillon sur la page des versions, écrire les nouveautés, cliquer sur **Publish release**.

Sur l'ordinateur, sans GitHub : `.\outils\version.ps1 1.1.0`, puis `.\outils\construire.ps1 -Final`,
puis `.\outils\installateur.ps1` ; le résultat est `dist\Typage-Setup.exe`.

## Licence

MIT OU Apache-2.0, au choix, comme PDFCraft. Copyright (c) 2026 ArtCraft Team et les contributeurs
de PdfCraft pour le code d'origine ; les ajouts de Typage sont sous la même licence.
