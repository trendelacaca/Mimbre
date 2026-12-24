// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Mimbre: closing up a cut across every lane.
//!
//! Taking a clip out leaves a hole, but only where nothing else goes on
//! showing: with a camera over a game, the camera's stretch deleted on its
//! own leaves the game playing, and moving anything would put the two out
//! of step. [`holes`] finds the stretches an edit left without footage,
//! and `cutTime` takes them out of the timeline, the titles, the captions,
//! the sounds and the watermark moving up with the footage they were laid
//! against.
//!
//! What was only over the stretch goes with it. What runs into it or over
//! it is shortened as its kind asks: a still, a title or a layer loses as
//! much of its length as the timeline did; footage and its own sound lose
//! the stretch itself, so they stay in step; a recording - music, most
//! often - plays on uncut, and only stops where the next thing on its lane
//! starts, or where the footage it ended with ends.

use crate::model::{Content, Item, ItemId, LaneId, MediaKind, Model, SequenceId, Take};
use crate::time::{Tick, TickDur, TickLen};

use super::place::lanes;
use super::{CommandError, Ed, MIN_LEN};

/// What an item gives up when a stretch it runs over is taken out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Gives {
    /// The stretch: it is footage, or the sound of footage.
    Stretch,
    /// As much off its end: nothing in it is tied to a moment.
    Length,
    /// Nothing, but for the room the next item needs: a recording.
    Nothing,
}

/// A picture made of footage: a clip of a video, or a timeline in a
/// timeline.
pub(super) fn is_footage(m: &Model, item: &Item) -> bool {
    match &item.content {
        Content::Nest(_) => true,
        Content::Media(cut) => {
            cut.take != Take::Sound
                && m.media
                    .get(cut.media)
                    .is_some_and(|media| media.kind == MediaKind::Video)
        }
        _ => false,
    }
}

fn is_image(m: &Model, item: &Item) -> bool {
    matches!(&item.content, Content::Media(cut)
        if m.media.get(cut.media).is_some_and(|media| media.kind == MediaKind::Image))
}

/// A picture that is a clip, not one drawn over the clips.
fn is_picture(m: &Model, item: &Item) -> bool {
    is_footage(m, item) || is_image(m, item)
}

pub(super) fn end_of(item: &Item) -> Tick {
    item.start + item.len
}

/// The pictures of a sequence on its visible lanes, each with how far up
/// the stack its lane is.
pub(super) fn pictures(m: &Model, sequence: SequenceId) -> Vec<(ItemId, usize, &Item)> {
    lanes(m, sequence)
        .into_iter()
        .enumerate()
        .filter(|(_, lane)| m.lanes.get(*lane).is_some_and(|lane| lane.visible))
        .flat_map(|(at, lane)| {
            m.items
                .index()
                .on_lane(lane)
                .filter_map(move |(id, _, _)| Some((id, at, &**m.items.get(id)?)))
        })
        .filter(|(_, _, item)| is_picture(m, item))
        .collect()
}

/// `[from, to)` with `cover` taken out of it.
fn uncovered(spans: Vec<(Tick, Tick)>, cover: (Tick, Tick)) -> Vec<(Tick, Tick)> {
    spans
        .into_iter()
        .flat_map(|(from, to)| [(from, to.min(cover.0)), (from.max(cover.1), to)])
        .filter(|(from, to)| from < to)
        .collect()
}

/// Whether a clip is a picture that closing up is for: what a delete or a
/// trim of it leaves is a hole. A title's or a sound's is not.
#[must_use]
pub fn holds_footage(m: &Model, item: ItemId) -> bool {
    m.items.get(item).is_some_and(|item| is_picture(m, item))
}

/// The stretches an edit left with nothing playing: where the clips in
/// `edited` showed in `before` and no longer do in `after`, and no other
/// footage does either, with more of the cut to come after them. A still
/// taken off the top of another leaves none; nor does the end of the cut,
/// where there is nothing to bring up.
#[must_use]
pub fn holes(before: &Model, after: &Model, edited: &[ItemId]) -> Vec<(Tick, TickLen)> {
    let mut found: Vec<(Tick, Tick)> = Vec::new();
    for id in edited {
        let Some(was) = before.items.get(*id).filter(|i| is_picture(before, i)) else {
            continue;
        };
        let Some(lane) = before.lanes.get(was.lane).filter(|lane| lane.visible) else {
            continue;
        };
        let mut left = vec![(was.start, end_of(was))];
        if let Some(now) = after.items.get(*id) {
            left = uncovered(left, (now.start, end_of(now)));
        }
        let showing = pictures(after, lane.sequence);
        let place = lanes(after, lane.sequence)
            .iter()
            .position(|other| *other == was.lane)
            .unwrap_or(0);
        let still = is_image(before, was);
        for (_, at, item) in &showing {
            // A still beneath a video is a background, and one above it a
            // watermark: neither is what plays there.
            if is_footage(after, item) || (still && *at < place) {
                left = uncovered(left, (item.start, end_of(item)));
            }
        }
        left.retain(|(_, to)| showing.iter().any(|(_, _, item)| item.start >= *to));
        found.extend(left);
    }
    joined(found)
        .into_iter()
        .filter_map(|(from, to)| Some((from, (to - from).to_len()?)))
        // A sliver under the shortest clip is two cuts meant as one.
        .filter(|(_, len)| *len >= MIN_LEN)
        .collect()
}

/// Spans in time order, those that touch or overlap made one.
fn joined(mut spans: Vec<(Tick, Tick)>) -> Vec<(Tick, Tick)> {
    spans.sort();
    let mut out: Vec<(Tick, Tick)> = Vec::new();
    for (from, to) in spans {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

/// Where an item goes when a stretch is taken out: its place, and how much
/// of its head is gone.
struct Landing {
    id: ItemId,
    start: Tick,
    skipped: TickDur,
    end: Tick,
}

impl Ed<'_> {
    /// `cutTime`.
    pub(crate) fn cut_time(
        &mut self,
        spans: &[(Tick, TickLen)],
        fixed: &[LaneId],
    ) -> Result<(), CommandError> {
        let sequence = self.showing()?;
        let spans = spans.iter().map(|(at, len)| (*at, *at + *len)).collect();
        // The last first, so taking one out moves none still to come.
        for (from, to) in joined(spans).into_iter().rev() {
            let from = from.max(Tick::ZERO);
            if from < to {
                self.cut_stretch(sequence, from, to, fixed)?;
            }
        }
        self.sweep_transitions(sequence)
    }

    fn cut_stretch(
        &mut self,
        sequence: SequenceId,
        from: Tick,
        to: Tick,
        fixed: &[LaneId],
    ) -> Result<(), CommandError> {
        // Where the footage ends once the stretch is out of it: a sound
        // that did not outlast it does not come to.
        let last = pictures(self.d, sequence)
            .into_iter()
            .filter(|(_, _, item)| is_footage(self.d, item))
            .map(|(_, _, item)| end_of(item))
            .max()
            .filter(|end| *end >= to);
        for lane in lanes(self.d, sequence) {
            if !fixed.contains(&lane) {
                self.cut_lane(lane, from, to, last)?;
            }
        }
        Ok(())
    }

    fn cut_lane(
        &mut self,
        lane: LaneId,
        from: Tick,
        to: Tick,
        last: Option<Tick>,
    ) -> Result<(), CommandError> {
        let by = to - from;
        // Footage under the whole stretch is cut at its far end: what is
        // after it moves up with the rest, and what is before it is
        // shortened below.
        let over: Vec<ItemId> = self
            .d
            .items
            .index()
            .overlapping(lane, from, to)
            .into_iter()
            .filter(|(id, start, end)| {
                *start < from && *end > to && self.gives(*id) == Gives::Stretch
            })
            .map(|(id, _, _)| id)
            .collect();
        for id in over {
            self.split_one(id, to, TickDur::ZERO)?;
        }

        let on: Vec<(ItemId, Tick, Tick)> = self.d.items.index().on_lane(lane).collect();
        let mut landings: Vec<Landing> = Vec::new();
        let mut gone: Vec<ItemId> = Vec::new();
        for (id, start, end) in on {
            let landing = |start, skipped, end| Landing {
                id,
                start,
                skipped,
                end,
            };
            landings.push(if start >= to {
                landing(start - by, TickDur::ZERO, end - by)
            } else if end <= from {
                landing(start, TickDur::ZERO, end)
            } else if start >= from {
                if end <= to {
                    gone.push(id);
                    continue;
                }
                landing(from, to - start, end - by)
            } else {
                let gives = self.gives(id);
                let end = match last {
                    _ if gives == Gives::Stretch => end.min(from),
                    _ if gives == Gives::Length && end > to => end - by,
                    Some(last) if end <= last => end.min(last - by),
                    _ => end,
                };
                landing(start, TickDur::ZERO, end)
            });
        }
        // What still runs on past the stretch makes way for what came up.
        for at in 1..landings.len() {
            let next = landings[at].start;
            let held = &mut landings[at - 1];
            held.end = held.end.min(next);
        }

        for id in gone {
            self.take_out(id)?;
        }
        for landing in landings {
            let item = self.item(landing.id)?;
            if landing.start == item.start && landing.end == end_of(&item) {
                continue;
            }
            match (landing.end - landing.start).to_len() {
                Some(len) if len >= MIN_LEN.min(item.len) => self.update(landing.id, |item| {
                    item.start = landing.start;
                    item.offset += landing.skipped;
                    item.len = len;
                })?,
                _ => self.take_out(landing.id)?,
            }
        }
        self.cut_transitions(lane, from, to)
    }

    /// The transitions of a lane: one on either end of the stretch is over
    /// the cut it leaves, and of two brought together the first stays.
    fn cut_transitions(&mut self, lane: LaneId, from: Tick, to: Tick) -> Result<(), CommandError> {
        let by = to - from;
        let on: Vec<(ItemId, Tick, Tick)> = self.d.items.index().transitions_on(lane).collect();
        let mut taken = Tick::ZERO;
        for (id, start, end) in on {
            if start < from {
                taken = taken.max(end);
                continue;
            }
            let start = start - by;
            if end <= to || start < taken {
                self.take_out(id)?;
                continue;
            }
            taken = end - by;
            self.update(id, |item| item.start = start)?;
        }
        Ok(())
    }

    pub(super) fn gives(&self, id: ItemId) -> Gives {
        let Some(item) = self.d.items.get(id) else {
            return Gives::Nothing;
        };
        match &item.content {
            Content::Media(cut) => match self.d.media.get(cut.media).map(|media| &media.kind) {
                Some(MediaKind::Image) => Gives::Length,
                // A video's sound is footage's while its picture is on the
                // timeline too, and a recording of its own once it is not.
                Some(MediaKind::Video)
                    if cut.take != Take::Sound || self.shows_picture_of(item) =>
                {
                    Gives::Stretch
                }
                _ => Gives::Nothing,
            },
            Content::Nest(_) => Gives::Stretch,
            Content::Title(_) | Content::Shape(_) | Content::Layer | Content::SoundLayer => {
                Gives::Length
            }
            Content::Transition(_) | Content::Unknown { .. } => Gives::Nothing,
        }
    }

    /// Whether the file a sound came from is on the same timeline as a
    /// picture.
    fn shows_picture_of(&self, sound: &Item) -> bool {
        let Content::Media(cut) = &sound.content else {
            return false;
        };
        let home = |item: &Item| self.d.lanes.get(item.lane).map(|lane| lane.sequence);
        self.d
            .items
            .index()
            .using_media(cut.media)
            .filter_map(|id| self.d.items.get(id))
            .any(|item| home(item) == home(sound) && is_footage(self.d, item))
    }
}
