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
For a ribbon, set width and twist. For a lathe, edit the profile's radius and
height points and the segment count. **Reset to Package Defaults** restores the
package values in the dialog. Each change discards any pending or displayed
preview and requires fresh approval.

Choose **Enable for This Mesh**, then **Preview Scene**. The wireframe shows
local geometry before layer dimensions, animation, materials, lights and camera.
**Regenerate Surface Mesh** replaces only that layer's geometry and settings
in one undo step. The layer keeps its ID, stack position and native edits.
Cancel leaves the project unchanged. Deselect all layers to add a separate mesh.

Wave sheets and ribbons use record version 1. Lathes use version 2.
New meshes carry an optional record of at most 2 KiB with the package
ID, version and digest, composition and layer IDs, typed settings and a SHA-256
check of the settings, vertices and indices. It contains no package, path or
permission. Playback and export use the embedded mesh directly. Older meshes,
copies, manually changed geometry, unsupported records and different packages
cannot regenerate in place. If the project, selection, playhead or reviewed
package changes during review, start again.

Opening a project clears the previous review and its permission. Saving again
keeps unsupported text records and opaque JSON objects or arrays up to 2 KiB
(compact JSON size for objects and arrays). **Inspect Saved Results** flags
them as unsupported. Larger records are discarded on open. In each case the
mesh keeps its vertices and triangles.

## Upgrade a saved surface

Select the original unlocked mesh alone and choose **Inspect Saved Results**.
**Review Surface on Layer** still requires the exact saved version and digest.
To try a newer release, refresh the folder and choose **Review Surface Upgrade
on Layer**. You can do this even if the original file is missing. EffectCraft
offers the newest compatible version with the same package ID, surface shape
and record schema. A newer ribbon, for example, leaves an intermediate lathe
update available for a lathe. Resolve duplicate or conflicting files and
refresh the folder before reviewing an ambiguous release. A changed file at
the same version cannot upgrade a mesh.

Compare the saved and proposed versions, digests and settings. The proposal
starts with your saved values. Edit them or choose **Reset to Package Defaults**
to try the newer values. Choose **Enable Upgrade for This Mesh**, then **Preview
Scene**. Switch between **Saved geometry** and **Proposed geometry** at the
same viewing angle. The summary reports whether the native geometry changes.

**Upgrade Surface Mesh** replaces the local mesh and its package record together,
even if only the record changes. One Undo restores both. Cancel keeps the original.
The file is checked again at approval, preview and apply. If it changes, refresh
the folder and start over. No permission is saved.
