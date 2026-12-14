//! Rounded boxes paint their background and border inside the same rounded edge.
use litehtml::{pixbuf::PixbufContainer, Color, Document, DrawContext};

const SCALE: f32 = 2.;
const WHITE: [u8; 3] = [255, 255, 255];
const BORDER: [u8; 3] = [0, 0, 255];
const FILL: [u8; 3] = [0, 255, 0];

fn render(html: &str) -> PixbufContainer {
    let mut canvas = PixbufContainer::new_with_scale(200, 80, SCALE);
    canvas.fill(Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    });
    {
        let page = format!("<body style='margin:0'>{html}</body>");
        let mut document = Document::from_html(&page, &mut canvas, None, None).unwrap();
        let _ = document.render(200.);
        document.draw(DrawContext::default(), 0., 0., None);
    }
    canvas
}

/// The surface pixel at the centre of CSS pixel (`x`, `y`).
fn pixel(canvas: &PixbufContainer, x: u32, y: u32) -> [u8; 3] {
    let (x, y) = ((x as f32 * SCALE) as u32 + 1, (y as f32 * SCALE) as u32 + 1);
    let at = ((y * canvas.width() + x) * 4) as usize;
    let p = &canvas.pixels()[at..at + 3];
    [p[0], p[1], p[2]]
}

#[test]
fn a_rounded_border_should_leave_the_corner_outside_its_curve_unpainted() {
    let canvas = render(
        "<div style='width:100px;height:40px;border:2px solid #0000ff;border-radius:12px'></div>",
    );
    assert_eq!(pixel(&canvas, 0, 0), WHITE);
    assert_eq!(pixel(&canvas, 103, 43), WHITE);
    assert_eq!(pixel(&canvas, 50, 0), BORDER);
}

#[test]
fn a_thick_rounded_border_should_follow_the_curve_of_its_corner() {
    // Ring between the outer 30px curve and the padding edge's 24px curve, both centred
    // at (30, 30): its middle at 45 degrees lies near (10, 10).
    let canvas = render(
        "<div style='width:100px;height:60px;background:#00ff00;border:6px solid #0000ff;border-radius:30px'></div>",
    );
    assert_eq!(pixel(&canvas, 10, 10), BORDER);
    assert_eq!(pixel(&canvas, 3, 3), WHITE);
    assert_eq!(pixel(&canvas, 56, 36), FILL);
}

#[test]
fn each_side_of_a_rounded_border_should_keep_its_own_color() {
    let canvas = render(
        "<div style='width:100px;height:40px;border:4px solid #0000ff;border-bottom-color:#ff0000;border-radius:16px'></div>",
    );
    assert_eq!(pixel(&canvas, 54, 1), BORDER);
    assert_eq!(pixel(&canvas, 54, 46), [255, 0, 0]);
    assert_eq!(pixel(&canvas, 0, 47), WHITE);
}

#[test]
fn overlapping_corner_radii_should_shrink_together() {
    // Left radii 30px and 10px on a 32px tall box scale by 0.8 to 24px and 8px, so the
    // top-left curve still bends away at (2, 10).
    let canvas = render(
        "<div style='width:100px;height:32px;background:#00ff00;border-radius:30px 0 0 10px'></div>",
    );
    assert_eq!(pixel(&canvas, 2, 10), WHITE);
    assert_eq!(pixel(&canvas, 50, 16), FILL);
}
