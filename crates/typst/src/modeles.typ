// Typage : modèles prêts à l'emploi dans les annotations Typst.
// Toujours disponibles, sans import : #warning-box[…], #info-box[…], #code-box[…], etc.
// La couleur du cadre suffit : pas de symbole, pas de titre automatique, pas de fond
// (sauf #code-box). Un titre et un fond pâle peuvent être demandés :
// #warning-box(title: "Mon titre", filled: true)[…]
// Vos propres fonctions (Annotation Typst ▸ Personnaliser) peuvent utiliser pdfbest-callout.
// Original work for Typage, MIT OR Apache-2.0.

#let pdfbest-callout(body, title: none, accent: black, fill: none) = block(
  // No `width: 100%`: the page is as wide as its content, so the box is too.
  fill: fill,
  stroke: (left: 3pt + accent, rest: 0.6pt + accent.lighten(40%)),
  radius: 3pt,
  inset: (x: 8pt, y: 6pt),
  breakable: false,
)[
  #if title != none [
    #text(fill: accent, weight: "bold")[#title]
    #v(2pt, weak: true)
  ]
  #body
]

#let warning-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#c77700"), fill: if filled { rgb("#fff6e5") } else { none })
#let danger-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#c0262d"), fill: if filled { rgb("#fdecec") } else { none })
#let info-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#1f6fb2"), fill: if filled { rgb("#eaf3fb") } else { none })
#let note-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#4b5563"), fill: if filled { rgb("#f3f4f6") } else { none })
#let tip-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#13795b"), fill: if filled { rgb("#e8f6f0") } else { none })
#let success-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#2e7d32"), fill: if filled { rgb("#ebf5ec") } else { none })
#let important-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#7b2cbf"), fill: if filled { rgb("#f4ecfb") } else { none })
#let example-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#0e7490"), fill: if filled { rgb("#e7f5f8") } else { none })
#let definition-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#0e4f5c"), fill: if filled { rgb("#e8f0f2") } else { none })
#let theorem-box(body, title: none, filled: false) = pdfbest-callout(body, title: title, accent: rgb("#1e3a8a"), fill: if filled { rgb("#eef2fb") } else { none })

// Du code, en police à chasse fixe sur fond gris, avec ou sans coloration :
//   #code-box[```python
//   print("bonjour")
//   ```]
// ou, plus court : #code-box(lang: "python", "print(\"bonjour\")")
#let code-box(body, title: none, lang: none) = {
  let inner = if type(body) == str { raw(body, lang: lang, block: true) } else { body }
  show raw: set text(font: "DejaVu Sans Mono", size: 0.92em)
  block(
    fill: rgb("#f6f8fa"),
    stroke: 0.6pt + rgb("#d0d7de"),
    radius: 3pt,
    inset: (x: 8pt, y: 6pt),
    breakable: false,
  )[
    #if title != none [
      #text(fill: rgb("#57606a"), weight: "bold", size: 0.85em)[#title]
      #v(2pt, weak: true)
    ]
    #inner
  ]
}

