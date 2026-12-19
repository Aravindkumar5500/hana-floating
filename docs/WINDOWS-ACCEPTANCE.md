# Windows 11 acceptance matrix

Run automated checks first: `npm run build`, `npm test`, the Blender asset validator, then `npm run test:e2e`. The end-to-end harness writes to `settings.e2e.json` so it will not overwrite a user’s real preferences.

Before a public release, run the packaged app on Windows 11 x64 with:

| Area | Required coverage |
| --- | --- |
| Install lifecycle | Clean install, upgrade over previous version, uninstall; current-user NSIS installer |
| Displays | 100%, 125%, and 150% scaling; 1366×768 and 1920×1080; primary and secondary monitor; taskbar on each edge |
| Graphics | Integrated graphics; idle rendering capped at 30 FPS; interaction at up to 60 FPS; WebGL disabled/context loss and missing model fallback |
| Input | Click greeting; click without drag; drag/reposition; keyboard-only menu and move; transparent margin click-through |
| Preferences | Size 80/100/120%; system/full/reduced motion; optional startup off by default; restart persistence |
| Tray | Show, hide, restore and quit |
| Release | Unsigned local smoke build; trusted Authenticode signed app and installer before public download |

Acceptance goals: a visible fallback appears immediately, never a blank/black window; the model loads promptly on integrated graphics; idle remains at or below 30 FPS; clicks on transparent margins reach the application behind the pet. Record results, Windows build, GPU class, display scaling, and observed frame rate in the release checklist. Do not enable startup during testing on a personal profile; use a clean VM or isolated Windows test account.

