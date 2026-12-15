# Plugins

EffectCraft has no plugin runtime of its own. Its earlier plug-in systems are retired with no
fallback: the WebAssembly effect loader (`effect.plugins.*`), the Plug-in Library (`library.*`),
external effect helpers (`effect.helpers.*`), the ScriptUI Panels folder and the Startup and
Shutdown script folders.

Plugins come from the shared Craft plugin kit. Today EffectCraft wires only its package review
(`craft-plugin-review`): `plugin.review.import {path}`, `plugin.review.compare {line}`,
`plugin.review.status` and `plugin.review.clear`. A review is display data only: nothing is
installed, enabled or run, no permission is granted, and the status always reports
`enabled: false`.

Projects keep effects that a retired system added. They stay in the project unchanged, render as
if switched off, show "Effect not installed" in Effect Controls, and are listed by
File ▸ Dependencies ▸ Find Missing Effects (`file.findMissing {"what": "effects"}`). Files in the
retired `Plug-ins`, `helpers`, `Scripts/ScriptUI Panels`, `Scripts/Startup` and `Scripts/Shutdown`
folders are left where they are and never read.

User-started scripts (`script.run`, File ▸ Scripts, the Script Console) are app automation, not
plugins, and still run. The bundled ScriptUI panels still open from the Window menu.
