# Add a surface

Open a square-pixel Advanced 3D composition. Choose a surface package from
the plugin folder or package picker. Check the composition, grid and shape
parameters, then enable for this composition and preview. No selection is needed.

Scrub the sampled wireframe to see five viewing angles. The middle view looks
straight at the surface. These angles inspect one static mesh before camera,
lighting and other layers. Closing the dialog discards the proposal.

**Add Surface Mesh** inserts one centered layer at the top for the full
composition. Edit its width, height, depth, transform or material in the project.
Undo removes the layer in one step. The project embeds vertices and triangle
indices, up to 4,096 vertices and 8,192 triangles. Keep the package separately
to generate a different grid or phase. No package is needed to reopen the mesh.

## Regenerate a surface

Select the original unlocked mesh alone and reopen the same surface package.
The dialog identifies the layer by number and starts with its saved settings.
Adjust columns, rows and phase. For a wave sheet, set cycles and amplitude.
For a ribbon, set width and twist. **Reset to Package Defaults** restores the
package values in the dialog. Each change discards any pending or displayed
preview and requires fresh approval.

Choose **Enable for This Mesh**, then **Preview Scene**. The wireframe shows
local geometry before layer dimensions, animation, materials, lights and camera.
**Regenerate Surface Mesh** replaces only that layer's geometry and settings
in one undo step. The layer keeps its ID, stack position and native edits.
Cancel leaves the project unchanged. Deselect all layers to add a separate mesh.

New meshes carry an optional version 1 record of at most 2 KiB with the package
ID, version and digest, composition and layer IDs, typed settings and a SHA-256
check of the settings, vertices and indices. It contains no package, path or
permission. Playback and export use the embedded mesh directly. Older meshes,
copies, manually changed geometry, unsupported records and different packages
cannot regenerate in place. If the project, selection, playhead or reviewed
package changes during review, start again.
