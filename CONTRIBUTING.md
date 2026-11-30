# Contributing to HotMic

HotMic is a Windows system tray app that detects silence while a push-to-talk
key is held. Bug reports, focused fixes, documentation, and usability improvements
are welcome. Please follow the [community conduct guidelines](CODE_OF_CONDUCT.md).

## Issues and proposed changes

Search the [existing issues](https://github.com/jodavan/HotMic/issues) before
opening a new one. For bugs, include your Windows version, HotMic version or
commit, microphone and mute method, PTT key, relevant settings, steps to reproduce,
and expected versus observed behavior. For a feature request, describe the user
problem and desired behavior. An issue is useful for discussing a substantial
change before implementing it.

Issues and pull requests are public. Remove personal paths, device identifiers,
credentials, and unrelated private information from logs, configuration excerpts,
and screenshots. Share only what is needed to explain the problem. For conduct
reports, use the route in [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## Set up on Windows

Use Windows 10 or 11, Git, and the stable Rust MSVC toolchain. Install Rust using
the [official Windows installer](https://rust-lang.org/tools/install/) and follow
its prompts for the Visual Studio C++ build tools and Windows SDK. A microphone
and a PTT key are needed for manual checks. This app uses native Windows APIs;
Linux, WSL, and macOS builds do not validate its Windows behavior.

Fork the repository on GitHub, clone your fork, and create a branch for your
change. Open PowerShell at the checkout root, where `Cargo.toml` is located.

Build the release executable:

```powershell
cargo build --locked --release
```

The output is `target\release\hotmic.exe`. `--locked` uses the committed
`Cargo.lock`; include lockfile changes when intentionally changing dependencies.
See [CLAUDE.md](CLAUDE.md) for the source layout and development notes, and check
the current source when changing behavior.

## Verify a change

Run the automated tests on Windows:

```powershell
cargo test --locked --all-targets
```

Tests in `src/detection/state_machine.rs` cover detection transitions, and tests
in `src/audio/level.rs` cover volume calculations. They do not exercise native
tray interactions, microphone capture, or notification delivery.

For behavior or UI changes, also check the real app. Exit any running HotMic
instance through its tray menu first; HotMic allows only one instance. Save a
copy of `%APPDATA%\HotMic\config.json` if you want to restore your settings after
testing. The development run uses the same settings as the normal app.

```powershell
cargo run --locked
```

1. Right-click the tray icon and open **Settings**. On the **Hotkey** tab, select
   the intended microphone and use **Capture...** to set the PTT key.
   Close Settings to save and apply the captured key before continuing. If you
   change notification options for a check, close Settings again before repeating it.
2. With monitoring enabled and the mic unmuted, hold PTT and speak. Verify that
   HotMic detects speech without a mute alert.
3. Hardware-mute the mic, hold PTT, and verify an alert after the configured grace
   and silence periods. Check the popup, sound, or toast options affected by your
   change in **Notifications**; note that Windows notification settings can affect
   toast delivery.
4. Release PTT, unmute, and check the changed behavior again. Reopen Settings to
   check persistence if settings changed.
5. Use **Exit** in the tray menu when finished and restore any settings you changed.

## Submit a pull request

Keep the diff focused and explain the user-visible problem and resulting
behavior. Link a related issue when there is one; use `Fixes #123` only when the
PR fully resolves that issue and targets the default branch. Describe the
commands and manual checks you actually ran, their results, and anything you
could not check. Include screenshots for visible UI changes, after removing
private information. For documentation-only changes, explain which instructions
or links you checked and why app tests were unnecessary.

Add or update tests when changing behavior covered by automated tests. Follow
the surrounding Rust style and avoid unrelated formatting or refactoring. Do not
include generated build output or local configuration. Contributions are under
the repository's [MIT license](LICENSE).
