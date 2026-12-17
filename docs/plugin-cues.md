# Caption layers, transient markers and beat grids

Open a composition and place the playhead at the intended start of the source.
Review a caption, transient or beat tool in the plugin workspace. Choose and read
one SRT or WAV from the desktop picker. Check the composition, start time,
package settings, file path and SHA-256 digest. The package cannot choose a path.

**Enable for This File and Composition** authorizes one proposal. Click
**Preview Cues** and move the sample slider to inspect each entry. Caption
previews show literal text and the exclusive end time. Marker previews show
the sample offset and comment. This is a timing and content review. Check font
fit and contrast in the composition after applying.

File selection, Preview and Apply read and hash the source in the background.
Cancel stops the pending review, including during the final file check.
Apply rechecks permission and the current preview before adding all entries in one undo step.
Moving the playhead, changing selection, editing the project or replacing
the package invalidates the review. Preview and Apply both check file contents.
Choose the source again if it changes. The project keeps ordinary editable
layers or composition markers and needs neither the package nor the source file.

## Input limits

- The selected file starts at the playhead, at normal speed. Existing layer
  trims, time remapping and audio mixes are never sampled. Select at most
  16 layers for scene review. The composition is the destination.
- SRT accepts up to 2 MiB of UTF-8, increasing cue numbers and ordered,
  nonoverlapping intervals. Use one or two lines of up to 256 bytes each.
  The package sets a limit of 1–512 entries and a signed offset up to 60
  seconds. Every shifted interval must fit and contain a composition frame.
  Captions become centered white point text at 82% of the composition height.
  Long lines may extend beyond the canvas. Markup remains literal.
- WAV accepts up to 16 MiB of little-endian RIFF PCM16, mono or stereo,
  8–192 kHz, with one format chunk before one data chunk and at most 1024
  chunks. Stereo channels are averaged and can cancel. The SDK analyzes
  blocks of up to 4096 samples. Its level threshold and minimum spacing
  detect attacks, which can include noise or miss sustained beats.
- For transient tools, each of 1–512 detected attacks becomes a composition marker at its sample
  time, converted to native ticks. Silence, overflow, out-of-range positions
  or two markers in one composition frame refuse the entire edit. Existing
  markers count for collisions. Audio stays outside the project.

## Review a beat grid

Choose the WAV as above and click **Preview Cues**. Check the detected BPM,
matched attacks and confidence. Confidence measures how regularly attacks
align with a single tempo. The SDK requires six matches and at least 72%
confidence. If that fails, try a steadier passage or use transient markers.
The grid fills the entire file, including gaps and silent tails.

- Choose **Half time** or **Double time** to change the pulse while keeping
  the detected anchor. This sample marks a beat, without implying a downbeat.
  **Phase in samples** shifts that anchor by a signed amount inside the WAV.
  Changing speed or phase clears all local corrections. Confidence always
  describes the original fit.
- Read the beat number and sample in the preview. For example, to move Beat 3
  to sample 12001, enter 3 and 12001 and click **Move beat**. **Insert before**
  accepts the next number after the last beat to append. **Remove beat**
  ignores the sample field. Each correction uses the current numbering.
  Use **Undo correction** to discard the last operation.
- Preview again after edits. Check each marker on the slider before choosing
  **Add Composition Markers**. Up to 512 corrections are allowed. The final
  1–512 positions must increase strictly within the WAV, fit the composition
  and occupy separate frames clear of existing markers. One undo restores
  the prior composition.
