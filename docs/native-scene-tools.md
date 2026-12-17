# Native scene tools

## Editable cubic outlines

In the desktop package dialog, open Ribbon Transfer (Art). Select one active,
unlocked, unparented 2D layer in a square-pixel composition. Use square-pixel
media. The command and its file picker are separate. The package supplies
only the placement flag.

* To send, select a vertex on each manual Bézier mask, choose a new JSON
  filename, enable the selection, preview and confirm export. Each entire
  mask is sampled at the playhead, in first-selected order. The outline
  preserves both endpoint handles, closure and the layer-to-composition
  transform. Existing files are refused. Export makes no project edit.
* To receive, choose and read one file, check its digest, canvas and placement,
  enable, preview and confirm Append Add Masks. With fit enabled, source
  pixels stretch independently to the composition dimensions. Otherwise
  pixels stay aligned at the top left. The inverse layer transform places
  the result in layer space. Undo removes all new masks together. Save and
  reopen to edit the native vertices without the package or file.

The preview traces cubic segments inside the composition outline. Appearance,
feather, inversion, animation, linked-handle hints and references do not transfer.
Open paths remain open. Use manual paths without expressions or automatic
tangents. Cancel and review again to change file or selection. A changed
input digest invalidates Apply. A failed write can leave an incomplete new file.

## Particle emitters

Open Effect → Plugin Package… and choose an Emitter tool such as Crosswind.
Point and line coordinates refer to the whole composition and need no selected
layer. Mask emission uses one selected vertex or more on the same closed
manual mask. The source rules above apply. The filled outline is sampled at
the playhead with antialiased nonzero coverage, ignoring mask appearance.
The mask grid supports up to 8192 pixels per side and 4,194,304 pixels total.

Review the source, seed, motion, radius and timing before enabling. Preview
Scene shows the composition boundary, particle centers, radii and fades in
the theme foreground. Scrub the samples to inspect events, then choose Add
Particle Layer. The bake must fit from the playhead through the last death.
The editor limits each edit to 256 births and 32,768 live particle samples.

The new top shape layer contains white editable ellipses. Each group has held
Position and Opacity keys at 120 Hz. Layer markers list deaths before births,
then ascending IDs within each kind. Playback and scrubbing evaluate native
keys without dispatching callbacks. Undo removes the whole layer. Reopening
requires neither an installed tool nor access to a source mask.
