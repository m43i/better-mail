# litehtml-sys

Better Mail builds the sources from litehtml-sys 0.2.5. The renderer and Rust API come from litehtml 0.2.6 in `packages/litehtml`. Layout aims to place every box where Chromium does; `packages/litehtml/tests/places.rs` holds the rules with Chromium's numbers. The local changes are marked `Better Mail:` in the sources:

- **Building**: the bundled Gumbo compatibility headers and the target C++ runtime on Windows, UTF-8 sources, portable logical operators, and an instantiated string type for the C stylesheet binding.
- **Intrinsic widths** (`intrinsic_width.cpp`): each box measures its narrowest and widest content once per layout. Upstream rendered content at several widths to find out, which doubled the work at each level of nested tables.
- **Tables** (`table_columns.cpp`, `table_borders.cpp`, `table.cpp`, `render_table.cpp`): column widths from percentages, fixed widths, `<col>`, spanning cells and fixed layout as browsers share them out; row heights, sections and row groups, baselines, and one set of collapsed borders drawn as lines. A cell is at least as tall as its `height`, which upstream ignored.
- **Lines** (`line_box.cpp`, `line_break.cpp`, `render_inline_context.cpp`): line breaks between words by Unicode class, line heights in standards and quirks mode, `vertical-align`, `line-clamp`, list markers inside the text, and right-to-left words.
- **Blocks and floats**: margins collapse as CSS 2.2 says, with the quirks of cells; floats, `clear`, shrink-to-fit widths and `box-sizing` on positioned boxes. A percentage height takes effect only when the containing block's height does not depend on its content; upstream resolved it against what was left of the window, so each full-height newsletter section grew to a whole screen.
- **Flexible boxes**: `gap`, line breaks and positioned children, and items that shrink to their content.
- **Styles**: `calc()`, `min()`, `max()` and `clamp()`, logical properties, width keywords, `initial`, `unset` and `revert`, system colours, lengths without a unit and colours without a hash in quirks mode, inherited letter and word spacing, and font sizes and weights as browsers compute them.
- **Pictures that fit**: `max-width: stretch` on a picture scales both dimensions to the room its container has, and its narrowest width in a table counts as its own width up to a quarter of the window. The desktop's reader sets it on every picture.
- **HTML attributes**: alignment on any block, `cellspacing`, `cellpadding`, `bordercolor`, `hspace`, `vspace`, `clear`, `nowrap` and the attributes of `<hr>`, `<col>` and `<body>`. They yield to the sender's CSS.
- **Speed**: elements share computed styles until one changes them, the browser's own stylesheet is parsed once per thread, equal `style` attributes are parsed once per letter, and a run of spaces is one element unless the letter has preformatted text.
- When the corner radii along a side add up to more than the side, every radius shrinks by the same factor, as CSS specifies; upstream scaled each corner on its own.
- `fallback_extent` in the container tells how far a word in a stand-in font reaches above and below its line, and `lh_element_visit_attribute` visits elements by attribute.

[![crates.io](https://img.shields.io/crates/v/litehtml-sys.svg)](https://crates.io/crates/litehtml-sys)

Raw FFI bindings for [litehtml](https://github.com/litehtml/litehtml) — a lightweight C++ HTML/CSS rendering engine.

This crate provides auto-generated bindings via `bindgen` through a C wrapper (litehtml is C++). For a safe Rust API, use the [`litehtml`](https://crates.io/crates/litehtml) crate instead.

## Features

- **`vendored`** (default) — compile litehtml from bundled source
- Disable to link against a system-installed litehtml (set `LITEHTML_DIR` or ensure headers/lib are on the search path)

## Requirements

C++17 compiler and `clang` (for bindgen).
