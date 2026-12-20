//! Where the boxes of a page go, as browsers place them. The numbers are Chromium's, for pages that
//! look the same in any font.
use litehtml::{pixbuf::PixbufContainer, OwnedDocument};

/// Chromium places boxes on 64ths of a pixel.
const TOLERANCE: f32 = 0.04;

/// What a page starts with: the doctype decides which rules browsers apply.
const STANDARD: &str = "<!DOCTYPE html>";
const QUIRKY: &str = "";

/// The place of an element's content by its id: left, top, width and height.
type Place = (&'static str, [f32; 4]);

/// Lay `body` out 500 pixels wide and compare where its elements went.
#[track_caller]
fn assert_places(doctype: &str, body: &str, expected: &[Place]) {
    let mut canvas = PixbufContainer::new_with_scale(500, 10, 1.);
    canvas.set_viewport(500., 800.);
    canvas.load_image_with("wide.png", 400, 100, |_| {});
    let page = format!(
        "{doctype}<style>body{{margin:0;font:15px/20px sans-serif}}\
        .w{{display:inline-block;vertical-align:top}}</style><body>{body}"
    );
    let mut document = OwnedDocument::from_html(&page, canvas, None, None)
        .ok()
        .unwrap();
    let _ = document.render(500.);
    let root = document.document().root().unwrap();
    for (id, place) in expected {
        let found = root.select_one(&format!("#{id}")).unwrap().placement();
        let found = [found.x, found.y, found.width, found.height];
        assert!(
            found
                .iter()
                .zip(place)
                .all(|(a, b)| (a - b).abs() <= TOLERANCE),
            "{id} is at {found:?} instead of {place:?} in {body}"
        );
    }
}

// Tables

#[test]
fn a_table_should_have_the_spacing_and_padding_of_a_browser() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t><tr><td id=a><i class=w style="width:50px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:30px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 90., 26.]),
            ("a", [3., 3., 50., 20.]),
            ("b", [57., 3., 30., 20.]),
        ],
    );
}

#[test]
fn table_attributes_should_yield_to_css() {
    assert_places(
        STANDARD,
        &[
            r#"<style>td{padding:5px}</style><table id=t cellspacing=8 cellpadding=12><tr><td id=a>"#,
            r#"<i class=w style="width:50px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 76., 46.]),
            ("a", [13., 13., 50., 20.]),
        ],
    );
}

#[test]
fn columns_should_share_the_spare_width_by_their_content() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=0><tr><td id=a>"#,
            r#"<i class=w style="width:50px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:100px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 20.]),
            ("a", [0., 0., 100., 20.]),
            ("b", [100., 0., 200., 20.]),
        ],
    );
}

#[test]
fn columns_should_shrink_between_their_narrowest_and_widest_content() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=200 cellspacing=0 cellpadding=0 style="font-size:0"><tr><td id=a>"#,
            r#"<i class=w style="width:60px;height:10px"></i> <i class=w style="width:60px;height:10px"></i> <i class=w style="width:60px;height:10px"></i>"#,
            r#"<td id=b>"#,
            r#"<i class=w style="width:40px;height:10px"></i> <i class=w style="width:40px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 200., 40.]),
            ("a", [0., 0., 135., 40.]),
            ("b", [135., 0., 65., 40.]),
        ],
    );
}

#[test]
fn a_percentage_column_should_take_its_share_and_leave_the_rest() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=0><tr><td id=a width="30%">"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=c>"#,
            r#"<i class=w style="width:40px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 20.]),
            ("a", [0., 0., 90., 20.]),
            ("b", [90., 0., 70., 20.]),
            ("c", [160., 0., 140., 20.]),
        ],
    );
    assert_places(
        STANDARD,
        &[
            r#"<table id=t cellspacing=0 cellpadding=0><tr><td id=a width="20%">"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:40px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 100., 20.]),
            ("a", [0., 0., 20., 20.]),
            ("b", [20., 0., 80., 20.]),
        ],
    );
}

#[test]
fn percentages_over_a_hundred_should_leave_the_last_columns_their_content() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=0><tr><td id=a width="60%">"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=b width="60%">"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=c width="20%">"#,
            r#"<i class=w style="width:20px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 20.]),
            ("a", [0., 0., 167.69, 20.]),
            ("b", [167.69, 0., 112.3, 20.]),
            ("c", [279.98, 0., 20.02, 20.]),
        ],
    );
}

#[test]
fn a_cell_width_should_hold_unless_the_content_needs_more() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=0><tr><td id=a width=100>"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:20px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 20.]),
            ("a", [0., 0., 100., 20.]),
            ("b", [100., 0., 200., 20.]),
        ],
    );
    assert_places(
        STANDARD,
        &[
            r#"<table id=t cellspacing=0 cellpadding=0><tr><td id=a width=40>"#,
            r#"<i class=w style="width:90px;height:10px"></i><td id=b width=40>"#,
            r#"<i class=w style="width:20px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 130., 20.]),
            ("a", [0., 0., 90., 20.]),
            ("b", [90., 0., 40., 20.]),
        ],
    );
}

#[test]
fn a_spanning_cell_should_widen_the_columns_below_it() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t cellspacing=0 cellpadding=0><tr><td id=a colspan=2>"#,
            r#"<i class=w style="width:200px;height:10px"></i><tr><td id=b>"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=c>"#,
            r#"<i class=w style="width:60px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 200., 40.]),
            ("a", [0., 0., 200., 20.]),
            ("b", [0., 20., 50., 20.]),
            ("c", [50., 20., 150., 20.]),
        ],
    );
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=0><tr><td id=a colspan=2 width=200>"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=d>"#,
            r#"<i class=w style="width:10px;height:10px"></i><tr><td id=b width=50>"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=c>"#,
            r#"<i class=w style="width:60px;height:10px"></i><td>"#,
            r#"<i class=w style="width:10px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 40.]),
            ("a", [0., 0., 284.38, 20.]),
            ("d", [284.38, 0., 15.62, 20.]),
            ("b", [0., 20., 50., 20.]),
            ("c", [50., 20., 234.38, 20.]),
        ],
    );
}

#[test]
fn a_fixed_table_should_take_its_columns_from_the_first_row() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=0 style="table-layout:fixed"><tr>"#,
            r#"<td id=a width=50><i class=w style="width:20px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=c>"#,
            r#"<i class=w style="width:20px;height:10px"></i><tr><td>"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=d>"#,
            r#"<i class=w style="width:150px;height:10px"></i><td>"#,
            r#"<i class=w style="width:20px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 40.]),
            ("a", [0., 0., 50., 20.]),
            ("b", [50., 0., 125., 20.]),
            ("c", [175., 0., 125., 20.]),
            ("d", [50., 20., 125., 20.]),
        ],
    );
}

#[test]
fn fixed_percentages_over_a_hundred_should_shrink_evenly() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=0 style="table-layout:fixed"><tr>"#,
            r#"<td id=a width="80%"><i class=w style="width:20px;height:10px"></i><td id=b width="80%">"#,
            r#"<i class=w style="width:20px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 20.]),
            ("a", [0., 0., 150., 20.]),
            ("b", [150., 0., 150., 20.]),
        ],
    );
}

#[test]
fn column_elements_should_set_the_width_of_their_columns() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=0><colgroup><col width=80><col></colgroup>"#,
            r#"<tr><td id=a><i class=w style="width:20px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:20px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 20.]),
            ("a", [0., 0., 80., 20.]),
            ("b", [80., 0., 220., 20.]),
        ],
    );
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=0><col span=2 style="width:60px"><col>"#,
            r#"<tr><td id=a><i class=w style="width:20px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=c>"#,
            r#"<i class=w style="width:20px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 20.]),
            ("a", [0., 0., 60., 20.]),
            ("b", [60., 0., 60., 20.]),
            ("c", [120., 0., 180., 20.]),
        ],
    );
}

#[test]
fn a_minimum_width_should_beat_a_maximum_width_in_a_cell() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t cellspacing=0 cellpadding=0><tr>"#,
            r#"<td id=a style="min-width:120px;max-width:60px">"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:20px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 140., 20.]),
            ("a", [0., 0., 120., 20.]),
            ("b", [120., 0., 20., 20.]),
        ],
    );
}

#[test]
fn a_nested_table_should_fit_its_cell() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t width=300 cellspacing=0 cellpadding=10><tr><td id=a>"#,
            r#"<table id=u width="100%" cellspacing=0 cellpadding=0><tr><td id=b>"#,
            r#"<i class=w style="width:30px;height:10px"></i><td id=c>"#,
            r#"<i class=w style="width:30px;height:10px"></i></table><td id=d>"#,
            r#"<i class=w style="width:40px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 300., 40.]),
            ("a", [10., 10., 151.42, 20.]),
            ("u", [10., 10., 151.42, 20.]),
            ("b", [10., 10., 75.7, 20.]),
            ("c", [85.7, 10., 75.72, 20.]),
            ("d", [181.42, 10., 108.58, 20.]),
        ],
    );
}

#[test]
fn a_spanning_row_should_share_its_extra_height() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t cellspacing=0 cellpadding=0><tr><td rowspan=2 id=a>"#,
            r#"<i class=w style="width:20px;height:100px"></i><td id=b>"#,
            r#"<i class=w style="width:20px;height:20px"></i><tr><td id=c>"#,
            r#"<i class=w style="width:20px;height:20px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 40., 100.]),
            ("a", [0., 0., 20., 100.]),
            ("b", [20., 0., 20., 50.]),
            ("c", [20., 50., 20., 50.]),
        ],
    );
}

#[test]
fn cells_should_align_their_content_in_the_row() {
    assert_places(
        STANDARD,
        &[
            r#"<table cellspacing=0 cellpadding=0><tr><td>"#,
            r#"<i class=w style="width:20px;height:100px"></i><td valign=top><div id=a>"#,
            r#"<i class=w style="width:20px;height:20px"></i></div><td valign=middle><div id=b>"#,
            r#"<i class=w style="width:20px;height:20px"></i></div><td valign=bottom><div id=c>"#,
            r#"<i class=w style="width:20px;height:20px"></i></div><td><div id=d>"#,
            r#"<i class=w style="width:20px;height:20px"></i></div></table>"#,
        ]
        .concat(),
        &[
            ("a", [20., 0., 20., 20.]),
            ("b", [40., 40., 20., 20.]),
            ("c", [60., 80., 20., 20.]),
            ("d", [80., 40., 20., 20.]),
        ],
    );
}

#[test]
fn spare_height_should_go_to_the_body_rows() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t height=200 cellspacing=0 cellpadding=0><thead><tr><td id=a>"#,
            r#"<i class=w style="width:20px;height:20px"></i><tbody><tr><td id=b>"#,
            r#"<i class=w style="width:20px;height:20px"></i><tr><td id=c>"#,
            r#"<i class=w style="width:20px;height:40px"></i><tfoot><tr><td id=d>"#,
            r#"<i class=w style="width:20px;height:20px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 20., 200.]),
            ("a", [0., 0., 20., 20.]),
            ("b", [0., 20., 20., 53.33]),
            ("c", [0., 73.33, 20., 106.67]),
            ("d", [0., 180., 20., 20.]),
        ],
    );
}

#[test]
fn a_footer_should_go_to_the_end_wherever_it_is_written() {
    assert_places(
        STANDARD,
        &[
            r#"<table cellspacing=0 cellpadding=0><tfoot><tr><td id=a>"#,
            r#"<i class=w style="width:20px;height:20px"></i><tbody><tr><td id=b>"#,
            r#"<i class=w style="width:20px;height:30px"></i></table>"#,
        ]
        .concat(),
        &[("a", [0., 30., 20., 20.]), ("b", [0., 0., 20., 30.])],
    );
}

#[test]
fn collapsed_borders_should_take_one_line_between_cells() {
    assert_places(
        STANDARD,
        &[
            r#"<table style="border-collapse:collapse"><tr><td style="border:4px solid">"#,
            r#"<i class=w id=a style="width:30px;height:20px"></i><td style="border:2px solid">"#,
            r#"<i class=w id=b style="width:30px;height:20px"></i></table>"#,
            r#"<div id=c style="height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("a", [5., 5., 30., 20.]),
            ("b", [41., 5., 30., 20.]),
            ("c", [0., 30., 500., 10.]),
        ],
    );
    assert_places(
        STANDARD,
        &[
            r#"<table border=1 style="border-collapse:collapse"><tr><td>"#,
            r#"<i class=w id=a style="width:30px;height:20px"></i><td>"#,
            r#"<i class=w id=b style="width:30px;height:20px"></i><tr><td>"#,
            r#"<i class=w id=c style="width:30px;height:20px"></i><td>"#,
            r#"<i class=w id=d style="width:30px;height:20px"></i></table>"#,
            r#"<div id=e style="height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("a", [2., 2., 30., 20.]),
            ("b", [35., 2., 30., 20.]),
            ("c", [2., 25., 30., 20.]),
            ("d", [35., 25., 30., 20.]),
            ("e", [0., 47., 500., 10.]),
        ],
    );
}

#[test]
fn a_full_height_block_should_fill_a_cell_of_a_sized_table() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t height=100 cellspacing=0 cellpadding=0><tr><td id=a>"#,
            r#"<div id=b style="height:100%">"#,
            r#"<i class=w style="width:30px;height:20px"></i></div></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 30., 100.]),
            ("a", [0., 0., 30., 100.]),
            ("b", [0., 0., 30., 100.]),
        ],
    );
}

#[test]
fn a_row_should_ignore_the_maximum_height_of_its_cells() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t cellspacing=0 cellpadding=0><tr><td id=a style="max-height:10px">"#,
            r#"<i class=w style="width:20px;height:40px"></i></table>"#,
        ]
        .concat(),
        &[("t", [0., 0., 20., 40.]), ("a", [0., 0., 20., 40.])],
    );
}

#[test]
fn a_right_to_left_table_should_start_at_the_right() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t dir=rtl width=200 cellspacing=0 cellpadding=0><tr><td id=a width=50>"#,
            r#"<i class=w style="width:20px;height:10px"></i><td id=b>"#,
            r#"<i class=w style="width:20px;height:10px"></i></table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 200., 20.]),
            ("a", [150., 0., 50., 20.]),
            ("b", [0., 0., 150., 20.]),
        ],
    );
}

#[test]
fn loose_cells_should_get_a_table_around_them() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=t style="display:inline-block;vertical-align:top">"#,
            r#"<div id=a style="display:table-cell">"#,
            r#"<i class=w style="width:40px;height:20px"></i></div>"#,
            r#"<div id=b style="display:table-cell">"#,
            r#"<i class=w style="width:30px;height:30px"></i></div></div>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 70., 30.]),
            ("a", [0., 0., 40., 30.]),
            ("b", [40., 0., 30., 30.]),
        ],
    );
}

// Blocks and margins

#[test]
fn adjoining_margins_should_collapse() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="margin-bottom:30px;height:10px"></div>"#,
            r#"<div id=b style="margin:20px 0;height:10px"></div>"#,
            r#"<div id=c style="margin-top:-5px;height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 500., 10.]),
            ("b", [0., 40., 500., 10.]),
            ("c", [0., 65., 500., 10.]),
        ],
    );
    assert_places(
        STANDARD,
        &[
            r#"<div id=a><div id=b style="margin-top:20px;height:10px"></div></div>"#,
            r#"<div id=c style="height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 20., 500., 10.]),
            ("b", [0., 20., 500., 10.]),
            ("c", [0., 30., 500., 10.]),
        ],
    );
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="padding-top:1px">"#,
            r#"<div id=b style="margin:20px 0;height:10px"></div></div>"#,
            r#"<div id=c style="height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 1., 500., 30.]),
            ("b", [0., 21., 500., 10.]),
            ("c", [0., 51., 500., 10.]),
        ],
    );
}

#[test]
fn an_empty_block_should_let_its_margins_collapse_through() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="height:10px"></div><div id=a style="margin:20px 0 30px"></div>"#,
            r#"<div id=b style="height:10px"></div>"#,
        ]
        .concat(),
        &[("a", [0., 30., 500., 0.]), ("b", [0., 40., 500., 10.])],
    );
}

#[test]
fn a_quirky_cell_should_drop_the_outer_margins_of_its_paragraphs() {
    assert_places(
        QUIRKY,
        &[
            r#"<table id=t cellspacing=0 cellpadding=0><tr><td id=a width=50>"#,
            r#"<p id=b style="line-height:20px">a<p id=c style="line-height:20px">b</table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 50., 56.]),
            ("a", [0., 0., 50., 56.]),
            ("b", [0., 0., 50., 20.]),
            ("c", [0., 36., 50., 20.]),
        ],
    );
}

#[test]
fn a_standard_cell_should_keep_the_margins_of_its_paragraphs() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=t cellspacing=0 cellpadding=0><tr><td id=a width=50>"#,
            r#"<p id=b style="line-height:20px">a<p id=c style="line-height:20px">b</table>"#,
        ]
        .concat(),
        &[
            ("t", [0., 0., 50., 85.]),
            ("a", [0., 0., 50., 85.]),
            ("b", [0., 15., 50., 20.]),
            ("c", [0., 50., 50., 20.]),
        ],
    );
}

#[test]
fn a_border_box_should_have_its_edges_inside() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="box-sizing:border-box;width:100px;height:50px;padding:10px;border:5px solid">"#,
            r#"<div id=b style="height:100%"></div></div>"#,
        ]
        .concat(),
        &[
            ("a", [15., 15., 70., 20.]),
            ("b", [15., 15., 70., 20.]),
        ],
    );
}

#[test]
fn a_positioned_border_box_should_have_its_edges_inside() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="position:relative;width:300px;height:200px">"#,
            r#"<div id=a style="position:absolute;left:10px;top:10px;box-sizing:border-box;width:50%;height:50px;padding:10px;border:5px solid"></div>"#,
            r#"<div id=b style="position:absolute;right:10px;bottom:10px;box-sizing:border-box;min-height:40px;width:60px;height:20px;padding:5px"></div></div>"#,
        ]
        .concat(),
        &[
            ("a", [25., 25., 120., 20.]),
            ("b", [235., 155., 50., 30.]),
        ],
    );
}

#[test]
fn an_auto_margin_should_center_a_block() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="width:100px;height:10px;margin:0 auto"></div>"#,
            r#"<div id=b style="width:100px;height:10px;margin-left:auto"></div>"#,
        ]
        .concat(),
        &[("a", [200., 0., 100., 10.]), ("b", [400., 10., 100., 10.])],
    );
}

#[test]
fn text_after_a_split_inline_should_follow_the_block_inside_it() {
    assert_places(
        STANDARD,
        r#"<span><div id=a style="height:10px"></div></span><div id=b style="height:10px"></div>"#,
        &[("a", [0., 0., 500., 10.]), ("b", [0., 10., 500., 10.])],
    );
    assert_places(
        STANDARD,
        &[
            r#"<span><i class=w id=a style="width:20px;height:20px"></i><b>"#,
            r#"<i class=w id=b style="width:20px;height:20px"></i><div id=c style="height:10px"></div>"#,
            r#"<i class=w id=d style="width:20px;height:20px"></i></b>"#,
            r#"<i class=w id=e style="width:20px;height:20px"></i></span>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 20., 20.]),
            ("b", [20., 0., 20., 20.]),
            ("c", [0., 20., 500., 10.]),
            ("d", [0., 30., 20., 20.]),
            ("e", [20., 30., 20., 20.]),
        ],
    );
}

// Floats

#[test]
fn lines_should_run_beside_a_float_and_then_below_it() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="width:200px"><div id=f style="float:left;width:80px;height:30px"></div>"#,
            r#"<i class=w id=a style="width:100px;height:20px"></i>"#,
            r#"<i class=w id=b style="width:100px;height:20px"></i>"#,
            r#"<i class=w id=c style="width:100px;height:20px"></i></div>"#,
        ]
        .concat(),
        &[
            ("f", [0., 0., 80., 30.]),
            ("a", [80., 0., 100., 20.]),
            ("b", [80., 20., 100., 20.]),
            ("c", [0., 40., 100., 20.]),
        ],
    );
}

#[test]
fn floats_that_do_not_fit_should_go_below_the_others() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="width:200px"><div id=a style="float:left;width:120px;height:30px"></div>"#,
            r#"<div id=b style="float:left;width:60px;height:50px"></div>"#,
            r#"<div id=c style="float:left;width:100px;height:10px"></div>"#,
            r#"<div id=d style="float:right;width:50px;height:10px"></div></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 120., 30.]),
            ("b", [120., 0., 60., 50.]),
            ("c", [0., 50., 100., 10.]),
            ("d", [150., 50., 50., 10.]),
        ],
    );
}

#[test]
fn clearing_should_go_below_the_floats_of_that_side() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=f style="float:left;width:50px;height:30px"></div>"#,
            r#"<div id=g style="float:right;width:50px;height:60px"></div>"#,
            r#"<div id=a style="clear:left;height:10px"></div>"#,
            r#"<div id=b style="clear:both;height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("f", [0., 0., 50., 30.]),
            ("g", [450., 0., 50., 60.]),
            ("a", [0., 30., 500., 10.]),
            ("b", [0., 60., 500., 10.]),
        ],
    );
    assert_places(
        STANDARD,
        &[
            r#"<div id=f style="float:left;width:50px;height:60px"></div>"#,
            r#"<i class=w id=a style="width:20px;height:20px"></i><br clear=all>"#,
            r#"<i class=w id=b style="width:20px;height:20px"></i>"#,
        ]
        .concat(),
        &[
            ("f", [0., 0., 50., 60.]),
            ("a", [50., 0., 20., 20.]),
            ("b", [0., 60., 20., 20.]),
        ],
    );
}

#[test]
fn a_float_should_shrink_to_its_content() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="float:left;padding:5px">"#,
            r#"<i class=w style="width:60px;height:20px"></i></div>"#,
            r#"<div id=b style="float:left;font-size:0">"#,
            r#"<i class=w style="width:60px;height:20px"></i> <i class=w style="width:60px;height:20px"></i></div>"#,
        ]
        .concat(),
        &[
            ("a", [5., 5., 60., 20.]),
            ("b", [70., 0., 120., 20.]),
        ],
    );
}

#[test]
fn a_block_that_clips_should_stand_beside_a_float() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=f style="float:left;width:80px;height:30px"></div>"#,
            r#"<div id=a style="overflow:hidden;height:20px"></div>"#,
        ]
        .concat(),
        &[("f", [0., 0., 80., 30.]), ("a", [80., 0., 420., 20.])],
    );
}

// Lines

#[test]
fn a_line_should_break_between_boxes_that_do_not_fit() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="width:100px"><i class=w id=a style="width:50px;height:20px"></i>"#,
            r#"<i class=w id=b style="width:50px;height:20px"></i>"#,
            r#"<i class=w id=c style="width:50px;height:20px"></i></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 50., 20.]),
            ("b", [50., 0., 50., 20.]),
            ("c", [0., 20., 50., 20.]),
        ],
    );
}

#[test]
fn text_that_does_not_wrap_should_run_out_of_its_box() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="width:100px;white-space:nowrap;font-size:0">"#,
            r#"<i class=w id=a style="width:50px;height:20px"></i> <i class=w id=b style="width:50px;height:20px"></i> <i class=w id=c style="width:50px;height:20px"></i></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 50., 20.]),
            ("b", [50., 0., 50., 20.]),
            ("c", [100., 0., 50., 20.]),
        ],
    );
}

#[test]
fn a_line_should_end_between_a_box_and_a_space_that_does_not_wrap() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="width:100px;font-size:0">"#,
            r#"<i class=w id=a style="width:60px;height:20px"></i><span style="white-space:nowrap"> <i class=w id=b style="width:30px;height:20px"></i>"#,
            r#"<i class=w id=c style="width:30px;height:20px"></i></span></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 60., 20.]),
            ("b", [0., 20., 30., 20.]),
            ("c", [30., 20., 30., 20.]),
        ],
    );
}

#[test]
fn a_centered_or_right_line_should_move_as_a_whole() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="text-align:center"><i class=w id=a style="width:50px;height:20px"></i>"#,
            r#"<i class=w id=b style="width:50px;height:20px"></i></div><div align=right>"#,
            r#"<i class=w id=c style="width:50px;height:20px"></i></div>"#,
        ]
        .concat(),
        &[
            ("a", [200., 0., 50., 20.]),
            ("b", [250., 0., 50., 20.]),
            ("c", [450., 20., 50., 20.]),
        ],
    );
}

#[test]
fn a_line_should_be_as_tall_as_its_line_height() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="line-height:30px">a</div>"#,
            r#"<div id=b style="font-size:10px;line-height:2">a</div>"#,
            r#"<div id=c style="line-height:150%;font-size:20px">a</div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 500., 30.]),
            ("b", [0., 30., 500., 20.]),
            ("c", [0., 50., 500., 30.]),
        ],
    );
}

#[test]
fn a_small_line_height_should_not_grow_with_a_small_font_in_quirks_mode() {
    assert_places(
        QUIRKY,
        r#"<div id=a style="line-height:30px"><span style="line-height:10px">a</span></div>"#,
        &[("a", [0., 0., 500., 10.])],
    );
}

#[test]
fn an_empty_line_should_take_the_height_of_a_line() {
    assert_places(
        STANDARD,
        r#"<div id=a>a<br><br>b</div>"#,
        &[("a", [0., 0., 500., 60.])],
    );
    assert_places(
        STANDARD,
        r#"<div id=a><br></div><div id=b></div>"#,
        &[("a", [0., 0., 500., 20.]), ("b", [0., 20., 500., 0.])],
    );
}

#[test]
fn zero_sized_text_should_take_no_room() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="font-size:0;line-height:0">"#,
            r#"<i class=w id=b style="width:30px;height:10px"></i> <i class=w id=c style="width:30px;height:10px"></i></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 500., 10.]),
            ("b", [0., 0., 30., 10.]),
            ("c", [30., 0., 30., 10.]),
        ],
    );
}

#[test]
fn a_clamped_text_should_show_that_many_lines() {
    assert_places(
        STANDARD,
        r#"<div id=a style="display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden">a<br>b<br>c</div>"#,
        &[("a", [0., 0., 500., 40.])],
    );
}

// Flexible boxes

#[test]
fn gaps_should_stand_between_flex_items() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="display:flex;gap:10px"><div id=a style="width:50px;height:10px"></div>"#,
            r#"<div id=b style="flex:1;height:10px"></div>"#,
            r#"<div id=c style="width:50px;height:10px"></div></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 50., 10.]),
            ("b", [60., 0., 380., 10.]),
            ("c", [450., 0., 50., 10.]),
        ],
    );
    assert_places(
        STANDARD,
        &[
            r#"<div style="display:flex;flex-wrap:wrap;gap:5px 10px;width:130px">"#,
            r#"<div id=a style="width:60px;height:10px"></div>"#,
            r#"<div id=b style="width:60px;height:10px"></div>"#,
            r#"<div id=c style="width:60px;height:10px"></div></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 60., 10.]),
            ("b", [70., 0., 60., 10.]),
            ("c", [0., 15., 60., 10.]),
        ],
    );
}

#[test]
fn flex_items_should_shrink_but_not_below_their_content() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="display:flex;width:200px"><div id=a style="width:200px">"#,
            r#"<i class=w style="width:120px;height:10px"></i></div><div id=b style="width:200px">"#,
            r#"<i class=w style="width:20px;height:10px"></i></div></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 120., 20.]),
            ("b", [120., 0., 80., 20.]),
        ],
    );
}

#[test]
fn flex_items_should_align_and_justify() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="display:flex;justify-content:space-between;align-items:center;height:50px">"#,
            r#"<div id=a style="width:50px;height:10px"></div>"#,
            r#"<div id=b style="width:50px;height:30px"></div></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 20., 50., 10.]),
            ("b", [450., 10., 50., 30.]),
        ],
    );
}

#[test]
fn a_positioned_child_should_take_no_room_in_a_flex_box() {
    assert_places(
        STANDARD,
        &[
            r#"<div style="display:flex;position:relative;gap:10px">"#,
            r#"<div id=a style="position:absolute;left:0;top:0;width:50px;height:10px"></div>"#,
            r#"<div id=b style="width:50px;height:10px"></div></div>"#,
        ]
        .concat(),
        &[("a", [0., 0., 50., 10.]), ("b", [0., 0., 50., 10.])],
    );
}

#[test]
fn a_flex_column_should_stack_its_items() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=x style="display:flex;flex-direction:column;gap:4px">"#,
            r#"<div id=a style="height:10px"></div>"#,
            r#"<div id=b style="height:10px;width:30px;align-self:flex-end"></div></div>"#,
        ]
        .concat(),
        &[
            ("x", [0., 0., 500., 24.]),
            ("a", [0., 0., 500., 10.]),
            ("b", [470., 14., 30., 10.]),
        ],
    );
}

// Lengths and keywords

#[test]
fn calculated_lengths_should_resolve() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="width:calc(100% - 50px);height:10px"></div>"#,
            r#"<div id=b style="width:min(100%,120px);height:10px"></div>"#,
            r#"<div id=c style="width:max(50%,120px);height:10px"></div>"#,
            r#"<div id=d style="width:clamp(100px,10%,200px);height:10px"></div>"#,
            r#"<div id=e style="width:calc((100% - 40px) / 3);height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 450., 10.]),
            ("b", [0., 10., 120., 10.]),
            ("c", [0., 20., 250., 10.]),
            ("d", [0., 30., 100., 10.]),
            ("e", [0., 40., 153.33, 10.]),
        ],
    );
}

#[test]
fn content_keywords_should_size_a_box() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="width:max-content;height:10px">"#,
            r#"<i class=w style="width:50px;height:10px"></i>"#,
            r#"<i class=w style="width:60px;height:10px"></i></div><div id=b style="width:min-content">"#,
            r#"<i class=w style="width:50px;height:10px"></i>"#,
            r#"<i class=w style="width:60px;height:10px"></i></div>"#,
            r#"<div id=c style="width:fit-content;height:10px">"#,
            r#"<i class=w style="width:50px;height:10px"></i></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 110., 10.]),
            ("b", [0., 10., 60., 40.]),
            ("c", [0., 50., 50., 10.]),
        ],
    );
}

#[test]
fn logical_sides_should_map_to_physical_ones() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="padding-inline:10px 20px;padding-block:5px;width:100px;height:10px"></div>"#,
            r#"<div id=b style="margin-inline-start:30px;inline-size:50px;block-size:10px"></div>"#,
            r#"<div id=c style="margin-inline:auto;width:100px;height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("a", [10., 5., 100., 10.]),
            ("b", [30., 20., 50., 10.]),
            ("c", [200., 30., 100., 10.]),
        ],
    );
}

#[test]
fn lengths_without_a_unit_should_count_in_quirks_mode_only() {
    assert_places(
        QUIRKY,
        r#"<div id=a style="width:100;height:10"></div>"#,
        &[("a", [0., 0., 100., 10.])],
    );
}

#[test]
fn lengths_without_a_unit_should_be_dropped_in_standards_mode() {
    assert_places(
        STANDARD,
        r#"<div id=a style="width:100;height:10px"></div>"#,
        &[("a", [0., 0., 500., 10.])],
    );
}

#[test]
fn initial_and_unset_should_undo_earlier_rules() {
    assert_places(
        STANDARD,
        &[
            r#"<style>div{width:50px}</style><div id=a style="width:initial;height:10px"></div>"#,
            r#"<div id=b style="width:unset;height:10px"></div><div id=c style="height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 500., 10.]),
            ("b", [0., 10., 500., 10.]),
            ("c", [0., 20., 50., 10.]),
        ],
    );
}

#[test]
fn physical_units_should_convert_to_pixels() {
    assert_places(
        STANDARD,
        &[
            r#"<div id=a style="width:1in;height:12pt"></div>"#,
            r#"<div id=b style="width:2.54cm;height:1pc"></div>"#,
        ]
        .concat(),
        &[("a", [0., 0., 96., 16.]), ("b", [0., 16., 96., 16.])],
    );
}

// Pictures and legacy attributes

#[test]
fn a_picture_should_keep_its_proportions() {
    assert_places(
        STANDARD,
        &[
            r#"<style>img{display:block}</style><img id=a src=wide.png width=100>"#,
            r#"<img id=b src=wide.png height=50><img id=c src=wide.png style="max-width:50%">"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 100., 25.]),
            ("b", [0., 25., 200., 50.]),
            ("c", [0., 75., 250., 62.5]),
        ],
    );
}

/// `max-width:stretch` is how the reader keeps pictures inside the pane. Small ones stand as they
/// do in Chromium without a limit, where `max-width:100%` would squeeze them.
#[test]
fn a_small_picture_should_keep_its_width_beside_a_cell_that_takes_the_rest() {
    let row = |limit: &str| {
        format!(
            r#"<style>img{{max-width:{limit}}}</style><table cellspacing=0 cellpadding=0><tr><td>
            <img id=a src=wide.png align=left width=60 height=60 style="margin-right:15px">
            <td id=b width="100%"><i class=w style="width:200px;height:10px"></i>
            <i class=w style="width:280px;height:10px"></i></table>"#
        )
    };
    for limit in ["none", "stretch"] {
        assert_places(
            STANDARD,
            &row(limit),
            &[("a", [0., 0., 60., 60.]), ("b", [75., 0., 425., 60.])],
        );
    }
}

#[test]
fn a_wide_picture_should_shrink_to_its_container_as_a_whole() {
    let limited =
        |body: &str| format!("<style>img{{display:block;max-width:stretch}}</style>{body}");
    for (body, place) in [
        (
            r#"<div style="padding:0 50px"><img id=a src=wide.png width=800 height=300></div>"#,
            [50., 0., 400., 150.],
        ),
        (
            r#"<table cellspacing=0 cellpadding=20><tr><td><img id=a src=wide.png width=920></table>"#,
            [20., 20., 460., 115.],
        ),
        (
            r#"<img id=a src=wide.png width=600 style="margin:0 10px;border:5px solid red">"#,
            [15., 5., 470., 117.5],
        ),
    ] {
        assert_places(STANDARD, &limited(body), &[("a", place)]);
    }
}

#[test]
fn a_picture_without_a_source_should_take_its_attributes() {
    assert_places(
        STANDARD,
        r#"<img id=a width=100 height=30 src=missing.png style="display:block">"#,
        &[("a", [0., 0., 100., 30.])],
    );
}

#[test]
fn a_picture_should_have_room_around_it() {
    assert_places(
        STANDARD,
        &[
            r#"<img id=a src=wide.png width=100 hspace=10 vspace=5 align=left>"#,
            r#"<div id=b style="overflow:hidden;height:10px"></div>"#,
        ]
        .concat(),
        &[("a", [10., 5., 100., 25.]), ("b", [120., 0., 380., 10.])],
    );
}

#[test]
fn an_aligned_block_should_stand_where_align_says() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=a align=center width=100 cellspacing=0><tr><td></table><div align=right>"#,
            r#"<table id=b width=100 cellspacing=0><tr><td></table></div><center>"#,
            r#"<div id=c style="width:100px;height:10px"></div></center>"#,
        ]
        .concat(),
        &[
            ("a", [200., 0., 100., 2.]),
            ("b", [400., 2., 100., 2.]),
            ("c", [200., 4., 100., 10.]),
        ],
    );
    assert_places(
        STANDARD,
        r#"<p align=center style="margin:0"><i class=w id=a style="width:50px;height:20px"></i></p>"#,
        &[("a", [225., 0., 50., 20.])],
    );
}

#[test]
fn tables_aligned_to_a_side_should_float() {
    assert_places(
        STANDARD,
        &[
            r#"<table id=a align=left width=100 height=40 cellspacing=0><tr><td></table>"#,
            r#"<table id=b align=right width=100 height=40 cellspacing=0><tr><td></table>"#,
            r#"<div id=c style="overflow:hidden;height:10px"></div>"#,
        ]
        .concat(),
        &[
            ("a", [0., 0., 100., 40.]),
            ("b", [400., 0., 100., 40.]),
            ("c", [100., 0., 300., 10.]),
        ],
    );
}

#[test]
fn a_rule_should_take_its_size_and_place_from_attributes() {
    assert_places(
        STANDARD,
        r#"<hr id=a width=100 size=5><hr id=b width="50%" align=left noshade size=1><hr id=c>"#,
        &[
            ("a", [200., 8.5, 100., 3.]),
            ("b", [1., 21., 250., 0.]),
            ("c", [1., 29.5, 498., 0.]),
        ],
    );
}

#[test]
fn a_right_to_left_line_should_start_at_the_right() {
    assert_places(
        STANDARD,
        &[
            r#"<div dir=rtl><i class=w id=a style="width:50px;height:20px"></i>"#,
            r#"<i class=w id=b style="width:30px;height:20px"></i></div>"#,
        ]
        .concat(),
        &[("a", [450., 0., 50., 20.]), ("b", [420., 0., 30., 20.])],
    );
}

#[test]
fn list_items_should_stand_behind_their_markers() {
    assert_places(
        STANDARD,
        &[
            r#"<ul id=a><li id=b>a<li id=c>b</ul><ol id=d style="padding:0;margin:0">"#,
            r#"<li id=e style="list-style:none">a</ol>"#,
        ]
        .concat(),
        &[
            ("a", [40., 15., 460., 40.]),
            ("b", [40., 15., 460., 20.]),
            ("c", [40., 35., 460., 20.]),
            ("d", [0., 70., 500., 20.]),
            ("e", [0., 70., 500., 20.]),
        ],
    );
}

#[test]
fn deeply_nested_tables_should_lay_out_as_fast_as_flat_ones() {
    // Measuring each level more than once would double the work thirty times over.
    let body = format!(
        "{}<div id=a style='width:50px;height:10px'></div>{}",
        "<table><tr><td>".repeat(30),
        "</table>".repeat(30)
    );
    assert_places(STANDARD, &body, &[("a", [90., 90., 50., 10.])]);
}
