// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! How often the window is redrawn, and how long one redraw takes.
//!
//! Mimbre: the monitor's own count (`Cadence`) says how many frames reached
//! the window, and a playback could count fifty a second and still look like
//! fifteen: a frame is only seen once the window has drawn itself again, all
//! of it, and nothing said how long that took. This does, on the same line
//! of the log.

use std::cell::Cell;
use std::time::{Duration, Instant};

/// The redraws since they were last taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Redraws {
    pub count: u32,
    /// Together, from the first thing drawn to the last handed to the GPU.
    pub took: Duration,
    /// The longest of them.
    pub worst: Duration,
}

impl Redraws {
    fn add(&mut self, took: Duration) {
        self.count += 1;
        self.took += took;
        self.worst = self.worst.max(took);
    }

    /// How long one took on average, nothing when there was none.
    pub fn each(&self) -> Duration {
        self.took.checked_div(self.count).unwrap_or_default()
    }
}

thread_local! {
    static DRAWN: Cell<Redraws> = const { Cell::new(Redraws { count: 0, took: Duration::ZERO, worst: Duration::ZERO }) };
    static BEGAN: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Starts counting `window`'s redraws. A renderer that cannot say when it
/// draws is left uncounted.
pub fn watch(window: &slint::Window) {
    let told = window.set_rendering_notifier(|state, _| match state {
        slint::RenderingState::BeforeRendering => BEGAN.set(Some(Instant::now())),
        slint::RenderingState::AfterRendering => {
            if let Some(began) = BEGAN.take() {
                let mut drawn = DRAWN.get();
                drawn.add(began.elapsed());
                DRAWN.set(drawn);
            }
        }
        _ => {}
    });
    if let Err(error) = told {
        log::debug!("window: its redraws are not counted: {error}");
    }
}

/// The redraws since the last call.
pub fn take() -> Redraws {
    DRAWN.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redraws_add_up_to_an_average_and_a_worst() {
        let ms = Duration::from_millis;
        let mut drawn = Redraws::default();
        assert_eq!(drawn.each(), Duration::ZERO, "none took no time");
        for took in [10, 20, 60] {
            drawn.add(ms(took));
        }
        assert_eq!(drawn.count, 3);
        assert_eq!(drawn.each(), ms(30));
        assert_eq!(drawn.worst, ms(60));
    }
}
