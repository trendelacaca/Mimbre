// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Closing up a cut across every lane: which edits leave a hole, and what
//! taking it out does to everything laid over the footage.

mod short;

use concat_doc::commands::{Command, Edge, holds_footage, holes};
use concat_doc::model::{Content, ItemId, Take};
use concat_doc::{Origin, Tick, TickDur};
use short::*;

impl Bench {
    /// Runs an edit of `items`, then closes up what it left; the holes.
    fn close(&mut self, items: &[ItemId], edit: Command) -> Vec<(f64, f64)> {
        let before = self.doc.clone();
        self.run(edit);
        let spans = holes(before.tables(), self.m(), items);
        let found = spans
            .iter()
            .map(|(at, len)| (at.display_seconds(), (*at + *len).display_seconds()))
            .collect();
        if !spans.is_empty() {
            self.run(Command::CutTime {
                spans,
                fixed: Vec::new(),
            });
        }
        found
    }

    fn delete(&mut self, items: &[ItemId]) -> Vec<(f64, f64)> {
        self.close(
            items,
            Command::RemoveClips {
                items: items.to_vec(),
                ripple: false,
            },
        )
    }
}

#[test]
fn a_stretch_deleted_from_both_lanes_brings_everything_up() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let before = b.text(WORDS, 1.0, 2.0);
    let inside = b.text(WORDS, 5.5, 7.0);
    let after = b.text(WORDS, 9.0, 10.0);
    let last = b.text(WORDS, 12.0, 13.0);
    let music = b.clip(b.song, MUSIC, 0.0, 20.0);
    let mark = b.clip(b.logo, MARK, 0.0, 20.0);

    assert_eq!(b.delete(&[game[1], camera[1]]), vec![(5.0, 8.0)]);
    assert_eq!(b.at(game[2]), (5.0, 17.0));
    assert_eq!(b.at(camera[2]), (5.0, 17.0));
    assert_eq!(b.from(game[2]), 8.0, "the clip is moved, not cut");
    assert_eq!(b.at(before), (1.0, 2.0));
    assert!(
        !b.has(inside),
        "what was only over the stretch goes with it"
    );
    assert_eq!(b.at(after), (6.0, 7.0));
    assert_eq!(b.at(last), (9.0, 10.0));
    assert_eq!(b.at(mark), (0.0, 17.0), "the watermark ends with the video");
    assert_eq!(b.at(music), (0.0, 17.0), "and so does the music");
    assert_eq!(b.from(music), 0.0, "which is not cut in the middle");
}

#[test]
fn a_stretch_the_game_still_plays_under_moves_nothing() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let words = b.text(WORDS, 9.0, 10.0);
    assert_eq!(b.delete(&[camera[1]]), vec![]);
    assert_eq!(b.at(camera[2]), (8.0, 20.0));
    assert_eq!(b.at(words), (9.0, 10.0));
    // The other one after it leaves the hole, and closes both.
    assert_eq!(b.delete(&[game[1]]), vec![(5.0, 8.0)]);
    assert_eq!(b.at(camera[2]), (5.0, 17.0));
    assert_eq!(b.at(game[2]), (5.0, 17.0));
    assert_eq!(b.at(words), (6.0, 7.0));
}

#[test]
fn only_the_part_with_nothing_on_it_closes() {
    let mut b = Bench::new();
    let game =
        [(0.0, 5.0), (5.0, 8.0), (8.0, 20.0)].map(|(from, to)| b.clip(b.video, GAME, from, to));
    let camera = b.clip(b.video, CAMERA, 0.0, 6.0);
    assert_eq!(b.delete(&[game[1]]), vec![(6.0, 8.0)]);
    assert_eq!(b.at(camera), (0.0, 6.0));
    assert_eq!(b.at(game[2]), (6.0, 18.0));
}

#[test]
fn a_hidden_lane_covers_nothing() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    b.run(Command::SetTrackFlag {
        lane: b.lanes[CAMERA],
        flag: concat_doc::commands::LaneFlag::Visible,
        value: false,
    });
    assert_eq!(b.delete(&[game[1]]), vec![(5.0, 8.0)]);
    assert!(!b.has(camera[1]), "it goes with the stretch");
    assert_eq!(b.at(camera[2]), (5.0, 17.0), "and stays in step");
}

#[test]
fn words_and_sounds_alone_leave_no_hole() {
    let mut b = Bench::new();
    b.short();
    let words = b.text(WORDS, 5.0, 6.0);
    let next = b.text(WORDS, 6.0, 7.0);
    let sound = b.clip(b.song, MUSIC, 2.0, 4.0);
    let mark = b.clip(b.logo, MARK, 1.0, 2.0);
    assert_eq!(b.delete(&[words]), vec![]);
    assert_eq!(b.delete(&[sound]), vec![]);
    assert_eq!(b.delete(&[mark]), vec![], "the video goes on under it");
    assert_eq!(b.at(next), (6.0, 7.0));
}

#[test]
fn the_end_of_the_cut_has_nothing_to_close() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let words = b.text(WORDS, 18.0, 19.0);
    assert_eq!(b.delete(&[game[2], camera[2]]), vec![]);
    assert_eq!(b.at(words), (18.0, 19.0));
}

#[test]
fn the_first_clip_deleted_starts_the_cut_at_zero() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let words = b.text(WORDS, 6.0, 7.0);
    assert_eq!(b.delete(&[game[0], camera[0]]), vec![(0.0, 5.0)]);
    assert_eq!(b.at(game[1]), (0.0, 3.0));
    assert_eq!(b.at(words), (1.0, 2.0));
}

#[test]
fn two_stretches_close_at_once() {
    let mut b = Bench::new();
    let game = [(0.0, 2.0), (2.0, 4.0), (4.0, 6.0), (6.0, 9.0), (9.0, 12.0)]
        .map(|(from, to)| b.clip(b.video, GAME, from, to));
    let early = b.text(WORDS, 4.5, 5.0);
    let late = b.text(WORDS, 10.0, 11.0);
    assert_eq!(b.delete(&[game[1], game[3]]), vec![(2.0, 4.0), (6.0, 9.0)]);
    assert_eq!(b.at(game[2]), (2.0, 4.0));
    assert_eq!(b.at(game[4]), (4.0, 7.0));
    assert_eq!(b.at(early), (2.5, 3.0));
    assert_eq!(b.at(late), (5.0, 6.0));
}

#[test]
fn words_across_an_end_of_the_stretch_keep_what_is_left() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let runs_in = b.text(WORDS, 4.0, 6.0);
    let runs_out = b.text(WORDS, 7.0, 9.0);
    let next = b.text(WORDS, 9.0, 10.0);
    b.delete(&[game[1], camera[1]]);
    assert_eq!(b.at(runs_in), (4.0, 5.0), "up to the words that came up");
    assert_eq!(b.at(runs_out), (5.0, 6.0));
    assert_eq!(b.at(next), (6.0, 7.0));

    let mut b = Bench::new();
    let [game, camera] = b.short();
    let alone = b.text(WORDS, 4.0, 6.0);
    b.delete(&[game[1], camera[1]]);
    assert_eq!(b.at(alone), (4.0, 6.0), "whole, with nothing in its way");
}

#[test]
fn a_song_makes_way_for_the_next_and_outlasts_the_video_if_it_did() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let first = b.clip(b.song, MUSIC, 0.0, 10.0);
    let second = b.clip(b.song, MUSIC, 10.0, 30.0);
    b.delete(&[game[1], camera[1]]);
    assert_eq!(b.at(first), (0.0, 7.0));
    assert_eq!(b.at(second), (7.0, 27.0), "it ran past the video before");
    assert_eq!(b.from(second), 10.0);
}

#[test]
fn a_sound_that_starts_in_the_stretch_stays_in_step() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let sound = b.clip(b.song, MUSIC, 7.0, 12.0);
    b.delete(&[game[1], camera[1]]);
    assert_eq!(b.at(sound), (5.0, 9.0));
    assert_eq!(b.from(sound), 8.0, "what was over the stretch is gone");
}

#[test]
fn the_videos_own_sound_is_cut_with_it() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let sound = b.clip(b.video, MUSIC, 0.0, 20.0);
    let mut draft = b.doc.begin("sound", Origin(0));
    draft
        .items
        .update(sound, |item| {
            if let Content::Media(cut) = &mut item.content {
                cut.take = Take::Sound;
            }
        })
        .unwrap();
    b.doc = draft.commit().unwrap().document().clone();
    b.delete(&[game[1], camera[1]]);
    assert_eq!(b.at(sound), (0.0, 5.0));
    let lane = b.lanes[MUSIC];
    let on: Vec<ItemId> = b
        .m()
        .items
        .index()
        .on_lane(lane)
        .map(|(id, ..)| id)
        .collect();
    assert_eq!(on.len(), 2);
    assert_eq!(b.at(on[1]), (5.0, 17.0));
    assert_eq!(b.from(on[1]), 8.0);
}

#[test]
fn a_lane_left_fixed_does_not_move() {
    let mut b = Bench::new();
    b.short();
    let words = b.text(WORDS, 9.0, 10.0);
    let mark = b.text(MARK, 9.0, 10.0);
    b.run(Command::CutTime {
        spans: vec![(secs(5.0), len(3.0))],
        fixed: vec![b.lanes[WORDS]],
    });
    assert_eq!(b.at(words), (9.0, 10.0));
    assert_eq!(b.at(mark), (6.0, 7.0));
}

#[test]
fn a_trim_of_both_closes_what_both_left() {
    let mut b = Bench::new();
    let [game, camera] = b.short();
    let words = b.text(WORDS, 9.0, 10.0);
    let trim = |item, edge, by: f64| Command::TrimClip {
        item,
        edge,
        delta: TickDur::ZERO + (secs(by.abs()) - Tick::ZERO) * by.signum() as i64,
        ripple: false,
    };
    // The heads of the last pair, up to 10 s.
    let items = [game[2], camera[2]];
    let edit = Command::Batch {
        commands: items.map(|id| trim(id, Edge::Head, 2.0)).to_vec(),
    };
    assert_eq!(b.close(&items, edit), vec![(8.0, 10.0)]);
    assert_eq!(b.at(game[2]), (8.0, 18.0));
    assert_eq!(b.from(camera[2]), 10.0);
    assert!(!b.has(words));
    // The tail of the first of one lane alone.
    assert_eq!(b.close(&[game[0]], trim(game[0], Edge::Tail, -1.0)), vec![]);
    assert_eq!(b.at(camera[1]), (5.0, 8.0));
}

#[test]
fn slides_close_up_whatever_mark_is_over_them() {
    let mut b = Bench::new();
    let slides =
        [(0.0, 4.0), (4.0, 8.0), (8.0, 12.0)].map(|(from, to)| b.clip(b.logo, GAME, from, to));
    let mark = b.clip(b.logo, MARK, 0.0, 12.0);
    let sticker = b.clip(b.logo, CAMERA, 1.0, 2.0);
    assert_eq!(b.delete(&[sticker]), vec![], "a slide goes on under it");
    assert_eq!(b.delete(&[slides[1]]), vec![(4.0, 8.0)]);
    assert_eq!(b.at(slides[2]), (4.0, 8.0));
    assert_eq!(b.at(mark), (0.0, 8.0));
}

#[test]
fn only_pictures_hold_footage() {
    let mut b = Bench::new();
    let [game, _] = b.short();
    let words = b.text(WORDS, 0.0, 1.0);
    let song = b.clip(b.song, MUSIC, 0.0, 1.0);
    assert!(holds_footage(b.m(), game[0]));
    assert!(!holds_footage(b.m(), words));
    assert!(!holds_footage(b.m(), song));
}
