// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Mimbre

//! Mimbre: opening a project of the editor Mimbre came after (`.edv`).
//!
//! A `.edv` is one JSON file: the frame, the files it uses, its tracks top
//! first, and its clips - pieces of those files and subtitles, each with
//! its place, size, crop, volume and, for a subtitle, its look and its way
//! in and out. It becomes a new Concat project beside it, named after it;
//! the `.edv` itself is only read.

use std::collections::HashMap;
use std::path::Path;

use concat_doc::commands::{self, Applied, Command};
use concat_doc::model::{
    Animated, Color, Content, Crop, Frame, Item, ItemId, LaneId, Media, MediaCut, MediaKind, Model,
    Move, SequenceId, Size, TextAlign, TimeMap, Title,
};
use concat_doc::{Document, TICKS_PER_SECOND, Tick, TickLen};
use serde_json::Value;

use crate::projects::{self, ProjectInfo};

/// The file ending the old editor saves with.
pub const EXTENSION: &str = "edv";

/// What an import made: the project, and a line for each kind of thing
/// that did not come across.
#[derive(Clone, Debug)]
pub struct Import {
    /// The new project.
    pub project: ProjectInfo,
    /// One line for each kind of thing left out.
    pub notes: Vec<String>,
}

/// Whether `path` is a `.edv` file.
pub fn is_edv(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(EXTENSION))
}

fn ticks(seconds: f64) -> Option<i64> {
    let ticks = (seconds * TICKS_PER_SECOND as f64).round();
    (ticks.is_finite() && ticks.abs() < 9.0e18).then_some(ticks as i64)
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// `#rrggbb` (or `#rgb`) as a colour.
fn color(hex: &str) -> Option<Color> {
    let hex = hex.trim().trim_start_matches('#');
    let hex = if hex.len() == 3 {
        hex.chars().flat_map(|c| [c, c]).collect::<String>()
    } else {
        hex.get(..6)?.to_owned()
    };
    let byte = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    Some(Color::rgb(byte(0)?, byte(2)?, byte(4)?))
}

/// A family the old editor named, as one Concat has: the system fonts it
/// leaned on, swapped for the nearest one Concat brings.
fn family(name: &str) -> (String, f64) {
    match name.trim().to_ascii_lowercase().as_str() {
        "arial black" | "impact" => ("Archivo Black".to_owned(), 400.0),
        "" => ("Inter".to_owned(), 700.0),
        _ => (name.trim().to_owned(), 700.0),
    }
}

/// The old editor's ways in and out, as Concat's moves.
fn motion(value: Option<&Value>, exit: bool) -> Option<Move> {
    let value = value?;
    let kind = text(value, "type")?;
    let name = match (kind, exit) {
        ("rebote" | "pop" | "bounce", _) => "pop",
        ("fade" | "aparecer" | "desvanecer", _) => "fade",
        ("zoom", false) => "zoom-in",
        ("zoom", true) => "zoom-out",
        _ => return None,
    };
    let len = TickLen::new(ticks(number(value, "dur").unwrap_or(0.2))?)?;
    Some(Move {
        name: name.to_owned(),
        len,
    })
}

/// A file the `.edv` uses: what a probe finds if it is there, what the
/// `.edv` says of it if it is not (it can be found again later).
fn media(file: &Value) -> Option<Media> {
    let path = text(file, "path")?.to_owned();
    if Path::new(&path).is_file()
        && let Ok(summary) = crate::media::probe(&path)
    {
        return Some(summary.to_new_media());
    }
    let kind = match text(file, "kind") {
        Some("audio") => MediaKind::Audio,
        Some("image") => MediaKind::Image,
        _ => MediaKind::Video,
    };
    let size = Size::new(
        number(file, "w").unwrap_or(0.0) as u32,
        number(file, "h").unwrap_or(0.0) as u32,
    );
    Some(Media {
        name: text(file, "name")
            .map(str::to_owned)
            .unwrap_or_else(|| path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned()),
        length: match kind {
            MediaKind::Image => None,
            _ => ticks(number(file, "duration")?).and_then(TickLen::new),
        },
        rate: number(file, "fps").and_then(|fps| concat_doc::Rate::from_decimal(fps).ok()),
        has_sound: kind != MediaKind::Image
            && file.get("hasAudio").and_then(Value::as_bool) != Some(false),
        size: if kind == MediaKind::Audio { None } else { size },
        kind,
        path,
        ..Media::default()
    })
}

/// What a `.edv` became: the document, its frame and canvas, and the
/// notes.
struct Imported {
    document: Document<Model>,
    frame: Frame,
    canvas: [u8; 4],
    notes: Vec<String>,
}

fn import_edv(edv: &Value) -> Result<Imported, String> {
    let settings = edv.get("settings").cloned().unwrap_or(Value::Null);
    let width = number(&settings, "w").unwrap_or(1920.0) as u32;
    let height = number(&settings, "h").unwrap_or(1080.0) as u32;
    let fps = number(&settings, "fps").unwrap_or(30.0);
    let bg = text(&settings, "bg")
        .and_then(color)
        .unwrap_or(Color::BLACK);
    let frame = Frame {
        width: std::num::NonZeroU32::new(width).unwrap_or(std::num::NonZeroU32::MIN),
        height: std::num::NonZeroU32::new(height).unwrap_or(std::num::NonZeroU32::MIN),
        rate: concat_doc::Rate::from_decimal(fps).unwrap_or(concat_doc::Rate::FPS_30),
        canvas: bg,
        ..Frame::hd()
    };
    let frame_h = f64::from(frame.height.get());
    let mut document = Document::<Model>::new();
    let mut notes: Vec<String> = Vec::new();
    let mut note = |what: &str| {
        if !notes.iter().any(|kept| kept == what) {
            notes.push(what.to_owned());
        }
    };
    let made = |document: &mut Document<Model>, command: Command| -> Result<Applied, String> {
        let (after, applied) = commands::made(document, &command).map_err(|e| e.to_string())?;
        *document = after;
        Ok(applied)
    };

    let applied = made(&mut document, Command::AddTimeline)?;
    let sequence: SequenceId = applied
        .created
        .and_then(|id| id.typed())
        .ok_or("no timeline was made")?;
    made(
        &mut document,
        Command::SetTimelineVideo {
            sequence,
            frame: frame.clone(),
        },
    )?;
    made(&mut document, Command::SelectTimeline { sequence })?;

    // The files, by the .edv's own ids.
    let mut files = HashMap::new();
    if let Some(list) = edv.get("media").and_then(Value::as_object) {
        for (id, file) in list {
            let Some(media) = media(file) else {
                note("files without a path");
                continue;
            };
            let applied = made(&mut document, Command::AddMedia { media })?;
            if let Some(media) = applied.created.and_then(|id| id.typed()) {
                files.insert(id.clone(), media);
            }
        }
    }

    let clips: Vec<&Value> = edv
        .get("clips")
        .and_then(Value::as_array)
        .map(|clips| clips.iter().collect())
        .unwrap_or_default();
    // The tracks that hold something, top first as the .edv lists them,
    // turned into lanes from the bottom: the pictures in their stacking
    // order on the lowest lanes, the sounds of their own above them.
    let tracks: Vec<&Value> = edv
        .get("tracks")
        .and_then(Value::as_array)
        .map(|tracks| tracks.iter().collect())
        .unwrap_or_default();
    let used = |track: &&Value| {
        let id = text(track, "id");
        clips.iter().any(|clip| text(clip, "track") == id)
    };
    let is_audio = |track: &&Value| text(track, "kind") == Some("audio");
    let mut order: Vec<&str> = tracks
        .iter()
        .rev()
        .filter(|track| used(track) && !is_audio(track))
        .chain(tracks.iter().filter(|track| used(track) && is_audio(track)))
        .filter_map(|track| text(track, "id"))
        .collect();
    // Clips on a track the list does not name still get a lane.
    for clip in &clips {
        if let Some(track) = text(clip, "track")
            && !order.contains(&track)
        {
            order.push(track);
        }
    }
    let mut lanes: HashMap<&str, LaneId> = HashMap::new();
    for (place, track) in order.iter().enumerate() {
        let have: Vec<LaneId> = document
            .lanes
            .index()
            .of(sequence)
            .map(|(id, _)| id)
            .collect();
        let lane = match have.get(place) {
            Some(lane) => *lane,
            None => {
                made(&mut document, Command::AddTrack { bottom: false })?;
                let Some((lane, _)) = document.lanes.index().of(sequence).last() else {
                    continue;
                };
                lane
            }
        };
        lanes.insert(track, lane);
    }
    // The empty lanes a new timeline comes with, past the ones used.
    let spare: Vec<LaneId> = document
        .lanes
        .index()
        .of(sequence)
        .map(|(id, _)| id)
        .skip(order.len().max(1))
        .collect();
    for lane in spare {
        made(&mut document, Command::RemoveTrack { lane })?;
    }

    for clip in clips {
        let Some(lane) = text(clip, "track")
            .and_then(|track| lanes.get(track))
            .copied()
        else {
            continue;
        };
        let (Some(start), Some(len)) = (
            number(clip, "start").and_then(ticks),
            number(clip, "dur").and_then(ticks).and_then(TickLen::new),
        ) else {
            continue;
        };
        let kind = text(clip, "type").unwrap_or("video");
        let mut item = if kind == "text" {
            let (font_family, font_weight) = family(text(clip, "font").unwrap_or(""));
            let size = number(clip, "size").unwrap_or(64.0);
            let outline = number(clip, "outline").unwrap_or(0.0);
            let title = Title {
                content: text(clip, "text").unwrap_or("").to_owned(),
                font_family,
                font_weight,
                // The old editor sized the em in the frame's pixels;
                // Concat as a share of the frame's height.
                font_size: (size / frame_h).max(0.005),
                color: text(clip, "color").and_then(color).unwrap_or(Color::WHITE),
                stroke_color: text(clip, "outlineColor")
                    .and_then(color)
                    .unwrap_or(Color::BLACK),
                stroke_width: (outline / frame_h).max(0.0),
                shadow: clip.get("shadow").and_then(Value::as_bool).unwrap_or(false),
                align: match text(clip, "align") {
                    Some("left") => TextAlign::Left,
                    Some("right") => TextAlign::Right,
                    _ => TextAlign::Center,
                },
                ..Title::default()
            };
            let mut item = Item::new(lane, Tick::new(start), len, Content::Title(title));
            let p = &mut item.picture;
            p.offset_x = Animated::fixed(number(clip, "px").unwrap_or(0.5) - 0.5);
            p.offset_y = Animated::fixed(number(clip, "py").unwrap_or(0.5) - 0.5);
            p.motion.enter = motion(clip.get("tin"), false);
            p.motion.exit = motion(clip.get("tout"), true);
            item
        } else {
            let Some(media) = text(clip, "media").and_then(|id| files.get(id)) else {
                note("clips of files the project does not list");
                continue;
            };
            let mut cut = MediaCut::whole(*media);
            let speed = number(clip, "speed")
                .and_then(commands::speed_from_decimal)
                .unwrap_or(concat_doc::model::Speed::NORMAL);
            cut.time = TimeMap::Linear {
                src_in: Tick::new(number(clip, "in").and_then(ticks).unwrap_or(0).max(0)),
                speed,
            };
            let mut item = Item::new(lane, Tick::new(start), len, Content::Media(cut));
            let p = &mut item.picture;
            if let Some(scale) = number(clip, "scale").filter(|s| *s > 0.0) {
                p.scale = Animated::fixed(scale);
            }
            p.offset_x = Animated::fixed(number(clip, "x").unwrap_or(0.0));
            p.offset_y = Animated::fixed(number(clip, "y").unwrap_or(0.0));
            if let Some(crop) = clip.get("crop").filter(|crop| crop.is_object()) {
                let side = |key: &str| number(crop, key).unwrap_or(0.0).clamp(0.0, 0.99);
                let crop = Crop {
                    left: side("l"),
                    top: side("t"),
                    right: side("r"),
                    bottom: side("b"),
                };
                if crop.left + crop.right < 1.0 && crop.top + crop.bottom < 1.0 {
                    p.crop = Some(crop);
                }
            }
            if clip.get("tin").is_some_and(|v| !v.is_null())
                || clip.get("tout").is_some_and(|v| !v.is_null())
            {
                p.motion.enter = motion(clip.get("tin"), false);
                p.motion.exit = motion(clip.get("tout"), true);
            }
            item.sound.volume = Animated::fixed(number(clip, "volume").unwrap_or(1.0).max(0.0));
            item.sound.muted = clip.get("muted").and_then(Value::as_bool).unwrap_or(false);
            item
        };
        if let Some(opacity) = number(clip, "opacity") {
            item.picture.opacity = Animated::fixed(opacity.clamp(0.0, 1.0));
        }
        let mut draft = document.begin("Import", concat_doc::Origin(0));
        let Ok(id) = draft.mint::<ItemId>() else {
            continue;
        };
        if draft.items.insert(id, item).is_err() {
            note("clips that do not fit where they were");
            continue;
        }
        match draft.commit() {
            Ok(commit) => document = commit.into_document(),
            Err(_) => note("clips that do not fit where they were"),
        }
    }
    if edv
        .get("markers")
        .and_then(Value::as_array)
        .is_some_and(|markers| !markers.is_empty())
    {
        note("markers");
    }
    let canvas = [bg.r, bg.g, bg.b, 255];
    Ok(Imported {
        document,
        frame,
        canvas,
        notes,
    })
}

/// Makes a project of the `.edv` at `file`, in the same folder, named
/// after it - "fulbito", then "fulbito 2" if that is taken - and writes
/// its whole document there.
pub fn import(file: &Path) -> Result<Import, String> {
    let body = std::fs::read_to_string(file)
        .map_err(|error| format!("could not read {}: {error}", file.display()))?;
    let edv: Value = serde_json::from_str(&body)
        .map_err(|error| format!("{} is not a project file: {error}", file.display()))?;
    let imported = import_edv(&edv)?;
    let location = file
        .parent()
        .map(|folder| folder.to_string_lossy().into_owned())
        .unwrap_or_default();
    let base = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "Proyecto".to_owned());
    let name = (1..)
        .map(|number| {
            if number == 1 {
                base.clone()
            } else {
                format!("{base} {number}")
            }
        })
        .find(|name| {
            !Path::new(&location)
                .join(projects::folder_name(name))
                .exists()
        })
        .expect("a free name");
    let frame = &imported.frame;
    let project = projects::create(
        &location,
        &name,
        frame.width.get(),
        frame.height.get(),
        i64::from(frame.rate.num()),
        i64::from(frame.rate.den()),
        imported.canvas,
    )?;
    concat_doc::save::save_document(
        &crate::session::document_path(Path::new(&project.path)),
        &imported.document,
    )
    .map_err(|error| format!("could not save the project: {error}"))?;
    log::info!(
        "edv: opened {} as {} ({} clip(s), {} file(s))",
        file.display(),
        project.path,
        imported.document.items.len(),
        imported.document.media.len()
    );
    for note in &imported.notes {
        log::info!("edv: not carried: {note}");
    }
    Ok(Import {
        project,
        notes: imported.notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project of a video clip under a subtitle comes across with the
    /// clip where it was and the subtitle's look.
    #[test]
    fn a_project_with_a_subtitle_comes_across() {
        let edv = serde_json::json!({
            "version": 1,
            "settings": {"w": 2560, "h": 1440, "fps": 60, "bg": "#000000"},
            "media": {"m1": {"id": "m1", "path": "/nowhere/replay.mkv", "name": "replay.mkv",
                "kind": "video", "duration": 58.47, "hasAudio": true, "w": 2560, "h": 1440, "fps": 60}},
            "tracks": [
                {"id": "t1", "kind": "text", "name": "Texto 1"},
                {"id": "t2", "kind": "video", "name": "Video 2"},
                {"id": "t3", "kind": "video", "name": "Video 1"},
                {"id": "t4", "kind": "audio", "name": "Audio 1"}
            ],
            "clips": [
                {"id": "c1", "media": "m1", "start": 2, "in": 5, "volume": 2, "opacity": 1,
                 "scale": 1.2, "x": 0, "y": 0.15, "type": "video", "dur": 8.5, "track": "t3",
                 "crop": {"l": 0.25, "t": 0, "r": 0.28, "b": 0}},
                {"id": "c2", "type": "text", "track": "t1", "dur": 1.38, "px": 0.5, "py": 0.8,
                 "align": "center", "opacity": 1, "outline": 7, "text": "Hola",
                 "font": "Arial Black", "size": 76, "color": "#ffffff", "outlineColor": "#000000",
                 "shadow": true, "tin": {"type": "rebote", "dur": 0.1},
                 "tout": {"type": "zoom", "dur": 0.15}, "start": 0}
            ],
            "markers": []
        });
        let imported = import_edv(&edv).expect("imports");
        let doc = &imported.document;
        assert_eq!(imported.frame.width.get(), 2560);
        assert_eq!(doc.media.len(), 1);
        assert_eq!(doc.items.len(), 2);
        let sequence = doc.view.showing.expect("a timeline shows");
        let lanes: Vec<LaneId> = doc.lanes.index().of(sequence).map(|(id, _)| id).collect();
        assert_eq!(lanes.len(), 2, "only the tracks used");
        let (video, title) = {
            let mut video = None;
            let mut title = None;
            for (_, item) in doc.items.iter() {
                match &item.content {
                    Content::Media(_) => video = Some(item),
                    Content::Title(_) => title = Some(item),
                    _ => {}
                }
            }
            (video.expect("the clip"), title.expect("the subtitle"))
        };
        assert_eq!(video.lane, lanes[0], "the video at the bottom");
        assert_eq!(title.lane, lanes[1], "the subtitle above");
        assert_eq!(video.sound.volume.value, 2.0);
        assert_eq!(video.picture.scale.value, 1.2);
        assert!(video.picture.crop.is_some());
        let Content::Title(words) = &title.content else {
            unreachable!()
        };
        assert_eq!(words.content, "Hola");
        assert_eq!(words.font_family, "Archivo Black");
        assert!(words.shadow);
        assert!((title.picture.offset_y.value - 0.3).abs() < 1e-9);
        assert_eq!(title.picture.motion.enter.as_ref().unwrap().name, "pop");
        assert_eq!(title.picture.motion.exit.as_ref().unwrap().name, "zoom-out");
    }
}
