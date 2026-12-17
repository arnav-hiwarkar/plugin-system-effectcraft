# Blend two solids with a package

Use a standalone, square-pixel composition with exactly two composition-sized
solids. Even hidden layers count. Set the project to 32 bpc, sRGB working
space with **Linearize Working Space** on, sRGB output and **Clip** HDR
handling. The package leaves project settings alone.

Put the source above the backdrop. Keep the source inside the composition
and the backdrop active for the entire source span. Move the playhead onto
the source and select both layers in either order. Start with Normal blending,
default switches and transforms, and no proxies, effects, masks, styles,
parents or mattes. Either layer can have static Opacity from 0 to 100%.

Choose a layer blend package in **Effect → Plugin Package…** or the plugin
library. Check the digest, layer names and IDs, source span, mode and proposed
opacity. **Enable for This Selection** allows the private preview to read the
two solid colors. Choose **Preview Layer Blend** to see the uniform result.
The swatch clips to display range. The linear premultiplied RGBA values below
it retain highlights. Cancel to discard the preview. Changing the selection,
playhead, project or package requires another review.

**Apply Layer Blend** sets the upper layer's native mode and multiplies its
opacity by the package strength. For example, 80% at strength 0.625 becomes
50%. Source Over maps to Normal. Multiply, Screen, Overlay, Difference,
Darken, Lighten and Add use their matching modes. A Normal operation that
would change nothing is refused, as is a blend the native compositor cannot
represent accurately. Edit Mode and Opacity in the timeline or undo once to
restore both. The backdrop and source items remain unchanged.
