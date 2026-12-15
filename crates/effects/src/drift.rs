use craft_plugin_lab::swarm::player::{Drift, Player, Region};
use effectcraft_color::ColorSpace;
use effectcraft_project::ParamUi;
use std::cell::RefCell;
use std::convert::identity;

use crate::{Buf, EffectCtx, EffectSpec, col, num, p, slider};

pub const ID: &str = "ec.generate.drift";

pub(crate) fn specs() -> Vec<EffectSpec> {
    vec![EffectSpec {
        id: ID,
        name: "Drift",
        category: "Generate",
        params: vec![
            p("seed", "Seed", num(41.0), slider(0.0, 65535.0, 0.0, 1024.0, 0)),
            p("count", "Particles", num(320.0), slider(1.0, Drift::LIMIT as f64, 1.0, 1024.0, 0)),
            p("speed", "Speed", num(0.14), slider(0.0, 1.0, 0.0, 1.0, 3)),
            p("drag", "Drag", num(5.0), slider(0.0, 20.0, 0.0, 20.0, 2)),
            p("age", "Simulation Time (s)", num(0.0), slider(0.0, 8.0, 0.0, 8.0, 3)),
            p("size", "Size", num(3.5), slider(0.0, 24.0, 0.0, 24.0, 2)),
            p("intensity", "Intensity", num(1.4), slider(0.0, 8.0, 0.0, 8.0, 2)),
            p("tint", "Tint", col(0.22, 0.65, 1.0), ParamUi::Color),
        ],
        render: draw,
        gpu: false,
        float: true,
    }]
}

thread_local! {
    static PLAYER: RefCell<Player> = RefCell::new(Player::default());
}

fn draw(ctx: &EffectCtx, mut b: Buf) -> Buf {
    let seed = ctx.params.f("seed");
    let count = ctx.params.f("count");
    if !seed.is_finite() || !count.is_finite() {
        return b;
    }
    let [r, g, blue, _] = ctx.params.color("tint");
    let p = Drift {
        seed: seed.round().clamp(0.0, 65535.0) as u32,
        count: count.round().clamp(1.0, Drift::LIMIT as f64) as usize,
        speed: ctx.params.f("speed") as f32,
        drag: ctx.params.f("drag") as f32,
        seconds: ctx.params.f("age") as f32,
        size: ctx.params.f("size") as f32,
        intensity: ctx.params.f("intensity") as f32,
        color: [r, g, blue],
    };
    let p = budgeted(p);
    let region =
        Region { width: b.img.width as usize, origin: b.offset.map(|v| v as f32), extent: ctx.layer_size.map(|v| (v * b.scale) as f32), scale: b.scale as f32 };
    let _ = PLAYER.try_with(|slot| {
        let Ok(mut player) = slot.try_borrow_mut() else { return };
        if ctx.env.working_linear {
            let _ = player.draw(p, region, &mut b.img.data, identity, identity);
        } else {
            let space = ctx.env.working_space.unwrap_or(ColorSpace::Srgb);
            let _ = player.draw(p, region, &mut b.img.data, |v| crate::beacon::decode(space, v), |v| crate::beacon::encode(space, v));
        }
    });
    b
}

/// The most particles Drift can simulate for `seconds` and draw at `size` within the kit's
/// particle-seconds and radius budgets ([`Drift::seconds_limit`], [`Drift::radius_limit`]).
pub fn fit(seconds: f32, size: f32) -> usize {
    let fits = |count: usize| seconds <= Drift::seconds_limit(count) && size <= Drift::radius_limit(count);
    let (mut low, mut high) = (1, Drift::LIMIT);
    while low < high {
        let mid = (low + high).div_ceil(2);
        if fits(mid) { low = mid } else { high = mid - 1 }
    }
    low
}

/// `p` with at most as many particles as its current time and size allow, so keyed or
/// expression-driven controls thin the swarm instead of blanking it. Every other control is left
/// as it is.
pub fn budgeted(mut p: Drift) -> Drift {
    p.count = p.count.min(fit(p.seconds, p.size));
    p
}

/// Effect Controls' note when the current time and size thin the swarm below its Particles
/// control, so a keyed or expression-driven swarm never thins silently.
pub(crate) fn warning(params: &crate::Params) -> Option<String> {
    let [count, seconds, size] = ["count", "age", "size"].map(|id| params.f(id));
    if ![count, seconds, size].iter().all(|v| v.is_finite()) {
        return None;
    }
    let count = count.round().clamp(1.0, Drift::LIMIT as f64) as usize;
    let fits = fit(seconds as f32, size as f32);
    (fits < count).then(|| {
        format!("At this simulation time and size Drift draws {fits} of {count} particles to stay within the particle budget. Lower the time, size or Particles to draw every one.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn over_budget_controls_thin_the_swarm_instead_of_blanking_it() {
        let wide = Drift { count: Drift::LIMIT, seconds: 8.0, size: 24.0, ..Drift::default() };
        assert!(wide.validate().is_err(), "the full count at the longest time and largest size is over budget");
        let fitted = budgeted(wide);
        assert!(fitted.count > 1 && fitted.count < wide.count, "{}", fitted.count);
        assert!(fitted.validate().is_ok(), "the thinned swarm is inside both budgets");
        let calm = Drift::default();
        assert_eq!(budgeted(calm), calm, "within budget nothing changes");
    }

    #[test]
    fn thinning_is_reported_with_the_drawn_count() {
        let params = |count: f64, age: f64, size: f64| crate::Params {
            values: [("count", count), ("age", age), ("size", size)].into_iter().map(|(k, v)| (k.to_owned(), effectcraft_keyframe::Value::Scalar(v))).collect(),
        };
        let thinned = warning(&params(Drift::LIMIT as f64, 8.0, 24.0)).expect("an over-budget swarm warns");
        assert!(thinned.contains(&fit(8.0, 24.0).to_string()), "{thinned}");
        assert!(warning(&params(320.0, 2.0, 3.5)).is_none(), "a swarm inside the budget draws every particle");
    }
}
