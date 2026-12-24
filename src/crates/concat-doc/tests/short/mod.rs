// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A short for the phone as they are cut, for the tests of what an edit
//! does to every lane: the music on the lowest lane, the game over it, the
//! camera over that, then the words and the watermark.

#![allow(dead_code, reason = "each test file uses its own part of it")]

use concat_doc::commands::{ClipMove, Command, Edge, run};
use concat_doc::model::{Item, ItemId, LaneId, Media, MediaId, MediaKind, Model, Size};
use concat_doc::{Document, Origin, TICKS_PER_SECOND, Tick, TickLen};

pub const MUSIC: usize = 0;
pub const GAME: usize = 1;
pub const CAMERA: usize = 2;
pub const WORDS: usize = 3;
pub const MARK: usize = 4;

pub fn secs(s: f64) -> Tick {
    Tick::new((s * TICKS_PER_SECOND as f64).round() as i64)
}

pub fn len(s: f64) -> TickLen {
    (secs(s) - Tick::ZERO).to_len().unwrap()
}

pub struct Bench {
    pub doc: Document<Model>,
    pub lanes: Vec<LaneId>,
    pub video: MediaId,
    pub song: MediaId,
    pub logo: MediaId,
}

pub fn run_on(doc: &mut Document<Model>, command: Command) -> Option<concat_doc::AnyId> {
    let outcome = run(doc, &command, Origin(0)).unwrap_or_else(|e| panic!("{e}"));
    if let Some(commit) = outcome.commit {
        *doc = commit.document().clone();
    }
    outcome.applied.created
}

pub fn file(name: &str, kind: MediaKind, seconds: Option<f64>) -> Media {
    Media {
        path: name.to_owned(),
        name: name.to_owned(),
        kind,
        length: seconds.map(len),
        size: (seconds.is_none() || name.ends_with("mp4"))
            .then(|| Size::new(1080, 1920))
            .flatten(),
        has_sound: seconds.is_some(),
        ..Media::default()
    }
}

impl Bench {
    pub fn new() -> Bench {
        let mut doc = Document::new();
        run_on(&mut doc, Command::AddTimeline);
        run_on(&mut doc, Command::AddTrack { bottom: false });
        let mut add = |media| {
            run_on(&mut doc, Command::AddMedia { media })
                .unwrap()
                .typed()
                .unwrap()
        };
        let video = add(file("game.mp4", MediaKind::Video, Some(60.0)));
        let song = add(file("song.mp3", MediaKind::Audio, Some(60.0)));
        let logo = add(file("logo.png", MediaKind::Image, None));
        let showing = doc.tables().view.showing.unwrap();
        let lanes = doc.tables().lanes.index().of(showing);
        let lanes: Vec<LaneId> = lanes.map(|(id, _)| id).collect();
        assert_eq!(lanes.len(), MARK + 1);
        Bench {
            doc,
            lanes,
            video,
            song,
            logo,
        }
    }

    pub fn m(&self) -> &Model {
        self.doc.tables()
    }

    pub fn run(&mut self, command: Command) -> Option<concat_doc::AnyId> {
        run_on(&mut self.doc, command)
    }

    /// `media` from `from` to `to` on a lane, its own seconds the same.
    pub fn clip(&mut self, media: MediaId, lane: usize, from: f64, to: f64) -> ItemId {
        let id: ItemId = self
            .run(Command::AddClipAtFirstFree {
                media,
                start: secs(200.0),
            })
            .unwrap()
            .typed()
            .unwrap();
        let whole = self.item(id).len;
        self.run(Command::TrimClip {
            item: id,
            edge: Edge::Tail,
            delta: secs(to) - (Tick::ZERO + whole),
            ripple: false,
        });
        self.run(Command::TrimClip {
            item: id,
            edge: Edge::Head,
            delta: secs(from) - Tick::ZERO,
            ripple: false,
        });
        self.run(Command::MoveClips {
            moves: vec![ClipMove {
                item: id,
                start: secs(from),
                lane: Some(self.lanes[lane]),
            }],
        });
        assert_eq!(self.at(id), (from, to));
        assert_eq!(self.item(id).lane, self.lanes[lane]);
        id
    }

    pub fn text(&mut self, lane: usize, from: f64, to: f64) -> ItemId {
        self.run(Command::AddTextClip {
            start: secs(from),
            len: Some(len(to - from)),
            lane: self.lanes.get(lane).copied(),
            above: true,
            offset_y: None,
            title: None,
        })
        .unwrap()
        .typed()
        .unwrap()
    }

    pub fn item(&self, id: ItemId) -> Item {
        (**self.m().items.get(id).unwrap()).clone()
    }

    pub fn has(&self, id: ItemId) -> bool {
        self.m().items.contains(id)
    }

    /// Where an item is, in seconds.
    pub fn at(&self, id: ItemId) -> (f64, f64) {
        let item = self.item(id);
        (
            item.start.display_seconds(),
            (item.start + item.len).display_seconds(),
        )
    }

    /// The file's moment an item starts on, in seconds.
    pub fn from(&self, id: ItemId) -> f64 {
        self.item(id).offset.display_seconds()
    }

    /// Game and camera in step: 0-5, 5-8, 8-20 on both lanes.
    pub fn short(&mut self) -> [[ItemId; 3]; 2] {
        [GAME, CAMERA].map(|lane| {
            [(0.0, 5.0), (5.0, 8.0), (8.0, 20.0)]
                .map(|(from, to)| self.clip(self.video, lane, from, to))
        })
    }
}
