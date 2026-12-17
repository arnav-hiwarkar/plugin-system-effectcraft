use super::*;
use craft_plugin_lab::filters::Direction;

fn sort() -> Filter {
    Filter::PixelSort { direction: Direction::Right, luminance: [0., 1.], max_run: 8 }
}

#[test]
fn sorting_moves_alpha_and_blends_in_associated_linear_light() {
    let pixels = [[0.5, 0.5, 0.5, 0.5], [0., 0., 0., 1.], [0.; 4], [0.2, 0.2, 0.2, 1.]];
    let run = |mix| process(sort(), mix, [4, 1], &pixels, Some(ColorSpace::Srgb), || false).unwrap();
    assert!(run(0.).is_none());
    let full = run(1.).unwrap();
    assert_eq!(full[0], pixels[1]);
    assert!((full[1][3] - 0.5).abs() < 1e-6);
    assert_eq!(full[2..], pixels[2..]);
    let half = run(0.5).unwrap();
    assert_eq!(half[0], half[1]);
    assert_eq!(half[0][3], 0.75);
    assert!((ColorSpace::Srgb.decode(half[0][0] / 0.75) - 1. / 3.).abs() < 0.00001);
}

#[test]
fn invalid_samples_extents_and_interruptions_discard_the_plane() {
    let pixels = vec![[0., 1., 0., 1.]; 4096];
    let calls = std::cell::Cell::new(0);
    let result = process(sort(), 1., [64, 64], &pixels, None, || {
        calls.set(calls.get() + 1);
        calls.get() > 25
    });
    assert!(result.is_err());
    assert!(calls.get() > 25);
    assert!(process(sort(), 1., [4096, 2161], &pixels, None, || false).is_err());
    assert!(process(sort(), 1., [1, 1], &[[0., 1., 0., f32::NAN]], None, || { false }).is_err());
    assert!(process(sort(), 1., [1, 2], &pixels, None, || false).is_err());
}

#[test]
fn saved_sort_recipe_runs_in_native_stack_and_corrupt_data_passes_through() {
    let img = effectcraft_raster::Image { width: 2, height: 1, data: vec![[0.5, 0., 0., 0.5], [0., 0., 0., 1.]] };
    let apply = |text| {
        let env = crate::EffectEnv { working_linear: true, ..Default::default() };
        crate::run_fx(ID, &[("filter", Value::Str(text))], img.clone(), 0., env).img.data
    };
    assert_eq!(apply(serde_json::to_string(&sort()).unwrap()), [img.data[1], img.data[0]]);
    assert_eq!(apply("{}".into()), img.data);
    assert_eq!(apply(" ".repeat(1025)), img.data);
}
