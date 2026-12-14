# litehtml-sys

Better Mail builds the sources from litehtml-sys 0.2.5. The local changes apply the computed table maximum width during column sizing, honor legacy HTML alignment for nested tables and other blocks, use the bundled Gumbo compatibility headers and the target C++ runtime on Windows, compile the C++ renderer as UTF-8 on Windows, use portable logical operators in style parsing, and pass an instantiated string type to the C stylesheet binding. The reader’s zero table spacing and cell padding defaults yield to HTML attributes, which in turn yield to sender CSS. Cells use the nearest table’s padding. The renderer handles body background colors at HTML attribute priority. The CSS engine resolves inherited letter and word spacing, adds word spacing to space runs and passes letter spacing to the shaper. Text runs round both edges so adjacent decorations meet, and `text-decoration: none` sets no line flags. When the corner radii along a side add up to more than the side, every radius shrinks by the same factor, as CSS specifies; upstream scaled each corner on its own. The renderer and Rust API come from litehtml 0.2.6 in `packages/litehtml`.

[![crates.io](https://img.shields.io/crates/v/litehtml-sys.svg)](https://crates.io/crates/litehtml-sys)

Raw FFI bindings for [litehtml](https://github.com/litehtml/litehtml) — a lightweight C++ HTML/CSS rendering engine.

This crate provides auto-generated bindings via `bindgen` through a C wrapper (litehtml is C++). For a safe Rust API, use the [`litehtml`](https://crates.io/crates/litehtml) crate instead.

## Features

- **`vendored`** (default) — compile litehtml from bundled source
- Disable to link against a system-installed litehtml (set `LITEHTML_DIR` or ensure headers/lib are on the search path)

## Requirements

C++17 compiler and `clang` (for bindgen).
