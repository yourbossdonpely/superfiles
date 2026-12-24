# Vendored xterm.js

In-app terminal for SFTP servers (IMP-054 slice 10). The app frontend is a
plain `<script>` with no bundler, so these UMD builds are vendored instead of
installed from npm:

- `xterm.js` + `xterm.css` — @xterm/xterm 6.0.0 (MIT)
- `addon-fit.js` — @xterm/addon-fit 0.11.0 (MIT)
- `LICENSE` — xterm.js MIT license text (copyright notice preserved)

Source: https://registry.npmjs.org/ (`npm pack` tarballs, files copied
verbatim). Loaded by `ui/index.html` before `ui/app.js`, which uses the
`Terminal` and `FitAddon` globals. To upgrade: fetch newer tarballs the same
way and replace these files.
