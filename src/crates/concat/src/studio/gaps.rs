// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors
//! Mimbre: closing the gap a delete or a trim leaves.
//!
//! With the lanes linked, what closes is the whole timeline and not the one
//! lane the clip came off: the words, the captions and the sounds after the
//! gap were placed against the footage after it, and go where it goes. And
//! only where there is a gap to close: a camera's clip deleted with the
//! game still playing under it leaves the picture running, so nothing
//! moves. The rules are the document's; see `concat_doc::commands::holes`.

use concat_doc::commands::{holds_footage, holes};

use super::*;

/// What moves up when a delete or a trim leaves a gap.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum CloseUp {
    /// Nothing: the gap stays.
    No,
    /// The rest of the lane it is on.
    Lane,
    /// Everything after it on every lane, if no footage plays over it.
    Across,
}

/// One edge of a clip moved by some of its length.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct EdgeCut {
    pub item: ItemId,
    pub edge: TrimEdge,
    pub delta: TickDur,
}

impl EdgeCut {
    fn shortens(&self) -> bool {
        match self.edge {
            TrimEdge::Head => self.delta > TickDur::ZERO,
            TrimEdge::Tail => self.delta < TickDur::ZERO,
        }
    }

    fn command(&self, ripple: bool) -> Command {
        Command::TrimClip {
            item: self.item,
            edge: self.edge,
            delta: self.delta,
            ripple,
        }
    }
}

/// `edit` with the gaps it leaves in `items` closed on every lane but the
/// `fixed` ones, as one step; `None` when it leaves none.
fn closed(
    document: &Document<Doc>,
    items: &[ItemId],
    edit: &Command,
    fixed: &[LaneId],
) -> Option<Command> {
    let after = doc_view::preview(document, edit)?;
    let spans = holes(document, &after, items);
    (!spans.is_empty()).then(|| Command::Batch {
        commands: vec![
            edit.clone(),
            Command::CutTime {
                spans,
                fixed: fixed.to_vec(),
            },
        ],
    })
}

fn has_footage(doc: &Doc) -> bool {
    doc_view::items(doc)
        .iter()
        .any(|(id, _)| holds_footage(doc, *id))
}

/// Clips deleted, closing up as `how` says. `asked` is Delete and close
/// the gap by name: where footage still plays over it, the lane the clips
/// were on closes up on its own rather than nothing at all.
pub(super) fn removal(
    document: &Document<Doc>,
    items: Vec<ItemId>,
    how: CloseUp,
    asked: bool,
    fixed: &[LaneId],
) -> Command {
    let remove = |ripple| Command::RemoveClips {
        items: items.clone(),
        ripple,
    };
    match how {
        CloseUp::No => remove(false),
        CloseUp::Lane => remove(true),
        CloseUp::Across => closed(document, &items, &remove(false), fixed)
            // With no footage on the timeline - a recording being cut -
            // there is only the lane to close.
            .unwrap_or_else(|| remove(asked || !has_footage(document))),
    }
}

/// Clips trimmed, closing up as `how` says.
pub(super) fn trims(
    document: &Document<Doc>,
    cuts: &[EdgeCut],
    how: CloseUp,
    fixed: &[LaneId],
) -> Command {
    let all = |ripple| match cuts {
        [one] => one.command(ripple),
        _ => Command::Batch {
            commands: cuts.iter().map(|cut| cut.command(ripple)).collect(),
        },
    };
    if how != CloseUp::Across || !has_footage(document) {
        return all(how != CloseUp::No);
    }
    // Footage made longer pushes what is after it on its lane, as it did;
    // a caption or a sound made longer moves none of the others.
    if cuts
        .iter()
        .any(|cut| !cut.shortens() && holds_footage(document, cut.item))
    {
        return all(true);
    }
    let items: Vec<ItemId> = cuts.iter().map(|cut| cut.item).collect();
    let plain = all(false);
    closed(document, &items, &plain, fixed).unwrap_or(plain)
}

impl Studio {
    /// How a delete or a trim closes up: the setting's word, and whether
    /// the timeline's lanes are linked.
    pub(super) fn close_up(&self) -> CloseUp {
        if self.prefs.magnetic() {
            self.close_up_asked()
        } else {
            CloseUp::No
        }
    }

    /// The same for an edit that is asked to close up, whatever the
    /// setting.
    pub(super) fn close_up_asked(&self) -> CloseUp {
        if doc_view::sequence(self.committed()).is_some_and(|sequence| sequence.linkage) {
            CloseUp::Across
        } else {
            CloseUp::Lane
        }
    }

    pub(super) fn locked_lanes(&self) -> Vec<LaneId> {
        doc_view::lanes(self.committed())
            .into_iter()
            .filter(|lane| self.lane_locked(*lane))
            .collect()
    }

    /// Makes an edit that may close a gap, and says how many clips nobody
    /// chose went with the stretch it closed: a title that was only over
    /// what is gone, a sound under it.
    pub(super) fn apply_closing(&mut self, command: Command, chosen: &[ItemId]) {
        let ids = |doc: &Doc| -> std::collections::BTreeSet<ItemId> {
            doc_view::items(doc)
                .into_iter()
                .filter(|(_, item)| !item.is_transition())
                .map(|(id, _)| id)
                .collect()
        };
        let before = ids(self.committed());
        self.apply(command);
        let after = ids(self.committed());
        let along = before
            .difference(&after)
            .filter(|id| !chosen.contains(id))
            .count();
        match along {
            0 => {}
            1 => self.notify(&t("studio.gapTookOne"), false),
            _ => self.notify(&crate::i18n::tf("studio.gapTookMany", &[&along]), false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc_view::bench::Bench;
    use concat_doc::model::MediaKind;

    /// Three clips of a video end to end, and a song under none of them.
    fn bench() -> (Bench, [ItemId; 3]) {
        let mut bench = Bench::new();
        let lane = bench.main_lane();
        let media = bench.add_media("a.mov", MediaKind::Video, 4.0);
        let clips = [0.0, 4.0, 8.0].map(|start| bench.add_clip(media, lane, start));
        (bench, clips)
    }

    fn starts(bench: &Bench, clips: &[ItemId]) -> Vec<Option<f64>> {
        clips
            .iter()
            .map(|id| doc_view::item(bench.doc(), *id).map(doc_view::start_s))
            .collect()
    }

    #[test]
    fn a_delete_closes_as_it_is_told() {
        for (how, last) in [
            (CloseUp::No, 8.0),
            (CloseUp::Lane, 4.0),
            (CloseUp::Across, 4.0),
        ] {
            let (mut bench, clips) = bench();
            let command = removal(&bench.document, vec![clips[1]], how, false, &[]);
            bench.apply(&command);
            assert_eq!(
                starts(&bench, &clips),
                [Some(0.0), None, Some(last)],
                "{how:?}"
            );
        }
    }

    #[test]
    fn a_delete_with_footage_left_playing_moves_only_what_is_asked() {
        let (mut bench, clips) = bench();
        let media = bench.add_media("b.mov", MediaKind::Video, 12.0);
        let top = *doc_view::lanes(bench.doc()).last().expect("a lane");
        bench.add_clip(media, top, 0.0);
        let quiet = removal(&bench.document, vec![clips[1]], CloseUp::Across, false, &[]);
        assert!(matches!(quiet, Command::RemoveClips { ripple: false, .. }));
        let asked = removal(&bench.document, vec![clips[1]], CloseUp::Across, true, &[]);
        assert!(matches!(asked, Command::RemoveClips { ripple: true, .. }));
    }

    #[test]
    fn a_trim_closes_what_it_leaves_and_pushes_as_it_grows() {
        let (mut bench, clips) = bench();
        let cut = |delta| {
            [EdgeCut {
                item: clips[0],
                edge: TrimEdge::Tail,
                delta: doc_view::dur(delta),
            }]
        };
        let shorter = trims(&bench.document, &cut(-1.0), CloseUp::Across, &[]);
        bench.apply(&shorter);
        assert_eq!(
            starts(&bench, &clips),
            [Some(0.0), Some(3.0), Some(7.0)],
            "every clip after it moved up"
        );
        let longer = trims(&bench.document, &cut(0.5), CloseUp::Across, &[]);
        assert!(matches!(longer, Command::TrimClip { ripple: true, .. }));
        let plain = trims(&bench.document, &cut(-1.0), CloseUp::No, &[]);
        assert!(matches!(plain, Command::TrimClip { ripple: false, .. }));
    }
}
