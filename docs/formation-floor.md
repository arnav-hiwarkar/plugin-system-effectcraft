# Inspect an OBJ against the Formation floor

Enable a Formation with physics and an embedded OBJ. Turn on **Inspect motion poses** and drag **Pose**. The private preview lists each numbered mesh above the canvas. Scroll for later copies. The playhead and project stay unchanged.

- The first reading measures the lowest referenced vertex against the floor. **Penetration** means it crossed the floor. **Gap** means it is above it.
- **Sphere** measures the solver proxy at the same pose. A gap on both readings can simply mean the solid is airborne.
- **At sphere contact** predicts the mesh reading if the sphere touched down at this orientation. A gap here explains an early bounce. Pinned copies stay fixed.

For penetration, try **Fit collision spheres to mesh** and revisit the same pose. For an early bounce, reduce stretch along the widest axis or compare with fitting off. Check the other poses after changing the fit because the same sphere controls collisions between copies.

Distances use layout pixels along the floor normal, with the shorter composition dimension as one simulation unit. They precede perspective projection and camera distance scaling. Camera inspection uses the bound view at the playhead, even during camera follow. Values under 0.005 px in magnitude read as touch. Only the selected sample is measured. Links, motion between keys and mesh-to-mesh contacts are outside this check.
