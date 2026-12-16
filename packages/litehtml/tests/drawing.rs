//! What the renderer paints: border shades, the open sides of a split box, pictures read only when
//! they show, and text from right to left.
use std::{cell::Cell, rc::Rc};

use litehtml::{pixbuf::PixbufContainer, Color, DrawContext, OwnedDocument, Position};

const WHITE: Color = Color {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};
const WIDTH: u32 = 200;

fn draw(body: &str) -> OwnedDocument<PixbufContainer> {
    let mut canvas = PixbufContainer::new_with_scale(WIDTH, 100, 1.);
    canvas.fill(WHITE);
    let page = format!(
        "<!DOCTYPE html><style>body{{margin:0;font:15px/20px sans-serif}}</style><body>{body}"
    );
    let mut document = OwnedDocument::from_html(&page, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(WIDTH as f32);
    document.draw(DrawContext::default(), 0., 0., None);
    document
}

fn pixel(document: &mut OwnedDocument<PixbufContainer>, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * WIDTH + x) * 4) as usize;
    let canvas = document.container();
    let pixel = &canvas.pixels()[at..at + 3];
    [pixel[0], pixel[1], pixel[2]]
}

fn place(document: &OwnedDocument<PixbufContainer>, selector: &str) -> Position {
    let root = document.document().root().unwrap();
    root.select_one(selector).unwrap().placement()
}

#[test]
fn shaded_borders_should_have_the_shades_of_a_browser() {
    // The top border's outer and inner half, then the bottom border's inner and outer half.
    for (style, color, expected) in [
        ("inset", "#000", [0x545454, 0x545454, 0xa8a8a8, 0xa8a8a8]),
        ("outset", "#000", [0xa8a8a8, 0xa8a8a8, 0x545454, 0x545454]),
        ("groove", "red", [0xab0000, 0xff0000, 0xab0000, 0xff0000]),
        ("ridge", "red", [0xff0000, 0xab0000, 0xff0000, 0xab0000]),
        ("inset", "#808080", [0x2c2c2c, 0x2c2c2c, 0xd4d4d4, 0xd4d4d4]),
        ("inset", "#333", [0x000000, 0x000000, 0x878787, 0x878787]),
        // Light enough already
        (
            "outset",
            "#f0f0f0",
            [0xf0f0f0, 0xf0f0f0, 0x9c9c9c, 0x9c9c9c],
        ),
        // Without a colour of its own
        ("inset", "", [0x9a9a9a, 0x9a9a9a, 0xeeeeee, 0xeeeeee]),
    ] {
        let mut drawn = draw(&format!(
            "<div style='border:4px {style} {color};height:12px'></div>"
        ));
        let found = [0, 3, 16, 19].map(|y| {
            let [r, g, b] = pixel(&mut drawn, 50, y);
            u32::from_be_bytes([0, r, g, b])
        });
        assert_eq!(found, expected, "{style} {color}: {found:06x?}");
    }
}

#[test]
fn a_table_with_the_border_attribute_should_be_shaded_unless_its_borders_collapse() {
    const TABLE: &str = "border=1 cellspacing=0 width=100 height=50><tr><td></table>";
    let mut drawn = draw(&format!("<table {TABLE}"));
    assert_eq!(pixel(&mut drawn, 50, 0), [0xa8; 3], "the table stands out");
    assert_eq!(pixel(&mut drawn, 50, 1), [0x54; 3], "the cell lies deeper");
    let mut drawn = draw(&format!("<table style='border-collapse:collapse' {TABLE}"));
    assert_eq!(pixel(&mut drawn, 50, 0), [0; 3]);
    let mut drawn = draw(&format!("<table bordercolor=red {TABLE}"));
    assert_eq!(pixel(&mut drawn, 50, 0), [255, 0, 0]);
    assert_eq!(pixel(&mut drawn, 50, 1), [255, 0, 0]);
}

#[test]
fn an_inline_box_split_by_a_block_should_stay_open_towards_it() {
    let mut drawn = draw(
        "<span id=a style='border:3px solid red'>\
        <i id=b style='display:inline-block;width:40px;height:10px'></i>\
        <div style='height:10px'></div>\
        <i id=c style='display:inline-block;width:40px;height:10px'></i></span>",
    );
    for (id, left_is_red) in [("#b", true), ("#c", false)] {
        let inside = place(&drawn, id);
        let (y, left, right) = (inside.y as u32 + 5, inside.x, inside.x + inside.width);
        assert_eq!(left, if left_is_red { 3. } else { 0. }, "{id}");
        if left_is_red {
            assert_eq!(pixel(&mut drawn, 1, y), [255, 0, 0]);
        }
        let after = pixel(&mut drawn, right as u32 + 1, y);
        assert_eq!(after == [255, 0, 0], !left_is_red, "{id}");
    }
}

#[test]
fn a_picture_should_be_read_only_when_it_is_drawn() {
    let reads = Rc::new(Cell::new(0));
    let mut canvas = PixbufContainer::new_with_scale(WIDTH, 50, 1.);
    for name in ["near.png", "far.png"] {
        let reads = Rc::clone(&reads);
        canvas.load_image_with(name, 20, 20, move |reader| {
            reads.set(reads.get() + 1);
            reader(1, 1, &[255, 0, 0, 255]);
        });
    }
    let page = "<!DOCTYPE html><body style='margin:0'><img src=near.png style='display:block'>\
        <div style='height:500px'></div><img src=far.png style='display:block'>";
    let mut document = OwnedDocument::from_html(page, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(WIDTH as f32);
    assert_eq!((reads.get(), document.document().height()), (0, 540.));
    let top = Position {
        x: 0.,
        y: 0.,
        width: WIDTH as f32,
        height: 50.,
    };
    document.draw(DrawContext::default(), 0., 0., Some(top));
    assert_eq!(reads.get(), 1);
    assert_eq!(pixel(&mut document, 10, 10), [255, 0, 0]);
}

/// The columns with ink between the first and last one.
fn ink(document: &mut OwnedDocument<PixbufContainer>) -> Option<(usize, usize)> {
    let canvas = document.container();
    let (pixels, _) = canvas.pixels().as_chunks::<4>();
    let width = canvas.width() as usize;
    let rows: Vec<_> = pixels.chunks_exact(width).collect();
    let mut columns = (0..width).filter(|x| rows.iter().any(|row| row[*x][0] < 200));
    let first = columns.next()?;
    Some((first, columns.next_back().unwrap_or(first)))
}

#[test]
fn right_to_left_text_should_be_drawn_at_the_right() {
    for text in ["שלום", "مرحبا"] {
        let (first, last) = ink(&mut draw(&format!("<div dir=rtl>{text}</div>"))).unwrap();
        assert!(first > 120 && last > 190, "{text} is at {first} to {last}");
        let (first, last) = ink(&mut draw(text)).unwrap();
        assert!(first < 10 && last < 80, "{text} is at {first} to {last}");
    }
}

#[test]
fn punctuation_should_follow_a_right_to_left_word_on_its_left() {
    // Arabic mostly comes from another font than the exclamation mark.
    let pixels = |body: &str| draw(body).container().pixels().to_vec();
    let word = pixels("<div dir=rtl>عالم!</div>");
    let difference = |other: Vec<u8>| -> u64 {
        let pairs = word.iter().zip(&other);
        pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum()
    };
    let behind = difference(pixels("<div dir=rtl>عالم<span>!</span></div>"));
    let before = difference(pixels("<div dir=rtl><span>!</span>عالم</div>"));
    assert!(behind < before, "{behind} against {before}");
}

#[test]
fn words_and_numbers_should_run_in_their_own_direction() {
    let order = |body: &str| {
        let document = draw(body);
        let mut ids = ["a", "b", "c"];
        ids.sort_by(|left, right| {
            let root = document.document().root().unwrap();
            let x = |id: &str| {
                let word = root.select_one(&format!("#{id}")).unwrap();
                word.inline_boxes()[0].x
            };
            x(left).total_cmp(&x(right))
        });
        ids.concat()
    };
    for (body, expected) in [
        // English and its number stay together inside Hebrew.
        (
            "<div dir=rtl><i id=a>שלום</i> <i id=b>hello</i> <i id=c>123</i></div>",
            "bca",
        ),
        // A number belongs to the Hebrew before it.
        (
            "<div dir=rtl><i id=a>שלום</i> <i id=b>123</i> <i id=c>עולם</i></div>",
            "cba",
        ),
        (
            "<div><i id=a>hello</i> <i id=b>שלום</i> <i id=c>123</i></div>",
            "acb",
        ),
        (
            "<div><i id=a>hello</i> <i id=b>שלום</i> <i id=c>world</i></div>",
            "abc",
        ),
    ] {
        assert_eq!(order(body), expected, "{body}");
    }
}

#[test]
fn runs_of_spaces_should_show_only_in_preformatted_text() {
    let width = |style: &str, text: &str| {
        let body = format!("<b id=x style='display:inline-block;{style}'>{text}</b>");
        place(&draw(&body), "#x").width
    };
    assert_eq!(width("", "a \n\t  b"), width("", "a b"));
    let space = width("", "a b") - width("", "ab");
    let kept = width("white-space:pre", "a    b") - width("", "ab");
    assert!(
        (kept - 4. * space).abs() < 0.5,
        "{kept} for four spaces of {space}"
    );
}
