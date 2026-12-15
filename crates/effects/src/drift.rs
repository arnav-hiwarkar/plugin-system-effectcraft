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
            p("count", "Particles", num(320.0), slider(1.0, 2048.0, 1.0, 1024.0, 0)),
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
        count: count.round().clamp(1.0, 2048.0) as usize,
        speed: ctx.params.f("speed") as f32,
        drag: ctx.params.f("drag") as f32,
        seconds: ctx.params.f("age") as f32,
        size: ctx.params.f("size") as f32,
        intensity: ctx.params.f("intensity") as f32,
        color: [r, g, blue],
    };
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
