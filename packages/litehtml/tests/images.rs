//! Images are drawn into the box litehtml lays out, not at their decoded pixel size.
use litehtml::{pixbuf::PixbufContainer, Color, Document, DrawContext};

/// A 400 x 100 image: red on the left half, blue on the right half.
fn halves() -> Vec<u8> {
    let pixels = image::RgbaImage::from_fn(400, 100, |x, _| {
        if x < 200 {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 255, 255])
        }
    });
    let mut png = Vec::new();
    pixels
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

fn render(html: &str) -> PixbufContainer {
    let mut canvas = PixbufContainer::new_with_scale(200, 60, 2.);
    canvas.load_image_data("halves.png", &halves());
    canvas.fill(Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    });
    {
        let mut document = Document::from_html(html, &mut canvas, None, None).unwrap();
        let _ = document.render(200.);
        document.draw(DrawContext::default(), 0., 0., None);
    }
    canvas
}

fn pixel(canvas: &PixbufContainer, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * canvas.width() + x) * 4) as usize;
    let p = &canvas.pixels()[at..at + 3];
    [p[0], p[1], p[2]]
}

#[test]
fn a_large_image_scales_down_into_its_layout_box() {
    // 100 x 25 CSS pixels at scale 2: a 200 x 50 surface region showing the whole image.
    let canvas = render(r#"<body style="margin:0"><img src="halves.png" width="100"></body>"#);
    assert_eq!(pixel(&canvas, 40, 20), [255, 0, 0]);
    assert_eq!(
        pixel(&canvas, 160, 20),
        [0, 0, 255],
        "right half of the image is visible"
    );
    assert_eq!(
        pixel(&canvas, 260, 20),
        [255, 255, 255],
        "nothing is drawn past the box"
    );
}

#[test]
fn a_background_tile_follows_background_size_and_repeat() {
    let canvas = render(
        r#"<body style="margin:0"><div style="width:200px;height:10px;
        background:url(halves.png) repeat-x;background-size:40px 10px"></div></body>"#,
    );
    // Tiles are 80 device pixels wide: red then blue, repeating across the row.
    assert_eq!(pixel(&canvas, 20, 10), [255, 0, 0]);
    assert_eq!(pixel(&canvas, 60, 10), [0, 0, 255]);
    assert_eq!(pixel(&canvas, 100, 10), [255, 0, 0]);
    assert_eq!(
        pixel(&canvas, 100, 30),
        [255, 255, 255],
        "repeat-x stays in one row"
    );
}
