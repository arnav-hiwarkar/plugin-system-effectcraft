# Clone selected keys with a package

Select the layers and timeline keys you want to copy. Open a key cloning
package through **Effect → Plugin Package…** or the plugin library. Check
the package digest, composition, signed frame offset and destination range.
Scroll through the review to see each layer, property, source and target
frame, exact layer ticks, value and mute state.

Choose **Enable for This Selection**, then **Preview Key Copies**. Scrub
the samples to inspect each move in time. The upper point is the original
and the lower point is the proposed copy. Cancel to discard everything.
Changing the project, playhead, package or key selection requires fresh
review, even if you reselect the same keys.

**Clone Selected Keys** adds native keyframes to their original tracks.
The originals stay selected. Each copy keeps all value dimensions, easing,
interpolation, spatial tangents, automatic and continuous flags, label and
mute state. Automatic curves still depend on their new neighbours. Undo
once to remove the entire batch. Saved copies remain editable without the
package.

Use Position with joined dimensions, Scale, Rotation or Opacity on up to
32 unlocked layers. Select up to 4096 distinct keys and keep each track
within 4096 keys including copies. The package offset must be between
−3600 and +3600 composition frames, excluding zero. A negative offset
copies earlier. Subframe offsets are preserved. Every destination must
fit exactly within the layer and composition and be vacant on that track.
A conflict, unsupported property, expression, roving track or inexact
stretch conversion blocks the whole batch.
