# Smooth Wipe from a package

Use a square-pixel composition containing exactly two opaque solids the size of
the composition. Give them different colors. Keep their default switches,
transforms and Normal blending. Leave masks, effects, styles, links and proxies
off. Footage, nested compositions and extra layers are unsupported.

Place the outgoing solid on top. Start the lower solid at or after the upper
one starts and let it run at least to the upper one's end. Align the overlap
to frame boundaries inside the composition and include at least three frames.
For example, at 30 fps a lower layer starting at frame 30 and an upper layer
ending just before frame 60 give Progress keys on frames 30 and 59.

Select both layers in either order. Choose a wipe package through **Effect →
Plugin Package…** or the plugin library. Check the package digest, layer IDs,
overlap and sweep settings. **Enable for This Selection** permits the preview
to read those two solid colors. **Preview Wipe** shows up to nine samples.
Scrub the slider to check direction and edge width. These thumbnails use
authored colors before project color processing and display conversion.
Check the final colors in the composition. Cancel to discard the proposal.
Changing the project, selection, playhead or package requires another review.

**Apply Smooth Wipe** adds one native effect to the upper layer. Undo once to
remove it. Edit its linear Progress keys, Slant, Softness or Reverse in Effect
Controls. Slant measures horizontal displacement from top to bottom in frame
widths. Reverse mirrors the sweep horizontally. Softness sets the full smooth
edge width as a fraction of projected travel. The native CPU effect and keys
reopen without the package. Keep the lower solid beneath the upper one.
Changing the stack or timing later does not automatically retarget the keys.
