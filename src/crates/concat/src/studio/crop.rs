// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Mimbre
//! Mimbre: Recortar y zoom (a rectangle over the clip's own picture that
//! chooses what of it shows) and Cámara arriba (a vertical cut made in one
//! press: the clip's camera corner on top, the game under it).

use super::*;
use crate::ui::{App, CropSheet};
use slint::ComponentHandle;

/// The crop sheet's shape list, as crop.slint orders it: the last is the
/// camera band Cámara arriba lays out.
const CAMERA_SHAPE: i32 = 6;

/// How much of a vertical frame the camera takes, from the top.
const CAMERA_SHARE: f64 = 1.0 / 3.0;

impl Studio {
    /// The picture clip the crop sheet acts on: the one selected, or the
    /// first of a batch of pictures.
    fn crop_target(&self) -> Option<(String, Item)> {
        let ids = self.edit_targets();
        let id = ids.first()?.clone();
        let clip = self.clip(&id)?.clone();
        matches!(self.kind(&clip), Kind::Video | Kind::Image).then_some((id, clip))
    }

    /// Opens Recortar y zoom on the selected picture: the box where its
    /// crop is now, and its picture at the playhead read off the file.
    pub fn open_crop(&mut self, app: &App, shape: i32) {
        let Some((_, clip)) = self.crop_target() else {
            self.notify(&t("crop.selectPicture"), false);
            return;
        };
        let Some(media) = doc_view::media_of(self.doc(), &clip).cloned() else {
            return;
        };
        self.flush_commit();
        let crop = clip.picture.crop.unwrap_or(model::Crop {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        });
        let aspect = media
            .size
            .map(|size| f64::from(size.width.get()) / f64::from(size.height.get()))
            .unwrap_or(16.0 / 9.0);
        let sheet = app.global::<CropSheet>();
        sheet.set_left(crop.left as f32);
        sheet.set_top(crop.top as f32);
        sheet.set_right(crop.right as f32);
        sheet.set_bottom(crop.bottom as f32);
        sheet.set_source_aspect(aspect as f32);
        sheet.set_custom_ratio(self.camera_band().map_or(0.0, |(w, h)| (w / h) as f32));
        sheet.set_ratio(shape);
        sheet.set_picture(slint::Image::default());
        sheet.set_loading(true);
        sheet.set_open(true);
        let path = media.path.clone();
        let seconds = self.source_at_playhead(&clip);
        spawn_in_project(
            move || concat_host::media::still_at(&path, seconds, 1280),
            move |_, app, _, still| {
                let sheet = app.global::<CropSheet>();
                sheet.set_loading(false);
                if let Ok(frame) = still {
                    sheet.set_picture(crate::host::image_of(&frame));
                }
            },
        );
    }

    /// The box laid on the picture (or on every picture of a batch) as
    /// its crop, in one edit, and the sheet put away.
    pub fn apply_crop(&mut self, app: &App) {
        let sheet = app.global::<CropSheet>();
        sheet.set_open(false);
        sheet.set_picture(slint::Image::default());
        let crop = model::Crop {
            left: f64::from(sheet.get_left()).clamp(0.0, 0.95),
            top: f64::from(sheet.get_top()).clamp(0.0, 0.95),
            right: f64::from(sheet.get_right()).clamp(0.0, 0.95),
            bottom: f64::from(sheet.get_bottom()).clamp(0.0, 0.95),
        };
        let crop = (crop.left + crop.top + crop.right + crop.bottom > 1e-4).then_some(crop);
        let commands: Vec<Command> = self
            .edit_targets()
            .into_iter()
            .filter(|id| matches!(self.kind_by(id), Kind::Video | Kind::Image))
            .filter_map(|id| doc_view::parse::<ItemId>(&id))
            .map(|item| Command::UpdateClip {
                item,
                patch: ItemPatch {
                    crop: Some(crop),
                    ..ItemPatch::default()
                },
            })
            .collect();
        if commands.is_empty() {
            return;
        }
        self.flush_commit();
        self.apply(Command::Batch { commands });
    }

    pub fn close_crop(&mut self, app: &App) {
        let sheet = app.global::<CropSheet>();
        sheet.set_open(false);
        sheet.set_picture(slint::Image::default());
    }

    /// The camera's band on top of the frame, in frame pixels.
    fn camera_band(&self) -> Option<(f64, f64)> {
        let (width, height) = self.output_size();
        let (width, height) = (f64::from(width), f64::from(height));
        (width > 0.0 && height > 0.0).then(|| (width, (height * CAMERA_SHARE).round()))
    }

    /// Cámara arriba: the selected video copied onto a lane above it; the
    /// copy cropped to the camera's corner and laid in the top third, the
    /// clip itself cropped to fill the rest under it. Then Recortar y zoom
    /// opens on the copy, held to the band's shape, to frame the face.
    pub fn camera_top(&mut self, app: &App) {
        let Some((id, clip)) = self.crop_target() else {
            self.notify(&t("crop.selectPicture"), false);
            return;
        };
        let (Some(item), Some(media)) = (
            doc_view::parse::<ItemId>(&id),
            doc_view::media_of(self.doc(), &clip).cloned(),
        ) else {
            return;
        };
        let Some((width, band)) = self.camera_band() else {
            return;
        };
        let (_, height) = self.output_size();
        let height = f64::from(height);
        let source = media
            .size
            .map(|size| f64::from(size.width.get()) / f64::from(size.height.get()))
            .unwrap_or(16.0 / 9.0);
        self.flush_commit();
        let Some(copy) = self.apply_making(Command::DuplicateClips { items: vec![item] }) else {
            return;
        };
        let Some(copy_item) = doc_view::parse::<ItemId>(&copy) else {
            return;
        };

        // The game: the source's middle, as wide as the space under the
        // band is in shape, filling it.
        let game_shape = width / (height - band);
        let side = ((1.0 - game_shape / source) / 2.0).clamp(0.0, 0.45);
        // The camera: a corner of the source in the band's shape, bottom
        // left, where a streamer's camera usually sits; framed after.
        let camera_shape = width / band;
        let cam_w = 0.3_f64;
        let cam_h = (cam_w * source / camera_shape).min(1.0);
        let crop = |left: f64, top: f64, right: f64, bottom: f64| {
            Some((left + top + right + bottom > 1e-4).then_some(model::Crop {
                left,
                top,
                right,
                bottom,
            }))
        };
        let place = |item: ItemId, centre_y: f64| Command::SetClipTransform {
            item,
            offset_x: Some(0.0),
            offset_y: Some(centre_y / height - 0.5),
            rotation: Some(0.0),
            scale: Some(1.0),
            stretch_x: Some(1.0),
            stretch_y: Some(1.0),
        };
        let commands = vec![
            Command::MoveClipsToNewTrack {
                moves: vec![ClipMove {
                    item: copy_item,
                    start: clip.start,
                    lane: None,
                }],
                bottom: false,
            },
            Command::UpdateClip {
                item,
                patch: ItemPatch {
                    crop: crop(side, 0.0, side, 0.0),
                    ..ItemPatch::default()
                },
            },
            place(item, band + (height - band) / 2.0),
            Command::UpdateClip {
                item: copy_item,
                patch: ItemPatch {
                    crop: crop(0.0, 1.0 - cam_h, 1.0 - cam_w, 0.0),
                    // One sound is enough: the copy is for its picture.
                    muted: Some(true),
                    name: Some(t("crop.cameraName")),
                    ..ItemPatch::default()
                },
            },
            place(copy_item, band / 2.0),
        ];
        self.apply(Command::Batch { commands });
        self.selection = vec![copy];
        self.transition_selected = None;
        self.notify(&t("crop.cameraTopDone"), false);
        self.open_crop(app, CAMERA_SHAPE);
    }
}
