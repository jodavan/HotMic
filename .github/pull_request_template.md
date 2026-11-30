## Problem and change

<!-- Explain the user-visible problem, what changed, and why. -->

## Related issue

<!-- Link an issue, or say "None". Use Fixes #123 only for a fully resolved issue
when targeting the default branch; use Refs #123 for partial or stacked work. -->

## Verification

<!-- See CONTRIBUTING.md. Record actual results, including failures or skipped
checks and their reasons. For docs-only changes, describe the guidance checked. -->

- Windows version and Rust toolchain (for code changes):
- `cargo build --locked --release`:
- `cargo test --locked --all-targets`:
- Manual app checks: PTT with speech, hardware mute alert, and affected settings
  or notifications:
- Screenshots for visible UI changes:

## Submission checks

- [ ] The diff is focused; unrelated formatting and build output are excluded.
- [ ] Tests or documentation were updated where the behavior change needs them.
- [ ] Public text and attachments contain no credentials or private information.
