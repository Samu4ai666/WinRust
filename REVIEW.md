# WinRust v0.8.8 review build

This branch groups three source experiments based on `adf32f8` (v0.8.8). Each plugin has its own commit so it can be reviewed independently. Later versions of WinRust have changed the module layout. Port the relevant pieces before testing against a newer release.

## Explorer

Right-click empty space in a folder and choose **Smart folder sizes** > **Enable**. The feature starts off. Enabling it also turns on a persistent 4 MiB cache and a busy-disk pause by default. Both options can be toggled. The menu offers 1, 4 and 16 MiB limits and a cache reset.

A worker runs on demand for local fixed drives. It skips reparse points. It checks cached totals against the NTFS change journal and discards unverified entries when the journal is unavailable or has gaps. A previous total can appear as an estimate while a folder is rescanned. Busy folders and automatic scan limits can leave a row without an exact total.

Snapshots in `%LOCALAPPDATA%\rust-explorer\smart-sizes` contain IDs, fingerprints, totals and journal state. They omit file names and contents. There is no background indexing service.

## Settings

The home panel remembers a grid or compact list view and has an on-screen exit control. Reopening Settings brings the existing panel forward with a short highlight. The matching topbar commit also handles repeated clicks on its task button without closing the current page.

## Topbar

Start interpolates hover across skipped rows and supports Tab and Shift+Tab between search, Mod Store when present, the app list and power controls. Calendar highlights a date and its four direct neighbors. Notifications fade between targets. Snap previews use a frame clock during a drag.

The x64 hover compositor selects AVX2 or SSE2. The conditional ARM64 NEON path still needs testing on ARM hardware.

During a supervised topbar restart, an external updater can hold the named mutex `Local\WinRust.Topbar.Update.<pid>` to skip restoring the Windows taskbar between processes. The stock installer does not set this marker. Ordinary exits retain the usual taskbar restoration.
