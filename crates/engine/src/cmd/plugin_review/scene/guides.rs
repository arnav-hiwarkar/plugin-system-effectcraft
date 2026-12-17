//! Add pixel guides to the active composition, preserving existing guide units.
use super::{Frame, LayerTarget, Project};
use craft_plugin_review::field::guides::{Guides, MAX_EXISTING, Positions};
use effectcraft_project::Guide;

pub(super) fn describe(t: &LayerTarget, settings: &Guides) -> Result<String, String> {
    settings.validate()?;
    let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let m = settings.margins_px;
    let mut text = format!(
        "Composition #{} · {} × {} px · keep {} guides\n{} columns × {} rows · gutters {} × {} px · margins L/R/T/B {}/{}/{}/{} px",
        t.comp.0,
        c.width,
        c.height,
        c.guides.len(),
        settings.columns,
        settings.rows,
        settings.column_gutter_px,
        settings.row_gutter_px,
        m.left,
        m.right,
        m.top,
        m.bottom
    );
    if let Some(b) = settings.baseline {
        text.push_str(&format!("\nBaseline every {} px from top margin + {} px", b.step_px, b.offset_px));
    }
    for (name, value) in [("Action", settings.action_safe_percent), ("Title", settings.title_safe_percent)] {
        if let Some(p) = value {
            text.push_str(&format!(" · {name} safe {p}%"));
        }
    }
    Ok(text)
}

pub(super) fn stage(t: &LayerTarget, settings: &Guides, stopped: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
    let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
    if c.guides.len() > MAX_EXISTING {
        return Err("Too many existing guides to compare.".into());
    }
    let mut existing = Positions::default();
    for guide in &c.guides {
        let axis = if guide.vertical { &mut existing.vertical } else { &mut existing.horizontal };
        axis.push(guide.px(c.width, c.height));
    }
    let add = settings.plan(c.width, c.height, None, &existing, stopped)?;
    if add.vertical.is_empty() && add.horizontal.is_empty() {
        return Err("All requested guides already exist.".into());
    }
    let mut project = (*t.project).clone();
    let target = project.comp_mut(t.comp).ok_or("Missing composition.")?;
    let (w, h) = (f64::from(c.width), f64::from(c.height));
    let mut lines = vec![vec![[0., 0.], [w, 0.], [w, h], [0., h], [0., 0.]]];
    let summary = format!(
        "Add {} vertical and {} horizontal pixel guides. Preview shows new guides and the composition border.",
        add.vertical.len(),
        add.horizontal.len()
    );
    for (vertical, positions) in [(true, add.vertical), (false, add.horizontal)] {
        for position in positions {
            if stopped() {
                return Err("Cancelled.".into());
            }
            target.guides.push(Guide { vertical, position, percent: false });
            lines.push(if vertical { vec![[position, 0.], [position, h]] } else { vec![[0., position], [w, position]] });
        }
    }
    let frame = Frame {
        seconds: t.time.seconds(),
        particles: vec![],
        lines,
        detail: format!("{} guides after Apply · editable throughout the composition", target.guides.len()),
    };
    Ok((project, vec![frame], summary))
}
