# WinRust shell previews

This branch preserves the combined Windows shell changes on the 0.8.9 source base (`6f872c92`). It includes Start, Alt+Tab, the sound mixer and volume overlay, Explorer folder sizes, and the settings and taskbar changes shown here. It is a reference snapshot. The four branches below each target upstream `main` directly and can be reviewed separately. They touch some of the same Settings files, so merging one may require updating the others.

## Taskbar menu

`review/bar-close-safety` hides Close by default. Explicitly enabling it keeps a confirmation step.

![Default taskbar menu](close-default.png)
![Close confirmation](close-confirm.png)

## Compact Settings

The `review/compact-settings` branch adds a compact list. Use Ctrl+M in Settings to switch views. Personalization controls whether the switch is visible.

![Compact list](compact.png)
![View switch](compact-switch.png)
![Switch hidden](compact-hidden.png)

## Coordinated colors

The `review/optional-shell-themes` branch keeps Original as the default. The following previews show the four optional presets.

| Matrix | Glacier |
| --- | --- |
| ![Matrix](matrix.png) | ![Glacier](glacier.png) |
| **Amber** | **Iris** |
| ![Amber](amber.png) | ![Iris](iris.png) |

![Taskbar preview](combined-bar.png)

## Settings performance

The `review/settings-sidebar-performance` branch limits repainting during sidebar hover when the rest of the window is stable. It also avoids unnecessary refresh work while minimized.
