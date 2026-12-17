//! Approved source frames. The handle at the end remains live movie footage.
use super::{Deserialize, Footage, FrameRate, ItemId, Serialize, Tick};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FlowBake(#[serde(deserialize_with = "checked")] Frames);

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Frames {
    item: ItemId,
    size: [u32; 2],
    rate: FrameRate,
    first: i64,
    #[serde(serialize_with = "encode", deserialize_with = "decode")]
    rgba: Vec<u8>,
    #[serde(skip)]
    fingerprint: u64,
}

// Render dependency and analysis keys use this compact description. Hash the
// validated pixels once on construction or reopen, never trust a saved hash.
impl fmt::Debug for Frames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Frames")
            .field("item", &self.item)
            .field("first", &self.first)
            .field("size", &self.size)
            .field("rate", &self.rate)
            .field("fingerprint", &self.fingerprint)
            .finish()
    }
}

impl FlowBake {
    pub const MAX_PIXELS: usize = 4_194_304;
    pub const MAX_FRAMES: usize = 24;

    pub fn new(item: ItemId, size: [u32; 2], rate: FrameRate, first: i64, rgba: Vec<u8>) -> Result<Self, &'static str> {
        let [w, h] = size;
        if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) || first < 0 || rate.num <= 0 || rate.den <= 0 {
            return Err("Invalid motion frame geometry or time.");
        }
        let stride = w as usize * h as usize * 4;
        if rgba.len() > Self::MAX_PIXELS * 4 || !rgba.len().is_multiple_of(stride) || !(1..=Self::MAX_FRAMES).contains(&(rgba.len() / stride)) {
            return Err("Invalid motion frame data.");
        }
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        rgba.hash(&mut h);
        Ok(Self(Frames { item, size, rate, first, rgba, fingerprint: h.finish() }))
    }

    /// Straight sRGB RGBA8, indexed by source time so a layer move follows the clip.
    pub fn frame(&self, item: ItemId, f: &Footage, time: Tick) -> Option<&[u8]> {
        let b = &self.0;
        if b.item != item || b.size != [f.width, f.height] || b.rate != f.frame_rate {
            return None;
        }
        let index = usize::try_from(b.rate.frame_at(time).checked_sub(b.first)?).ok()?;
        let stride = f.width as usize * f.height as usize * 4;
        b.rgba.get(index.checked_mul(stride)?..)?.get(..stride)
    }
}

fn checked<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Frames, D::Error> {
    let Frames { item, size, rate, first, rgba, .. } = Frames::deserialize(d)?;
    FlowBake::new(item, size, rate, first, rgba).map(|b| b.0).map_err(serde::de::Error::custom)
}

// Avoid an indented JSON number per channel in a saved project.
fn encode<S: serde::Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &v in bytes {
        text.push(HEX[usize::from(v >> 4)] as char);
        text.push(HEX[usize::from(v & 15)] as char);
    }
    s.serialize_str(&text)
}

fn decode<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    use serde::de::Error;
    let text = String::deserialize(d)?;
    if text.len() > FlowBake::MAX_PIXELS * 8 || !text.len().is_multiple_of(8) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(D::Error::custom("Invalid motion data length."));
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(D::Error::custom)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_bounds_and_corrupt_project_data() {
        let rate = FrameRate::FPS_30;
        let f = Footage { width: 1, height: 1, frame_rate: rate, ..Default::default() };
        let bake = FlowBake::new(ItemId(7), [1, 1], rate, 3, vec![1, 2, 3, 4]).unwrap();
        let mut encoded = serde_json::to_value(&bake).unwrap();
        let saved: FlowBake = serde_json::from_value(encoded.clone()).unwrap();
        assert!(saved.frame(ItemId(7), &f, rate.tick_of(2)).is_none());
        assert!(saved.frame(ItemId(7), &f, rate.tick_of(4)).is_none());
        assert!(saved.frame(ItemId(8), &f, rate.tick_of(3)).is_none());
        assert_eq!(saved.frame(ItemId(7), &f, rate.tick_of(3)).unwrap(), &[1, 2, 3, 4]);
        for invalid in ["", "010203", "0102030x"] {
            encoded["rgba"] = invalid.into();
            assert!(serde_json::from_value::<FlowBake>(encoded.clone()).is_err());
        }
        encoded["rgba"] = "01020304".into();
        encoded["size"] = serde_json::json!([1, 2]);
        assert!(serde_json::from_value::<FlowBake>(encoded).is_err());
    }
}
