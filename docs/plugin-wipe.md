# Smooth Wipe from a package

Use exactly two opaque layers in a square-pixel composition. Choose two solids
or two file-backed layers. A movie and a still can be paired. Match both
sources to the composition size. Keep default transforms, switches and Normal
blending. Remove proxies (including disabled ones), masks, effects, styles,
links and time remapping. Adjustment layers and nested inputs are unsupported.

Place the outgoing layer above the incoming layer. Start the lower layer at
or after the upper one starts and keep it through the upper one's end. Align
the overlap to frame boundaries inside the composition. Include at least
three frames. For example, at 30 fps a lower layer starting at frame 30 and
an upper layer ending just before frame 60 give Progress keys at 30 and 59.

## File inputs

- Use two distinct original files, each at most 2 GiB, at absolute paths
  without symbolic links. Stills can be PNG, JPEG or BMP. Use progressive
  movies at the composition frame rate, without looping or rate conversion.
  Align each movie's start to a frame. The overlap must fit both sources.
- Use a standalone composition with up to 8,847,360 pixels per frame and
  3–120 frames of overlap. Choose sRGB output or unmanaged gamma 2.2.
- Both images must be fully opaque throughout the overlap. The tool checks
  every frame, including those between preview samples. Audio is unchanged.

## Review and apply

Select both layers in either order. Choose a wipe package through **Effect →
Plugin Package…** or the plugin library. Check the package digest, layer IDs,
overlap and sweep settings. Choose **Enable for This Selection**.

For files, check both paths. Choose **Approve Outgoing File** and **Approve
Incoming File** separately, in either order. Each approval reads and hashes
only its own file. Decoding starts on **Preview Wipe** after both approvals.
The host checks file hashes before and after preview and again on Apply. If
a source changes, reload the footage and review again.

Scrub up to nine samples. File thumbnails sample the full-size native CPU
render at each displayed time, with the two layer starts applied independently.
For two solids, **Preview Wipe** uses the authored colors before project color
processing and display conversion. Check the final colors in the composition.

Cancel to discard the proposal. Changing the project, selection, playhead or
package requires another review.

**Apply Smooth Wipe** adds one native effect to the upper layer. Undo once to
remove it. Edit its linear Progress keys, Slant, Softness or Reverse in Effect
Controls. Slant measures horizontal displacement from top to bottom in frame
widths. Reverse mirrors the sweep horizontally. Softness sets the full smooth
edge width as a fraction of projected travel. The native CPU effect and keys
reopen without the package. Keep the lower layer beneath the upper one.
Changing the stack or timing later does not automatically retarget the keys.
