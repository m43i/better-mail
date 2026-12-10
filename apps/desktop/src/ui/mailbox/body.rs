use crate::{
    state::State,
    ui::components::{Palette, label},
};
use mail_core::{BodyBlock, BodyKind, Letter};
use rune::{El, Link, Span, TextStyle, col, el, row};
use std::ops::Range;

pub(super) fn message_body(state: &State, letter: &Letter, p: Palette) -> El {
    if let Some(document) = &state.reader.document {
        return document.view(state, p);
    }
    structured_body(state, letter, p)
}
pub(crate) fn structured_body(state: &State, letter: &Letter, p: Palette) -> El {
    let prose = TextStyle::new(15., 400.).lh(24.);
    if letter.blocks.is_empty()
        || letter
            .blocks
            .iter()
            .any(|b| letter.body.get(b.range.clone()).is_none())
    {
        return rich_text(letter, 0..letter.body.len(), prose, p, false, false);
    }
    let mut body = col().w_full().min_w(0.).selection_group(true);
    let mut previous: Option<&BodyBlock> = None;
    for block in &letter.blocks {
        let quoted = block.quote_depth > 0;
        let mut content = match &block.kind {
            BodyKind::InlineImage { cid } => {
                let alt = &letter.body[block.range.clone()];
                match crate::ui::inline_media::image(state, cid, alt) {
                    Some(image) => {
                        let first = letter
                            .spans
                            .partition_point(|s| s.range.end <= block.range.start);
                        if let Some(url) = letter
                            .spans
                            .get(first)
                            .filter(|s| s.range == block.range)
                            .and_then(|s| s.url.as_deref())
                            .and_then(mail_core::message_link)
                        {
                            let menu_url = url.clone();
                            image
                                .key(format!("linked-image-{}", block.range.start))
                                .role("link")
                                .focusable(true)
                                .on_secondary_press(move |s: &mut State, point, tx| {
                                    crate::ui::context_menu::link_menu(s, &menu_url, point, tx)
                                })
                                .cursor(rune::Cursor::Pointer)
                                .label(if alt.is_empty() { &url } else { alt })
                                .help(&url)
                                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                    crate::ui::link_prompt::request(s, &url, tx);
                                })
                        } else {
                            image
                        }
                    }
                    None if !alt.is_empty() => {
                        rich_text(letter, block.range.clone(), prose, p, quoted, false)
                    }
                    None => continue,
                }
            }
            BodyKind::Heading(level) => {
                let size = match level {
                    1 => 23.,
                    2 => 20.,
                    _ => 17.,
                };
                rich_text(
                    letter,
                    block.range.clone(),
                    TextStyle::new(size, 650.).lh(size * 1.32),
                    p,
                    quoted,
                    false,
                )
                .role("heading")
            }
            BodyKind::ListItem { marker, depth } => row()
                .w_full()
                .min_w(0.)
                .gap(7.)
                .pl(12. * f32::from(depth.saturating_sub(1).min(5)))
                .child(label(marker, prose, p.muted).min_w(14.))
                .child(
                    rich_text(letter, block.range.clone(), prose, p, quoted, false)
                        .grow(1.)
                        .min_w(0.),
                ),
            BodyKind::Preformatted => col()
                .w_full()
                .min_w(0.)
                .radius(6.)
                .padding(10.)
                .fill(p.message_surface)
                .child(rich_text(
                    letter,
                    block.range.clone(),
                    TextStyle::new(13., 400.).lh(20.),
                    p,
                    false,
                    true,
                )),
            BodyKind::Paragraph => rich_text(letter, block.range.clone(), prose, p, quoted, false),
        };
        if quoted {
            content = row()
                .w_full()
                .min_w(0.)
                .gap(10.)
                .pl(8. * f32::from(block.quote_depth.saturating_sub(1).min(5)))
                .child(el().w(2.).self_stretch().fill(p.line))
                .child(content.grow(1.).min_w(0.));
        }
        let spacing = match previous {
            None => 0.,
            Some(last)
                if quoted
                    && last.quote_depth == block.quote_depth
                    && letter
                        .body
                        .get(last.range.end..block.range.start)
                        .is_some_and(|gap| !gap.contains("\n\n")) =>
            {
                0.
            }
            Some(last)
                if matches!(
                    (&last.kind, &block.kind),
                    (BodyKind::ListItem { .. }, BodyKind::ListItem { .. })
                ) =>
            {
                4.
            }
            Some(_) if matches!(block.kind, BodyKind::Heading(_)) => 18.,
            Some(_) => 10.,
        };
        body = body.child(content.mt(spacing));
        previous = Some(block);
    }
    body
}

fn rich_text(
    letter: &Letter,
    range: Range<usize>,
    font: TextStyle,
    p: Palette,
    muted: bool,
    mono: bool,
) -> El {
    let text = &letter.body[range.clone()];
    let mut body = label(text, font, if muted { p.muted } else { p.ink })
        .wrap_anywhere()
        .selectable(true);
    let mut styles = Vec::new();
    if mono {
        styles.push(Span::new(0, text.len()).mono());
    }
    let first = letter.spans.partition_point(|s| s.range.end <= range.start);
    for span in letter.spans[first..]
        .iter()
        .take_while(|s| s.range.start < range.end)
    {
        let start = span.range.start.max(range.start) - range.start;
        let end = span.range.end.min(range.end).saturating_sub(range.start);
        if text.get(start..end).is_none() || start == end {
            continue;
        }
        let mut style = Span::new(start, end);
        if span.bold {
            style = style.bold();
        }
        if span.italic {
            style = style.italic();
        }
        if span.code {
            style = style.mono();
            if !mono {
                style = style.size(14.).bg(p.message_surface, 2.);
            }
        }
        if let Some(url) = span.url.as_deref().and_then(mail_core::message_link) {
            style = style.color(p.accent).underline(p.accent);
            body = body.link(Link::new(start..end, &url).help(url));
        }
        styles.push(style);
    }
    body.spans(styles)
        .on_link_secondary(crate::ui::context_menu::link_menu)
        .on_link(crate::ui::link_prompt::request)
}
