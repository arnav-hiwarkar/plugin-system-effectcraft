# Plugins

EffectCraft has no plugin runtime of its own. Its earlier plug-in systems are retired with no
fallback: the WebAssembly effect loader (`effect.plugins.*`), the Plug-in Library (`library.*`),
external effect helpers (`effect.helpers.*`), the ScriptUI Panels folder and the Startup and
Shutdown script folders.

Plugins come from the shared Craft plugin kit's package review (`craft-plugin-review`):
`plugin.review.import {path}`, `plugin.review.compare {line}`, `plugin.review.status`,
`plugin.review.offer` and `plugin.review.clear`. These commands only review: nothing is
installed, enabled or run, no permission is granted, and every reply reports `enabled: false`.

Review and consent last only for the current project. Closing, replacing, reverting or
reopening it clears the review, workspace scan and previews. Quit does the same on exit.
Cancelling the save prompt keeps the current review and controls. Workers receive a stop
signal without a join. A staged QOI still needs the current review to publish. Save keeps
applied native edits, never the grant.

The desktop picker and library check the chosen file again at consent and before
applying a result. A library member is tied to the entire suite. Repacking even
an unchanged member into a different suite requires a fresh review. The QOI
writer repeats this check after private staging, before publishing the file.
These checks do not monitor the folder in the background. The review command
reads a snapshot through the host's permitted reader. Bundled packages also
use snapshots. Neither snapshot gives permission to reopen a filesystem path.

Repeated worker panics or timeouts can stop further private previews for the
reviewed package digest. This covers layer renders, cards, scene tools (including
filters and reveals), tracking steps and picture previews. A different package
with the same name and version has its own record if its bytes differ. Comparing
the original frame, choosing or verifying files and publishing output are separate
operations. A refused preview leaves the project unchanged.

## Inspect a composition before handoff

Open the composition you want to check. In **Effect → Plugin Package…**, use
**Choose Package…** for a single inspection package such as CleanSlate. For a
local collection, choose **Browse Plugin Library**, select its folder and review
the inspection entry, including an individual member of a suite.

Check the composition number, package identity and rules. Only **Inspect** reads
the stack. It checks every layer in timeline order, regardless of selection.
A nested composition counts as one layer. Visibility follows the video switch,
so a solo switch or a layer outside the current frame does not make it hidden.
The package can check names, visibility, locks, layer count and canvas pixel count.
It receives no source paths, media or thumbnails.

Use **Previous** and **Next** to read each issue. Layer 1 is at the top. Long
display names end in an ellipsis, but checks use the entire name. Canvas and
layer-count issues refer to the composition. Browsing leaves the playhead,
selection and undo history alone. **Cancel** discards the private report. Make
any fixes in the timeline, then review and inspect again. Changing the project,
composition, selection, playhead or package invalidates the review.

EffectCraft hides the package dialog contents and the Plugin Workspace during
automated and injected input passes and while a control screenshot is pending.
This covers findings, saved results, controls and private frames. Read-only UI
requests omit private widget labels, locations and focus details even after a
local draw. A screenshot leaves the review open. When capture finishes or times
out, resume the review on the desktop if its target is still current.

Inspection refuses more than 4,096 layers or 4 MiB of combined layer names.
Clear large selections before review if prompted. A package’s lower layer or
pixel target produces a finding. It never shortens the scan. Nothing monitors
the composition or writes a report to disk.

## Remove one draft marker

Open the composition and choose a marker removal package in **Effect → Plugin Package…**.
Check the composition number and the package’s literal prefix, for example `Draft ·`.
The prefix is case-sensitive and contains 1–32 printable characters, including any spaces.
It cannot be blank. **Inspect** stays read-only and grants no removal permission.

Choose **Enable Marker Review**. **Previous** and **Next** browse eligible points
without selecting one. Press **Choose This Marker**, check its composition marker
number, entire quoted comment and exact tick time, then choose **Confirm Removal**.
Control characters appear as escapes. **Review Again** clears the choice. **Cancel**
or Escape leaves the project alone. Automation cannot see or confirm this preview.
Undo restores the marker in one step. Saving keeps the edit only.

Only in-range composition points with comments up to 512 bytes qualify. Layer markers,
protected points, ranges, chapters, links, frame targets and cue points stay untouched.
Review stops if any layer uses the composition or any project property has an
expression, even a disabled one. Review checks at most 4,096 project items,
4,096 layers in total, 4,096 composition markers and 262,144 property nodes
down to 64 groups below each root. A change to the reviewed target or package
requires a fresh review. Confirmation checks the original file or suite again.

## Find saved results after reopening

Open the composition and choose **Inspect Saved Results** in Plugin Workspace with no
preview active. Scroll down in a short dock to reach the local library. Inspection uses
the open composition and the current library scan. It reads no package files, changes
no selection and grants no access. Inspect again after a project edit or composition
switch. The list stops at 32 results, 1,024 layers or 128 children per layer root or
effects group and flags a partial inspection. Larger compositions cannot establish a
unique original layer through this list.

For a Surface, choose a folder containing the original package and refresh after file
changes. Restore the listed ID, version and digest for missing or changed packages.
Resolve conflicts by keeping one original in the scanned folder. Select only the
original unlocked layer in a square-pixel Advanced 3D composition and choose **Review
Surface on Layer**. The review starts Off. EffectCraft checks the chosen file again
when you enable it. Preview before applying. Copies, changed geometry and unsupported
records retain their native mesh. Deselect the mesh to create a separate surface
through a normal package review.

For a newer release of the same package, use the separate **Review Surface
Upgrade on Layer** action to [compare geometry and settings](plugin-surface.md#upgrade-a-saved-surface).
Exact recovery never selects a newer version automatically.

Optical Stack, Reviewed Filter, Looping Texture, Beacon and Drift are identified by native effect type.
Their presence does not identify a package. Edit them in Effect Controls.
**Reset** restores the visible controls and keeps hidden package data, including
the texture recipe and Beacon holdout. Ordinary meshes, keys, layers and other
edits without distinctive metadata are omitted.

## Review a package

Beacon and Grade both use the selected layer; Motion uses the ordered layer selection. Each
package needs an explicit Enable click.

1. Effect ▸ Plugin Package… (`plugin.package.open`) opens the dialog. Choose Package… picks a
   `.craftplugin` file in the system's file chooser; Use Bundled Beacon imports the package that
   ships with EffectCraft. Either is an explicit import and replaces the previous review.
2. The dialog shows the package's id, version, digest and the permission it asks for, switched
   off. Check the selected layer name before enabling.
3. Enable for Selected Layer grants the package to the one selected layer of the active
   composition, as it is at that moment. No command, script or agent can enable a package.
4. While enabled, Beacon's controls start from the package's settings and the preview renders
   from a private copy of the project. Desktop previews run on a worker. Apply waits for the latest result. Any edit, undo, redo,
   selection change, different frame or re-import invalidates the grant. Apply is then refused and the dialog
   says why. Cancel drops the grant and leaves the project as it was.
5. Apply adds one effect to that layer as one undo step. From then on it is an ordinary
   effect: it keyframes, saves with the project and renders without the package.

A v16 recipe can provide up to 32 controls, including up to eight colors. For example, Pendulum changes swing count and reach. Reset Controls restores the package defaults. The resulting animation stays editable as native keys.

For an animated recipe such as Orbit, choose a layer at least two frames long. The kit
samples 65 positions and brightness multipliers. The dialog offsets the path with Light
Position. Apply writes regular layer-time keys, which remain editable on reopen. Static
recipes keep the light controls unkeyed. No package needs to be present to play either.

Beacon is not offered in the Effect menu, Effects & Presets, search, animation presets or
`effect.apply`; a project that already has a Beacon renders it as before.

Projects keep effects that a retired system added. They stay in the project unchanged, render as
if switched off, show "Effect not installed" in Effect Controls, and are listed by
File ▸ Dependencies ▸ Find Missing Effects (`file.findMissing {"what": "effects"}`). Files in the
retired `Plug-ins`, `helpers`, `Scripts/ScriptUI Panels`, `Scripts/Startup` and `Scripts/Shutdown`
folders are left where they are and never read.

User-started scripts (`script.run`, File ▸ Scripts, the Script Console) are app automation, not
plugins, and still run. The bundled ScriptUI panels still open from the Window menu.


## Fill a Guest Card

Only the latest successful frame can be applied. Starting another preview retires the previous frame immediately, even if the values match or the new preview fails. Enable, Preview and Apply each verify the published mappings again.

1. In the source composition, publish Source Text and a Boolean checkbox that already
   controls the badge. Use uniform text and static controls with no expressions or linked
   properties. A separate Font control on the same text also counts as a conflicting binding.
2. Select one visible, unlocked precomposition instance. Open **Effect → Plugin Package…**
   and choose the packed card. Check its ID, version and digest. Match both slots by control
   number and source layer. Each original lists the mirrors that will follow it.
3. Choose **Enable for This Instance**, enter a single line within the displayed UTF-8
   byte limit and set the badge. **Preview Instance** renders the current frame privately.
   Check the fit and badge behavior. Changing a value requires another preview.
4. **Apply to This Instance** records the changed Essential Properties in one undo step.
   The master and siblings stay unchanged. Cancel discards the preview. The saved overrides
   remain editable without the package. Another fill requires fresh consent and can replace
   hand edits to the two selected properties.

## Portable color grades

Choose **Use Bundled Grade** or open a Grade file such as Harbor from **Effect → Plugin Package…**. Select an active unlocked layer in an unmanaged, sRGB or Rec. 709 SDR composition. Review the package, enable it for the layer, adjust contrast, saturation, strength or the creator's controls and wait for the private preview. Apply adds a Color Grading effect. The project retains its inline 17³ Input LUT. No external file is needed. The table clips out-of-range RGB. Wide gamut, linearized working spaces and HDR tone mapping are outside this profile.

## Plugin Workspace

Choose **Plugin Package…** from **Effect** or the **Effects & Presets** options menu. If you already enabled a package for the current selection, this returns to its controls. Choose **Review Again** to end that preview and review another package or change permissions.

Open **Plugin Workspace** from **Effect** or **Window**. Dock it beside another panel or float it. Switching tabs retains the grant while the target remains current. **Cancel** or closing the panel discards the private preview and grant. The idle panel identifies the reviewed package as **Off**. Choose **Clear Plugin Review** to forget it. Starting another preview requires an explicit Enable.

While a review stays open, its controls keep their identities as you move the panel or resize it between stacked and side-by-side layouts. Reopening **Plugin Package…** returns to that draft. Closing the workspace ends the review. Enabling the same package again starts with fresh controls.

To browse local packages, choose **Browse Plugin Library** in **Plugin Package…** or go directly to the idle **Plugin Workspace**. Choose a folder containing `.craftplugin` files. EffectCraft scans only the folder you choose. Search by name, mark favorites or filter to favorites. Use Tab to reach the list and the keyboard to select and review a package. Browsing leaves packages Off. A favorite grants no access.

Review a layer package with the intended layers or keys selected. For a card, select one precomposition instance and map its published text and checkbox controls in the review dialog. **Choose Package…** still opens an individual file. Each review reads the file again. If a file changed or disappeared, refresh the list and review again. A failed replacement discards the old review and any private preview. Resolve conflicting packages in the folder before refreshing.

The private CPU preview can reuse the masked input when only effect controls change. It still renders the effect stack. Original comparison images survive **Reset Controls** within the same grant. Inspecting the exact frame where you enabled the package reuses that image. A playhead between frames keeps its own comparison.

Editing controls or toggling an option retires the previous package frame. The canvas reserves its space while the new result renders. A failed render leaves the old image hidden. Adjust the controls or choose **Reset Controls** to retry. **Apply** waits for a successful preview of the current draft and writes one undo step.

Try **Chromapath** on one layer. Drag the curve handles on **Path**, position the point on **Tint**, then adjust the **Finish** dial. The corresponding numeric controls are also available. Search across tabs, clear the search to return, or reset the listed values. A package can request controls through the v16 adapter. It cannot create its own window, invoke commands or approve itself.

### Local presets

On desktop, enable a layer package with **Package controls**. **Save preset…** proposes a new JSON file for the current numbers and colors, including hidden controls. Check the path and choose **Save new preset**. Existing files are protected. The file contains package identity and values only. It carries no project data or permissions.

Choose **Load preset…** for a file up to 8 KiB from the same package build. Check the path, choose **Read preset once**, then inspect the changes before choosing **Use reviewed settings**. Preview the resulting draft before **Apply**. Cancel the preset to keep your draft, or use **Reset Controls** to return to package defaults. If a native chooser goes away without answering, use **Retry picker**. Changing the selection, closing the workspace or replacing the project retires the request.

## Formation

Open an **Advanced 3D** composition. Select one visible, unlocked layer that can
hold effects at the playhead. Its position in the layer stack and its time span
anchor the new layers. Its pixels and effects stay unchanged.

Choose **Effect → Plugin Package…**, then **Use Bundled Formation** or select
an authored package such as Helix. Review the ID, digest, layer count and shape.
Choose **Enable for Selected Layer**, adjust size, spread, depth, twist and material,
then inspect the private frame. An authored path can expose more controls such
as the number of turns. **Cancel** discards the result. **Apply** adds the
whole group of native primitives as a single undo step and selects them.

Each primitive has editable geometry, material and transform properties. The
project retains those values independently of the package. A different count
or shape requires a fresh import. Formation does not change the renderer,
camera, lights or source media. The Studio sample uses a faceted preview camera.
Check the actual composition view before committing the layout.

For motion, select an anchor at least two frames long. Open **Turntable**,
**Cadence** or **Blossom** and review the animated layer permission. After
enabling, use **Inspect motion poses** to move just the proposed solids
over the current frame. Clear the checkbox to see the native composition
at its playhead. Moving the playhead itself invalidates consent.

Apply always writes the entire motion. The 33 samples span the first through
last visible frame of the new layers. Position, orientation, base color and
geometry dimensions get keys only where the property varies. Short spans
can have subframe keys. The new solids share the anchor's in and out points.
Their animation uses each new layer's local time. Undo removes the whole group.

### Use your own mesh

Before Enable, click **Choose OBJ…** and review the vertex and triangle counts per copy.
EffectCraft reads the file once. The package receives neither the path nor the file.
**Use package solid** removes the override. Cancelling the file picker keeps the previous
choice. After Enable, changing the mesh requires a new review.

Export ASCII OBJ with XYZ vertices and bare vertex indices for triangles or convex planar
quads. Remove material libraries, UVs and normals. The limits are 512 KiB, 4,096 vertices
and 4,096 faces. EffectCraft triangulates quads, drops unused vertices, centers the mesh
and fits its longest side to the formation size. All copies together may use up to 98,304
vertices and 49,152 triangles. Links share the triangle budget.

Inspect the private preview with the composition camera or opt into camera placement.
For packages with physics, enable **Fit collision spheres to mesh** after Enable to
change how copies bounce against each other and the floor. Leave it off to keep the
package's original collision sizes.

Each sphere is centered on the copy and reaches its farthest vertex after sizing,
axis proportions and seeded variation. Try increasing **Width proportion** and
stepping through **Inspect motion poses**. A wider copy can now come to rest higher.
A pinned first copy must still clear the floor. Reduce its size if the preview refuses it.
This is a sphere approximation. Flat or hollow shapes can leave gaps, triangles and
links have no contact surfaces, and fast motion can overlap between solver steps.
The fit scans the shared mesh once for uniform copies or once per varied copy,
within the same 98,304-vertex total. Rotation needs no refit.

**Apply** embeds the flat-shaded geometry with
editable dimensions, materials and transforms in native Advanced 3D layers. Undo removes
the whole placement. Reopening the project needs neither the OBJ nor the package.

### Formation physics

A Formation package can ask for physics (`required.simulation`, which also means object time).
The shared kit runs the simulation over the same 33 samples a package's poses use, starting
again from the first sample for every preview, so a pose shows exactly the row Apply writes.
**Inspect motion poses** shows one simulated row. A stopped or cancelled preview stops the
simulation too. Apply writes the simulated rows as ordinary keys under the same layer and key
limits as any moving Formation; no physics state is saved and the package is not needed later. The
simulation's authored length is spread over the anchor's visible span: the 33 rows are always
evenly spaced from its first to its last visible frame, so a longer layer plays the same physics
more slowly rather than running longer.

### Formation in front of the camera

A Formation can be placed relative to the composition's active camera instead of its center.
Before **Enable**, choose **In front of the active camera** under Placement. The row names the
camera or the default composition camera. The zoom appears only after camera consent. The button then reads **Enable for Selected Layer and Camera**. That click is the
consent: EffectCraft reads the camera's position, orientation and zoom through its own camera
evaluation, including parents and expressions. The values stay in EffectCraft. The package
program sees only its usual instance fractions, never the camera.

After Enable:

- **Distance from camera** sets how far along the view axis the formation's center sits, in
  composition pixels. **Focal Plane** returns to the camera's zoom distance, where the authored
  spread matches the composition framing. Solids keep their framing at any distance; distance
  changes their depth, parallax, lighting and world size.
- **Turn solids with the camera** keeps the authored pitch and roll relative to the camera, so
  the formation faces the lens even when the camera looks away from the composition center.
  Clear it to keep world-aligned angles.
- **Follow the camera across the layer's span** samples the camera at 33 times from the first
  to the last visible frame, like animated formations. A moving camera's path becomes keys.
  Fast camera moves between samples can drift slightly. The anchor must be at least two frames
  long, and one camera layer must stay active for the whole span.

The grant binds the camera layer and its frame at the playhead. Moving, retiming or switching
the camera, or changing the placement choice, makes the review stale. Review again to continue.

The review command reports the camera name only. After consent, the dialog explains refused rigs including an
orthographic view, a camera whose parent skews or unevenly scales it, invalid camera values, or
a different active camera during the span with Follow on. The viewer's 3D views do not count;
placement always uses the composition's active camera.

### Grouping and round solids

Every Formation can **Group under a 3D null**. One **Formation Rig** null parents all solids. In
composition space it sits at the composition center. In front of the camera it sits at the aim
point and carries the camera's turn, and with Follow it carries the camera's keys while the
solids keep camera-relative values. Move, rotate or scale the null to adjust the whole group.
**Round segments** sets the facet count of spheres, cylinders and cones (8–64; spheres get half
as many rings). Apply still adds everything in one undo step.

### Larger formations and native geometry

A package can place up to 96 solids. Moving solids are limited to 48: an animated package
with more is refused at review, and **Follow** with more than 48 needs **Group under a 3D
null**, so the null carries the camera keys instead of every solid. One placement writes at
most (48 × 6 + 2) × 33 keys; tracks that stay constant get no keys.

Round solids share one facet budget, 24 spheres at 64 segments. With more solids the
**Round segments** slider tops out lower and says where; 96 spheres get up to 32 segments.

These native choices leave the package and its reviewed count unchanged:

- **Geometry** keeps the package solid or chooses a cube, sphere, cylinder, cone, ring or card.
  The package shape appears only once. A ring is a torus with adjustable thickness. A card is a plane.
  Changing geometry recalculates the segment and facet budget before preview or Apply.
- **Width**, **Height** and **Depth proportion** (0.25–4) stretch every solid through its
  Scale property.
- **Variation** gives each solid its own size and proportions, repeatably for the same
  **Variation seed**. Variation adds no keys.
- **Links** joins the solids in the package's order with native cylinder layers named
  *Formation Link NN*: **Open path** joins each solid to the next, **Closed loop** also joins
  the last to the first (three solids or more). Each tube runs from center to center, takes
  the average of the two solids' colors and the material of the formation, and is
  **Link thickness** (5–100 %) of the smaller solid's size. With motion or **Follow** every
  tube is keyed at the same 33 samples as the solids, so it stretches and turns with them;
  **Group under a 3D null** parents the tubes to the null too. Tubes use the **Round
  segments** setting and share the facet budget with round solids.

Below the geometry controls the dialog shows what the placement costs: layers, facets out of
the shared budget, and at most how many keys it can write. Each moving tube adds five tracks,
so moving solids with links fit only up to about 26 solids; past the key limit the line turns
red, the preview reports why and Apply is refused. Solids, tubes and the group null land as one
undo step.

### Drift particle light

Select a visible layer at least two frames long. Choose **Effect → Plugin Package… → Use Bundled Drift** or open Fireflies.craftplugin. Review and enable for that layer. Change Seed for another distribution, then tune speed and drag. Simulation seconds maps the layer span onto up to eight seconds of motion. The private preview uses the selection and current time. Cancel discards it. Apply creates one editable Drift effect and Undo removes it.

The three field outputs control simulation time, size and brightness over the layer. Varying channels become keyframes. A constant stays editable as one value. Particles brighten covered pixels only, so use an opaque dark layer to see them in isolation. Rendering uses the CPU with a bounded cache per thread. No package or particle state is needed to reopen the saved edit.

Drift takes up to 4,096 particles within two budgets: particles × simulation seconds at most
16,384, and particles × size² at most 2,048 × 24². Over budget, the dialog shows how many fit
and **Fit Particles** sets that count. On the timeline, keys or expressions that push time or
size past the budget thin the swarm for those frames instead of blanking it, and Effect
Controls shows a warning with how many of the Particles are drawn at the current time.

### Paint a Beacon holdout

Import Shade.craftplugin in **Effect → Plugin Package…**. Choose a layer at least two frames long and enable for that layer. Select Feather or Hard edge. Draw on the black layer grid and release to refresh the private composition preview. A white mark blocks the light in that location. The pad shows the entire effect area before layer placement. It is separate from the composition view. Holdouts follow the effect area and stay fixed as the light moves. They do not change which highlight is selected.

Undo stroke restores up to 16 previous gestures. Clear holdout discards all strokes. Cancel discards the draft. Apply bakes the mask and motion into one native Beacon. Adjust **Holdout Strength** after adoption. Repainting requires another review. A project stores only the fixed coverage plane, up to 256 samples on the long side, and native controls. A pack requiring pen pressure is refused at review. Use a separate pressure-independent pack for interchange with PhotoCraft.

## Timing on layers and selected keys

Select one to 32 unlocked, visible picture layers. Make the first layer active at the playhead. In **Effect → Plugin Package…**, choose a Timing package. Check the operation, frame limit and ordered layer list. Timing a whole layer also affects its audio. Changing selection order, moving the playhead or editing the project ends the grant.

* **RippleTime** staggers in selection order. **Upbeat** advances everything equally. **Relay** sequences layers from the first layer's start. **Headroom** shortens the start and **Countdown** trims the end.
* For **KeyWave**, **GlideKeys**, **EchoEase** and **EchoValue**, first select up to 128 keys on Position, Rotation, Opacity or Scale. KeyWave moves the keys. GlideKeys starts with zero-speed handles and the package’s per-key influences. EchoEase copies temporal easing from the first selected key. EchoValue copies its value. Select the same transform property kind on every destination for either transfer. No system clipboard is involved.
* Enable for that selection. Read the private change list and use **Inspect another frame** across the composition. Adjust any package controls or cancel. Apply stores the listed changes together. One Undo restores the previous tracks. Save and reopen with ordinary native layer and key data.

The editor refuses tracks with expressions, roving keys or more than 4096 keys, plus muted selected keys and separate Position dimensions. It refuses moves across other keys or outside the visible span. Trims cannot extend source material. Minimum layer duration is one frame. The list displays frame numbers rounded from composition time. Layer and key edits preserve subframe offsets where native timing permits.

### Edit an easing curve

Enable **GlideKeys** or another **Ease selected keys** package. Turn on **Use one curve for selected keys** to replace the package influences with a shared draft. Turn it off to return to the package settings.

Drag **Start · out** or **End · in**. Focus the plot and use Space to switch handles, arrows to move and Shift + arrow for fine changes. **Snap 5%** rounds drag and arrow edits. Enter exact fractions in **Time** and **Progress**, or set **Influence** and **Velocity ×**. A velocity of 1 follows the segment average. Zero comes to rest. **Reset curve** restores zero speed and one-third influence.

Select both ends of a segment for the full plotted shape. One selected key changes its own sides only. Neighbours keep their handles, including holds. Muted neighbours are skipped. Each side needs an adjacent active key to change. Isolated keys cannot be eased. Scale uses signed speeds per axis. Position uses the motion path length and requires ordered progress handles between 0 and 1 and a nonzero path.

Check the list of native speeds and influences and inspect frames between keys. Cancel discards the draft. Apply writes explicit temporal Bézier handles in one undo step. Key times, values and spatial tangents stay intact. The saved keys play without the package.

## Motion on selected layers

For gravity and contacts, select up to 12 unparented 2D layers and open **Effect → Plugin Package…**. Choose Ricochet.craftplugin for bouncing discs or PlumbLine.craftplugin to anchor the first pivot and connect the others in selection order. Select at least two layers for PlumbLine. Review the layer list before enabling. Use **Inspect motion poses** to check individual samples. Apply writes native keys and Undo removes them together.

Each layer acts like a circular disc centered on Position. These examples use a radius of 4.5% of the shorter side of the composition and a floor 47% of that side below the center. Move a low pivot up before enabling. Physics ignores the layer outline, alpha and scale. Fast objects can pass through each other. Keep all 33 linear keys for the closest replay of the sampled motion. Sparse or eased keys change the path between poses. The kit's layer adapter v11 adds this option to Motion. No simulation engine or plugin file is needed to reopen the saved keys.


A Motion package animates layers you already have. Select 1 to 12 layers in the order they
should start: the selection order is the stagger order, and the first layer must be unlocked,
visible at the playhead and at least two frames long. Its visible span is the span of the
whole motion. Review the package in **Effect → Plugin Package…**; the dialog lists the layers
in order. **Enable for Selected Layers** grants the package to exactly that ordered selection.
Selecting, deselecting or reordering a layer, any edit, undo, redo, a different frame or a
re-import makes the grant stale.

The package's stagger (0 to 0.9), travel (fractions of the composition width and height) and
fade come from the review; only its custom sliders can be changed. While enabled, the preview
renders a private copy, and **Inspect motion poses** holds every layer at one of the 33
samples. **Cancel** leaves the project unchanged.

Apply adds 33 Position keys and 33 Opacity keys per layer in one undo step, at most 792 keys.
Position gets the sample's offset in composition pixels on top of its current value (Z is
kept); Opacity is the current value times the sample's multiplier. A track that never changes
stays a single value. Keys use each layer's own layer time and stay editable. Motion never
replaces work: it refuses layers with Position or Opacity keys or expressions, parented layers,
separate Position dimensions, cameras and lights. A text-only Motion accepts text layers only
and names the layer to deselect.

### Keys and interpolation

After Enable, **Keys** chooses how many of the 33 samples become keys: every sample (33), every
second (17), fourth (9) or eighth (5), or just the first and last (2). Every choice keeps both
ends. **Interpolation** chooses Linear (the default), Smooth (Easy Ease on the first and last
key and automatic Bezier between them) or Hold. The spatial path between Position keys stays
straight. Both choices refresh the private preview, which shows the keyed result at the granted
frame; inspected poses show the raw samples. They change only how the same tracks are keyed on the
same granted properties, so they need no new Enable, and **Reset Controls** restores 33 linear
keys. Fewer keys follow the package's samples less closely between keys.

### Characters and words

A text-only Motion can animate the characters or the words of one text layer instead of whole
layers. Before Enable, choose **Animate: Each character** or **Each word** in the dialog; the
offer is reviewed again for that choice and Enable grants exactly it. Changing the choice later
needs a new Enable.

Select exactly one unlocked, visible text layer at least two frames long whose Source Text has
no keys or expression and which has no text animators yet. Characters skip spaces and words
are split at whitespace, as the text layout counts them; the text must have 1 to 12 of the
chosen units. Anything else is refused with the reason, and nothing is written.

The shared kit samples one track per unit, staggered in reading order (the field input's index
is the unit's place in the text). Apply adds, in one undo step, one native text animator per unit
named **Motion Character N** or **Motion Word N**. Its Range Selector uses Index units and
Based On Characters Excluding Spaces or Words to select exactly that unit; its Position carries
the unit's offset and its Opacity the unit's multiplier of 100 %. Keys follow the **Keys** and
**Interpolation** choices, use the layer's own time and stay editable; at most 792 keys are
written. The animators save, render and export like any other and need no package later.

Limitations: offsets are fractions of the composition size applied in the text layer's own
pixels, so a scaled or rotated layer scales or turns the travel. Per-character 3D layers get a
3D Position with zero depth. Editing the text after Apply keeps the animators on the same
indices, so added units stay still and removed ones leave unused animators. Longer texts need
whole-layer Motion or the native text animators directly; the 12-unit limit is the kit's track
limit.

## Separate path and appearance controls

Open **Spindle.craftplugin** in an Advanced 3D composition. Review the 21 cubes, then enable for the selected layer. Coil angle and radius control the path. Color rhythm and minimum size vary each solid’s appearance. The tint multiplies the two native ramp colors. Apply creates editable solids with independent position, rotation, size and color. Undo removes the group.

Open **Solstice.craftplugin** on an opaque layer at least two frames long. Set the current time before review. Set arc height, speed and the two light colors. The 65 samples control light position, intensity, tint, size, streak and ring. Apply writes varying channels as native keys and keeps constant controls as single values. Undo removes the effect. Both packages use one ordinary review and one native edit.

The review-only `plugin.review.offer` reply includes the operation name, a readable field summary (or null for a package without a program) and the names of the layers it would be granted for, in selection order, or why there are none.

### Named plugin variations

After Enable, open **Variations** under **Package controls**. Try Glide, Switchback and Horizon in Transit to change the light path and its colors together. Duet changes a portable Grade. Choosing a variation refreshes the private preview and leaves native settings and the granted layer unchanged.

### Authored rig defaults

Carousel is an API 1.23 package with a grouped set of round solids. The optional Rig declaration initializes grouping and segment count. Distance, turn and follow take effect only if you choose the active camera before enabling. The camera remains a native target. Reset Controls restores the package values.

### Working on the preview

After Enable, **On the preview** chooses what a drag on the private preview does.

- **Light Position** (Beacon) drags or clicks the light onto the frame. Arrow keys nudge it by 1%, or 10% with Shift. The handle is mapped through the layer as that frame shows it, so moved, scaled, rotated and 3D layers place correctly. When the package animates the light, the handle offsets the whole path.
- A Beacon package with an X/Y pair of 0–1 sliders, named like "Target X" and "Target Y", gets a handle with that name. It is shown at those fractions of the layer, as in Studio. The sliders stay available. Other operations keep such pairs as sliders only.
- **Compare with original** renders the same frame without the package once, then splits the two. Drag the divider, or use Original, Split and Package.
- **Inspect another frame** renders any frame of the layer's visible span without moving the playhead. Release the slider, or step with the arrows, to render it. Formation and Motion poses and frame inspection are exclusive.

A drag renders nothing until release. One private render runs at a time, and a result for older settings is discarded. A stale grant clears the preview, its handles and the original frame. Apply still adds one native edit and writes the full span.

Whole-layer Motion uses unparented 2D layers. A 3D Position would require a camera projection to preserve the intended screen distance. Character and word offsets stay in text-local coordinates. An unrelated effect that refuses a composition render still logs its warning and invalidates that preview cache. Only a refusal from the proposed effect itself rejects the package preview.

## Optical stacks

Open **Effect → Plugin Package…** on one visible unlocked layer. Choose a spatial Grade such as Afterlight or Chisel. Review the neighboring-pixel read before enabling. An adjustment layer would read other layers, so choose an ordinary layer. The built-in pipeline accepts supported working primaries up to 9,437,184 pixels per input. OCIO and ACES2065-1 require another working space.

After Apply, open **Effect Controls → Optical Stack**. New Bloom, Soft Glow and Diffusion passes each have five native controls. **Gain** adjusts the light, **Radius** spans 1–96 source pixels, **Threshold** and **Soft knee** select highlights, and **Tint** controls the color. Keyframe them the same way as Strength. Radius rounds to whole pixels. The number in **Glow 3** is the pass position, so a stack starting with two non-glow operations starts its glow controls at 3. Each pass keeps its reviewed kernel and response. Existing saved stacks with only Strength keep their original appearance. To get the new controls on an older project, review the package again on a layer without the old effect.

For a 3D mesh, the [Formation floor inspector](formation-floor.md) shows the difference between the actual geometry and the contact sphere in a private pose preview.

The v15 adapter accepts API 1.35 gradient contours. **TraceLight** follows luminance. **Cutline** follows alpha and adds a halo. **NeonWeave** combines smoothing, isolated edges and two diffusion passes. Set three colors and direction in Studio. After enabling in the editor, adjust gain, threshold and softness. Select a non-adjustment layer with transparent areas for Cutline. A solid has no internal alpha edge. The original alpha footprint stays fixed.

The v14 adapter accepts API 1.34 Lens and Grain. Try **Porthole** for barrel distortion and colored fringes or **Glasshouse** for a four-pass CRT look. The lens samples within this layer and keeps each output pixel’s original alpha. **SilverDust** and **Darkroom** use a fixed seed, so the grain stays still across frames. Check the fine pattern at full resolution.

Use the v12 adapter for API 1.32 diffusion. Open **Aureole** to spread light above a perceptual threshold, or **Firelight** for two linear glows. Both use the normal Optical Stack consent, Strength, undo and project paths. Light can reach the entire layer. A private GPU comparison that differs from the CPU leaves the CPU result in place.

The v10 layer adapter accepts API 1.30 line screens and soft glow. **Telecast** places 360
lines across the input height. Inspect the result at full resolution because reduced previews
average bands finer than two pixels. **Radiance** diffuses the full color of bright pixels with
a triangular falloff. **Twilight** follows that pass with a cool outline. Older fixed-pitch CRT
and box bloom recipes retain their original sampling.

The v9 panel supports named slider values, nudges and inline choices. A pass can apply a custom 3 × 3 matrix, threshold bloom, outline or CRT pattern. Dragging the comparison divider shows how the proposal differs from the original. Check fine details again at native resolution. Apply writes one Optical Stack with editable Strength. A saved project retains the bound settings. A later change to dimensions or working space can make a stack unavailable. Check Effect Controls for the reason.

Desktop builds with `plugin-gpu` offer **Compare GPU with CPU on this preview** after Enable. This is a diagnostic for the proposed optical effect only. The comparison skips the layer cache, uses the current preview size and reads no extra project layers. A differing float keeps the CPU output. The CRT pass shares filtered row and column coverage with the CPU at reduced scales. A busy device or a work limit keeps CPU. The checkbox does not change the saved effect, playback or export.

### Exporting a saved stack

### GPU rendering and movie output

In a linear working space, use full Strength and neutral contrast and saturation for these GPU paths.

- A saved stack of Raster and unsplit CRT passes can run in one dispatch. The screen pattern follows render scale.
- A stack composed of Bloom and Soft Glow keeps its intermediate textures on the GPU. Each pass extracts highlights, filters rows, then filters columns and merges with the source. The work limit is 512 × 1,024 × 1,024 units per stack. Each pass charges pixel count times (4 × scaled radius + 3). A large radius at 4K can exceed that budget even if the layer fits the normal pixel limit.

Mixed stacks, Diffusion, unsupported inputs and the private CPU comparison use the CPU path. Consecutive CPU effects share one buffer until a GPU step or placement needs the result. A preceding GPU step can require a readback for a CPU effect. A few pixels may round differently near a threshold. Choose the CPU renderer for exact CPU reference comparisons.

On macOS, GPU rendering and VideoToolbox encoding are independent choices. With GPU rendering and the native VideoToolbox encoder, eligible 8-bit SDR H.264 and HEVC jobs use NV12. Managed Rec.2100 PQ and HLG jobs with HEVC Main 10 use P010 on a Metal device with normalized 16-bit textures. When the movie pipeline requests GPU planes, the timing report counts retained frames after renderer selection. GPU conversion includes both shared surfaces and plane readbacks. Host conversion counts frames converted from a host image, which may still have been rendered on the GPU. This path copies the packed planes on the GPU into the encoder pool. P010 starts mapping a four-byte validity flag before submitting the Metal copy. Both the copy and a clean flag must complete before the encoder can receive the picture. A failed transfer drains the pending check. Earlier effects or color transforms can still require host processing.

Use full-frame output, no crop or resize, a width divisible by eight and an even height. When shared input is unavailable the job uses the ordinary input path. After two failed surface attempts the job stops requesting new surfaces. Main 10 then goes directly to host conversion. SDR can still use GPU plane readback. Two batches can overlap, each targeting at most 96 MiB of aligned plane data with a minimum of one picture. This excludes encoder-internal and compositor memory. A Main 10 profile, bit-depth or chroma mismatch stops export. For comparisons set `EFFECTCRAFT_DISABLE_SHARED_NV12=1` or `EFFECTCRAFT_DISABLE_SHARED_P010=1` for that process. Both controls retain the chosen encoder.

For dense opaque gradients and footage, the renderer can decode exact 8-bit values while preparing the linear image. It checks each channel against the working space’s table and uses the usual transfer function for any other pixel, including partial alpha. This does not reduce the project bit depth.

If a saved optical effect refuses its input, the Render Queue fails the job and uses its normal partial-output cleanup. This includes failures in a nested composition or one field of an interlaced frame. The first reported reason appears in the export error. Frame commands for PNG, layered PSD, ProEXR and clipboard copies also refuse to publish a frame with a missing effect. These checks apply to effects the renderer evaluates. Skipped frames, disabled effects and existing sequence files are outside the check.

To recover, restore a supported working space or reduce the source dimensions, then render the affected frame again. Disabling the effect is an explicit way to export without it. The interactive viewer can still show the input and log a warning when an effect refuses it.

## Four-point tracking

Use a kit revision that offers the Track command to EffectCraft. Open **Effect ▸ Plugin Package…** and choose the matching package after selecting layers.

- **PinFollow** in Corner Pin mode takes a video layer first and a separate solid or footage overlay second. Match dimensions, square pixels, Anchor, Position, Scale and Rotation. Keep those transforms static and joined. The four tracked points become the corners of the whole overlay. The preview shows the proposed outline on the source crop. It never decodes the overlay.
- **HoldSteady** takes one video layer. It writes the inverse motion to that layer’s four outer corners. Large or unsafe warps can prevent a bake. The extra preview samples cached luma with nearest-neighbor filtering. Transparent areas there indicate the limit of the approved crop. Final rendering uses the full layer.

Use independent 2D layers without effects, auto-orientation, proxies, stretch or time remapping. Unlock the destination and enable effects. Use square-pixel video at the composition rate. Align its start and the playhead to frames. Choose one continuous shot before the work area ends.

1. Check the package, read layer, write layer and start time. Set Left, Top, Width and Height in source pixels and choose 2–120 frames. Each side must be 32–1024 pixels and all crops together must fit in 32 MiB. Allow travel plus at least five pixels around each feature.
2. **Allow Crop Reads and Reviewed Corner Pin** authorizes this range and destination. The host may decode whole frames. Tracking only receives a fixed crop of raw RGB converted to 8-bit luma with weights 0.2126, 0.7152 and 0.0722. The first read pauses for point selection.
3. Select each corner clockwise from upper left. Click textured features on one plane or use Feature X and Y. Confirm all four. Loss pauses reads on that frame. Reposition all four points and confirm to resume using cached crops. Cancel discards the proposal.
4. Scrub Preview frame and inspect all four matches. Confidence is a heuristic. Repeated patterns and cuts can fool it. Offset sliders set a correction key for the selected point in reference pixels. Add zero keys to constrain its reach. Corrections interpolate between keys and hold beyond them. Remove Offset Key clears the selected key. Repair invalid geometry before baking.
5. **Bake Corner Pin** adds one native effect with four editable point tracks in one undo step. End values hold beyond the range. Save and reopen to edit the baked keys without the package. Only the baked keys persist in the project. A project edit, footage reload, selection or playhead change, or package reimport requires fresh review.

### Follow a track with another layer’s Position

Place a label, graphic or null where you want it on the first frame. Select the video first and that layer second. Open **PinFollow** and choose **Use Position and Keep Initial Offset** before importing a track or allowing crop reads. Check both layer names and IDs. The second layer can be a solid, text, shape, null or available visual footage without a proxy. Its size and placement may differ from the video.

Use independent 2D layers with joined, static transforms and no expressions, effects, layer references or baked Flow. Unlock the destination. Existing Position keys anywhere on the track block this operation. Both layers must cover the range.

1. Choose **Allow Crop Reads and Reviewed Position** and track and correct the four points as above. For a previously exported solve, use **Import Corrected Track…** and **Allow Track Read and Preview** instead.
2. Scrub **Preview frame**. Check the four points and the proposed Position in composition pixels. The destination starts at its current Position and follows the average displacement of the four corrected points, including the source layer’s scale and rotation. Only translation transfers. A constant correction across every frame cancels out.
3. Choose **Bake Position** or **Allow and Bake Imported Position**. Each frame becomes an editable **Transform ▸ Position** key on the second layer. End values hold outside the range. One Undo restores the original layer. Save and reopen without the package to edit the keys.

**Cancel** discards the review. To use a different destination after solving, export the corrected track first, cancel, select the new pair and import the track under a new approval.

### Reuse a corrected track

Before baking a completed solve, choose **Export Corrected Track…** and a new JSON filename in a trusted local folder that supports hard links. Check the path and SHA-256, then choose **Allow and Save Track**. The native `craft.track.1` file stores source dimensions, crop, rate, first footage frame, measurements, evidence and offset keys. It contains no footage or media paths. Saving leaves the project untouched and keeps the solve open. Existing files are never replaced. Undo and Cancel cannot remove an exported file.

To reuse the measurements with either package, select the appropriate layers and align the playhead with the same source frame. Choose **Import Corrected Track…** before allowing crop reads. Choose one native JSON file up to 256 KiB and select **Allow Track Read and Preview**. This reads the selected file without decoding footage. The dimensions, exact frame rate, first footage frame and available range must match. Missing measurements and invalid geometry block the bake.

Check the digest, destination and source range. Scrub the proposed corners against the source bounds. The digest identifies file bytes alone, so verify the shot yourself. **Allow and Bake Imported Corner Pin** rechecks those bytes and adds the previewed keys in one undo step. **Back** discards the file review. **Cancel** closes the dialog without editing the project.

## QOI snapshot

Open **Effect → Plugin Package…** with Proof Frame and a square-pixel composition. Choose a new local QOI file under your home directory. Approve one full-resolution CPU render of the current frame. Inspect the sampled thumbnail, dimensions, profile, byte count, digest and destination. **Write Reviewed QOI to New File** publishes those bytes only after a final live check. No project edit is made. Undo cannot remove a published file.

Use sRGB output or unmanaged gamma 2.2, up to 16,777,216 pixels. Choose a trusted private directory on a supported local volume. Existing paths and unsupported storage are refused. The folder must remain under your control during the write.

Proof Frame refuses a snapshot if required video or proxy frames cannot be decoded, including inside nested compositions. Relink missing media and review again. Ordinary playback can still show the remaining layers.

## Duplicate nested compositions

Open the composition you want to copy. Choose a duplication package through Effect ▸ Plugin Package… or review it in the Plugin Workspace library. Check the composition name and package depth, then choose **Enable for This Composition** and **Preview Dependency Plan**. No layer selection is needed.

Review the numbered names and item IDs before choosing **Duplicate Compositions**. Each composition and solid gets one new project item in its existing folder. Repeated uses point to the same copy. A name already in use advances to the next available number, including names reserved earlier in the preview. Footage remains linked to the original project item. No media file is read or copied. Parent, matte, tracker and layer control links, including keyed controls, follow the copied layers.

Cancel discards the private preview. Changing the project, selection, frame or package requires a fresh review. Applying leaves the original composition open. One Undo removes the entire copy. Save and reopen the project to keep editing the copies without the package.

Depth counts nested composition edges from the open composition. The package allows 1–16 levels. Every path must fit, including paths to a repeated composition. Preview accepts up to 4096 project items, 128 reachable items including the root, 512 reachable layers and 16 MiB of serialized dependencies. Dependency names are limited to 256 UTF-8 bytes and property groups to 32 levels below the root.

The preview refuses cycles, unresolved or mismatched references, proxies, model or data sources, baked motion, Essential Graphics controls or overrides, Roto Brush and Object Matte effects, and expressions including disabled ones. It never attempts to rewrite expression text.

## Looping texture on a solid

Select one visible, unlocked solid at the playhead. Use a square-pixel solid
the size of the composition, up to 8,847,360 pixels. Keep the default switches,
transforms and blending, with no masks, effects, styles, proxies or links.
The in point must match the layer start. Use built-in sRGB, Rec. 709 or
unmanaged RGB with working gamma 2.2.

Open a texture package from the picker or library. Check the solid, tile size,
travel and loop length before enabling. Scrub the isolated preview through the
return to frame zero. It samples a full loop even when the layer ends sooner.
Cancel to discard it. Changing the project, selection, playhead or reviewed
package requires another review.

**Add Looping Texture** adds one CPU effect that replaces the layer’s color and
alpha. It leaves the source solid and layer duration intact. Undo removes the
edit in one step. Playback starts at layer time zero. In Effect Controls, animate
**Phase** or set it to 50% to start halfway through the cycle. A saved project
keeps the recipe and renders on reopen and export without the package. A newer
package cannot replace that recipe. If the saved settings are unreadable,
**Inspect Saved Results** and Effect Controls flag them. The effect passes
through the input, and saving keeps the settings for a compatible editor.

If a saved project animates the hidden recipe itself, the inventory marks it
as unchecked. Inspect the affected frames in Effect Controls. Animating the
visible **Phase** control alone does not trigger this warning.
