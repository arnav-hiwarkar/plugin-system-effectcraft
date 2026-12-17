# Bake a handheld move

Select one unlocked, visible 2D precomp with the same dimensions and square
pixels as the parent composition. Use opaque content, centered anchor and
position, 100% scale and opacity, and zero rotation. Leave transforms unanimated.
Remove parenting, auto-orient, collapse, masks, mattes and time remapping.
Place the playhead where the move should start. The end key must fit inside
the composition, layer and source.

Choose the package from the folder or file picker. Check the layer ID, time
range and crop. **Enable Shake Keys Only** preserves all blur settings.
**Enable Shake Keys and Blur Change** also authorizes the displayed changes.
A positive angle turns on layer and composition blur and sets the shared
shutter angle, phase and sample count. Other blurred layers share these values.
Zero turns off blur on this layer alone. Render queue overrides remain in force.

Preview and scrub the fixed canvas against the moving frame and crosshairs.
Each sample shows a baked key before blur. This diagram cannot verify opacity
or predict pixels from effects. Closing discards the preview. Changing the
selection, package, project or playhead requires a new review.

**Apply Shake** writes editable linear Position, Rotation and Scale keys
in layer time. The first and last keys keep the cover zoom outside the move.
The interval is at most 16 ms and shortens for higher frequencies. Envelope
boundaries are included. More than 8,192 samples or colliding ticks stop
the bake. Undo reverses the move and any accepted blur changes together.
The saved project plays without the package.
