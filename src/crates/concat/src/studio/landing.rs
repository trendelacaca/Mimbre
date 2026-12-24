// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors
//! Mimbre: a picture let go over another one goes in there.
//!
//! It used to go to the first lane above with room for it, which for a
//! clip dropped at a cut was a lane over everything, far from where it was
//! let go. Now the clip under it is cut at that place, and the rest of it
//! waits until the new one is over, with everything after it on every lane
//! while the lanes are linked. While the clip is still in hand nothing
//! moves: it is drawn over what it would go into, with a line at the place.
//! The rules are the document's; see `concat_doc::commands::room`.

use concat_doc::commands::{Arrival, MIN_LEN, Room, holds_footage, holes, length_of, room};
use concat_doc::model::MediaKind;

use super::gaps::CloseUp;
use super::*;

type Span = (Tick, Tick);

/// `spans` with each of `cover` taken out of them.
fn without(spans: Vec<Span>, cover: &[Span]) -> Vec<Span> {
    cover.iter().fold(spans, |spans, (start, end)| {
        spans
            .into_iter()
            .flat_map(|(from, to)| [(from, to.min(*start)), (from.max(*end), to)])
            .filter(|(from, to)| from < to)
            .collect()
    })
}

/// Clips let go where they are wanted, over what is there: the room they
/// need, and where they go in it.
pub(super) fn fit(doc: &Doc, moves: &[ClipMove]) -> Option<(Room, Vec<ClipMove>)> {
    let moving: Vec<ItemId> = moves.iter().map(|wanted| wanted.item).collect();
    let arrivals: Vec<Arrival> = moves
        .iter()
        .filter_map(|wanted| {
            let item = doc_view::item(doc, wanted.item).filter(|item| !item.is_transition())?;
            Some(Arrival {
                lane: wanted.lane.unwrap_or(item.lane),
                start: wanted.start,
                len: item.len,
                picture: holds_footage(doc, wanted.item),
            })
        })
        .collect();
    let room = room(doc, &arrivals, &moving)?;
    let moves = moves
        .iter()
        .map(|wanted| ClipMove {
            start: wanted.start + room.shift,
            ..*wanted
        })
        .collect();
    Some((room, moves))
}

/// The edit that lets clips go into the room [`fit`] found, as one step.
///
/// `linked` is whether the other lanes wait too, and `close` how the place
/// the clips came from closes up behind them: a clip taken from later in
/// the video to earlier then swaps places with what is between, and the
/// words and the sounds over it go along with it.
pub(super) fn going_in(
    document: &Document<Doc>,
    room: Room,
    moves: Vec<ClipMove>,
    linked: bool,
    close: CloseUp,
    locked: &[LaneId],
) -> Command {
    let Some(len) = room.len.to_len() else {
        return Command::MoveClips { moves };
    };
    let doc: &Doc = document;
    let clips: Vec<(ItemId, Item, LaneId, Tick)> = moves
        .iter()
        .filter_map(|wanted| {
            let item = doc_view::item(doc, wanted.item)?.clone();
            let lane = wanted.lane.unwrap_or(item.lane);
            Some((wanted.item, item, lane, wanted.start))
        })
        .collect();
    let mut onto: Vec<LaneId> = clips.iter().map(|(_, _, lane, _)| *lane).collect();
    onto.sort();
    onto.dedup();
    let fixed: Vec<LaneId> = if linked {
        locked.to_vec()
    } else {
        doc_view::lanes(doc)
            .into_iter()
            .filter(|lane| !onto.contains(lane))
            .collect()
    };

    // What the clips leave with nothing on it, before anything moves.
    let ids: Vec<ItemId> = moves.iter().map(|wanted| wanted.item).collect();
    let left: Vec<Span> = match close {
        CloseUp::No => Vec::new(),
        CloseUp::Lane => clips
            .iter()
            .filter(|(id, item, ..)| onto.contains(&item.lane) && holds_footage(doc, *id))
            .map(|(_, item, ..)| (item.start, item.start + item.len))
            .collect(),
        CloseUp::Across => doc_view::preview(
            document,
            &Command::RemoveClips {
                items: ids.clone(),
                ripple: false,
            },
        )
        .map(|after| holes(doc, &after, &ids))
        .unwrap_or_default()
        .into_iter()
        .map(|(from, len)| (from, from + len))
        .collect(),
    };
    let mut moves = moves;
    if close == CloseUp::Across
        && let Some((_, item, _, start)) = clips.first()
    {
        let by = *start - item.start;
        let along: Vec<ClipMove> = doc_view::items(doc)
            .into_iter()
            .filter(|(id, item)| {
                !ids.contains(id)
                    && !locked.contains(&item.lane)
                    && !item.is_transition()
                    && !holds_footage(doc, *id)
                    && left
                        .iter()
                        .any(|(from, to)| item.start >= *from && item.start + item.len <= *to)
            })
            .map(|(item, was)| ClipMove {
                item,
                start: was.start + by,
                lane: None,
            })
            .collect();
        moves.extend(along);
    }

    // The same place once there is room, but for what the clips are on now.
    let now = |(from, to): Span| -> Vec<Span> {
        if to <= room.at {
            vec![(from, to)]
        } else if from >= room.at {
            vec![(from + len, to + len)]
        } else {
            vec![(from, room.at), (room.at + len, to + len)]
        }
    };
    let taken: Vec<Span> = clips
        .iter()
        .map(|(_, item, _, start)| (*start, *start + item.len))
        .collect();
    let spans: Vec<(Tick, TickLen)> = without(left.into_iter().flat_map(now).collect(), &taken)
        .into_iter()
        .filter_map(|(from, to)| Some((from, (to - from).to_len()?)))
        .filter(|(_, len)| *len >= MIN_LEN)
        .collect();

    let mut commands = vec![
        Command::OpenTime {
            at: room.at,
            len,
            onto,
            fixed: fixed.clone(),
            moving: moves.iter().map(|wanted| wanted.item).collect(),
        },
        Command::MoveClips { moves },
    ];
    if !spans.is_empty() {
        commands.push(Command::CutTime { spans, fixed });
    }
    Command::Batch { commands }
}

impl Studio {
    /// The room clips in hand need where they are let go; see [`fit`].
    pub(super) fn landing(&self, moves: &[ClipMove]) -> Option<(Room, Vec<ClipMove>)> {
        fit(self.committed(), moves)
    }

    /// The edit a release over other clips ends in, or `None` where the
    /// document would refuse it.
    pub(super) fn landing_edit(&self, room: Room, moves: Vec<ClipMove>) -> Option<Command> {
        let ids: Vec<ItemId> = moves.iter().map(|wanted| wanted.item).collect();
        let command = going_in(
            &self.document,
            room,
            moves,
            self.close_up_asked() == CloseUp::Across,
            self.close_up(),
            &self.locked_lanes(),
        );
        let command = doc_view::sweep_strays(&self.document, command, &ids);
        doc_view::preview(&self.document, &command).map(|_| command)
    }

    /// The lanes with clips in hand drawn where they would go in, over what
    /// is there.
    pub(super) fn hold_over(&mut self, moves: &[ClipMove]) {
        let mut shown = Doc::clone(&self.document);
        for wanted in moves {
            let _ = shown.items.update(wanted.item, |item| {
                item.start = wanted.start;
                item.lane = wanted.lane.unwrap_or(item.lane);
            });
        }
        self.echo = Some(shown);
    }

    /// The room files let go on a lane need, laid end to end from `start`.
    pub(super) fn room_for(&self, media: &[MediaId], lane: LaneId, start: Tick) -> Option<Room> {
        let doc = self.committed();
        let files: Vec<_> = media.iter().filter_map(|id| doc.media.get(*id)).collect();
        let len = files
            .iter()
            .fold(TickDur::ZERO, |sum, file| sum + length_of(file).dur())
            .to_len()?;
        let arrival = Arrival {
            lane,
            start,
            len,
            picture: files
                .iter()
                .any(|file| matches!(file.kind, MediaKind::Video | MediaKind::Image)),
        };
        room(doc, &[arrival], &[])
    }

    /// `place` with room made for it on a lane first, as one step.
    pub(super) fn with_room(&self, room: Room, lane: LaneId, place: Command) -> Command {
        let fixed = if self.close_up_asked() == CloseUp::Across {
            self.locked_lanes()
        } else {
            doc_view::lanes(self.committed())
                .into_iter()
                .filter(|other| *other != lane)
                .collect()
        };
        let open = room.len.to_len().map(|len| Command::OpenTime {
            at: room.at,
            len,
            onto: vec![lane],
            fixed,
            moving: Vec::new(),
        });
        match open {
            Some(open) => Command::Batch {
                commands: vec![open, place],
            },
            None => place,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc_view::bench::Bench;

    /// Three clips of a game end to end, 0-4-8-12, with words over the last.
    fn bench() -> (Bench, [ItemId; 3], ItemId) {
        let mut bench = Bench::new();
        let game = bench.add_media("game.mp4", MediaKind::Video, 4.0);
        let lane = bench.main_lane();
        let clips = [0.0, 4.0, 8.0].map(|start| bench.add_clip(game, lane, start));
        let words = bench
            .apply(&Command::AddTextClip {
                start: doc_view::tick(9.0),
                len: Some(doc_view::len(1.0)),
                lane: Some(bench.lane(0)),
                above: true,
                offset_y: None,
                title: None,
            })
            .created
            .and_then(|id| id.typed())
            .expect("a title");
        (bench, clips, words)
    }

    fn let_go(
        bench: &mut Bench,
        item: ItemId,
        start: f64,
        linked: bool,
        close: CloseUp,
    ) -> Option<Room> {
        let moves = [ClipMove {
            item,
            start: doc_view::tick(start),
            lane: Some(bench.main_lane()),
        }];
        let (room, moves) = fit(bench.doc(), &moves)?;
        let command = going_in(&bench.document, room, moves, linked, close, &[]);
        bench.apply(&command);
        Some(room)
    }

    fn start(bench: &Bench, id: ItemId) -> f64 {
        doc_view::start_s(doc_view::item(bench.doc(), id).expect("still there"))
    }

    #[test]
    fn a_clip_from_another_lane_goes_in_and_the_rest_waits() {
        let (mut bench, clips, words) = bench();
        let bird = bench.add_media("bird.mp4", MediaKind::Video, 11.0);
        let top = bench.lane(1);
        let bird = bench.add_clip(bird, top, 0.0);
        assert!(let_go(&mut bench, bird, 4.0, true, CloseUp::Across).is_some());
        let item = doc_view::item(bench.doc(), bird).expect("still there");
        assert_eq!(item.lane, bench.main_lane());
        assert_eq!(start(&bench, bird), 4.0);
        assert_eq!(clips.map(|id| start(&bench, id)), [0.0, 15.0, 19.0]);
        assert_eq!(start(&bench, words), 20.0);
    }

    #[test]
    fn a_clip_moved_earlier_swaps_places_and_takes_its_words() {
        for (close, clips_at, words_at) in [
            (CloseUp::Across, [0.0, 8.0, 4.0], 5.0),
            (CloseUp::No, [0.0, 8.0, 4.0], 13.0),
        ] {
            let (mut bench, clips, words) = bench();
            let after = bench.add_media("end.mp4", MediaKind::Video, 4.0);
            let lane = bench.main_lane();
            let after = bench.add_clip(after, lane, 12.0);
            let_go(&mut bench, clips[2], 4.0, true, close);
            assert_eq!(clips.map(|id| start(&bench, id)), clips_at, "{close:?}");
            assert_eq!(start(&bench, words), words_at, "{close:?}");
            let last = if close == CloseUp::No { 16.0 } else { 12.0 };
            assert_eq!(start(&bench, after), last, "{close:?}");
        }
    }

    #[test]
    fn a_clip_nudged_over_the_next_changes_nothing_with_gaps_closed() {
        let (mut bench, clips, words) = bench();
        let_go(&mut bench, clips[1], 4.5, true, CloseUp::Across);
        assert_eq!(clips.map(|id| start(&bench, id)), [0.0, 4.0, 8.0]);
        assert_eq!(start(&bench, words), 9.0);
    }

    #[test]
    fn with_the_lanes_unlinked_only_its_own_moves() {
        let (mut bench, clips, words) = bench();
        let_go(&mut bench, clips[2], 4.0, false, CloseUp::Lane);
        assert_eq!(clips.map(|id| start(&bench, id)), [0.0, 8.0, 4.0]);
        assert_eq!(start(&bench, words), 9.0);
    }

    #[test]
    fn a_clip_where_there_is_room_is_left_to_the_move() {
        let (mut bench, clips, _) = bench();
        assert!(let_go(&mut bench, clips[2], 9.0, true, CloseUp::Across).is_none());
        assert!(let_go(&mut bench, clips[2], 8.0, true, CloseUp::Across).is_none());
    }
}
