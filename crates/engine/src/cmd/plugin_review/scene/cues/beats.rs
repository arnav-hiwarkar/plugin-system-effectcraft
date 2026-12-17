//! Review in WAV samples before mapping the entire proposal to native ticks.
use super::{failure, wave};
use craft_plugin_review::field::{
    beats::{Beats, Grid},
    cues::CueError,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum BeatSpeed {
    Half,
    #[default]
    Detected,
    Double,
}

/// One-based beat numbers in the grid after the preceding edits.
#[derive(Clone, Copy)]
pub enum BeatEdit {
    Move(usize, u64),
    Insert(usize, u64),
    Remove(usize),
}

#[derive(Clone, Default)]
pub struct BeatOptions {
    pub speed: BeatSpeed,
    pub phase_samples: i64,
    pub edits: Vec<BeatEdit>,
}

pub(super) fn review(bytes: &[u8], controls: Beats, options: &BeatOptions, stop: &dyn Fn() -> bool) -> Result<(Grid, String), String> {
    let (attacks, frames) = wave::attacks(bytes, controls.onset, stop)?;
    let rate = attacks.sample_rate();
    let fit = controls
        .estimate(&attacks, frames, stop)
        .map_err(failure)?
        .ok_or("Insufficient beat confidence. Choose a steady passage with at least six matching attacks or use transient markers.")?;
    let [half, double] = fit.alternatives();
    let mut tempo = match options.speed {
        BeatSpeed::Half => half,
        BeatSpeed::Detected => fit.tempo,
        BeatSpeed::Double => double,
    };
    tempo.anchor = tempo
        .anchor
        .checked_add_signed(options.phase_samples)
        .filter(|&s| s < frames)
        .ok_or_else(|| format!("Phase must keep anchor sample {} inside the {frames}-sample WAV.", fit.tempo.anchor))?;
    let mut grid = tempo.grid(rate, frames, stop).map_err(failure)?;
    if options.edits.len() > 512 {
        return Err("Use at most 512 beat corrections.".into());
    }
    for (n, edit) in options.edits.iter().enumerate() {
        let (number, remove, sample) = match *edit {
            BeatEdit::Move(i, s) => (i, true, Some(s)),
            BeatEdit::Insert(i, s) => (i, false, Some(s)),
            BeatEdit::Remove(i) => (i, true, None),
        };
        let index = number.checked_sub(1).ok_or("Beat numbers start at one.")?;
        grid = grid.corrected(index..index + usize::from(remove), sample.as_slice(), stop).map_err(|error| match error {
            CueError::Timing => format!("Correction {} needs a valid beat number and increasing sample positions inside the WAV.", n + 1),
            other => failure(other),
        })?;
    }
    let count = grid.samples().len();
    if !(1..=512).contains(&count) {
        return Err(format!("Grid has {count} beats. Preview 1–512 markers using a shorter passage or a different speed."));
    }
    let summary = format!(
        "Detected {:.6} BPM · {:.1}% confidence · {} of {} attacks matched · original anchor sample {}\nGrid {:.6} BPM · anchor sample {} · {} corrections · {count} markers · {rate} Hz",
        fit.tempo.micro_bpm as f64 / 1e6,
        fit.confidence * 100.,
        fit.matched,
        attacks.samples().len(),
        fit.tempo.anchor,
        tempo.micro_bpm as f64 / 1e6,
        tempo.anchor,
        options.edits.len()
    );
    Ok((grid, summary))
}
