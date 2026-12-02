// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Mimbre
//! Mimbre: automatic subtitles the way Tren writes them by hand. Short
//! pieces of two to four words, starting in lower case and with no full
//! stop at the end, in the bouncing subtitle look, in Spanish unless the
//! sheet says otherwise.

use concat_doc::commands::{Command, ItemPatch};
use concat_doc::model::Motion;
use concat_speech::transcribe::Segment;

use crate::doc_view;
use crate::studio::Studio;

/// The look automatic subtitles take until another is picked.
pub const STYLE: &str = "mimbre.subtitulo-rebote";
/// The language they are heard in until another is picked.
pub const LANGUAGE: &str = "es";

/// Most words a piece holds.
const WORDS: usize = 4;
/// Most characters a piece holds, about.
const CHARS: usize = 22;
/// A pause this long between two words starts a new piece.
const PAUSE: f64 = 0.3;

/// A piece of what was said, in seconds from the start of what was heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// The words as Tren writes a subtitle: one line, the first letter in
/// lower case, and no full stop (or comma) at the end. A question or an
/// exclamation keeps its mark.
pub fn tidy(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = joined
        .trim_end_matches(|c: char| c == '.' || c == ',' || c == ';' || c == ':' || c == '…')
        .trim()
        .to_owned();
    // The first letter, past any opening ¿ ¡ or quote.
    if let Some((at, first)) = out.char_indices().find(|(_, c)| c.is_alphabetic())
        && first.is_uppercase()
    {
        let lower: String = first.to_lowercase().collect();
        out.replace_range(at..at + first.len_utf8(), &lower);
    }
    out
}

/// Whether a word ends a sentence.
fn ends_sentence(word: &str) -> bool {
    word.trim_end_matches(['"', '\'', '”', '»', ')'])
        .ends_with(['.', '!', '?', '…'])
}

/// The words of `segments` cut into short pieces. Words timed on their own
/// keep their times; a line timed only as a whole shares its time out by
/// the length of each piece's words.
pub fn pieces(segments: &[Segment]) -> Vec<Piece> {
    // Every word with its time.
    let mut words: Vec<(f64, f64, String)> = Vec::new();
    for segment in segments {
        if !segment.words.is_empty() {
            for word in &segment.words {
                if !word.text.trim().is_empty() {
                    words.push((word.start, word.end, word.text.trim().to_owned()));
                }
            }
            continue;
        }
        let said: Vec<&str> = segment.text.split_whitespace().collect();
        let total: usize = said.iter().map(|w| w.chars().count() + 1).sum();
        if total == 0 {
            continue;
        }
        let span = (segment.end - segment.start).max(0.0);
        let mut at = segment.start;
        for word in said {
            let share = span * (word.chars().count() + 1) as f64 / total as f64;
            words.push((at, at + share, word.to_owned()));
            at += share;
        }
    }
    let mut out = Vec::new();
    let mut piece: Vec<&(f64, f64, String)> = Vec::new();
    let flush = |piece: &mut Vec<&(f64, f64, String)>, out: &mut Vec<Piece>| {
        if let (Some(first), Some(last)) = (piece.first(), piece.last()) {
            let text = tidy(
                &piece
                    .iter()
                    .map(|(_, _, word)| word.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            if !text.is_empty() {
                out.push(Piece {
                    start: first.0,
                    end: last.1.max(first.0),
                    text,
                });
            }
        }
        piece.clear();
    };
    for (index, word) in words.iter().enumerate() {
        if let Some(last) = piece.last() {
            let length: usize = piece.iter().map(|(_, _, w)| w.chars().count() + 1).sum();
            let full = piece.len() >= WORDS || length + word.2.chars().count() > CHARS;
            if full || word.0 - last.1 >= PAUSE {
                flush(&mut piece, &mut out);
            }
        }
        piece.push(word);
        let next_far = words
            .get(index + 1)
            .is_none_or(|next| next.0 - word.1 >= PAUSE);
        if ends_sentence(&word.2) || next_far {
            flush(&mut piece, &mut out);
        }
    }
    flush(&mut piece, &mut out);
    out
}

/// The entrance and exit of the caption look in use, laid on the titles
/// just placed as captions between `from` and `to` (timeline seconds)
/// that have none, each shortened to fit its title.
pub fn motion_commands(studio: &Studio, from: f64, to: f64) -> Vec<Command> {
    let id = super::captions::caption_style_id(studio);
    let Some(motion) = studio
        .text_presets
        .iter()
        .find(|preset| preset.id == id)
        .map(|preset| preset.motion.clone())
        .filter(|motion| motion.enter.is_some() || motion.exit.is_some())
    else {
        return Vec::new();
    };
    let doc = studio.doc();
    doc_view::items(doc)
        .into_iter()
        .filter(|(_, item)| {
            doc_view::title(item).is_some()
                && item.picture.motion == Motion::default()
                && doc
                    .lanes
                    .get(item.lane)
                    .is_some_and(|lane| lane.captions.is_some())
        })
        .filter(|(_, item)| {
            let start = doc_view::start_s(item);
            start >= from - 0.01 && start <= to + 0.01
        })
        .map(|(id, item)| {
            let mut fitted = motion.clone();
            let room = doc_view::len_s(item) * 0.4;
            for step in [&mut fitted.enter, &mut fitted.exit].into_iter().flatten() {
                let secs = doc_view::dur_secs(step.len.dur()).min(room).max(0.05);
                if let Some(len) = concat_doc::TickLen::new(doc_view::dur(secs).get()) {
                    step.len = len;
                }
            }
            Command::UpdateClip {
                item: id,
                patch: ItemPatch {
                    motion: Some(fitted),
                    ..ItemPatch::default()
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Piece, pieces, tidy};
    use concat_speech::transcribe::Segment;

    #[test]
    fn a_subtitle_is_written_the_way_tren_writes_it() {
        assert_eq!(tidy("Hola, ¿Cómo estás?"), "hola, ¿Cómo estás?");
        assert_eq!(tidy("Vamos a jugar."), "vamos a jugar");
        assert_eq!(tidy("¡Qué golazo!"), "¡qué golazo!");
        assert_eq!(tidy("Y después,"), "y después");
    }

    #[test]
    fn a_line_is_cut_into_short_pieces() {
        let segments = vec![Segment {
            start: 0.0,
            end: 4.0,
            text: "Como vas a combinar el fulbito con algo. Dale.".to_owned(),
            words: Vec::new(),
        }];
        let cut = pieces(&segments);
        let texts: Vec<&str> = cut.iter().map(|piece| piece.text.as_str()).collect();
        assert_eq!(
            texts,
            ["como vas a combinar", "el fulbito con algo", "dale"]
        );
        assert!(
            cut.windows(2)
                .all(|pair| pair[0].end <= pair[1].start + 1e-9)
        );
        let Piece { start, .. } = &cut[0];
        assert_eq!(*start, 0.0);
    }
}
