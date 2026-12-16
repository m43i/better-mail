# litehtml

Better Mail builds the sources from litehtml 0.2.6 (MIT, https://github.com/franzos/litehtml-rs). The local changes include the following improvements.

- Font lists resolve to the first installed or generic family for both layout and painting. Letter spacing is part of the text shaping attributes and the width cache key.
- The pixbuf renderer draws solid underlines, overlines and strike-throughs in the computed decoration color, including across spaces.
- Containers on one thread share a font database, glyph cache and word-width cache instead of scanning system fonts and reshaping every word per document.
- A clip mask is built once per clip stack, rectangular clips fill only their area, and `PixbufContainer::fill` paints an opaque page so the output needs no compositing pass.
- Images draw into the box litehtml lays out (an `<img>` content box or a background tile after `background-size` and `background-position`), repeat per `background-repeat`, and follow rounded corners. Upstream drew decoded pixels at their natural size, which cropped any image scaled down by its markup.
- `Document::container_mut` and `DocumentContainer::as_any_mut` let a caller grow the surface of a laid-out document instead of parsing it again.
- `OwnedDocument` owns its container, so a laid-out document can be kept and drawn again a tile at a time without parsing or laying it out again. `PixbufContainer::set_origin` shifts drawing by whole physical rows after scaling, and `set_viewport` gives layout a viewport independent of the surface.
- Fonts are chosen by weight and style among the installed faces, thickened or slanted when a family lacks one, and kerned as browsers do. `pixbuf/fallback.rs` finds the fonts for letters a font lacks in fontconfig's order.
- Right-to-left words are drawn where they are placed, with their letters in order when they come from several fonts.
- `PixbufContainer::load_image_with` takes a picture's size and a function that lends its pixels when it is drawn, so one out of view is never decoded. Pictures are scaled once per size and shared by the tiles that show them.
- Flat boxes and square borders fill whole surface pixels without the path rasteriser, so they meet without seams. `inset`, `outset`, `groove` and `ridge` have a browser's shades.
- `Element::with_attribute` finds every element with an attribute in one pass.
- Gradients are built in document coordinates; upstream applied the surface transform to them twice.
- A rounded box draws its border as the ring between the rounded border edge and the padding edge (each radius less the adjoining border width). Four identical sides paint the ring at once; otherwise each visible side paints its own part of the ring, split at each corner along the line from the outer corner through the padding-edge corner (as browsers do), at its own width, with dashes or dots centred on its straight part. Transparent and missing sides paint nothing. Upstream drew straight side rectangles that left square corners around a rounded background. Radii are fitted to the box with one factor for all corners, as CSS does.

# litehtml

[![crates.io](https://img.shields.io/crates/v/litehtml.svg)](https://crates.io/crates/litehtml)

Safe Rust bindings for [litehtml](https://github.com/litehtml/litehtml) — a lightweight HTML/CSS rendering engine.

## Features

- **`vendored`** (default) — compile litehtml from bundled source
- **`pixbuf`** — CPU-based pixel buffer rendering via `tiny-skia` and `cosmic-text`
- **`html`** — encoding detection, sanitization, URI resolution, legacy attribute preprocessing
- **`email`** — email-specific defaults on top of `html`

## Quick start

```rust
use litehtml::html::prepare_html;

let prepared = prepare_html(raw_bytes, None, None);
// prepared.html — sanitized UTF-8 HTML
// prepared.images — resolved data:/cid: images
```

See the [repository](https://github.com/franzos/litehtml-rs) for full documentation and examples.
