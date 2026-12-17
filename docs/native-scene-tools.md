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

Review the source and package defaults. Set Seed to repeat a particular spread.
Wind X and Gravity Y are acceleration in canvas widths and heights per second
squared. Positive values point right and down. Drag slows motion. Reset motion
restores all four package values. Changing a value cancels approval and clears
any pending or displayed bake. Choose Enable This Source and Motion, then
Preview Scene. Source, timing, jitter, initial velocity and radius stay fixed.

Preview opens on a tick with the most particle centers inside the composition.
The ring locates the first live particle when its center is on canvas. Its ID
and pixel position appear below the preview. The ring is a review aid only.
Use Tick at 120 Hz, Start, Previous event or Next event. Each event stop is
one layer marker, including simultaneous deaths and births. The final death
shows an empty frame. Seeking reuses the staged frames without moving the
playhead or sampling the mask again. Add Particle Layer commits the complete
reviewed bake regardless of the displayed tick. The bake must fit from the
playhead through the last death.
The editor limits each edit to 256 births and 32,768 live particle samples.

The new top shape layer contains white editable ellipses. Each group has held
Position and Opacity keys at 120 Hz. Layer markers list deaths before births,
then ascending IDs within each kind. Playback and scrubbing evaluate native
keys without dispatching callbacks. Undo removes the whole layer. Reopening
requires neither an installed tool nor access to a source mask.

## Connected Reveal

Select one visible, unlocked 2D solid or PNG still. Draw static masks if
needed. Place the playhead on a frame in the work area with at least three
frames remaining. Choose a Reveal package in Effect → Plugin Package… or
the local library. Check the layer, PNG path if present, seed positions,
threshold, feather and timing. Choose **Approve This Source and Its Masks**
and preview the first, middle and last samples before applying.

The CPU effect reads layer alpha after masks, before transforms and blending.
Seed coordinates run from zero to one from the upper left. Each seed must
land on positive alpha at or above the threshold. The reveal travels through
horizontal and vertical neighbors. It leaves disconnected regions without
seeds transparent, preserves fractional alpha and scales premultiplied color
with it. Feather controls the front width. Start and end are fractions of
Progress. Preview thumbnails show the isolated layer in sRGB.

**Add Connected Reveal** creates two editable Progress keys from the
playhead to the last frame inside both the work area and the layer. Undo
removes the effect in one step. The project saves the settings and keys.
Playback and export recompute coverage from current layer pixels without
the package. Keep linked PNGs available. Recheck seeds after changing masks
or resolution, since thin connections can disappear at reduced scale.

Use square pixels, at most 4096 pixels per side and 4,194,304 pixels total,
up to 64 masks and a PNG of at most 64 MiB. Use built-in sRGB, Rec. 709 or
unmanaged gamma 2.2. Remove proxies, existing effects, expressions, links,
motion blur, frame blending and time stretch. Movies, sequences, adjustment
layers and nested sources are unavailable. The desktop checks PNG size and
modification time at approval, preview and application.
