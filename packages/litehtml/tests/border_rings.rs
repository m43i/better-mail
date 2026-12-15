//! Every surface pixel of a rounded border box: nothing outside the outer contour or inside the
//! padding edge is painted, and nothing between them is left out, whatever the side widths,
//! radii and orientation.
use litehtml::{pixbuf::PixbufContainer, Color, Document, DrawContext};

const SIZE: u32 = 200;
/// Distance in CSS pixels from either contour within which anti-aliasing may blend.
const EDGE: f32 = 0.75;

/// A border box: content size, side widths (top, right, bottom, left) and corner radii
/// (top left, top right, bottom right, bottom left), each horizontal and vertical.
#[derive(Clone, Copy, Debug)]
struct Case {
    content: (f32, f32),
    widths: [f32; 4],
    radii: Radii,
}

/// The same circular radius at every corner.
fn round(r: f32) -> Radii {
    [(r, r); 4]
}

impl Case {
    /// The same box turned a quarter clockwise.
    fn turned(self) -> Self {
        let [t, r, b, l] = self.widths;
        let [tl, tr, br, bl] = self.radii;
        Case {
            content: (self.content.1, self.content.0),
            widths: [l, t, r, b],
            radii: [bl, tl, tr, br].map(|(x, y)| (y, x)),
        }
    }
}

type Radii = [(f32, f32); 4];

/// CSS's overlapping-curves rule: one factor for every radius.
fn fit(radii: Radii, w: f32, h: f32) -> Radii {
    let [tl, tr, br, bl] = radii;
    let scale = |side: f32, sum: f32| {
        if sum > side && sum > 0. {
            side / sum
        } else {
            1.
        }
    };
    let f = scale(w, tl.0 + tr.0)
        .min(scale(w, bl.0 + br.0))
        .min(scale(h, tl.1 + bl.1))
        .min(scale(h, tr.1 + br.1));
    radii.map(|(x, y)| (x * f, y * f))
}

/// Whether (`px`, `py`) lies inside the rounded rectangle grown by `grow` (negative shrinks).
fn inside(p: (f32, f32), (x, y, w, h): (f32, f32, f32, f32), radii: Radii, grow: f32) -> bool {
    let (x, y, w, h) = (x - grow, y - grow, w + 2. * grow, h + 2. * grow);
    if w <= 0. || h <= 0. || p.0 < x || p.0 > x + w || p.1 < y || p.1 > y + h {
        return false;
    }
    let corners = [
        (x, y, 1., 1.),
        (x + w, y, -1., 1.),
        (x + w, y + h, -1., -1.),
        (x, y + h, 1., -1.),
    ];
    for ((cx, cy, sx, sy), (rx, ry)) in corners.into_iter().zip(radii) {
        if rx <= 0. || ry <= 0. {
            continue;
        }
        let (rx, ry) = ((rx + grow).max(0.), (ry + grow).max(0.));
        let (ox, oy) = (cx + sx * rx, cy + sy * ry);
        let (dx, dy) = ((p.0 - ox) * sx, (p.1 - oy) * sy);
        if dx < 0.
            && dy < 0.
            && (rx <= 0. || ry <= 0. || (dx / rx).powi(2) + (dy / ry).powi(2) > 1.)
        {
            return false;
        }
    }
    true
}

fn check(case: Case, style: &str, scale: f32) {
    let ((cw, ch), [t, r, b, l], [tl, tr, br, bl]) = (case.content, case.widths, case.radii);
    let html = format!(
        "<body style='margin:0'><div style='width:{cw}px;height:{ch}px;border-style:{style};\
         border-width:{t}px {r}px {b}px {l}px;border-color:#ff0000 #0000ff #ff00ff #000000;\
         border-radius:{}px {}px {}px {}px / {}px {}px {}px {}px'></div></body>",
        tl.0, tr.0, br.0, bl.0, tl.1, tr.1, br.1, bl.1
    );
    let mut canvas = PixbufContainer::new_with_scale(SIZE, SIZE, scale);
    canvas.fill(Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    });
    {
        let mut document = Document::from_html(&html, &mut canvas, None, None).unwrap();
        let _ = document.render(SIZE as f32);
        document.draw(DrawContext::default(), 0., 0., None);
    }
    let (w, h) = (cw + l + r, ch + t + b);
    let outer = fit([tl, tr, br, bl], w, h);
    let (iw, ih) = ((w - l - r).max(0.), (h - t - b).max(0.));
    let inset = |(rx, ry): (f32, f32), dx: f32, dy: f32| ((rx - dx).max(0.), (ry - dy).max(0.));
    let inner = fit(
        [
            inset(outer[0], l, t),
            inset(outer[1], r, t),
            inset(outer[2], r, b),
            inset(outer[3], l, b),
        ],
        iw,
        ih,
    );
    let (outer_box, inner_box) = ((0., 0., w, h), (l, t, iw, ih));
    let size = canvas.width();
    let (mut ring_pixels, mut outside_pixels) = (0, 0);
    for sy in 0..canvas.height() {
        for sx in 0..size {
            let p = ((sx as f32 + 0.5) / scale, (sy as f32 + 0.5) / scale);
            // Every border colour has no green; the page is white.
            let green = canvas.pixels()[((sy * size + sx) * 4 + 1) as usize];
            let outside = !inside(p, outer_box, outer, EDGE);
            let padding = inside(p, inner_box, inner, -EDGE);
            let ring = inside(p, outer_box, outer, -EDGE) && !inside(p, inner_box, inner, EDGE);
            assert!(
                !outside || green == 255,
                "{case:?} at {scale}x: paint outside the outer edge at {p:?}"
            );
            assert!(
                !padding || green == 255,
                "{case:?} at {scale}x: paint inside the padding edge at {p:?}"
            );
            // Dashes and dots leave gaps by design.
            assert!(
                !ring || style != "solid" || green < 200,
                "{case:?} at {scale}x: gap in the border at {p:?}"
            );
            ring_pixels += usize::from(ring);
            outside_pixels += usize::from(outside);
        }
    }
    assert!(
        ring_pixels > 0 && outside_pixels > 0,
        "{case:?} at {scale}x: nothing was checked"
    );
}

/// The case and its three quarter turns.
fn check_turns(case: Case) {
    check_turns_in(case, "solid");
}

fn check_turns_in(case: Case, style: &str) {
    let mut case = case;
    for _ in 0..4 {
        for scale in [1., 1.5, 2.] {
            check(case, style, scale);
        }
        case = case.turned();
    }
}

#[test]
fn a_thick_side_on_a_short_box_should_stay_inside_the_outer_edge() {
    check_turns(Case {
        content: (100., 4.),
        widths: [30., 2., 2., 2.],
        radii: round(18.),
    });
}

#[test]
fn a_thick_side_with_thin_neighbours_should_fill_the_ring() {
    check_turns(Case {
        content: (100., 10.),
        widths: [20., 2., 2., 2.],
        radii: round(16.),
    });
}

#[test]
fn a_single_side_should_fill_its_part_of_the_ring() {
    check_turns(Case {
        content: (100., 20.),
        widths: [10., 0., 0., 0.],
        radii: round(12.),
    });
}

#[test]
fn a_radius_larger_than_the_box_should_draw_a_full_ring() {
    check_turns(Case {
        content: (60., 20.),
        widths: [8., 3., 2., 3.],
        radii: round(999.),
    });
}

#[test]
fn a_box_without_content_height_should_draw_only_its_borders() {
    check_turns(Case {
        content: (80., 0.),
        widths: [6., 2., 6., 2.],
        radii: round(20.),
    });
}

#[test]
fn mixed_corner_radii_and_widths_should_fill_the_ring() {
    check_turns(Case {
        content: (100., 30.),
        widths: [4., 1., 8., 2.],
        radii: [(30., 30.), (5., 5.), (0., 0.), (15., 15.)],
    });
}

#[test]
fn dashed_and_dotted_borders_should_stay_inside_the_ring() {
    for style in ["dashed", "dotted"] {
        check_turns_in(
            Case {
                content: (100., 4.),
                widths: [30., 2., 2., 2.],
                radii: round(18.),
            },
            style,
        );
        check_turns_in(
            Case {
                content: (100., 30.),
                widths: [4., 1., 8., 2.],
                radii: [(30., 30.), (5., 5.), (0., 0.), (15., 15.)],
            },
            style,
        );
    }
}

#[test]
fn four_matching_thick_sides_on_a_short_box_should_stay_inside_the_ring() {
    check_turns(Case {
        content: (100., 2.),
        widths: [10.; 4],
        radii: round(40.),
    });
}

#[test]
fn elliptical_corners_should_fill_the_ring() {
    check_turns(Case {
        content: (120., 30.),
        widths: [6., 2., 3., 4.],
        radii: [(60., 20.), (20., 30.), (40., 10.), (10., 25.)],
    });
}
