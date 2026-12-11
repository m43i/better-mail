//! A laid-out document drawn a tile at a time matches the same document drawn whole.
use litehtml::{pixbuf::PixbufContainer, Color, DrawContext, OwnedDocument, Position};

const WHITE: Color = Color {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};

const PAGE: &str = r#"<body style="margin:0;font:15px sans-serif;background:#f4f1e8">
<div style="background:#3300ff;color:white;height:70px;padding:8px">Banner across the first tile edge</div>
<p>Text that wraps over several lines, long enough to reach past the end of the first tile and
keep going into the next one so that glyphs straddle the boundary between both tiles.</p>
<table width="100%"><tr><td style="background:#ffcc00;height:90px">Cell</td></tr></table>
<div style="height:150px;background:linear-gradient(#ff0000,#0000ff)"></div>
<div style="position:fixed;top:0;right:0;width:20px;height:20px;background:#00aa00"></div>
</body>"#;

fn whole(width: u32, scale: f32) -> (Vec<u8>, u32) {
    let mut canvas = PixbufContainer::new_with_scale(width, 1, scale);
    let mut document = OwnedDocument::from_html(PAGE, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(width as f32);
    let height = document.document().height().ceil();
    canvas = document.into_container();
    canvas.resize_with_scale(width, height as u32, scale);
    canvas.set_viewport(width as f32, 800.);
    canvas.fill(WHITE);
    let mut document = OwnedDocument::from_html(PAGE, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(width as f32);
    document.draw(DrawContext::default(), 0., 0., None);
    let canvas = document.container();
    (canvas.pixels().to_vec(), canvas.width())
}

#[test]
fn tiles_drawn_at_an_offset_match_the_whole_page() {
    for scale in [1., 1.5, 2., 1.25] {
        compare(scale);
    }
}

fn compare(scale: f32) {
    let (width, tile_rows) = (300, 64_u32);
    let (expected, stride) = whole(width, scale);
    let stride = stride as usize * 4;
    let total_rows = expected.len() / stride;

    let surface = (tile_rows as f32 / scale).ceil() as u32;
    let mut canvas = PixbufContainer::new_with_scale(width, surface, scale);
    canvas.set_viewport(width as f32, 800.);
    let mut document = OwnedDocument::from_html(PAGE, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(width as f32);
    let height = document.document().height().ceil();
    let mut tiled = Vec::new();
    for top in (0..total_rows).step_by(tile_rows as usize) {
        let rows = (total_rows - top).min(tile_rows as usize);
        document.container().set_origin(top as u32);
        document.container().fill(WHITE);
        // Whole CSS pixels covering the tile, as the reader draws it.
        let from = (top as f32 / scale).floor();
        let to = ((top + tile_rows as usize) as f32 / scale)
            .ceil()
            .min(height);
        let clip = Position {
            x: 0.,
            y: from,
            width: width as f32,
            height: to - from,
        };
        document.draw(DrawContext::default(), 0., 0., Some(clip));
        tiled.extend_from_slice(&document.container().pixels()[..rows * stride]);
    }
    assert!(
        total_rows > 2 * tile_rows as usize,
        "page shorter than three tiles"
    );
    let differing = expected
        .chunks(4)
        .zip(tiled.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differing, 0,
        "{differing} pixels differ between tiled and whole drawing at {scale}"
    );
}

#[test]
fn an_owned_document_returns_its_container() {
    let canvas = PixbufContainer::new_with_scale(120, 10, 1.5);
    let document = OwnedDocument::from_html("<p>Hi</p>", canvas, None, None)
        .ok()
        .unwrap();
    assert_eq!(document.into_container().scale_factor(), 1.5);
}
