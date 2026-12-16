//! Passive email HTML uses litehtml for CSS layout and rendering.
mod images;
mod layout;
mod permissions;
mod source;
use super::{
    components::{META, Palette, label},
    inline_media::{Picture, ReaderImages},
};
use crate::{i18n::Label, state::State};
use layout::Layout;
pub(super) use permissions::sender_permission;
use rune::{El, col, el};
use source::Source;
use std::sync::Arc;

enum BodyLayout {
    Pending,
    Ready(Layout),
    Unavailable,
}

pub(crate) struct Document {
    source: Arc<Source>,
    probe: String,
    layout: BodyLayout,
    requested: Option<(u32, f32, usize)>,
    render: Option<Arc<()>>,
    remote: Vec<String>,
    loading: Option<Arc<()>>,
    pub failed: bool,
}
/// How the reader shows an HTML body.
pub(crate) enum Reading {
    /// A designed letter, drawn as authored.
    Designed(Document),
    /// Plain HTML, in the structured reader.
    Plain(mail_core::StructuredBody),
    /// Too large for either; the letter's stored structured body stands.
    Stored,
}

impl Document {
    pub fn read(raw: &str, images: &mut ReaderImages) -> Reading {
        let source = match Source::parse(raw, images) {
            source::Parsed::Designed(source) => source,
            source::Parsed::Plain(body) => return Reading::Plain(body),
            source::Parsed::TooLarge => return Reading::Stored,
        };
        Reading::Designed(Self {
            remote: source.remote.clone(),
            source: Arc::new(source),
            probe: format!("mail-viewport-{}", mail_core::Uuid::new_v4()),
            layout: BodyLayout::Pending,
            requested: None,
            render: None,
            loading: None,
            failed: false,
        })
    }
    /// The designed letter in `raw`, if it is one.
    pub fn parse(raw: &str, images: &mut ReaderImages) -> Option<Self> {
        match Self::read(raw, images) {
            Reading::Designed(document) => Some(document),
            Reading::Plain(_) | Reading::Stored => None,
        }
    }
    pub(crate) fn prepare_for_open(
        &mut self,
        images: &ReaderImages,
        width: f32,
        scale: f32,
        current: impl Fn() -> bool,
    ) {
        let width = width.round().clamp(1., 4096.) as u32;
        self.requested = Some((width, scale, images.len()));
        let layout = Layout::render(&self.source, images, width, scale, &[], current);
        self.install(layout);
    }

    fn install(&mut self, layout: Option<Layout>) -> bool {
        let before = self.remote.len();
        if let Some(layout) = &layout {
            for url in &layout.hosts {
                if self.remote.len() < 32 && !self.remote.contains(url) {
                    self.remote.push(url.clone());
                }
            }
        }
        if let Some(layout) = layout {
            self.layout = BodyLayout::Ready(layout);
        } else if matches!(self.layout, BodyLayout::Pending) {
            self.layout = BodyLayout::Unavailable;
        }
        self.remote.len() != before
    }

    pub(super) fn showing_permission(&self, s: &State) -> bool {
        !s.sender_images_allowed()
            && s.image_sender().is_some()
            && self.remote.iter().any(|url| !s.reader_images.contains(url))
    }
    pub fn view(&self, s: &State, p: Palette) -> El {
        let mut view = col().key("html-message").w_full().min_w(0.).gap(8.).child(
            el().key(self.probe.clone())
                .absolute(0., 0.)
                .w_full()
                .h(0.)
                .on_layout_tx(|s: &mut State, [_, _, width, _], tx| {
                    if width < 1. {
                        tx.live_only();
                        return;
                    }
                    s.reader.viewport_width = width;
                    s.reader.viewport_scale = tx.scale();
                    if !s.layout_mail(width, tx.scale()) {
                        tx.live_only();
                    }
                }),
        );
        if self.remote.iter().any(|url| !s.reader_images.contains(url)) {
            view = view.child(permissions::banner(self, s, p));
        }
        match &self.layout {
            BodyLayout::Ready(layout) => view.child(layout.view()),
            BodyLayout::Pending => view.child(
                label(Label::OpeningMessage.get(), META, p.muted)
                    .key("html-layout-pending")
                    .role("status")
                    .py(8.),
            ),
            BodyLayout::Unavailable => view.children(
                s.selected
                    .as_ref()
                    .map(|(_, letter)| super::mailbox::body::structured_body(s, letter, p)),
            ),
        }
    }
}

/// Key of the reader's scroll viewport, which long letters measure their tiles against.
pub(crate) const READER_SCROLL: &str = "reader-scroll";

type LayoutJob = Box<dyn FnOnce() + Send>;

pub(crate) fn queue_layout(job: LayoutJob) {
    use std::sync::{OnceLock, mpsc};
    static QUEUE: OnceLock<mpsc::Sender<LayoutJob>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (sender, jobs) = mpsc::channel::<LayoutJob>();
        // Layout recurses into the letter, and some nest tables very deep.
        let worker = std::thread::Builder::new()
            .name("mail-layout".into())
            .stack_size(64 << 20);
        if let Err(error) = worker.spawn(move || {
            for job in jobs {
                job();
            }
        }) {
            eprintln!("Better Mail: could not start the layout worker: {error}");
        }
        sender
    });
    let _ = queue.send(job);
}

/// Prepare the layout worker for the first letter.
pub(crate) fn warm_up() {
    queue_layout(Box::new(|| {
        Layout::warm_up();
    }));
}

impl State {
    fn layout_mail(&mut self, width: f32, scale: f32) -> bool {
        let Some(doc) = self.reader.document.as_mut() else {
            return false;
        };
        let width = width.round().clamp(1., 4096.) as u32;
        let size = (width, scale, self.reader_images.len());
        if doc.requested == Some(size) {
            return false;
        }
        doc.requested = Some(size);
        let token = Arc::new(());
        let current = Arc::downgrade(&token);
        doc.render = Some(token);
        let source = Arc::clone(&doc.source);
        let near = match &doc.layout {
            BodyLayout::Ready(layout) => layout.near(),
            BodyLayout::Pending | BodyLayout::Unavailable => Vec::new(),
        };
        if let Some(handle) = self.handle.clone() {
            let images = self.reader_images.clone();
            queue_layout(Box::new(move || {
                // A resize or selection change can supersede an expensive layout before it starts.
                if current.strong_count() == 0 {
                    return;
                }
                let layout = Layout::render(&source, &images, width, scale, &near, || {
                    current.strong_count() != 0
                });
                handle.update_if(move |s, _| {
                    if current.strong_count() == 0 {
                        return false;
                    }
                    s.apply_mail_layout(layout);
                    true
                });
            }));
        } else {
            let layout = Layout::render(&source, &self.reader_images, width, scale, &near, || true);
            self.apply_mail_layout(layout);
        }
        true
    }
    /// Lay the letter out at its present size if images arrived since.
    fn layout_mail_again(&mut self) {
        let size = self.reader.document.as_ref().and_then(|doc| doc.requested);
        if let Some((width, scale, _)) = size {
            self.layout_mail(width as f32, scale);
        }
    }
    /// A tile of a long letter came near the viewport or moved away from it. False when nothing
    /// the view shows changed.
    fn near_mail_tile(&mut self, index: usize, near: bool) -> bool {
        let Some(Document {
            layout: BodyLayout::Ready(layout),
            ..
        }) = self.reader.document.as_mut()
        else {
            return false;
        };
        let drawn = layout.has_tile(index);
        let Some(live) = layout.near_tile(index, near) else {
            return drawn != layout.has_tile(index);
        };
        if let Some(handle) = self.handle.clone() {
            queue_layout(Box::new(move || {
                let pixels = Layout::draw_tile(live, index);
                handle.update_if(move |s, _| s.install_mail_tile(live, index, pixels));
            }));
        } else {
            let pixels = Layout::draw_tile(live, index);
            self.install_mail_tile(live, index, pixels);
        }
        true
    }
    fn install_mail_tile(&mut self, live: u64, index: usize, pixels: Option<rune::Pixels>) -> bool {
        match self.reader.document.as_mut() {
            Some(Document {
                layout: BodyLayout::Ready(layout),
                ..
            }) => layout.install_tile(live, index, pixels),
            _ => false,
        }
    }
    fn apply_mail_layout(&mut self, layout: Option<Layout>) {
        let Some(doc) = self.reader.document.as_mut() else {
            return;
        };
        if doc.install(layout) && self.sender_images_allowed() {
            self.load_mail_images();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button_bounds(html: &str, width: f32, scale: f32) -> [f32; 4] {
        let mut state = State::default();
        state.reader.document = Document::parse(html, &mut state.reader_images);
        let mut rt = rune::Runtime::new(
            state,
            |s, cx| {
                let palette =
                    Palette::from_colors(&s.appearance.colors(cx.system_dark(), None, false));
                s.reader.document.as_ref().unwrap().view(s, palette)
            },
            (width, 250.),
            rune::Env::new(false, scale),
        );
        for _ in 0..4 {
            rt.frame(0.016);
        }
        rt.presented("https://example.org/account").unwrap().0
    }

    #[test]
    fn a_cached_personal_reply_should_reopen_in_the_native_reader() {
        let mut state = State::default();
        crate::scenes::themed_mail(&mut state);
        assert!(state.reader.document.is_none());
        let letter = &mut state.selected.as_mut().unwrap().1;
        assert!(letter.html_for_layout().is_none());
        letter.themed_html_version = 2;
        let old = letter.html_for_layout().unwrap();
        let Reading::Plain(body) = Document::read(old, &mut state.reader_images) else {
            panic!("a cached reply should also use the theme");
        };
        letter.set_themed_body(body);
        assert!(letter.html_for_layout().is_none());
        assert!(letter.spans.iter().any(|span| span.bold));
        assert!(letter.spans.iter().any(|span| span.url.is_some()));
        assert_eq!(letter.blocks.last().unwrap().quote_depth, 1);
    }

    #[test]
    fn legacy_table_spacing_should_reach_the_reader_and_yield_to_css() {
        // The inner table says nothing and gets a browser's 2px of spacing and 1px of padding.
        for (css, expected) in [
            ("", 23.),
            ("table[width]{border-spacing:3px}th{padding:5px}", 11.),
        ] {
            let html = format!(
                r#"<style>{css}</style><table width="300" cellpadding="12" cellspacing="8">
                <tr><th align="left"><table><tr><td>
                <a href="https://example.org/account" style="display:inline-block;width:90px;line-height:30px">Open</a>
                </td></tr></table></th></tr></table>"#
            );
            let [x, y, _, _] = button_bounds(&html, 400., 1.);
            assert_eq!(x, expected, "{css}");
            assert_eq!(y, expected, "{css}");
        }
    }

    #[test]
    fn inline_mail_buttons_use_the_authored_size_and_their_parents_alignment() {
        let template = r##"<table width="100%" cellspacing="0" cellpadding="0"><tr><td align="center"><div>
        <a href="https://example.org/account" style="display:inline-block;width:350px;font-size:16px;
        line-height:50px;text-align:center;border-radius:28px;background-color:#3300ff;color:white">Reset password</a>
        </div></td></tr></table>"##;
        for width in [440., 280.] {
            let [x, _, w, h] = button_bounds(template, width, 1.);
            assert!(
                (w - 350_f32.min(width)).abs() <= 1.
                    && (h - 50. * (width / 350.).min(1.)).abs() <= 1.
                    && (x - (width - w) / 2.).abs() <= 1.,
                "viewport {width}, button {x} {w} {h}"
            );
        }
    }
    #[test]
    fn a_centered_cell_should_center_the_nested_button_table_and_its_link() {
        let html = r#"<table width="480" align="center"><tr><td align="center">
            <table style="text-align:left"><tr><td style="width:375px">
            <a href="https://example.org/account" style="display:inline-block;width:375px;line-height:50px">Open</a>
            </td></tr></table></td></tr></table>"#;
        let [x, _, w, _] = button_bounds(html, 640., 2.);
        assert!(
            (x - 132.5).abs() <= 1. && (w - 375.).abs() <= 1.,
            "x={x}, width={w}"
        );
    }

    #[test]
    fn cached_html_has_its_authored_layout_on_the_first_frame_at_double_scale() {
        let mut state = State::default();
        crate::scenes::mailbox(&mut state);
        let letter = &mut state.selected.as_mut().unwrap().1;
        letter.html = Some(r#"<table width="100%"><tr><td align="center"><a
            style="display:inline-block;width:240px;line-height:48px" href="https://example.org/control">Open account</a></td></tr></table>
            <img src="https://example.org/blocked">"#.to_string());
        let mut doc =
            Document::parse(letter.html.as_deref().unwrap(), &mut state.reader_images).unwrap();
        doc.prepare_for_open(&state.reader_images, 480., 2., || true);
        state.reader.document = Some(doc);
        let mut rt = rune::Runtime::new(
            state,
            |s, cx| {
                let palette =
                    Palette::from_colors(&s.appearance.colors(cx.system_dark(), None, false));
                s.reader.document.as_ref().unwrap().view(s, palette)
            },
            (480., 300.),
            rune::Env::new(false, 2.),
        );
        rt.frame(0.);
        let ([x, _, w, h], _) = rt.presented("https://example.org/control").unwrap();
        assert!(
            (x - 120.).abs() <= 1. && (w - 240.).abs() <= 1. && (h - 48.).abs() <= 1.,
            "button x={x}, width={w}, height={h}"
        );
        assert!(rt.find("load-mail-images").is_some());
        assert!(rt.find("html-layout-pending").is_none());

        // Losing a resize result must not replace a previously rendered letter.
        rt.update(|s, _| s.apply_mail_layout(None));
        rt.frame(0.016);
        assert!(rt.presented("https://example.org/control").is_some());
    }

    #[test]
    fn opening_html_keeps_the_plain_copy_hidden_until_layout_finishes() {
        let mut state = State::default();
        crate::scenes::html_mail(&mut state);
        let letter = &mut state.selected.as_mut().unwrap().1;
        letter.body = "Waiting fallback marker".into();
        letter.blocks.clear();
        letter.spans.clear();
        // Hold the async result so the first frame represents a real in-flight render.
        state.reader.document.as_mut().unwrap().requested =
            Some((500, 1., state.reader_images.len()));
        let mut rt = rune::Runtime::new(
            state,
            |s, cx| {
                let palette =
                    Palette::from_colors(&s.appearance.colors(cx.system_dark(), None, false));
                s.reader.document.as_ref().unwrap().view(s, palette)
            },
            (500., 600.),
            rune::Env::new(false, 1.),
        );
        for _ in 0..3 {
            rt.frame(0.016);
        }
        let shows_plain = |rt: &rune::Runtime<State>| {
            rt.accessibility_tree().nodes.iter().any(|(_, n)| {
                n.value()
                    .or(n.label())
                    .is_some_and(|text| text.contains("Waiting fallback marker"))
            })
        };
        assert!(
            !shows_plain(&rt),
            "pending HTML displayed the unstyled alternative"
        );
        rt.update(|s, _| s.apply_mail_layout(None));
        rt.frame(0.016);
        assert!(
            shows_plain(&rt),
            "an unrenderable document still needs a readable alternative"
        );
    }

    /// A letter taller than 12 million CSS pixels at this width, the old limit for drawing it at
    /// all, in a reader scrolled by the wheel.
    fn long_letter() -> rune::Runtime<State> {
        let rows: String = (0..1200)
            .map(|i| format!(r#"<tr><td style="background:#eeeeee">Row {i}</td></tr>"#))
            .collect();
        let mut state = State::default();
        state.reader.document = Document::parse(
            &format!(r#"<table width="100%">{rows}</table>"#),
            &mut state.reader_images,
        );
        let mut rt = rune::Runtime::new(
            state,
            |s, cx| {
                let palette =
                    Palette::from_colors(&s.appearance.colors(cx.system_dark(), None, false));
                let letter = s.reader.document.as_ref().unwrap().view(s, palette);
                crate::ui::components::scroll(col().w_full().child(letter))
                    .key(READER_SCROLL)
                    .w_full()
                    .h(400.)
            },
            (600., 400.),
            rune::Env::new(false, 2.),
        );
        settle(&mut rt);
        rt
    }

    fn settle(rt: &mut rune::Runtime<State>) {
        for _ in 0..20 {
            rt.frame(0.016);
        }
    }

    /// Scroll far in one direction: negative wheel deltas scroll down.
    fn scroll_to_end(rt: &mut rune::Runtime<State>, down: bool) {
        for _ in 0..200 {
            rt.wheel(300., 200., if down { -2000. } else { 2000. });
            rt.frame(0.016);
        }
        settle(rt);
    }

    /// The tiles holding pixels, and how many tiles the letter has.
    fn drawn(rt: &rune::Runtime<State>) -> (Vec<usize>, usize) {
        match &rt.state.reader.document.as_ref().unwrap().layout {
            BodyLayout::Ready(layout) => layout.drawn_tiles(),
            _ => panic!("the long letter fell back to the structured reader"),
        }
    }

    #[test]
    fn a_letter_taller_than_the_raster_budget_draws_the_tiles_scrolled_to() {
        let mut rt = long_letter();
        let (top, count) = drawn(&rt);
        // The first screen and the lookahead below it are drawn, the end of the letter is not.
        assert!(
            top.contains(&0) && top.contains(&3) && !top.contains(&(count - 1)),
            "{top:?} of {count}"
        );
        scroll_to_end(&mut rt, true);
        let (bottom, _) = drawn(&rt);
        assert!(
            bottom.contains(&(count - 1)) && !bottom.contains(&0),
            "{bottom:?} of {count}"
        );
    }

    #[test]
    fn a_new_layout_of_a_long_letter_draws_where_the_reader_already_is() {
        let mut rt = long_letter();
        scroll_to_end(&mut rt, true);
        // Loading images or resizing lays the letter out again while it is scrolled down.
        rt.update(|s, _| {
            s.reader.document.as_mut().unwrap().requested = None;
            s.layout_mail(600., 2.);
        });
        settle(&mut rt);
        let (drawn, count) = drawn(&rt);
        assert!(drawn.contains(&(count - 1)), "{drawn:?} of {count}");
    }

    #[test]
    fn a_superseded_layout_leaves_the_letter_on_screen_drawable() {
        let mut rt = long_letter();
        scroll_to_end(&mut rt, true);
        rt.update(|s, _| {
            let doc = s.reader.document.as_ref().unwrap();
            // A resize finished after the reader moved on, then the next layout failed.
            drop(Layout::render(
                &doc.source,
                &s.reader_images,
                500,
                2.,
                &[],
                || true,
            ));
            s.apply_mail_layout(None);
        });
        scroll_to_end(&mut rt, false);
        let (drawn, _) = drawn(&rt);
        assert!(drawn.contains(&0), "{drawn:?}");
    }

    #[test]
    fn opening_a_letter_should_decode_only_the_pictures_of_its_first_screen() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(20, 20)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let mut images = ReaderImages::default();
        for name in ["near", "far"] {
            images.insert(name.into(), Picture::open(&png, &mut 1000).unwrap());
        }
        let html = r#"<table width="300"><tr><td><img src="cid:near"></td></tr>
            <tr><td height="4000"></td></tr><tr><td><img src="cid:far"></td></tr></table>"#;
        let doc = Document::parse(html, &mut images).unwrap();
        let layout = Layout::render(&doc.source, &images, 500, 2., &[], || true).unwrap();
        assert!(images.get("near").unwrap().is_decoded());
        assert!(!images.get("far").unwrap().is_decoded());
        let (drawn, count) = layout.drawn_tiles();
        assert!(drawn.contains(&0) && !drawn.contains(&(count - 1)));
    }

    #[test]
    fn warming_up_should_draw_a_letter() {
        assert!(Layout::warm_up());
    }

    #[test]
    fn a_letter_lays_out_the_same_at_every_display_scale() {
        let html = r#"<style>@media (min-height: 700px) { .tall { height: 300px } }</style>
            <table width="100%"><tr><td><div class="tall">Hi</div></td></tr></table>"#;
        let images = ReaderImages::default();
        let doc = Document::parse(html, &mut ReaderImages::default()).unwrap();
        let height = |scale| {
            Layout::render(&doc.source, &images, 500, scale, &[], || true)
                .unwrap()
                .height
        };
        assert_eq!(height(1.), height(2.));
    }

    #[test]
    fn hidden_and_tracking_images_do_not_request_external_content() {
        let doc=Document::parse(r#"<img src="https://example.org/logo"><img width="1" src="https://example.org/pixel"><div hidden><img src="https://example.org/hidden"></div><script>irrelevant</script><img src="file:///test">"#,&mut ReaderImages::default()).unwrap();
        assert_eq!(doc.remote, ["https://example.org/logo"]);
    }
}
