# Bake pixel motion on a movie

Select one unlocked, visible 2D movie layer. Use progressive, square-pixel
SDR sRGB footage at the composition rate, with no proxy, loop, time remap,
speed change, frame blending or layer motion blur. For unmanaged projects
use working gamma 2.2. The host assumes untagged video is sRGB. Use a
constant-rate source with no cuts inside the chosen range.

1. Put the playhead on the first frame to process. Set the exclusive work
   area end one frame past the last frame you approve for reading. The
   final approved frame supplies the next picture and stays unchanged.
   For example, approve frames 10 through 12 to bake frames 10 and 11.
2. Choose the pixel motion package under **Effect → Plugin Package…** or
   in the plugin library. Check the movie path, source frame numbers,
   search radius, time, shutter and minimum speed. Time zero blurs the
   current picture when the shutter is open. A closed shutter with time
   0.5 interpolates halfway toward the next picture.
3. Choose **Enable for This Selection**, then **Preview Scene**. Scrub the
   sRGB thumbnails sampled from the actual output before layer effects,
   masks, transforms and project display processing. Cancel discards the
   result. **Bake Movie Motion** embeds all reviewed frames in one undo
   step. Playback and export read them at source time. Audio, timing,
   the movie file and other layers using it stay unchanged.

Each preview opens a private decoder and requests only the approved
frames in order, including the final handle. It leaves the playback
decoder and frame cache alone and never prefetches the next frame.
The codec may decode earlier pictures to seek to the first frame.
If a private reader is unavailable, preview stops. Cancel interrupts
the review without clearing playback frames.

The range covers 2–25 consecutive frames. The host limits the bake to
4,194,304 total output pixels and the two linear inputs, motion fields and
linear result to 104 MiB per pair. At 1920 × 1080 approve at most three
frames including the final handle. Processing uses linear premultiplied
RGBA. The saved source is straight sRGB RGBA8, up to 16 MiB of pixels
or 32 MiB of hexadecimal project text per layer. Keep the original movie
available for the rest of the shot. Each layer accepts one bake. Undo to
change it. A bake stays frozen if the file contents subsequently change.

A composition, layer or footage marker between frames blocks the range.
A suspected cut aborts the entire preview. The motion estimate can miss
similar cuts or reject fast movement. Check the shot manually. The editor
checks selection, playhead, project, package, footage reloads and the
movie's size and modification time before applying. A file replacement
preserving both metadata values may go undetected.
