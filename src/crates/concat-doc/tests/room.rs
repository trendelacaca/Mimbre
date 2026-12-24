// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A clip let go over another goes in there: where the timeline opens for
//! it, and what that does to everything on the other lanes.

mod short;

use concat_doc::commands::{Arrival, ClipMove, Command, MIN_LEN, Room, holds_footage, room};
use concat_doc::model::{ItemId, LaneId};
use concat_doc::{Tick, TickDur, TickLen};
use short::*;

/// A few ticks, as a place that went through the lanes' seconds is out by.
fn hair() -> TickLen {
    TickLen::new(5_000).unwrap()
}

fn arrival(b: &Bench, item: ItemId, lane: usize, start: Tick) -> Arrival {
    Arrival {
        lane: b.lanes[lane],
        start,
        len: b.item(item).len,
        picture: holds_footage(b.m(), item),
    }
}

impl Bench {
    /// Lets clips go on a lane at a place, as the lanes do; the opening.
    fn let_go(&mut self, clips: &[(ItemId, usize, Tick)], fixed: &[usize]) -> Option<Room> {
        let moving: Vec<ItemId> = clips.iter().map(|(item, ..)| *item).collect();
        let arrivals: Vec<Arrival> = clips
            .iter()
            .map(|(item, lane, start)| arrival(self, *item, *lane, *start))
            .collect();
        let found = room(self.m(), &arrivals, &moving);
        let shift = found.map_or(TickDur::ZERO, |room| room.shift);
        let lanes = |of: &[usize]| -> Vec<LaneId> { of.iter().map(|l| self.lanes[*l]).collect() };
        let onto: Vec<usize> = clips.iter().map(|(_, lane, _)| *lane).collect();
        let open = found.and_then(|room| {
            Some(Command::OpenTime {
                at: room.at,
                len: room.len.to_len()?,
                onto: lanes(&onto),
                fixed: lanes(fixed),
                moving,
            })
        });
        let place = Command::MoveClips {
            moves: clips
                .iter()
                .map(|(item, lane, start)| ClipMove {
                    item: *item,
                    start: *start + shift,
                    lane: Some(self.lanes[*lane]),
                })
                .collect(),
        };
        self.run(Command::Batch {
            commands: open.into_iter().chain([place]).collect(),
        });
        found
    }

    /// What is on a lane, in seconds.
    fn on(&self, lane: usize) -> Vec<(f64, f64)> {
        let on = self.m().items.index().on_lane(self.lanes[lane]);
        on.map(|(id, ..)| self.at(id)).collect()
    }
}

#[test]
fn a_clip_let_go_on_a_cut_goes_in_between() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let before = b.text(WORDS, 1.0, 2.0);
    let after = b.text(WORDS, 9.0, 10.0);
    let bird = b.clip(b.video, MARK, 40.0, 51.0);

    b.let_go(&[(bird, CAMERA, secs(5.0))], &[]);
    assert_eq!(b.at(bird), (5.0, 16.0));
    assert_eq!(b.item(bird).lane, b.lanes[CAMERA], "where it was let go");
    assert_eq!(
        b.on(CAMERA),
        [(0.0, 5.0), (5.0, 16.0), (16.0, 19.0), (19.0, 31.0)]
    );
    assert_eq!(b.on(GAME), [(0.0, 5.0), (16.0, 19.0), (19.0, 31.0)]);
    assert_eq!(b.at(game[1]), b.at(camera[1]), "still in step");
    assert_eq!(b.at(before), (1.0, 2.0));
    assert_eq!(b.at(after), (20.0, 21.0), "words go with their footage");
    assert_eq!(b.lanes.len(), b.m().lanes.ids().count(), "no lane was made");
}

#[test]
fn a_clip_let_go_inside_another_cuts_it_there() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let bird = b.clip(b.video, MARK, 40.0, 44.0);

    b.let_go(&[(bird, GAME, secs(10.0))], &[]);
    assert_eq!(b.at(bird), (10.0, 14.0));
    assert_eq!(b.at(game[2]), (8.0, 10.0));
    assert_eq!(b.at(camera[2]), (8.0, 10.0));
    for lane in [GAME, CAMERA] {
        let index = b.m().items.index().on_lane(b.lanes[lane]);
        let (tail, start, _) = index.last().unwrap();
        assert_eq!(start, secs(14.0));
        assert_eq!(b.at(tail), (14.0, 24.0));
        assert_eq!(b.from(tail), 10.0, "it goes on from where it was cut");
    }
}

#[test]
fn a_pair_goes_in_together() {
    let mut b = Bench::new();
    b.short();
    let pair = [GAME, CAMERA].map(|lane| b.clip(b.video, lane, 40.0, 42.0));
    b.let_go(
        &[(pair[0], GAME, secs(8.0)), (pair[1], CAMERA, secs(8.0))],
        &[],
    );
    for lane in [GAME, CAMERA] {
        assert_eq!(
            b.on(lane),
            [(0.0, 5.0), (5.0, 8.0), (8.0, 10.0), (10.0, 22.0)]
        );
    }
}

#[test]
fn what_lasts_the_whole_video_goes_on_lasting_it() {
    let mut b = Bench::new();
    b.short();
    let music = b.clip(b.song, MUSIC, 0.0, 20.0);
    let mark = b.clip(b.logo, MARK, 0.0, 20.0);
    let short = b.text(WORDS, 9.0, 11.0);
    let long = b.text(WORDS, 11.0, 18.0);
    let bird = b.clip(b.video, GAME, 40.0, 43.0);

    b.let_go(&[(bird, GAME, secs(10.0))], &[]);
    assert_eq!(b.at(music), (0.0, 23.0));
    assert_eq!(b.from(music), 0.0, "the song is not cut");
    assert_eq!(b.at(mark), (0.0, 23.0));
    assert_eq!(b.at(short), (9.0, 11.0), "shorter than what came in");
    assert_eq!(b.at(long), (14.0, 21.0));

    // In the middle of the long one, which lasts that much longer.
    let again = b.clip(b.video, GAME, 50.0, 52.0);
    b.let_go(&[(again, GAME, secs(16.0))], &[]);
    assert_eq!(b.at(long), (14.0, 23.0));
}

#[test]
fn a_song_lasts_no_longer_than_its_file() {
    let mut b = Bench::new();
    b.clip(b.video, GAME, 0.0, 58.0);
    let music = b.clip(b.song, MUSIC, 0.0, 58.0);
    let bird = b.clip(b.video, MARK, 40.0, 50.0);
    b.let_go(&[(bird, GAME, secs(20.0))], &[]);
    assert_eq!(b.at(music), (0.0, 60.0));
}

#[test]
fn a_hole_too_small_is_made_as_long_as_the_clip() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    b.run(Command::RemoveClips {
        items: vec![camera[1]],
        ripple: false,
    });
    let bird = b.clip(b.video, MARK, 40.0, 44.0);
    b.let_go(&[(bird, CAMERA, secs(5.0))], &[]);
    assert_eq!(b.at(bird), (5.0, 9.0));
    assert_eq!(b.at(camera[2]), (9.0, 21.0), "only what was missing");
    assert_eq!(b.at(game[1]), (5.0, 8.0));
    assert_eq!(b.at(game[2]), (9.0, 21.0));

    let small = b.clip(b.video, MARK, 40.0, 42.0);
    b.run(Command::RemoveClips {
        items: vec![bird],
        ripple: false,
    });
    assert_eq!(b.let_go(&[(small, CAMERA, secs(6.0))], &[]), None);
    assert_eq!(b.at(small), (6.0, 8.0));
    assert_eq!(b.at(camera[2]), (9.0, 21.0), "there was room for this one");
}

#[test]
fn lanes_that_are_not_linked_stay() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let words = b.text(WORDS, 9.0, 10.0);
    let bird = b.clip(b.video, MARK, 40.0, 44.0);
    b.let_go(&[(bird, CAMERA, secs(5.0))], &[MUSIC, GAME, WORDS, MARK]);
    assert_eq!(b.at(bird), (5.0, 9.0));
    assert_eq!(b.at(camera[1]), (9.0, 12.0));
    assert_eq!(b.at(game[1]), (5.0, 8.0));
    assert_eq!(b.at(words), (9.0, 10.0));
}

#[test]
fn a_clip_a_hair_off_a_cut_meets_it() {
    for before in [false, true] {
        let mut b = Bench::new();
        b.short();
        let bird = b.clip(b.video, MARK, 40.0, 44.0);
        let start = if before {
            secs(5.0) - hair()
        } else {
            secs(5.0) + hair()
        };
        b.let_go(&[(bird, CAMERA, start)], &[]);
        assert_eq!(b.at(bird), (5.0, 9.0));
        for lane in [GAME, CAMERA] {
            let on = b.m().items.index().on_lane(b.lanes[lane]);
            let shortest = on.map(|(_, start, end)| end - start).min().unwrap();
            assert!(shortest >= MIN_LEN.dur(), "no sliver is left");
        }
        assert_eq!(b.on(GAME), [(0.0, 5.0), (9.0, 12.0), (12.0, 24.0)]);
    }
}

#[test]
fn a_clip_that_fills_a_hole_needs_no_room() {
    let mut b = Bench::new();
    let [_, camera] = b.short();
    b.run(Command::RemoveClips {
        items: vec![camera[1]],
        ripple: false,
    });
    // Its end was to meet the next clip, and is a few ticks past it.
    let bird = b.clip(b.video, MARK, 40.0, 42.0);
    let found = b.let_go(&[(bird, CAMERA, secs(6.0) + hair())], &[]);
    assert_eq!(found.map(|room| room.len), Some(TickDur::ZERO));
    assert_eq!(b.at(bird), (6.0, 8.0));
    assert_eq!(b.at(camera[2]), (8.0, 20.0));

    // Words are held to a cut the same way.
    let first = b.text(WORDS, 2.0, 4.0);
    let second = b.text(MARK, 10.0, 12.0);
    b.let_go(&[(second, WORDS, secs(4.0) - hair())], &[]);
    assert_eq!(b.item(second).lane, b.item(first).lane);
    assert_eq!(b.at(second), (4.0, 6.0));
}

#[test]
fn words_and_sounds_make_no_room() {
    let mut b = Bench::new();
    let [game, _] = b.short();
    b.text(WORDS, 5.0, 7.0);
    let words = b.text(MARK, 10.0, 12.0);
    assert_eq!(b.let_go(&[(words, WORDS, secs(6.0))], &[]), None);
    assert_eq!(b.on(WORDS), [(5.0, 7.0)]);
    let sound = b.clip(b.song, MUSIC, 0.0, 4.0);
    assert_eq!(b.let_go(&[(sound, GAME, secs(6.0))], &[]), None);
    let bird = b.clip(b.video, GAME, 40.0, 44.0);
    assert_eq!(b.let_go(&[(bird, WORDS, secs(6.0))], &[]), None);
    assert_eq!(b.at(game[1]), (5.0, 8.0), "nothing moved");
}

#[test]
fn a_clip_moved_along_its_own_lane_is_in_nobodys_way() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    b.run(Command::RemoveClips {
        items: camera.to_vec(),
        ripple: false,
    });
    // The last goes before the second: 0-5, then it, then 5-8 moved on.
    b.let_go(&[(game[2], GAME, secs(5.0))], &[]);
    assert_eq!(b.at(game[2]), (5.0, 17.0));
    assert_eq!(b.at(game[1]), (17.0, 20.0));
}
