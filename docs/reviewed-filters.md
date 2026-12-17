# Chroma Key and Pixel Sort

Select one unlocked, visible 2D solid, still, sequence or video layer at the playhead. Use square pixels with no proxy, leave effects enabled, and choose built-in sRGB, Rec. 709 or unmanaged RGB with working gamma 2.2. The source and the actual filter buffer must each fit 8,847,360 pixels. Adjustment layers would read the underlying composite and are refused.

Open Effect → Plugin Package, choose a filter package, inspect the source and settings, then enable for this selection and preview. The thumbnail shows the full-resolution CPU result sampled in sRGB with alpha, after masks and earlier effects and before styles and compositing. Pixel runs and matte neighborhoods follow the render grid. A reduced-resolution viewer can differ from a full-resolution render.

Apply adds a single native effect across the layer duration. Edit or animate Strength in Effect Controls. Zero bypasses the filter. Partial Strength mixes premultiplied linear pixels. Chroma Key refines the matte and suppresses spill. Pixel Sort moves color and alpha together and stops at transparent pixels. The project stores the reviewed recipe and renders without the package. One undo removes the addition.

Changing the project, selection, frame, package or render context requires another review. Cancelling discards the private preview. If a saved filter cannot render, check Effect Controls or `effect.warning` for recipe and project settings errors. A render refusal leaves the input intact.
