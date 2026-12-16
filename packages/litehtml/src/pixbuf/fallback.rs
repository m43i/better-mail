//! Better Mail: the fonts that stand in for letters a font lacks.
//!
//! cosmic-text looks through a fixed list of families, and only those with the exact weight and
//! style of the text. Browsers on Linux take the first font in fontconfig's order that has the
//! letter, which also decides how tall its line gets. Other systems keep cosmic-text's lists.

use std::collections::HashMap;

use cosmic_text::{
    fontdb::{Database, ID},
    rustybuzz::ttf_parser,
    Style,
};

use super::InstalledFont;

#[derive(Default)]
pub(super) struct Fallbacks {
    order: Option<Vec<ID>>,
    /// Whether a font has a letter. Reading it from the font file takes a few system calls.
    has_letter: HashMap<(ID, char), bool>,
    found: HashMap<char, Option<ID>>,
}

impl Fallbacks {
    /// `text` in runs of one font each, `None` standing for `font` itself. Empty when `font` draws
    /// all of it.
    pub(super) fn split<'t>(
        &mut self,
        db: &Database,
        font: &InstalledFont,
        text: &'t str,
    ) -> Vec<(&'t str, Option<InstalledFont>)> {
        let mut runs: Vec<(usize, Option<ID>)> = Vec::new();
        let mut letters = text.char_indices().peekable();
        while let Some((at, letter)) = letters.next() {
            if joins_previous(letter) {
                continue;
            }
            let is_emoji = matches!(letters.peek(), Some((_, '\u{fe0f}'))) || is_emoji(letter);
            let id = if letter.is_whitespace() && self.has(db, font.id, letter) {
                None
            } else if is_emoji {
                self.emoji(db)
                    .or_else(|| self.stand_in(db, font.id, letter))
            } else {
                self.stand_in(db, font.id, letter)
            };
            if runs.is_empty() && at > 0 {
                // Spaces before the first letter are the font's own.
                runs.push((0, None));
            }
            if runs.last().is_none_or(|(_, last)| *last != id) {
                runs.push((at, id));
            }
        }
        if runs.iter().all(|(_, id)| id.is_none()) {
            return Vec::new();
        }
        let italic = font.style != Style::Normal || font.is_slanted;
        let ends = runs.iter().skip(1).map(|(start, _)| *start);
        let ends: Vec<usize> = ends.chain([text.len()]).collect();
        runs.iter()
            .zip(ends)
            .map(|((start, id), end)| {
                let font = id
                    .and_then(|id| db.face(id))
                    .map(|face| InstalledFont::new(face, face.weight.0, italic && !is_color(face)));
                (&text[*start..end], font)
            })
            .collect()
    }

    /// The font for a letter `font` lacks, `None` when it has it or no font does.
    fn stand_in(&mut self, db: &Database, font: ID, letter: char) -> Option<ID> {
        if self.has(db, font, letter) {
            return None;
        }
        if let Some(found) = self.found.get(&letter) {
            return *found;
        }
        let order = self.order(db).to_vec();
        let found = order.into_iter().find(|id| self.has(db, *id, letter));
        self.found.insert(letter, found);
        found
    }

    fn emoji(&mut self, db: &Database) -> Option<ID> {
        self.order(db)
            .iter()
            .copied()
            .find(|id| db.face(*id).is_some_and(is_color))
    }

    fn has(&mut self, db: &Database, font: ID, letter: char) -> bool {
        *self.has_letter.entry((font, letter)).or_insert_with(|| {
            db.with_face_data(font, |data, index| {
                ttf_parser::Face::parse(data, index)
                    .is_ok_and(|face| face.glyph_index(letter).is_some())
            })
            .unwrap_or_default()
        })
    }

    fn order(&mut self, db: &Database) -> &[ID] {
        self.order.get_or_insert_with(|| system_order(db))
    }
}

fn is_color(face: &cosmic_text::fontdb::FaceInfo) -> bool {
    face.post_script_name.contains("Emoji")
}

/// The installed fonts in the order fontconfig would try them, without those that add no letters.
#[cfg(all(unix, not(target_os = "macos")))]
fn system_order(db: &Database) -> Vec<ID> {
    use cosmic_text::fontdb::Source;
    let Ok(output) = std::process::Command::new("fc-match")
        .args(["-s", "-f", "%{index}\t%{file}\n", ":scalable=true"])
        .output()
    else {
        return Vec::new();
    };
    let ids: HashMap<(String, u32), ID> = db
        .faces()
        .filter_map(|face| match &face.source {
            Source::File(path) | Source::SharedFile(path, _) => {
                Some(((path.to_string_lossy().into_owned(), face.index), face.id))
            }
            Source::Binary(_) => None,
        })
        .collect();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (index, path) = line.split_once('\t')?;
            // The upper half names an instance of a variable font.
            let index = index.parse::<u32>().ok()? & 0xffff;
            ids.get(&(path.to_string(), index)).copied()
        })
        .collect()
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn system_order(_db: &Database) -> Vec<ID> {
    Vec::new()
}

/// Marks and joiners that stay in the font of the letter before them.
fn joins_previous(letter: char) -> bool {
    letter.is_control()
        || matches!(letter,
            '\u{ad}' | '\u{300}'..='\u{36f}' | '\u{61c}' | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{20d0}'..='\u{20ff}'
            | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}'
            | '\u{e0000}'..='\u{e0fff}')
}

/// Letters that are pictures unless a variation selector says otherwise (Emoji_Presentation).
fn is_emoji(letter: char) -> bool {
    matches!(letter,
        '\u{231a}'..='\u{231b}' | '\u{23e9}'..='\u{23ec}' | '\u{23f0}' | '\u{23f3}'
        | '\u{25fd}'..='\u{25fe}' | '\u{2614}'..='\u{2615}' | '\u{2648}'..='\u{2653}'
        | '\u{267f}' | '\u{2693}' | '\u{26a1}' | '\u{26aa}'..='\u{26ab}'
        | '\u{26bd}'..='\u{26be}' | '\u{26c4}'..='\u{26c5}' | '\u{26ce}' | '\u{26d4}'
        | '\u{26ea}' | '\u{26f2}'..='\u{26f3}' | '\u{26f5}' | '\u{26fa}' | '\u{26fd}'
        | '\u{2705}' | '\u{270a}'..='\u{270b}' | '\u{2728}' | '\u{274c}' | '\u{274e}'
        | '\u{2753}'..='\u{2755}' | '\u{2757}' | '\u{2795}'..='\u{2797}' | '\u{27b0}'
        | '\u{27bf}' | '\u{2b1b}'..='\u{2b1c}' | '\u{2b50}' | '\u{2b55}' | '\u{1f004}'
        | '\u{1f0cf}' | '\u{1f18e}' | '\u{1f191}'..='\u{1f19a}' | '\u{1f1e6}'..='\u{1f201}'
        | '\u{1f21a}' | '\u{1f22f}' | '\u{1f232}'..='\u{1f236}' | '\u{1f238}'..='\u{1f23a}'
        | '\u{1f250}'..='\u{1f251}' | '\u{1f300}'..='\u{1f320}' | '\u{1f32d}'..='\u{1f335}'
        | '\u{1f337}'..='\u{1f37c}' | '\u{1f37e}'..='\u{1f393}' | '\u{1f3a0}'..='\u{1f3ca}'
        | '\u{1f3cf}'..='\u{1f3d3}' | '\u{1f3e0}'..='\u{1f3f0}' | '\u{1f3f4}'
        | '\u{1f3f8}'..='\u{1f43e}' | '\u{1f440}' | '\u{1f442}'..='\u{1f4fc}'
        | '\u{1f4ff}'..='\u{1f53d}' | '\u{1f54b}'..='\u{1f54e}' | '\u{1f550}'..='\u{1f567}'
        | '\u{1f57a}' | '\u{1f595}'..='\u{1f596}' | '\u{1f5a4}' | '\u{1f5fb}'..='\u{1f64f}'
        | '\u{1f680}'..='\u{1f6c5}' | '\u{1f6cc}' | '\u{1f6d0}'..='\u{1f6d2}'
        | '\u{1f6d5}'..='\u{1f6d8}' | '\u{1f6dc}'..='\u{1f6df}' | '\u{1f6eb}'..='\u{1f6ec}'
        | '\u{1f6f4}'..='\u{1f6fc}' | '\u{1f7e0}'..='\u{1f7eb}' | '\u{1f7f0}'
        | '\u{1f90c}'..='\u{1f93a}' | '\u{1f93c}'..='\u{1f945}' | '\u{1f947}'..='\u{1f9ff}'
        | '\u{1fa70}'..='\u{1faff}')
}
