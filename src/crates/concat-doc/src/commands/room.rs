// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Mimbre: making room for a clip where another one is.
//!
//! A picture let go over another goes in there, as a page goes into a book:
//! what it lands on is cut at that moment, and the rest of it and all that
//! follows wait until the new clip is over. [`room`] says where the timeline
//! opens and by how much, and `openTime` opens it, on every lane, so that a
//! camera stays in step with its game and the words with what they are said
//! over. It is [`super::Command::CutTime`] the other way round.
//!
//! What runs over the place is cut in two where it is footage, or the sound
//! of footage. A song plays on uncut. A title, a still or a layer stays
//! where it is, unless what comes in is shorter than it: then it lasts that
//! much longer. And what went on to the end of the video still does.

use crate::model::{ItemId, LaneId, Model};
use crate::time::{Tick, TickDur, TickLen};

use super::gaps::{Gives, end_of, holds_footage, is_footage, pictures};
use super::place::lanes;
use super::speed::window_limits;
use super::{CommandError, Ed, MIN_LEN};

/// A clip on its way to a lane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Arrival {
    /// The lane it was let go on.
    pub lane: LaneId,
    /// Where.
    pub start: Tick,
    /// How long it is.
    pub len: TickLen,
    /// It is a video or a still, and not words or a sound.
    pub picture: bool,
}

/// How clips let go over others fit in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Room {
    /// How far the clips move first, to meet a cut they missed by a hair.
    pub shift: TickDur,
    /// Where the timeline opens.
    pub at: Tick,
    /// By how much; nothing when meeting the cut was enough.
    pub len: TickDur,
}

/// The room that clips let go over others need. `None` when nothing is in
/// their way, or when no picture among them is over another picture: words
/// and sounds over others go by the rules of the command that places them.
///
/// The clips in `moving` are on their way out of where they are, and are in
/// nobody's way.
#[must_use]
pub fn room(m: &Model, arrivals: &[Arrival], moving: &[ItemId]) -> Option<Room> {
    let first = arrivals.iter().map(|one| one.start).min()?;
    let last = arrivals.iter().map(|one| one.start + one.len).max()?;
    let hits = |shift: TickDur| -> Vec<(Tick, Tick, bool)> {
        arrivals
            .iter()
            .flat_map(|one| {
                let from = one.start + shift;
                m.items
                    .index()
                    .overlapping(one.lane, from, from + one.len)
                    .into_iter()
                    .filter(|(id, _, _)| !moving.contains(id))
                    .map(|(id, start, end)| (start, end, one.picture && holds_footage(m, id)))
            })
            .collect()
    };
    let near = |a: Tick, b: Tick| a != b && a - b < MIN_LEN.dur() && b - a < MIN_LEN.dur();

    // To the cut in front first, then back from the one behind: a clip that
    // was meant to touch another is over it by less than can be seen.
    let mut shift = TickDur::ZERO;
    let mut over = hits(shift);
    let front = over
        .iter()
        .flat_map(|(start, end, _)| [*start, *end])
        .find(|edge| near(*edge, first));
    if let Some(edge) = front {
        shift = edge - first;
        over = hits(shift);
    }
    if let Some(next) = over.iter().map(|(start, _, _)| *start).min()
        && front.is_none()
        && near(next, last)
        && first + (next - last) >= Tick::ZERO
    {
        let back = next - last;
        if hits(back).is_empty() {
            shift = back;
            over.clear();
        }
    }
    let (first, last) = (first + shift, last + shift);
    if over.is_empty() {
        return (shift != TickDur::ZERO).then_some(Room {
            shift,
            at: first,
            len: TickDur::ZERO,
        });
    }
    if !over.iter().any(|(_, _, pictures)| *pictures) {
        return None;
    }
    // Let go in a hole too small for it, the clip starts there all the
    // same, and only what it lacks is made.
    let next = over.iter().map(|(start, _, _)| *start).min()?;
    let at = first.max(next);
    Some(Room {
        shift,
        at,
        len: last - at,
    })
}

impl Ed<'_> {
    /// `openTime`.
    pub(crate) fn open_time(
        &mut self,
        at: Tick,
        len: TickLen,
        onto: &[LaneId],
        fixed: &[LaneId],
        moving: &[ItemId],
    ) -> Result<(), CommandError> {
        let sequence = self.showing()?;
        let at = at.max(Tick::ZERO);
        let last = pictures(self.d, sequence)
            .into_iter()
            .filter(|(id, _, item)| !moving.contains(id) && is_footage(self.d, item))
            .map(|(_, _, item)| end_of(item))
            .max()
            .filter(|end| *end >= at);
        for lane in lanes(self.d, sequence) {
            if onto.contains(&lane) || !fixed.contains(&lane) {
                self.open_lane(lane, at, len, onto.contains(&lane), last, moving)?;
            }
        }
        self.sweep_transitions(sequence)
    }

    /// `onto`: clips come in on this lane, so nothing may go on over the
    /// place.
    fn open_lane(
        &mut self,
        lane: LaneId,
        at: Tick,
        len: TickLen,
        onto: bool,
        last: Option<Tick>,
        moving: &[ItemId],
    ) -> Result<(), CommandError> {
        let on: Vec<(ItemId, Tick, Tick)> = self
            .d
            .items
            .index()
            .on_lane(lane)
            .filter(|(id, _, end)| *end > at && !moving.contains(id))
            .collect();
        for (id, start, end) in on {
            if start >= at {
                self.update(id, |item| item.start = start + len)?;
                continue;
            }
            let gives = self.gives(id);
            if !onto && gives != Gives::Stretch {
                self.outlast(id, len, last, gives == Gives::Length)?;
                continue;
            }
            // Less than a frame on either side of the place is a cut that
            // was meant to be there: what is over it goes, rather than be
            // left as a clip nobody can see.
            let (before, after) = (at - start, end - at);
            if let Some(rest) = after.to_len().filter(|_| before < MIN_LEN.dur()) {
                self.update(id, |item| {
                    item.start = at + len;
                    item.offset += before;
                    item.len = rest;
                })?;
            } else if let Some(rest) = before.to_len().filter(|_| after < MIN_LEN.dur()) {
                self.update(id, |item| item.len = rest)?;
            } else if let Some(tail) = self.split_one(id, at, TickDur::ZERO)? {
                self.update(tail, |item| item.start = at + len)?;
            }
        }
        let on: Vec<(ItemId, Tick, Tick)> = self.d.items.index().transitions_on(lane).collect();
        for (id, start, _) in on {
            if start >= at && !moving.contains(&id) {
                self.update(id, |item| item.start = start + len)?;
            }
        }
        Ok(())
    }

    /// An item over the place that is not cut there. It lasts longer by
    /// what comes in if it went on to the end of the video, as far as its
    /// file does, or if it is `loose` - nothing in it is tied to a moment -
    /// and longer than what comes in, which is then only an aside.
    fn outlast(
        &mut self,
        id: ItemId,
        len: TickLen,
        last: Option<Tick>,
        loose: bool,
    ) -> Result<(), CommandError> {
        let item = self.item(id)?;
        let end = end_of(&item);
        let mut by = if loose && item.len > len {
            len.dur()
        } else {
            match last {
                Some(last) if end + MIN_LEN >= last => (last + len - end).min(len.dur()),
                _ => return Ok(()),
            }
        };
        if let (_, Some(high)) = window_limits(self.d, &item) {
            by = by.min(high - (item.offset + item.len));
        }
        match (item.len.dur() + by).to_len() {
            Some(longer) if by > TickDur::ZERO => self.update(id, |item| item.len = longer),
            _ => Ok(()),
        }
    }
}
