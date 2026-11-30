# HotMic - Development Guide

## Project Overview

HotMic is a lightweight Windows system tray application that detects when a user's push-to-talk key is pressed but no audio is coming through their microphone (indicating hardware mute), and notifies them to unmute.

## Architecture

```
src/
├── main.rs              # Entry point, single-instance mutex, file logging
├── app.rs               # Application orchestration, message loop, live config
├── main_thread.rs       # Wake-up messages posted to the message-loop thread
├── startup.rs           # Windows startup registry management
├── keyboard/
│   ├── mod.rs           # Keyboard module exports
│   ├── keys.rs          # Mouse button table, capturable keys, key names
│   └── hook.rs          # Global keyboard/mouse hooks (WH_KEYBOARD_LL, WH_MOUSE_LL)
├── audio/
│   ├── mod.rs           # Audio module exports
│   ├── capture.rs       # WASAPI audio capture client
│   └── level.rs         # RMS/dB calculations
├── detection/
│   ├── mod.rs           # Detection module exports
│   └── state_machine.rs # PTT + audio state machine
├── notification/
│   ├── mod.rs           # Notification module exports
│   ├── toast.rs         # Windows toast notifications
│   ├── overlay.rs       # Fullscreen-compatible, click-through overlay window
│   └── sound.rs         # WAV playback (system sounds + custom files)
├── tray/
│   ├── mod.rs           # Tray module exports
│   ├── icon.rs          # Dynamic tray icon generation
│   └── menu.rs          # Context menu with muda
├── ui/
│   ├── mod.rs           # UI module exports
│   └── settings_egui.rs # Settings window (egui/eframe), including hotkey capture
└── config/
    ├── mod.rs           # Load/save JSON config
    └── schema.rs        # Configuration types
```

## Key Dependencies

- `windows` (0.58) - Windows API bindings for hooks, audio, COM, GetAsyncKeyState
- `egui` / `eframe` - Immediate-mode GUI for settings and dialogs
- `winit` - Window management (used with eframe for threading)
- `tray-icon` / `muda` - System tray and context menu
- `serde` / `serde_json` - Configuration serialization
- `rfd` - Native file dialogs for WAV file selection

## Build Commands

```bash
# Development build
cargo build

# Release build (optimized, ~1MB)
cargo build --release

# Run with debug logging (written to %APPDATA%\HotMic\hotmic.log)
RUST_LOG=debug cargo run
```

## How It Works

1. **Keyboard Hook** (`keyboard/hook.rs`): Global low-level hook captures PTT key presses and posts a wake-up message to the main thread; only the hook the current key needs is installed
2. **Audio Capture** (`audio/capture.rs`): WASAPI captures mic input only when PTT is pressed; a 25 ms timer drives detection while it is held. A capture error shows an amber tray icon and the device is reopened on the next press
3. **Detection Engine** (`detection/state_machine.rs`): State machine with timing logic:
   - Grace period (300ms) - ignore initial silence
   - Sustained silence (500ms) - confirm mute before alerting
   - Cooldown (5000ms) - prevent notification spam; audio during the cooldown still turns the tray green
4. **Notification** (`notification/`): Multiple notification methods:
   - Toast notifications (Windows toast API; the app id is registered under `HKCU\Software\Classes\AppUserModelId` on first use)
   - Overlay popup (works in fullscreen games)
   - Sound alerts (Windows system sounds or custom WAV)

## Configuration

Config stored at `%APPDATA%\HotMic\config.json`. Missing fields get defaults; a file that cannot be parsed is renamed to `config.json.invalid-<time>` and replaced with defaults. The main thread owns the live config: Settings sends a saved copy back, the app applies it and saves it on a background thread.

```json
{
  "version": 1,
  "hotkey": {
    "virtual_key": 20,
    "is_mouse_button": false,
    "display_name": "Caps Lock"
  },
  "audio_device_id": null,
  "detection": {
    "silence_threshold_db": -50.0,
    "grace_period_ms": 300,
    "sustained_silence_ms": 500,
    "notification_cooldown_ms": 5000
  },
  "sound": {
    "enabled": false,
    "use_custom_file": false,
    "system_sound_path": "C:\\Windows\\Media\\Windows Notify Calendar.wav",
    "custom_file_path": null
  },
  "popup": {
    "enabled": true,
    "display_duration_ms": 3000
  },
  "toast": {
    "enabled": true
  },
  "start_with_windows": false,
  "monitoring_enabled": true
}
```

### Configuration Fields

| Field | Type | Description |
|-------|------|-------------|
| `version` | u32 | Config schema version for migrations |
| `hotkey.virtual_key` | u32 | Windows virtual key code |
| `hotkey.is_mouse_button` | bool | True if PTT is a mouse button |
| `hotkey.display_name` | string | Human-readable key name |
| `audio_device_id` | string? | Specific mic device ID (null = default) |
| `detection.silence_threshold_db` | f32 | dB level below which is "silent" |
| `detection.grace_period_ms` | u64 | Ignore silence at start of PTT |
| `detection.sustained_silence_ms` | u64 | How long silence must persist |
| `detection.notification_cooldown_ms` | u64 | Minimum time between alerts |
| `sound.enabled` | bool | Play sound on mute detection |
| `sound.use_custom_file` | bool | Use custom WAV vs system sound |
| `sound.system_sound_path` | string? | Path to Windows system sound |
| `sound.custom_file_path` | string? | Path to custom WAV file |
| `popup.enabled` | bool | Show overlay popup notification |
| `popup.display_duration_ms` | u64 | How long popup stays visible |
| `toast.enabled` | bool | Show a Windows toast notification |
| `start_with_windows` | bool | Auto-start via registry Run key (the Run key is read at startup and wins) |
| `monitoring_enabled` | bool | Master enable/disable switch |

## Common Virtual Key Codes

| Key | Code | Hex |
|-----|------|-----|
| Caps Lock | 20 | 0x14 |
| Pause/Break | 19 | 0x13 |
| Scroll Lock | 145 | 0x91 |
| F13 | 124 | 0x7C |
| F24 | 135 | 0x87 |
| Middle mouse | 3 | - (set `is_mouse_button: true`) |
| Mouse4 | 4 | - (set `is_mouse_button: true`) |
| Mouse5 | 5 | - (set `is_mouse_button: true`) |

**Note:** Key capture uses `GetAsyncKeyState` to scan every virtual key the hook can match (Ctrl+Break and 0x08-0xFE, without the generic Shift/Ctrl/Alt codes, since the hook reports left and right separately), including keys like Pause/Break that egui doesn't support natively. Mouse buttons are stored as the hook's button number (1-5); `keyboard/keys.rs` maps them to virtual keys and names.

## Adding Features

### Adding a new menu item
1. Add ID constant in `tray/menu.rs` → `menu_ids`
2. Add variant to `MenuAction` enum
3. Add menu item in `create_menu()`
4. Handle action in `app.rs` → `handle_menu_event()`

### Changing detection logic
Modify `detection/state_machine.rs`. The state machine handles:
- `on_ptt_pressed(now)` / `on_ptt_released()`
- `on_audio_level(db, now)` → returns `true` if notification should show
Every input carries its time, so tests drive the engine without sleeping.

### Adding notification types
Add new module in `notification/` directory:
- Implement notification display function
- Export from `notification/mod.rs`
- Call from `app.rs` in `show_mute_alert()`, behind its own enable flag in the config

## Architecture Notes

### Settings Window (EventLoop Limitation)
winit allows one event loop per process, so the app must never create a second one. eframe keeps that loop on the thread that first ran a window and reuses it, so a window can close and reopen there. One settings thread opens the window per request and, while it is closed, waits on its own message queue (winit destroys a closed window by posting it a message). Do not hide the window instead of closing it: eframe then polls and uses a full CPU core. See `ui/settings_egui.rs`.

### Audio Capture
WASAPI is used for low-latency audio capture. COM is initialized once per thread. Audio samples are only captured while PTT is pressed to minimize CPU usage. Supported mix formats are 32-bit float and 16/32-bit PCM; anything else fails when the device opens, so it can never read as silence.

### System Sounds
The sound notification feature scans `C:\Windows\Media` for available WAV files and presents them in a dropdown. Custom WAV files can also be selected via file picker.

## Performance Targets

| Metric | Target | Actual |
|--------|--------|--------|
| Binary size | <5 MB | ~1 MB |
| Idle CPU | <0.1% | ✓ |
| Idle RAM | <10 MB | ~5 MB |

## Testing

`cargo test` runs the unit tests; CI runs build, test and clippy on every pull request. Unit tests cover:
- `detection/state_machine.rs` - grace period, alert, recovery and cooldown, driven by explicit times
- `audio/level.rs` - RMS/dB calculations
- `audio/capture.rs` - which mix formats can be read
- `config/` - old, partial, invalid and non-UTF-8 files, concurrent saves
- `keyboard/keys.rs` and `ui/settings_egui.rs` - the mouse table, key names, and hotkey capture rules
- `startup.rs` - the quoted Run value

Manual check: run the app, press the PTT key, and confirm the tray icon changes (gray → green when speaking). Mute the mic, hold PTT, and with the default settings the alert should show after about 800 ms (grace period plus sustained silence).

## Known Limitations

- No installer yet (single exe, just run it)
- Overlay notifications work in fullscreen; toast notifications may not

## License

MIT - See LICENSE file
