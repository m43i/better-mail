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
<p>Text that <a href="https://example.org">wraps over several lines, long enough to reach past the end of the first tile</a> and
keep going into the next one so that glyphs straddle the boundary between both tiles.</p>
<table width="100%"><tr><td style="background:#ffcc00;height:90px">Cell</td></tr></table>
<div style="height:150px;background:linear-gradient(#ff0000,#0000ff)"></div>
<div style="position:fixed;top:0;right:0;width:20px;height:20px;background:#00aa00"></div>
</body>"#;

/// Page backgrounds are drawn per tile against the tile's clip.
const GRADIENT_PAGES: [&str; 2] = [
    r#"<body style="margin:0;background:linear-gradient(#ff0000,#0000ff)"><div style="height:400px"></div></body>"#,
    r#"<body style="margin:0;background:radial-gradient(circle,#ffcc00,#003366)"><div style="height:400px"></div></body>"#,
];

fn whole(page: &str, width: u32, scale: f32) -> (Vec<u8>, u32) {
    let mut canvas = PixbufContainer::new_with_scale(width, 1, scale);
    let mut document = OwnedDocument::from_html(page, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(width as f32);
    let height = document.document().height().ceil();
    canvas = document.into_container();
    canvas.resize_with_scale(width, height as u32, scale);
    canvas.set_viewport(width as f32, 800.);
    canvas.fill(WHITE);
    let mut document = OwnedDocument::from_html(page, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(width as f32);
    document.draw(DrawContext::default(), 0., 0., None);
    let canvas = document.container();
    (canvas.pixels().to_vec(), canvas.width())
}

#[test]
fn a_body_background_attribute_should_yield_to_the_senders_stylesheet() {
    for (css, color) in [("", [255, 0, 0]), ("body{background:blue}", [0, 0, 255])] {
        let page = format!("<style>{css}</style><body bgcolor='red'><p>Text</p></body>");
        let (pixels, _) = whole(&page, 120, 1.);
        assert_eq!(pixels[..3], color);
    }
}

#[test]
fn spacing_should_change_both_the_width_and_ink_of_a_label() {
    for scale in [1., 2.] {
        let render = |style: &str| {
            let page = format!("<body style='margin:0;font:20px sans-serif;{style}'><div style='display:inline-block' id='label'>AB CD</div></body>");
            let canvas = PixbufContainer::new_with_scale(200, 50, scale);
            let mut doc = OwnedDocument::from_html(&page, canvas, None, None)
                .ok()
                .unwrap();
            let _ = doc.render(200.);
            let width = doc
                .document()
                .root()
                .unwrap()
                .select_one("#label")
                .unwrap()
                .placement()
                .width;
            doc.draw(DrawContext::default(), 0., 0., None);
            let canvas = doc.container();
            let last = canvas
                .pixels()
                .as_chunks::<4>()
                .0
                .chunks_exact(canvas.width() as usize)
                .filter_map(|row| row.iter().rposition(|pixel| pixel[3] != 0))
                .max()
                .unwrap();
            (width, last as f32 / scale)
        };
        let (width, end) = render("");
        for (style, extra, shift) in [
            ("letter-spacing:0.2em", 20., 16.),
            ("letter-spacing:-1px", -5., -4.),
            ("word-spacing:12px", 12., 12.),
        ] {
            let (spaced, ink) = render(style);
            assert!(
                (spaced - width - extra).abs() <= 1.,
                "{style}: {width} to {spaced}"
            );
            assert!((ink - end - shift).abs() <= 1., "{style}: {end} to {ink}");
        }
    }
}

#[test]
fn a_missing_font_should_use_the_next_family_for_measurement_and_drawing() {
    let render = |families: &str| {
        let html =
            format!("<body style='margin:0;font:20px {families}'>iiii WWWW iiii WWWW</body>");
        whole(&html, 180, 1.).0
    };
    assert!(render("MissingExampleFont, monospace") == render("monospace"));
}

#[test]
fn an_underlined_link_should_have_a_continuous_line_below_each_run() {
    let page = r#"<body style="margin:0;font:16px/24px sans-serif">
        <a href="https://example.org" style="color:black;text-decoration:underline">Read more<br>Read more</a><br>
        <a href="https://example.org" style="color:black;text-decoration:none">Read more</a>
        </body>"#;
    for scale in [1., 1.5, 2.] {
        let (pixels, width) = whole(page, 180, scale);
        let line_height = (24. * scale) as usize;
        let mut lines = [false; 3];
        let rows = pixels.as_chunks::<4>().0.chunks_exact(width as usize);
        for (y, row) in rows.enumerate() {
            // A solid rule below the letters spans both words and the space between them.
            if row
                .split(|pixel| pixel[0] >= 128)
                .any(|run| run.len() as f32 > 50. * scale)
            {
                assert!(y % line_height > line_height * 2 / 3);
                lines[y / line_height] = true;
            }
        }
        assert_eq!(lines, [true, true, false], "scale {scale}");
    }
}

#[test]
fn tiles_drawn_at_an_offset_match_the_whole_page() {
    for page in [PAGE].into_iter().chain(GRADIENT_PAGES) {
        for scale in [1., 1.5, 2., 1.25] {
            compare(page, scale);
        }
    }
}

fn compare(page: &str, scale: f32) {
    let (width, tile_rows) = (300, 64_u32);
    let (expected, stride) = whole(page, width, scale);
    let stride = stride as usize * 4;
    let total_rows = expected.len() / stride;

    let surface = (tile_rows as f32 / scale).ceil() as u32;
    let mut canvas = PixbufContainer::new_with_scale(width, surface, scale);
    canvas.set_viewport(width as f32, 800.);
    let mut document = OwnedDocument::from_html(page, canvas, None, None)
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
        // Gradients may round a channel differently under the tile's translation; seams and
        // restarted backgrounds differ by far more.
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 2))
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

#[test]
fn elements_with_an_attribute_should_come_in_document_order_with_its_value() {
    let page = "<p data-n=one>a</p><table><tr><td data-n='two &amp; three'>b</td></tr></table>";
    let canvas = PixbufContainer::new_with_scale(100, 50, 1.);
    let mut document = OwnedDocument::from_html(page, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(100.);
    let found = document.document().root().unwrap().with_attribute("data-n");
    let found: Vec<_> = found
        .iter()
        .map(|(value, element)| (value.as_str(), element.get_text()))
        .collect();
    assert_eq!(
        found,
        [("one", "a".to_owned()), ("two & three", "b".to_owned())]
    );
}
