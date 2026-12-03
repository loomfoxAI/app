# App icon

- `AppIcon.png`: the 1024×1024 master. The fox glyph from the brandbook (Logos: glyph-white) in `chalk` on a `night` rounded square, drawn inside Apple's macOS icon grid (an 824×824 tile with transparent margin and a soft shadow), because macOS does not mask app icons for you.
- `AppIcon.icns`: every macOS size (16 to 1024, 1x and 2x), made from the PNG with `iconutil`.

The packaging step (making `Loomfox.app`) points at these files. To change the icon, replace `AppIcon.png` and rebuild the `.icns`.
