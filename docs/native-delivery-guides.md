# Delivery and composition guides

Open a composition, then choose the tool package from the desktop package
picker or library. No layer selection is needed. Check the package identity
and composition number, choose **Enable for This Composition**, then preview.
Cancel discards the preview. A changed project, selection, playhead or
package requires a fresh review. Each Apply creates one undo step.

## Delivery

Use a square-pixel composition and set a working space and explicit Rec. 709
output. **Preview Queue Settings** shows the source and output dimensions,
codec, encoder, bitrate, audio policy, frame rate and zero-based frame
interval. The end is exclusive. Resizing stretches both axes to the requested
size. Work area endpoints must fall on frame boundaries. Apply freezes the
interval as a custom time span. Out-of-bounds trims are refused.

**Add Unchecked Render Queue Item** appends an editable MP4 item with no
destination. The package label is for review only. Nothing is rendered or
written. Later, in Render Queue, choose **Output To**, verify project color
and composition rate again, check the item and start rendering separately.

H.264 and HEVC use the built-in software encoder. Hardware preference shows
a software fallback because the review cannot verify an exact hardware
configuration. Required hardware, HDR, unmanaged and other output spaces
are refused. Wait for any running queue job to finish before reviewing.

## Guides

**Preview Guides** outlines the full composition and draws only new guide
lines. Positions are measured in composition pixels. Existing guides,
including percentages, count when checking for duplicates. A layout
already present has nothing to apply.

**Add Composition Guides** appends editable pixel guides. Existing guides
keep their positions and units. Show and unlock guides in the viewer as
needed to move them. Grid, margins, safe zones and baselines become
individual guides and do not follow later changes to composition size.
