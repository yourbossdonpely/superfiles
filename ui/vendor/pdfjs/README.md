# Vendored PDF.js

PDF rendering / text extraction in the app. The app frontend is a plain
`<script>` with no bundler, and the app is offline (no CDN at runtime), so
these UMD builds are vendored instead of installed from npm:

- `pdf.min.js` — pdfjs-dist 3.11.174, UMD build (`build/pdf.min.js` in the
  tarball), defines the global `pdfjsLib` (Apache-2.0)
- `pdf.worker.min.js` — pdfjs-dist 3.11.174 worker (`build/pdf.worker.min.js`)
- `cmaps/` — pdfjs-dist 3.11.174 `cmaps/` (169 `.bcmap` files + its `LICENSE`),
  needed for text extraction from PDFs with CMap-encoded fonts
- `standard_fonts/` — pdfjs-dist 3.11.174 `standard_fonts/` (Foxit/Liberation
  standard 14 font files + `LICENSE_FOXIT` / `LICENSE_LIBERATION`)
- `LICENSE` — PDF.js Apache-2.0 license text (copyright notice preserved)

Homepage: https://mozilla.github.io/pdf.js/
License: Apache-2.0 (Mozilla PDF.js; package `pdfjs-dist`, license field
`Apache-2.0`)

Why 3.11.174 and not 4.x: pdfjs-dist 4.x ships only ES-module builds
(`build/pdf.mjs`, no UMD `pdf.min.js`, no `pdfjsLib` global), which a plain
`<script>` tag cannot load. 3.11.174 is the last line with the UMD build.

Loaded by `ui/index.html` before `ui/app.js` as
`<script src="vendor/pdfjs/pdf.min.js"></script>`. `ui/app.js` then sets:

```js
pdfjsLib.GlobalWorkerOptions.workerSrc = "vendor/pdfjs/pdf.worker.min.js";
pdfjsLib.getDocument({
  data, // or url
  cMapUrl: "vendor/pdfjs/cmaps/",
  cMapPacked: true,
  standardFontDataUrl: "vendor/pdfjs/standard_fonts/",
});
```

`cMapUrl` / `standardFontDataUrl` are concatenated directly with the file
name in PDF.js, so the trailing slash is required. Paths are relative to
`ui/index.html`, matching the `vendor/xterm/...` convention.

Not vendored: `pdf.sandbox.min.js` (AcroForm JavaScript sandbox, only used by
the full PDF.js viewer, not the API) and `image_decoders/`
(`pdf.image_decoders.min.js`, not referenced by the 3.11.174 API/worker —
JBIG2 decoding is built into the worker). Re-add from the same tarball if a
PDF is ever found to need them.

To upgrade: `npm pack pdfjs-dist@<version>` into a temp dir (not the repo),
then copy `build/pdf.min.js`, `build/pdf.worker.min.js`, `LICENSE`, `cmaps/`
and `standard_fonts/` verbatim from the extracted tarball over this folder.
Re-check that the new version still ships a UMD build defining `pdfjsLib`
(4.x+ does not); if you move to an ES-module build, the loader in
`ui/index.html` / `ui/app.js` must switch to `<script type="module">` /
`import` at the same time. Source tarballs:
https://registry.npmjs.org/pdfjs-dist
