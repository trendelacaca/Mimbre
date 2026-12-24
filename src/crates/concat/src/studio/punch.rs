// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Mimbre
//! Mimbre: Punch-in. A quick zoom on the picture at the playhead that
//! holds a moment and goes back: four keys on the clip's size, laid in one
//! edit, which the Keyframes pane can then shape like any other.

use super::*;
use concat_doc::model::{Animated, Ease, Key};

/// How far in it goes, over the size the picture has there.
const ZOOM: f64 = 1.3;
/// How long the zoom takes to come in, holds, and takes to go back.
const IN: f64 = 0.12;
const HOLD: f64 = 1.0;
const OUT: f64 = 0.25;

/// `size` with a punch-in from content tick `at`, inside `[from, to)`:
/// the keys already there before or after it stay.
pub(super) fn punched(size: &Animated<f64>, at: Tick, to: Tick) -> Option<Animated<f64>> {
    let room = doc_view::secs(to) - doc_view::secs(at);
    if room < 0.2 {
        return None;
    }
    // A clip that ends sooner gets the same shape, shorter.
    let squeeze = (room / (IN + HOLD + OUT)).min(1.0);
    let base = doc_view::value_at(size, at);
    let peak = base * ZOOM;
    let mark = |seconds: f64| doc_view::tick(doc_view::secs(at) + seconds * squeeze);
    let ends = [
        (at, base, Ease::LINEAR),
        (
            mark(IN),
            peak,
            Ease::Bezier {
                x1: 0.0,
                y1: 0.0,
                x2: 0.2,
                y2: 1.0,
            },
        ),
        (mark(IN + HOLD), peak, Ease::LINEAR),
        (
            mark(IN + HOLD + OUT),
            base,
            Ease::Bezier {
                x1: 0.42,
                y1: 0.0,
                x2: 0.58,
                y2: 1.0,
            },
        ),
    ];
    let last = ends[3].0;
    let mut keys: Vec<Key<f64>> = size
        .keys
        .iter()
        .filter(|key| key.at < at || key.at > last)
        .cloned()
        .collect();
    keys.extend(
        ends.into_iter()
            .map(|(at, value, ease)| Key { at, value, ease }),
    );
    keys.sort_by_key(|key| key.at);
    Some(Animated {
        value: size.value,
        keys,
    })
}

impl Studio {
    /// Punch-in on the selected pictures under the playhead.
    pub fn punch_in(&mut self, only: Option<&str>) {
        let targets = match only {
            Some(id) if !self.selection.iter().any(|held| held == id) => vec![id.to_owned()],
            _ => self.selection.clone(),
        };
        let at = doc_view::tick(f64::from(self.playhead));
        let mut commands = Vec::new();
        for id in targets {
            let (Some(item), Some(before)) =
                (doc_view::parse::<ItemId>(&id), self.clip(&id).cloned())
            else {
                continue;
            };
            if !self.kind(&before).is_visual() || self.lane_locked(before.lane) {
                continue;
            }
            let end = before.start + before.len;
            if at < before.start || at >= end {
                continue;
            }
            let from = doc_view::content_at(&before, at);
            let to = doc_view::content_at(&before, end);
            let Some(size) = punched(&before.picture.scale, from, to) else {
                continue;
            };
            let mut after = before.clone();
            after.picture.scale = size;
            commands.extend(clip_edit_commands(item, &before, &after, false));
        }
        if commands.is_empty() {
            self.notify(&t("punch.nothing"), false);
            return;
        }
        self.flush_commit();
        self.apply(Command::Batch { commands });
        self.notify(&t("punch.done"), false);
    }
}

#[cfg(test)]
mod tests {
    use super::{ZOOM, punched};
    use crate::doc_view;
    use concat_doc::model::Animated;

    /// A punch-in goes in, holds, and comes back to where it was.
    #[test]
    fn a_punch_in_comes_back() {
        let size = Animated::fixed(1.0);
        let at = doc_view::tick(2.0);
        let done = punched(&size, at, doc_view::tick(10.0)).expect("room for it");
        assert_eq!(done.keys.len(), 4);
        assert_eq!(doc_view::value_at(&done, at), 1.0);
        let held = doc_view::value_at(&done, doc_view::tick(2.6));
        assert!((held - ZOOM).abs() < 1e-9, "{held}");
        assert_eq!(doc_view::value_at(&done, doc_view::tick(4.0)), 1.0);
        assert!(punched(&size, at, doc_view::tick(2.1)).is_none());
    }
}
