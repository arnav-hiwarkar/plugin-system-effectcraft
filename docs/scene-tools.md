# Bake scene motion

Select layers in the order below and set the playhead to the first sample. Open **Effect → Plugin Package… → Choose Package…** and select a local `.craftplugin`, or review the same package from the Plugin Workspace library. Check the digest, composition, time span and numbered layer IDs before choosing **Enable for This Selection**. If a slot is wrong, cancel and reselect. The package defines the settings. To change them, edit the author declaration and repack it.

**Preview Motion** solves on a private copy. Scrub the sample slider to inspect the bones or rectangular outlines and the numeric poses. The diagram fits the entire motion and excludes footage, masks and effects. **Apply Scene Keys** commits that preview once. Undo removes the whole bake. The resulting Position and Rotation keys are ordinary linear keys. As with other native keys, the first and last values hold outside the sampled interval. Save and reopen without the package.

Cancel or close the dialog to discard the preview. Changing the selection, composition, playhead or project invalidates approval. Replacing the package, including a failed import, retires the old approval. Automation can inspect `plugin.review.offer` but cannot grant permission.

## Two-bone rig

Choose five separate, unparented 2D layers. Place each pivot at the corresponding joint and align the artwork in its rest pose.

| Slot | Role | Keys added |
| --- | --- | --- |
| 0 | Root of upper segment | Rotation |
| 1 | Elbow and start of lower segment | Position and Rotation |
| 2 | Tip of lower segment | Position |
| 3 | Target | None |
| 4 | Pole | None |

Animate the target and pole with ordinary Position keys. Both are sampled in their own layer time at composition frame intervals from the playhead up to the exclusive work area end, at most 4,096 samples. The package can offset the aim, choose a fixed bend side or follow the pole with a deadband. The solver preserves both segment lengths and reports frames limited by reach. A collapsed segment or an aim at the root stops the bake.

## Rigid bodies

Choose one to sixteen rectangular solids. Numbering starts at zero in selection order. Each solid starts at rest with unit mass and can move and rotate. The outline uses source dimensions, scale, anchor and rotation. It ignores transparency and any visual modifications to the rectangle. The solver handles convex contacts between solids and against a horizontal floor. The preview reports contact starts.

Settings include gravity, floor position, friction, bounce, seeded force, steps and sampling stride. Each distance joint specifies two different slots, local anchor offsets from the pivots in scaled pixels and a length in pixels. Simulation runs at 120 Hz for up to 1,200 steps. Leave room for the final sample inside the composition and all layers. The bake adds Position and Rotation keys at the start, each stride and the final step. Coarse strides can miss motion between samples.

## Input limits

Use square pixels, positive time stretch, nonzero scales and joined Position dimensions. Turn off auto-orientation and unlock driven layers. The selected layers must span the bake. Parenting, repeated roles and expressions on the sampled transform channels are refused to prevent feedback. Keep Anchor Point, Scale, Rotation and Position static except for controller Position. Existing keys on those channels are never replaced.
