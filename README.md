# Hana — Floating macOS Desktop Companion

A lightweight desktop companion that lives above your macOS apps. Hana combines an animated character with configurable wellbeing reminders and a simple focus timer, while staying out of the way during normal work.

<div align="center">
  <img src="app-icon.svg" alt="Hana app icon" width="112" />
  <p><strong>Tauri 2 · React 19 · TypeScript · Rust · macOS AppKit</strong></p>
</div>

## What Hana does

- **Floating companion window** — transparent, frameless, always-on-top window designed to sit above other apps without taking keyboard focus during normal use.
- **Animated character** — custom 2D canvas rig with character selection, idle motion, walking, reactions, reminder animations, and other state-driven movement.
- **Water reminders** — configurable reminders, with a default interval of 30 minutes.
- **Eye-rest reminders** — configurable breaks, with a default interval of 20 minutes.
- **Focus timer** — start a focus session with a configurable duration (default: 50 minutes).
- **Done and snooze controls** — acknowledge a reminder or postpone it by five minutes.
- **Quiet mode** — suppresses reminder behavior and companion bubbles while enabled.
- **Idle-aware scheduling** — pauses reminder countdowns while the Mac is idle, rather than firing a burst of overdue reminders when you return.
- **Persistent settings** — saves reminder intervals, quiet mode, and selected character locally between launches.
- **Native notifications and menu-bar controls** — uses the Tauri notification plugin and native tray/menu events for showing, hiding, and opening settings.

## How it is built

Hana is split into three main layers:

| Layer | Responsibility |
| --- | --- |
| React + TypeScript | Companion UI, controls, settings, reminder state, and canvas rendering |
| Companion engine | Animation state machine, character rig, pointer interactions, and desktop movement |
| Tauri 2 + Rust | Native window commands, menu/tray integration, notifications, and macOS window behavior |
| macOS AppKit integration | Floating-window level, Spaces behavior, focus handling, screen work area, and idle-time lookup |

The animation engine is kept separate from React rendering so the canvas animation loop can run without forcing the whole interface to re-render on every frame.

## Tech stack

- **Desktop:** Tauri 2
- **Frontend:** React 19, TypeScript, Vite
- **Native layer:** Rust
- **macOS integration:** AppKit, IOKit, CoreFoundation
- **Notifications:** Tauri notification plugin
- **Rendering:** Canvas 2D and a custom character/pose/sprite system

## Run locally

### Requirements

- macOS for the full native companion behavior
- Node.js and npm
- Rust toolchain
- Xcode Command Line Tools

### Development

```bash
git clone https://github.com/Aravindkumar5500/hana-floating.git
cd hana-floating
npm install
npm run tauri dev
```

### Build an app bundle

```bash
npm run tauri build
```

The Tauri bundle is configured to produce a macOS DMG. Distribution signing and notarization require the appropriate Apple Developer ID setup.

## Repository layout

```text
src/
  components/   Companion, controls, and settings UI
  lib/          Tauri bridge and reminder state/hooks
  rig/          Character definitions, drawing, poses, and animation engine
src-tauri/
  src/          Rust commands and macOS-native window integration
  capabilities/ Tauri permissions/capabilities
  icons/        App icons
tools/          Artwork and sprite-generation utilities
```

## Privacy and current scope

Hana's current implementation is a local desktop companion. It does **not** include:

- LLM or cloud-AI conversations
- Microphone access, voice input, or voice output
- Screen capture or reading the contents of other apps
- A Live2D model or Live2D runtime

Reminder settings are stored locally in the app's webview storage. macOS notification permission is requested when a notification needs to be sent. The native idle-time command reads system idle duration; it does not capture screen content.

## Current status

The repository contains the Tauri, React, TypeScript, and Rust implementation described above. A successful build or runtime test on another developer's Mac is not implied by this README; verify the app on the target macOS version before distributing it.

Known release work includes testing native notifications and idle detection across supported macOS versions, validating window behavior across Spaces/full-screen apps and multiple displays, and signing/notarizing the DMG for distribution.

## Contributing

This is a personal project and is evolving. Issues and focused pull requests are welcome.
