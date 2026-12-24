// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Mimbre
//! Mimbre: Copiar efectos and Pegar efectos. What a clip was given (its
//! size and place, crop, effects, entry and exit, speed, opacity, volume,
//! a title's style) copied off it and laid on other clips, as one edit.
//! With the tray's "Elegir qué pegar" on, a sheet asks which parts first.

use super::*;
use crate::ui::{App, PasteLook};
use concat_doc::model::TimeMap;
use slint::ComponentHandle;

/// The parts of a look, in the order paste.slint lists them.
const SIZE: usize = 0;
const CROP: usize = 1;
const EFFECTS: usize = 2;
const MOTION: usize = 3;
const SPEED: usize = 4;
const OPACITY: usize = 5;
const SOUND: usize = 6;
const STYLE: usize = 7;
const PARTS: usize = 8;

/// Which parts mean anything on a clip of this kind.
fn parts_of(kind: Kind) -> [bool; PARTS] {
    let picture = matches!(kind, Kind::Video | Kind::Image | Kind::Text | Kind::Shape);
    let mut parts = [false; PARTS];
    parts[SIZE] = picture;
    parts[CROP] = matches!(kind, Kind::Video | Kind::Image);
    parts[EFFECTS] = picture || matches!(kind, Kind::Audio | Kind::Layer | Kind::SoundLayer);
    parts[MOTION] = picture;
    parts[SPEED] = matches!(kind, Kind::Video | Kind::Audio);
    parts[OPACITY] = picture || matches!(kind, Kind::Layer);
    parts[SOUND] = matches!(kind, Kind::Video | Kind::Audio);
    parts[STYLE] = matches!(kind, Kind::Text);
    parts
}

/// `target` with the chosen parts of `source` laid on it.
pub(super) fn laid(source: &Item, target: &Item, picked: &[bool; PARTS]) -> Item {
    let mut after = target.clone();
    let (from, to) = (&source.picture, &mut after.picture);
    if picked[SIZE] {
        to.offset_x = from.offset_x.clone();
        to.offset_y = from.offset_y.clone();
        to.scale = from.scale.clone();
        to.rotation = from.rotation.clone();
        to.stretch_x = from.stretch_x.clone();
        to.stretch_y = from.stretch_y.clone();
    }
    if picked[CROP] {
        to.crop = from.crop;
    }
    if picked[MOTION] {
        to.motion = from.motion.clone();
    }
    if picked[OPACITY] {
        to.opacity = from.opacity.clone();
        to.blend = from.blend.clone();
        to.flip_h = from.flip_h;
        to.flip_v = from.flip_v;
    }
    if picked[EFFECTS] {
        after.effects = source.effects.clone();
        after.filters = source.filters.clone();
    }
    if picked[SOUND] {
        after.sound.volume = source.sound.volume.clone();
        after.sound.fade_in = source.sound.fade_in;
        after.sound.fade_out = source.sound.fade_out;
    }
    if picked[SPEED]
        && let (Content::Media(cut), Some(map)) = (&mut after.content, doc_view::time_map(source))
    {
        match (&mut cut.time, map) {
            (TimeMap::Linear { speed, .. }, TimeMap::Linear { speed: wanted, .. }) => {
                *speed = *wanted;
            }
            // A curve the person drew goes over whole.
            (time, TimeMap::Keyed { drawn: Some(_), .. }) => *time = map.clone(),
            // A curve's average pace, for a curve with nothing drawn.
            _ => {}
        }
    }
    if picked[STYLE]
        && let (Some(style), Some(title)) =
            (doc_view::title(source), doc_view::title_mut(&mut after))
    {
        // The look of the words, never the words.
        let (words, runs) = (
            std::mem::take(&mut title.content),
            std::mem::take(&mut title.runs),
        );
        *title = Title {
            content: words,
            runs,
            ..style.clone()
        };
    }
    after
}

/// Whether a look off a clip of kind `from` has anything for one of `to`.
pub(super) fn parts_meet(from: Kind, to: Kind) -> bool {
    let (a, b) = (parts_of(from), parts_of(to));
    (0..PARTS).any(|part| a[part] && b[part])
}

impl Studio {
    /// Copiar efectos: the clip's look held for Pegar efectos.
    pub fn copy_look(&mut self, id: &str) {
        let Some(clip) = self.clip(id).cloned() else {
            return;
        };
        let kind = self.kind(&clip);
        self.copied_look = Some((kind, clip));
        self.notify(&t("look.copied"), false);
    }

    /// Whether Pegar efectos has anything for a clip of this kind.
    pub fn look_fits(&self, kind: Kind) -> bool {
        self.copied_look
            .as_ref()
            .is_some_and(|(from, _)| parts_meet(*from, kind))
    }

    /// Pegar efectos on the clip right-clicked, or on the selection when
    /// it is one of it: at once, or by way of the sheet when the tray
    /// asks for it.
    pub fn paste_look(&mut self, id: &str) {
        let targets = if self.selection.iter().any(|held| held == id) {
            self.selection.clone()
        } else {
            vec![id.to_owned()]
        };
        let Some((from, _)) = &self.copied_look else {
            return;
        };
        let theirs = parts_of(*from);
        let mut offered = [false; PARTS];
        for target in &targets {
            let kind = self.kind_by(target);
            for (part, on) in parts_of(kind).iter().enumerate() {
                offered[part] |= *on && theirs[part];
            }
        }
        if !offered.iter().any(|on| *on) {
            self.notify(&t("look.nothingFits"), false);
            return;
        }
        self.paste_targets = targets;
        if !self.prefs.choose_paste() {
            self.lay_look(&[true; PARTS]);
            return;
        }
        // The sheet is the window's: opened once this turn is over.
        let _ = slint::invoke_from_event_loop(move || {
            crate::host::Shell::with(|_, app| {
                let sheet = app.global::<PasteLook>();
                let offered: Vec<bool> = offered.to_vec();
                sheet.set_offered(slint::ModelRc::new(VecModel::from(offered)));
                sheet.set_open(true);
            });
        });
    }

    /// The sheet's Pegar: the parts ticked laid on the clips it was opened
    /// for.
    pub fn apply_paste_look(&mut self, app: &App) {
        let sheet = app.global::<PasteLook>();
        sheet.set_open(false);
        let mut picked = [false; PARTS];
        let (ticked, offered) = (sheet.get_picked(), sheet.get_offered());
        for (part, on) in picked.iter_mut().enumerate() {
            *on = ticked.row_data(part).unwrap_or(false) && offered.row_data(part).unwrap_or(false);
        }
        self.lay_look(&picked);
    }

    pub fn close_paste_look(&mut self, app: &App) {
        app.global::<PasteLook>().set_open(false);
        self.paste_targets.clear();
    }

    /// The copied look's chosen parts on every clip waiting for it, as one
    /// edit.
    fn lay_look(&mut self, picked: &[bool; PARTS]) {
        let targets = std::mem::take(&mut self.paste_targets);
        let Some((_, source)) = self.copied_look.clone() else {
            return;
        };
        let mut commands = Vec::new();
        for id in targets {
            let (Some(item), Some(before)) =
                (doc_view::parse::<ItemId>(&id), self.clip(&id).cloned())
            else {
                continue;
            };
            // Only the parts this clip has: a sound is given no crop.
            let mut fits = parts_of(self.kind(&before));
            for (part, on) in fits.iter_mut().enumerate() {
                *on &= picked[part];
            }
            let after = laid(&source, &before, &fits);
            commands.extend(clip_edit_commands(item, &before, &after, false));
        }
        if commands.is_empty() {
            return;
        }
        self.flush_commit();
        self.apply(Command::Batch { commands });
        self.notify(&t("look.pasted"), false);
    }
}

#[cfg(test)]
mod tests {
    use super::{PARTS, SIZE, STYLE, laid, parts_of};
    use crate::doc_view::{self, Kind, bench::Bench};
    use concat_doc::model::{Animated, Content, MediaKind, Title};

    /// A look laid on another clip brings what was picked and nothing else.
    #[test]
    fn a_look_lays_what_is_picked() {
        let mut bench = Bench::new();
        let media = bench.add_media("take", MediaKind::Video, 10.0);
        let lane = bench.main_lane();
        let a = bench.add_clip(media, lane, 0.0);
        let b = bench.add_clip(media, lane, 10.0);
        let mut source = doc_view::item(bench.doc(), a).unwrap().clone();
        let target = doc_view::item(bench.doc(), b).unwrap().clone();
        source.picture.scale = Animated::fixed(1.8);
        source.picture.opacity = Animated::fixed(0.5);
        let mut only_size = [false; PARTS];
        only_size[SIZE] = true;
        let after = laid(&source, &target, &only_size);
        assert_eq!(after.picture.scale.value, 1.8);
        assert_eq!(after.picture.opacity.value, 1.0);
        assert_eq!(after.start, target.start);
        let all = laid(&source, &target, &[true; PARTS]);
        assert_eq!(all.picture.opacity.value, 0.5);
    }

    /// A title's style goes over; its words stay its own.
    #[test]
    fn a_title_keeps_its_words() {
        let mut bench = Bench::new();
        let lane = bench.main_lane();
        let media = bench.add_media("take", MediaKind::Video, 10.0);
        let a = bench.add_clip(media, lane, 0.0);
        let mut source = doc_view::item(bench.doc(), a).unwrap().clone();
        let mut target = source.clone();
        source.content = Content::Title(Title {
            content: "Hola".to_owned(),
            font_size: 0.2,
            ..Title::default()
        });
        target.content = Content::Title(Title {
            content: "Chau".to_owned(),
            ..Title::default()
        });
        let mut style = [false; PARTS];
        style[STYLE] = true;
        let after = laid(&source, &target, &style);
        let title = doc_view::title(&after).unwrap();
        assert_eq!(title.content, "Chau");
        assert_eq!(title.font_size, 0.2);
        assert!(!parts_of(Kind::Audio)[SIZE]);
    }
}
