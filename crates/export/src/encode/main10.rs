//! Convert the compositor's encoded Rec. 2100 floats directly to video-range
//! BT.2020 non-constant-luminance samples. Core Video packs these into P010.
use super::{Result, enc};
use effectcraft_raster::Image;

pub(crate) struct Planes {
    pub y: Vec<u16>,
    pub u: Vec<u16>,
    pub v: Vec<u16>,
}

pub(super) fn planes(img: &Image, bg: [f32; 3], w: usize, h: usize) -> Result<Planes> {
    let (iw, ih) = (img.width as usize, img.height as usize);
    if w == 0 || h == 0 || (w | h) & 1 != 0 || w > 8192 || h > 4320 || iw.checked_mul(ih) != Some(img.data.len()) {
        return Err(enc("Invalid HEVC Main 10 frame dimensions"));
    }
    let mut out = Planes { y: vec![0; w * h], u: Vec::with_capacity(w * h / 4), v: Vec::with_capacity(w * h / 4) };
    for row in (0..h).step_by(2) {
        for col in (0..w).step_by(2) {
            let mut cb = 0.;
            let mut cr = 0.;
            for j in row..row + 2 {
                for i in col..col + 2 {
                    // Match fit()'s black padding for a rounded output size.
                    let [r, g, b] = if j < ih && i < iw {
                        let p = img.data[j * iw + i];
                        let k = 1.0 - p[3].clamp(0., 1.);
                        let color = |c: usize| (p[c] + bg[c] * k).clamp(0., 1.);
                        [color(0), color(1), color(2)]
                    } else {
                        [0.; 3]
                    };
                    let l = 0.2627 * r + 0.6780 * g + 0.0593 * b;
                    if !l.is_finite() {
                        return Err(enc("Non-finite HEVC Main 10 sample"));
                    }
                    out.y[j * w + i] = (64. + 876. * l).round() as u16;
                    cb += b - l;
                    cr += r - l;
                }
            }
            out.u.push((512. + cb * (112. / (1. - 0.0593))).round().clamp(64., 960.) as u16);
            out.v.push((512. + cr * (112. / (1. - 0.2627))).round().clamp(64., 960.) as u16);
        }
    }
    Ok(out)
}

#[test]
fn main10_retains_sub_byte_steps_and_neutral_black_padding() {
    let mut img = Image::new(3, 2);
    for row in img.data.chunks_exact_mut(3) {
        for (p, code) in row.iter_mut().zip([0., 1., 876.]) {
            *p = [code / 876., code / 876., code / 876., 1.];
        }
    }
    let p = planes(&img, [0.; 3], 4, 2).unwrap();
    assert_eq!(p.y, [64, 65, 940, 64, 64, 65, 940, 64]);
    assert_eq!(p.u, [512, 512]);
    assert_eq!(p.v, [512, 512]);
    img.data[0][0] = f32::NAN;
    assert!(planes(&img, [0.; 3], 4, 2).is_err());
    assert!(planes(&img, [0.; 3], 3, 2).is_err());
}
