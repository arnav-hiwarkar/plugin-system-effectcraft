use super::{EmbeddedMesh, Instance, Mat4, Pose, Simulation, SolidLook, Vec3};
use effectcraft_render::three_d::adv::scene::model_to_layer;

/// Maximum projection of a referenced vertex in units of native width.
/// Project the floor normal into model space once per solid.
pub(super) fn support(mesh: &EmbeddedMesh, look: &SolidLook, index: usize, angles: Vec3, down: Vec3, stopped: &dyn Fn() -> bool) -> Result<f64, &'static str> {
    let scale = Vec3::from(look.scale(index).map(|v| v / 100.0));
    let transform = Mat4::orientation(angles) * Mat4::scale(scale) * model_to_layer(1.0);
    let axis = transform.transpose().apply_vec(down);
    let mut reach = f64::NEG_INFINITY;
    for chunk in mesh.triangles().chunks(128) {
        if stopped() {
            return Err("Preview cancelled.");
        }
        for &vertex in chunk.iter().flatten() {
            let point = mesh.vertices()[usize::from(vertex)];
            reach = reach.max(axis.dot(Vec3::from(point.map(f64::from))));
        }
    }
    Ok(reach)
}

struct Contact {
    mesh: f64,
    sphere: f64,
}

fn describe(distance: f64) -> String {
    if distance.abs() < 0.005 {
        "touch".into()
    } else if distance < 0.0 {
        format!("penetration {:.2}", -distance)
    } else {
        format!("gap {distance:.2}")
    }
}

pub(super) struct Inspection<'a> {
    pub mesh: &'a EmbeddedMesh,
    pub look: &'a SolidLook,
    pub simulation: Simulation,
    pub scales: Option<&'a [f32]>,
    pub down: Vec3,
    pub side: f64,
}

impl Inspection<'_> {
    fn contact(&self, index: usize, body: &Instance, pose: &Pose, stopped: &dyn Fn() -> bool) -> Result<Contact, String> {
        let reach = support(self.mesh, self.look, index, pose.angles, self.down, stopped)?;
        let clearance = f64::from(self.simulation.floor) - f64::from(body.center[1]);
        let radius = 0.5 * (body.size * self.scales.map_or(1.0, |s| s[index]));
        Ok(Contact { mesh: (clearance - reach * f64::from(body.size)) * self.side, sphere: (clearance - f64::from(radius)) * self.side })
    }

    pub(super) fn report(&self, sample: usize, bodies: &[Instance], poses: &[Pose], stopped: &dyn Fn() -> bool) -> Result<Vec<String>, String> {
        let mut report = Vec::with_capacity(bodies.len() + 2);
        report.push(format!("Floor · pose {sample} · layout pixels before projection · touch within 0.005 px"));
        let mut penetration = 0;
        let mut early = 0;
        for (index, (body, pose)) in bodies.iter().zip(poses).enumerate() {
            let contact = self.contact(index, body, pose, stopped)?;
            penetration += usize::from(contact.mesh <= -0.005);
            early += usize::from(contact.sphere.abs() < 0.005 && contact.mesh >= 0.005);
            let pin = if index == 0 && self.simulation.pin_first { " (pinned)" } else { "" };
            report.push(format!(
                "Mesh {:02}{pin} · {} · sphere {} · at sphere contact {}",
                index + 1,
                describe(contact.mesh),
                describe(contact.sphere),
                describe(contact.mesh - contact.sphere)
            ));
        }
        if self.look.mesh_floor {
            report.insert(1, format!("{penetration} penetrating · Mesh controls floor contact. Sphere readings show the body proxy only."));
            return Ok(report);
        }
        let tip = if self.scales.is_none() {
            "Try Fit collision spheres to mesh for penetration. Check for early bounces afterward."
        } else {
            "For early bounces, reduce overhang or compare with fitting off. Check for penetration again."
        };
        report.insert(1, format!("{penetration} penetrating · {early} gaps at contact. {tip}"));
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asymmetric_support_follows_native_scale_orientation_and_camera_down() {
        let mesh = EmbeddedMesh::new(vec![[-0.5, -0.125, 0.0], [0.5, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, -1.0, 0.0]], vec![[0, 1, 2]]).unwrap();
        let look = SolidLook { stretch: [2.0, 3.0, 1.0], ..SolidLook::DEFAULT };
        let mut inspection = Inspection {
            mesh: &mesh,
            look: &look,
            simulation: Simulation { floor: 0.5, ..Default::default() },
            scales: None,
            down: Vec3::from([0.0, 1.0, 0.0]),
            side: 100.0,
        };
        let body = Instance { center: [0.0, 0.375, 0.0], angles: [0.0; 3], size: 0.25, color: [1.0; 3] };
        let mut pose = Pose { position: Vec3::from([0.0; 3]), angles: Vec3::from([0.0; 3]), size: 25.0, color: body.color };
        let contact = inspection.contact(0, &body, &pose, &|| false).unwrap();
        assert_eq!(contact.sphere, 0.0);
        assert_eq!(contact.mesh, 3.125);
        pose.angles.z = 90.0;
        assert!((inspection.contact(0, &body, &pose, &|| false).unwrap().mesh + 12.5).abs() < 1e-8);
        inspection.down = Vec3::from([-1.0, 0.0, 0.0]);
        assert!((inspection.contact(0, &body, &pose, &|| false).unwrap().mesh - 3.125).abs() < 1e-8);
        assert!(inspection.contact(0, &body, &pose, &|| true).is_err());
    }

    #[test]
    fn varied_mesh_and_fitted_sphere_use_the_same_copy_and_preserve_airborne_offset() {
        let mesh = EmbeddedMesh::new(vec![[0.0, -0.5, 0.0], [0.125, 0.0, 0.0], [-0.125, 0.0, 0.0]], vec![[0, 1, 2]]).unwrap();
        let look = SolidLook { stretch: [1.0, 2.0, 1.0], variation: 0.8, seed: 31, ..SolidLook::DEFAULT };
        let scales = look.collision_scales(&mesh, 4, &|| false).unwrap();
        let inspection = Inspection {
            mesh: &mesh,
            look: &look,
            simulation: Simulation { floor: 0.5, ..Default::default() },
            scales: Some(&scales),
            down: Vec3::from([0.0, 1.0, 0.0]),
            side: 100.0,
        };
        let body = Instance { center: [0.0; 3], angles: [0.0; 3], size: 0.125, color: [1.0; 3] };
        let pose = Pose { position: Vec3::from([0.0; 3]), angles: Vec3::from([0.0; 3]), size: 12.5, color: body.color };
        for i in 0..4 {
            let contact = inspection.contact(i, &body, &pose, &|| false).unwrap();
            assert!((contact.mesh - (50.0 - 6.25 * look.scale(i)[1] / 100.0)).abs() < 1e-8);
            assert!((contact.mesh - contact.sphere).abs() < 1e-5);
        }
    }
}
