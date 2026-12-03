# Fonts

Static Latin cuts copied from hyuskui (`apps/www/public/fonts`), which took them from Google Fonts.
All are under the SIL Open Font License 1.1.

- Inter 400 / 500 / 600: Copyright 2020 The Inter Project Authors (https://github.com/rsms/inter)
- JetBrains Mono 400 / 500: Copyright 2020 The JetBrains Mono Project Authors (see JetBrainsMono-OFL.txt)

The brandbook's code font is IBM Plex Mono. It is not bundled yet: the app uses it when it is
installed on the system and falls back to the bundled JetBrains Mono otherwise. To bundle it, add
the TTFs here and to `src/fonts.rs`.
