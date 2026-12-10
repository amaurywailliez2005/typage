hayro-svg 0.7.0 from crates.io (Apache-2.0 OR MIT, Copyright the hayro authors), unchanged except
for src/glyph.rs: the craft-libs hayro-interpret that PDFCraft patches in adds a `Clip` glyph mode,
which this copy treats like invisible text. Typst's SVG export (typst-svg) depends on it.
