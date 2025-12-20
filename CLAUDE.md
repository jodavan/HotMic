# HotMic - Development Guide

## Project Overview

HotMic is a lightweight Windows system tray application that detects when a user's push-to-talk key is pressed but no audio is coming through their microphone (indicating hardware mute), and notifies them to unmute.

## Architecture

```
src/
├── main.rs              # Entry point, single-instance mutex
├── app.rs               # Application orchestration, message loop
├── lib.rs               # Library exports
├── startup.rs           # Windows startup registry management
├── keyboard/
│   ├── mod.rs           # Key name lookup utilities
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
│   ├── overlay.rs       # Fullscreen-compatible overlay window
│   ├── popup.rs         # Native Win32 popup with auto-dismiss
│   └── sound.rs         # WAV playback (system sounds + custom files)
├── tray/
│   ├── mod.rs           # Tray module exports
│   ├── icon.rs          # Dynamic tray icon generation
│   └── menu.rs          # Context menu with muda
├── ui/
│   ├── mod.rs           # UI module exports
│   ├── settings_egui.rs # Settings window (egui/eframe) - MAIN IMPLEMENTATION
│   ├── dark_mode.rs     # Windows dark mode API integration
│   ├── theme.rs         # Studio Monitor dark theme styling
│   └── hotkey_capture.rs # Hotkey capture overlay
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
- `image` - Icon generation for tray and window icons

## Build Commands

```bash
# Development build
cargo build

# Release build (optimized, ~1MB)
cargo build --release

# Run with logging
RUST_LOG=debug cargo run
```

## How It Works

1. **Keyboard Hook** (`keyboard/hook.rs`): Global low-level hook captures PTT key presses
2. **Audio Capture** (`audio/capture.rs`): WASAPI captures mic input only when PTT is pressed
3. **Detection Engine** (`detection/state_machine.rs`): State machine with timing logic:
   - Grace period (300ms) - ignore initial silence
   - Sustained silence (500ms) - confirm mute before alerting
   - Cooldown (5000ms) - prevent notification spam
4. **Notification** (`notification/`): Multiple notification methods:
   - Toast notifications (Windows toast API)
   - Overlay popup (works in fullscreen games)
   - Sound alerts (Windows system sounds or custom WAV)

## Configuration

Config stored at `%APPDATA%\HotMic\config.json`:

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
  "notification_method": "toast",
  "sound": {
    "enabled": false,
    "use_custom_file": false,
    "system_sound": "exclamation",
    "system_sound_path": "C:\\Windows\\Media\\Windows Notify Calendar.wav",
    "custom_file_path": null
  },
  "popup": {
    "enabled": true,
    "display_duration_ms": 3000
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
| `notification_method` | enum | "toast", "balloon", or "iconflash" |
| `sound.enabled` | bool | Play sound on mute detection |
| `sound.use_custom_file` | bool | Use custom WAV vs system sound |
| `sound.system_sound_path` | string? | Path to Windows system sound |
| `sound.custom_file_path` | string? | Path to custom WAV file |
| `popup.enabled` | bool | Show overlay popup notification |
| `popup.display_duration_ms` | u64 | How long popup stays visible |
| `start_with_windows` | bool | Auto-start via registry Run key |
| `monitoring_enabled` | bool | Master enable/disable switch |

## Common Virtual Key Codes

| Key | Code | Hex |
|-----|------|-----|
| Caps Lock | 20 | 0x14 |
| Pause/Break | 19 | 0x13 |
| Scroll Lock | 145 | 0x91 |
| F13 | 124 | 0x7C |
| F24 | 135 | 0x87 |
| Mouse4 | 4 | - (set `is_mouse_button: true`) |
| Mouse5 | 5 | - (set `is_mouse_button: true`) |

**Note:** Key capture uses `GetAsyncKeyState` to detect ALL virtual keys (0x07-0xFE), including special keys like Pause/Break that egui doesn't support natively.

## Adding Features

### Adding a new menu item
1. Add ID constant in `tray/menu.rs` → `menu_ids`
2. Add variant to `MenuAction` enum
3. Add menu item in `create_menu()`
4. Handle action in `app.rs` → `handle_menu_event()`

### Changing detection logic
Modify `detection/state_machine.rs`. The state machine handles:
- `on_ptt_pressed()` / `on_ptt_released()`
- `on_audio_level(db)` → returns `true` if notification should show

### Adding notification types
Add new module in `notification/` directory:
- Implement notification display function
- Export from `notification/mod.rs`
- Call from `app.rs` in `show_notification()`

## Architecture Notes

### Settings Window (EventLoop Limitation)
The egui settings window uses a hide/show pattern instead of create/destroy because winit only allows ONE EventLoop per process lifetime. See `ui/settings_egui.rs` for implementation details.

### Audio Capture
WASAPI is used for low-latency audio capture. COM is initialized per-thread. Audio samples are only captured while PTT is pressed to minimize CPU usage.

### System Sounds
The sound notification feature scans `C:\Windows\Media` for available WAV files and presents them in a dropdown. Custom WAV files can also be selected via file picker.

## Performance Targets

| Metric | Target | Actual |
|--------|--------|--------|
| Binary size | <5 MB | ~1 MB |
| Idle CPU | <0.1% | ✓ |
| Idle RAM | <10 MB | ~5 MB |

## Testing

Currently manual testing only. Run the app and:
1. Press configured PTT key
2. Verify tray icon changes (gray → green when speaking)
3. Mute headset, hold PTT → should show notification after ~800ms

Unit tests exist for:
- `detection/state_machine.rs` - State machine transitions
- `audio/level.rs` - RMS/dB calculations

## Known Limitations

- Microphone selection available in Settings UI and config file
- No installer yet (single exe, just run it)
- Overlay notifications work in fullscreen; toast notifications may not

## License

MIT - See LICENSE file
