# Terminal Buddy 3D

Terminal Buddy is a local-first Windows 11 desktop companion and task assistant with Blender-authored 3D creature mascots (**Mochi**, **Pip**, **Pebble**, **Spark**, plus **None** mini-bar-only mode). The companion stays transparent, always on top, and available from the system tray and global shortcut (`Alt+Win+P`, fallback `Alt+Shift+P`).

Click the **capsule dock** below your mascot to open **Quick Chat**, trigger **Voice / Quick Command**, or open the menu (**Mini & Pets**, **Full Workspace**, size 80–120%, motion, Windows startup, Hide mini, and Quit).

## AI & Cost Modes

- **Local Tools (\$0 · Offline, default):** Notes, folder-scoped file search/previews, checklists, and pet commands with zero network calls.
- **Ollama Local (\$0 · Private):** Connects to `http://127.0.0.1:11434` (configured for `qwen2.5:1.5b` out of the box).
- **Optional Free-Tier BYOK:** Bring your own free API key for Gemini AI Studio, Groq, or OpenRouter `:free` models in **AI & Cost** (stored locally on this device).

File access starts only after you choose a workspace folder; search and text previews stay inside that folder, and file moves/renames require preview + approval.

## Run on Windows 11

Install Node.js LTS, Rust through rustup, Visual Studio Build Tools with the **Desktop development with C++** workload, and WebView2 (included with Windows 11).

```powershell
npm install
npm run tauri dev
```

Click the mascot to greet it; drag to move it across the screen. Press **M** to open the menu, **Escape** to close popovers, and focus the mascot to nudge it with arrow keys (Shift + arrow moves farther).

Preferences are stored locally in `%APPDATA%\dev.hana.terminalbuddy`. Logs stay on the device under `%LOCALAPPDATA%\dev.hana.terminalbuddy\logs`.

## Character Source and Export

`artwork/terminal-buddy.blend` and `tools/build_pets.py` generate the 4 creature GLBs (`public/models/pets/*.glb`) and transparent fallback renders (`*-fallback.png`):

```powershell
& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background --python tools/build_pets.py
& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background --python tools/validate_asset.py
```

Normal app builds use the checked-in `public/models/pets/*.glb` and `*-fallback.png`; they do not need Blender. Each asset includes 8 clips (`Startup`, `Idle`, `Blink`, `Wave`, `Thinking`, `Speaking`, `Drag`, `Land`) under 25,000 triangles and 5 MB.

## Build and Verify

```powershell
npm test
npm run build
cargo test --manifest-path src-tauri\Cargo.toml
npm run test:e2e
npm run tauri build
```

## Structure

- `src/PetCanvas.tsx` — Three.js scene, dynamic GLB loading, 8-clip playback, recurring blink, and PNG fallback
- `src/petCatalog.ts`, `src/petState.ts`, `src/settings.ts` — mascot catalog, sticky-fallback state machine, and synced local preferences
- `src/MiniChatPopover.tsx`, `src/PetsGallery.tsx` — inline quick chat and MetaMuse-style Mini & Pets gallery
- `src/aiClient.ts`, `src/AssistantWorkspace.tsx`, `src/assistantData.ts` — \$0 AI router, folder-scoped files, notes, checklists, and history
- `src/App.tsx`, `src/styles.css` — 3-button capsule dock, greeting bubble, and workspace styling
- `tools/build_pets.py`, `tools/validate_asset.py` — procedural Blender 5.3 builder and GLB validator
- `src-tauri/src/lib.rs`, `src-tauri/tauri.conf.json` — tray, global shortcut, transparent click-through, and Rust AI proxy
- `e2e/`, `src/*.test.ts` — Windows WebDriver and frontend unit tests
