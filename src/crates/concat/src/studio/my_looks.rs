// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Mimbre
//! Mimbre: Mis efectos. A clip's look kept under a name in the config
//! folder, for every project, and laid on clips the way Pegar efectos lays
//! a copied one (see look.rs).

use super::*;
use crate::ui::{App, MyLookRow, MyLooks};
use slint::ComponentHandle;

/// The file the looks are kept in, beside the preferences.
const FILE: &str = "mis-efectos.json";

/// One kept look: its name, the kind of clip it came from, and the clip.
#[derive(Clone)]
pub struct MyLook {
    pub name: String,
    pub kind: Kind,
    pub item: Item,
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Video => "video",
        Kind::Audio => "audio",
        Kind::Image => "image",
        Kind::Text => "text",
        Kind::Layer => "layer",
        Kind::SoundLayer => "soundLayer",
        Kind::Shape => "shape",
        Kind::Transition => "transition",
        Kind::Other => "other",
    }
}

fn kind_of(name: &str) -> Kind {
    match name {
        "video" => Kind::Video,
        "audio" => Kind::Audio,
        "image" => Kind::Image,
        "text" => Kind::Text,
        "layer" => Kind::Layer,
        "soundLayer" => Kind::SoundLayer,
        "shape" => Kind::Shape,
        "transition" => Kind::Transition,
        _ => Kind::Other,
    }
}

/// The looks as the file spells them.
pub(super) fn to_text(looks: &[MyLook]) -> String {
    let rows: Vec<serde_json::Value> = looks
        .iter()
        .map(|look| {
            serde_json::json!({
                "name": look.name,
                "kind": kind_name(look.kind),
                "item": concat_doc::file::write_item(&look.item),
            })
        })
        .collect();
    serde_json::to_string_pretty(&rows).unwrap_or_else(|_| "[]".to_owned())
}

/// The looks a file holds; a row that cannot be read is left out.
pub(super) fn from_text(text: &str) -> Vec<MyLook> {
    let Ok(serde_json::Value::Array(rows)) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            Some(MyLook {
                name: row.get("name")?.as_str()?.to_owned(),
                kind: kind_of(row.get("kind")?.as_str()?),
                item: concat_doc::file::read_item(row.get("item")?.as_str()?)?,
            })
        })
        .collect()
}

impl Studio {
    fn my_looks_path(&self) -> std::path::PathBuf {
        self.host.dirs.config.join(FILE)
    }

    /// Every kept look, read from the file each time: another window may
    /// have kept one since.
    pub fn my_looks(&self) -> Vec<MyLook> {
        std::fs::read_to_string(self.my_looks_path())
            .map(|text| from_text(&text))
            .unwrap_or_default()
    }

    fn keep_my_looks(&mut self, looks: &[MyLook]) {
        let path = self.my_looks_path();
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        if let Err(error) = std::fs::write(&path, to_text(looks)) {
            log::warn!("Mis efectos: could not write {}: {error}", path.display());
            self.notify(&t("myLooks.notSaved"), true);
        }
    }

    /// The sheet's rows, against the clip it was opened on.
    fn my_look_rows(&self) -> Vec<MyLookRow> {
        let target = self
            .my_looks_target
            .as_deref()
            .map_or(Kind::Other, |id| self.kind_by(id));
        self.my_looks()
            .iter()
            .map(|look| MyLookRow {
                name: look.name.as_str().into(),
                kind: t(&format!("myLooks.kind.{}", kind_name(look.kind))).into(),
                fits: look::parts_meet(look.kind, target),
            })
            .collect()
    }

    /// Opens Mis efectos on clip `id`: to keep its look, or lay one on it.
    pub fn show_my_looks(&mut self, app: &App) {
        let sheet = app.global::<MyLooks>();
        let can_save = self
            .my_looks_target
            .as_deref()
            .is_some_and(|id| self.clip(id).is_some());
        sheet.set_can_save(can_save);
        if sheet.get_name().is_empty()
            && let Some(clip) = self.my_looks_target.as_deref().and_then(|id| self.clip(id))
        {
            sheet.set_name(clip.name.as_str().into());
        }
        let rows = self.my_look_rows();
        sheet.set_rows(slint::ModelRc::new(VecModel::from(rows)));
        sheet.set_open(true);
    }

    /// Keeps the clip's look under the name typed; a name already kept is
    /// replaced.
    pub fn save_my_look(&mut self, app: &App) {
        let sheet = app.global::<MyLooks>();
        let name = sheet.get_name().trim().to_owned();
        let Some(clip) = self
            .my_looks_target
            .as_deref()
            .and_then(|id| self.clip(id))
            .cloned()
        else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let kind = self.kind(&clip);
        let mut looks = self.my_looks();
        looks.retain(|look| look.name != name);
        looks.push(MyLook {
            name,
            kind,
            item: clip,
        });
        self.keep_my_looks(&looks);
        sheet.set_name("".into());
        self.notify(&t("myLooks.saved"), false);
        self.show_my_looks(app);
    }

    /// Lays look `index` on the clip the sheet was opened on (or on the
    /// selection holding it), by way of Pegar efectos.
    pub fn apply_my_look(&mut self, app: &App, index: i32) {
        let looks = self.my_looks();
        let (Some(look), Some(target)) = (
            usize::try_from(index).ok().and_then(|at| looks.get(at)),
            self.my_looks_target.clone(),
        ) else {
            return;
        };
        app.global::<MyLooks>().set_open(false);
        self.copied_look = Some((look.kind, look.item.clone()));
        self.paste_look(&target);
    }

    pub fn remove_my_look(&mut self, app: &App, index: i32) {
        let mut looks = self.my_looks();
        if let Some(at) = usize::try_from(index).ok().filter(|at| *at < looks.len()) {
            looks.remove(at);
            self.keep_my_looks(&looks);
        }
        self.show_my_looks(app);
    }

    pub fn close_my_looks(&mut self, app: &App) {
        app.global::<MyLooks>().set_open(false);
    }
}

#[cfg(test)]
mod tests {
    use super::{MyLook, from_text, to_text};
    use crate::doc_view::{self, Kind, bench::Bench};
    use concat_doc::model::{Animated, MediaKind};

    /// A kept look reads back as it was written.
    #[test]
    fn a_look_survives_the_file() {
        let mut bench = Bench::new();
        let media = bench.add_media("take", MediaKind::Video, 10.0);
        let lane = bench.main_lane();
        let id = bench.add_clip(media, lane, 0.0);
        let mut item = doc_view::item(bench.doc(), id).unwrap().clone();
        item.picture.scale = Animated::fixed(1.7);
        let looks = vec![MyLook {
            name: "Zoom cámara".to_owned(),
            kind: Kind::Video,
            item: item.clone(),
        }];
        let back = from_text(&to_text(&looks));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].name, "Zoom cámara");
        assert_eq!(back[0].kind, Kind::Video);
        assert_eq!(back[0].item, item);
    }
}
