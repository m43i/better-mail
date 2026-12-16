//! Percentage heights need a definite containing block, and table cells keep their own height.
use litehtml::{pixbuf::PixbufContainer, OwnedDocument};

/// Lay `body` out on a page with a 200 x 800 viewport.
fn layout(body: &str) -> OwnedDocument<PixbufContainer> {
    let mut png = Vec::new();
    image::RgbaImage::new(400, 100)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let mut canvas = PixbufContainer::new_with_scale(200, 10, 1.);
    canvas.set_viewport(200., 800.);
    canvas.load_image_data("wide.png", &png);
    let page = format!(
        "<!DOCTYPE html><style>body{{margin:0;font:15px/20px sans-serif}}table{{border-spacing:0}}td{{padding:0}}</style><body>{body}</body>"
    );
    let mut document = OwnedDocument::from_html(&page, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(200.);
    document
}

fn page_height(body: &str) -> f32 {
    layout(body).document().height()
}

/// The laid-out width and height of the element with id `x`.
fn size_of_x(body: &str) -> (f32, f32) {
    let document = layout(body);
    let placement = document
        .document()
        .root()
        .unwrap()
        .select_one("#x")
        .unwrap()
        .placement();
    (placement.width, placement.height)
}

#[test]
fn a_percentage_height_in_an_auto_height_parent_should_fit_its_content() {
    for body in [
        r#"<div><div style="height:100%">Text</div></div>"#,
        r#"<div><div style="min-height:100%">Text</div></div>"#,
        r#"<table height="100%"><tr><td>Text</td></tr></table>"#,
        r#"<table><tr><td><div style="height:100%">Text</div></td></tr></table>"#,
        r#"<div style="display:flex;flex-direction:column"><div style="height:100%">Text</div></div>"#,
    ] {
        assert_eq!(page_height(body), 20., "{body}");
    }
}

#[test]
fn newsletter_sections_of_full_height_should_follow_each_other() {
    let section = r#"<div><div style="display:table;width:100%;height:100%"><div style="display:table-cell">
        <div style="height:100%"><div style="box-sizing:border-box;height:100%">Text</div></div></div></div></div>"#;
    assert_eq!(page_height(&section.repeat(3)), 60.);
}

#[test]
fn a_percentage_max_height_in_an_auto_height_parent_should_not_clip() {
    assert_eq!(
        page_height(
            r#"<div><div style="max-height:1%"><div style="height:90px"></div></div></div>"#
        ),
        90.
    );
}

#[test]
fn a_percentage_height_should_resolve_against_a_fixed_height() {
    for (body, expected) in [
        (
            r#"<div style="height:80px"><div id="x" style="height:50%">Text</div></div>"#,
            40.,
        ),
        // Inline content beside a block sits in an anonymous box, which percentages skip.
        (
            r#"<div style="height:80px"><div>Text</div><img id="x" src="wide.png" style="height:50%"></div>"#,
            40.,
        ),
    ] {
        assert_eq!(size_of_x(body).1, expected, "{body}");
    }
}

#[test]
fn an_image_of_full_height_in_an_auto_height_parent_should_keep_its_proportions() {
    assert_eq!(
        size_of_x(r#"<div><img id="x" src="wide.png" style="width:100px;height:100%"></div>"#),
        (100., 25.)
    );
}

#[test]
fn a_flex_item_of_full_height_in_an_auto_height_row_should_stretch_to_the_row() {
    let body = r#"<div style="display:flex"><div id="x" style="height:100%">Text</div><div style="height:70px">Text</div></div>"#;
    assert_eq!(size_of_x(body).1, 70.);
}

#[test]
fn a_table_cell_should_be_at_least_as_tall_as_its_height() {
    for (body, expected) in [
        (r#"<table><tr><td height="24"></td></tr></table>"#, 24.),
        (
            r#"<table><tr><td style="height:24px"></td></tr></table>"#,
            24.,
        ),
        (r#"<table><tr><td height="5">Text</td></tr></table>"#, 20.),
        (
            r#"<table><tr><td style="height:40px;padding:10px 0">Text</td></tr></table>"#,
            60.,
        ),
        (
            r#"<table><tr><td style="height:40px;padding:10px 0;box-sizing:border-box">Text</td></tr></table>"#,
            40.,
        ),
        (
            r#"<table><tr><td rowspan="2" height="90">Text</td><td>Text</td></tr><tr><td>Text</td></tr></table>"#,
            90.,
        ),
    ] {
        assert_eq!(page_height(body), expected, "{body}");
    }
}

#[test]
fn spare_table_height_should_go_to_the_rows_without_a_fixed_cell() {
    let body = r#"<table height="200"><tr><td id="x" height="50">Text</td></tr><tr><td>Text</td></tr></table>"#;
    assert_eq!(size_of_x(body).1, 50.);
}
