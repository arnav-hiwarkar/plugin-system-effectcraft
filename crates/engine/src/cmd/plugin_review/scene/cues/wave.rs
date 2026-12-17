//! Narrow RIFF reader for a user-selected, bounded PCM snapshot.
use super::failure;
use craft_plugin_review::field::cues::{Markers, OnsetControls, Onsets};

const FORMAT: &str = "Choose a complete mono or stereo PCM16 WAV at 8–192 kHz.";

fn word(bytes: &[u8]) -> Result<u32, String> {
    Ok(u32::from_le_bytes(bytes.try_into().map_err(|_| FORMAT)?))
}

pub(super) fn detect(bytes: &[u8], controls: OnsetControls, stop: &dyn Fn() -> bool) -> Result<Markers, String> {
    attacks(bytes, controls, stop).map(|(markers, _)| markers)
}

pub(super) fn attacks(bytes: &[u8], controls: OnsetControls, stop: &dyn Fn() -> bool) -> Result<(Markers, u64), String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" || word(&bytes[4..8])? as usize != bytes.len() - 8 {
        return Err(FORMAT.into());
    }
    let mut rest = &bytes[12..];
    let mut format = None;
    let mut data = None;
    for _ in 0..1024 {
        if rest.is_empty() {
            break;
        }
        if stop() {
            return Err("Cancelled.".into());
        }
        let header = rest.get(..8).ok_or(FORMAT)?;
        let size = word(&header[4..])? as usize;
        let body = &rest[8..];
        let chunk = body.get(..size).ok_or(FORMAT)?;
        rest = body.get(size + size % 2..).ok_or(FORMAT)?;
        match &header[..4] {
            b"fmt " => {
                if format.is_some()
                    || !(size == 16 || (size == 18 && chunk[16..] == [0, 0]))
                    || chunk[..2] != [1, 0]
                    || !matches!(chunk[2], 1 | 2)
                    || chunk[3] != 0
                {
                    return Err(FORMAT.into());
                }
                let stride = chunk[2] * 2;
                let rate = word(&chunk[4..8])?;
                if !(8000..=192000).contains(&rate) || word(&chunk[8..12])? != rate * u32::from(stride) || chunk[12..16] != [stride, 0, 16, 0] {
                    return Err(FORMAT.into());
                }
                format = Some((rate, usize::from(stride)));
            }
            b"data" => {
                if format.is_none() || data.is_some() || chunk.is_empty() {
                    return Err(FORMAT.into());
                }
                data = Some(chunk);
            }
            _ => {}
        }
    }
    let (rate, stride) = format.ok_or(FORMAT)?;
    let data = data.ok_or(FORMAT)?;
    if !rest.is_empty() || !data.len().is_multiple_of(stride) {
        return Err(FORMAT.into());
    }
    let mut detector = Onsets::new(rate, controls).map_err(failure)?;
    let mut mono = Vec::with_capacity(4096);
    for block in data.chunks(4096 * stride) {
        mono.clear();
        for frame in block.chunks_exact(stride) {
            let left = f32::from(i16::from_le_bytes([frame[0], frame[1]]));
            let value = if stride == 4 { (left + f32::from(i16::from_le_bytes([frame[2], frame[3]]))) * 0.5 } else { left };
            mono.push(value / 32768.);
        }
        detector.push(&mono, stop).map_err(failure)?;
    }
    Ok((detector.finish(stop).map_err(failure)?, (data.len() / stride) as u64))
}
