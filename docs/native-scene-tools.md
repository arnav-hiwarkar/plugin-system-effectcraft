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
