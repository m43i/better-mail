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

/// Whether the centre of CSS pixel (`x`, `y`) is mostly border blue.
fn is_blue(canvas: &PixbufContainer, x: u32, y: u32) -> bool {
    let [r, g, b] = pixel(canvas, x, y);
    b > 200 && r < 80 && g < 80
}

#[test]
fn a_transparent_side_of_a_rounded_border_should_stay_unpainted() {
    let canvas = render(
        "<div style='width:100px;height:40px;border:4px solid #0000ff;border-bottom-color:transparent;border-radius:12px'></div>",
    );
    assert_eq!(pixel(&canvas, 54, 46), WHITE);
    assert!(is_blue(&canvas, 54, 1));
    assert!(is_blue(&canvas, 1, 24));
}

#[test]
fn a_missing_side_of_a_dashed_rounded_border_should_draw_no_dashes() {
    // Without a bottom border the box ends at y = 44.
    let canvas = render(
        "<div style='width:100px;height:40px;border:4px dashed #0000ff;border-bottom:none;border-radius:12px'></div>",
    );
    assert!((20..88).all(|x| !is_blue(&canvas, x, 43) && !is_blue(&canvas, x, 42)));
    assert!((20..88).any(|x| is_blue(&canvas, x, 1)));
}

#[test]
fn a_single_dashed_side_should_draw_dashes_only_along_that_side() {
    let canvas = render(
        "<div style='width:100px;height:40px;border-top:4px dashed #0000ff;border-radius:12px'></div>",
    );
    assert!((20..88).any(|x| is_blue(&canvas, x, 1)));
    assert!((16..40).all(|y| !is_blue(&canvas, 0, y) && !is_blue(&canvas, 99, y)));
    assert!((20..88).all(|x| !is_blue(&canvas, x, 43)));
}

#[test]
fn each_dashed_side_should_be_stroked_at_its_own_width() {
    // Top and bottom are 2px wide; the 8px sides reach their outer edges, with a dash
    // centred on the middle of each (y = 22 in a 44px tall border box).
    let canvas = render(
        "<div style='width:100px;height:40px;border-style:dashed;border-color:#0000ff;border-width:2px 8px;border-radius:12px'></div>",
    );
    assert!(is_blue(&canvas, 1, 22));
    assert!(is_blue(&canvas, 114, 22));
}

#[test]
fn a_single_thick_side_should_paint_its_whole_width() {
    // A 20px top border on a 10px tall box: the outer box is 30px tall, so the border runs
    // well past the middle of the box.
    let canvas = render(
        "<div style='width:100px;height:10px;border-top:20px solid #0000ff;border-radius:8px'></div>",
    );
    assert!(is_blue(&canvas, 50, 1));
    assert!(is_blue(&canvas, 50, 18));
    assert_eq!(pixel(&canvas, 50, 24), WHITE);
}

#[test]
fn a_thick_top_with_thin_sides_should_paint_the_top_to_its_inner_edge() {
    let canvas = render(
        "<div style='width:100px;height:10px;border:2px solid #0000ff;border-top:20px solid #ff0000;border-bottom:none;border-radius:12px'></div>",
    );
    assert_eq!(pixel(&canvas, 52, 18), [255, 0, 0]);
    assert_eq!(pixel(&canvas, 52, 24), WHITE);
    // The thin sides continue below the top border, down into the bottom corners.
    assert!(is_blue(&canvas, 0, 20));
    assert!(is_blue(&canvas, 102, 20));
}

#[test]
fn a_thick_side_should_keep_its_whole_band_against_a_visible_opposite_side() {
    // 32px tall: the 20px top and the bottom's 16px corners would overlap, but only the
    // corners may give way; the top band stays red to its inner edge.
    let canvas = render(
        "<div style='width:100px;height:10px;border:2px solid #0000ff;border-top:20px solid #ff0000;border-radius:16px'></div>",
    );
    assert_eq!(pixel(&canvas, 52, 18), [255, 0, 0]);
    assert_eq!(pixel(&canvas, 52, 19), [255, 0, 0]);
    assert_eq!(pixel(&canvas, 52, 24), WHITE);
    assert!(is_blue(&canvas, 52, 31));
    assert!(is_blue(&canvas, 1, 21));
    assert!(is_blue(&canvas, 102, 21));
}
