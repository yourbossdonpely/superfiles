// Super Files by Don PELY — Compare Images (#44 / IMP-103) headless asserts.
// Copyright (C) 2026 Don PELY — GPL-3.0, see NOTICE.md / LICENSE.
// Extracts the pure linked-viewport transform from ui/app.js.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const appJs = fs.readFileSync(path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "ui", "app.js"), "utf8");
const start = appJs.indexOf("function compareViewportTransform(");
const end = appJs.indexOf("\nconst CMP_IMAGE_EXTS", start);
if (start < 0 || end < 0) { console.error("compareViewportTransform not found"); process.exit(1); }
const { compareViewportTransform, isStilImageEntry } = new Function(
  `${appJs.slice(start, end)}
   const CMP_IMAGE_EXTS = new Set(["png","jpg","jpeg","gif","webp","bmp","ico","svg","heic","avif","tiff","tif"]);
   function category(e){ return CMP_IMAGE_EXTS.has((e.extension||"").toLowerCase()) ? "image" : "other"; }
   ${appJs.slice(appJs.indexOf("function isStilImageEntry("), appJs.indexOf("\nfunction closeCompareImages", start))}
   return { compareViewportTransform, isStilImageEntry };`
)();

let fails = 0;
const eq = (name, got, want) => {
  const a = JSON.stringify(got), b = JSON.stringify(want);
  if (a !== b) { console.error(`FAIL ${name}: got ${a}, want ${b}`); fails++; }
  else console.log(`ok ${name}`);
};
const near = (name, got, want, eps = 1e-6) => {
  if (Math.abs(got - want) > eps) { console.error(`FAIL ${name}: got ${got}, want ${want}`); fails++; }
  else console.log(`ok ${name}`);
};

// Fit: 2000x1000 image in 500x500 box -> fit scale 0.25, centered.
let t = compareViewportTransform({ zoom: 1, cx: 0.5, cy: 0.5 }, 500, 500, 2000, 1000);
near("fit scale", t.scale, 0.25);
near("fit tx centered", t.tx, 0);
near("fit ty centered", t.ty, 125);
// Zoom 4x about center: image fills 2000x1000 display px, center stays centered.
t = compareViewportTransform({ zoom: 4, cx: 0.5, cy: 0.5 }, 500, 500, 2000, 1000);
near("zoom4 scale", t.scale, 1);
near("zoom4 tx", t.tx, -750);
near("zoom4 ty", t.ty, -250);
// Center at image corner (0,0) zoomed: corner pinned to box center.
t = compareViewportTransform({ zoom: 2, cx: 0, cy: 0 }, 400, 400, 1000, 1000);
near("corner tx", t.tx, 200);
near("corner ty", t.ty, 200);
// Different pixel sizes share the normalized viewport: same fraction.
const a = compareViewportTransform({ zoom: 2, cx: 0.25, cy: 0.75 }, 600, 400, 4000, 3000);
const b = compareViewportTransform({ zoom: 2, cx: 0.25, cy: 0.75 }, 600, 400, 800, 600);
near("same normalized center fraction x", (300 - a.tx) / a.w, 0.25);
near("same normalized center fraction x (small img)", (300 - b.tx) / b.w, 0.25);
near("center fraction y", (200 - a.ty) / a.h, 0.75);
// Defaults when view fields are absent.
t = compareViewportTransform({}, 100, 100, 50, 50);
near("defaults scale", t.scale, 2);
near("defaults centered tx", t.tx, 0);

// Still-image gating (upstream Pair.image rules).
eq("regular png ok", isStilImageEntry({ name: "a.png", extension: "png", is_dir: false }), true);
eq("dir refused", isStilImageEntry({ name: "a.png", extension: "png", is_dir: true }), false);
eq("symlink refused", isStilImageEntry({ name: "a.png", is_symlink: true }), false);
eq("video refused", isStilImageEntry({ name: "a.mp4", extension: "mp4" }), false);
eq("ext from name", isStilImageEntry({ name: "Photo.JPEG" }), true);

if (fails) { console.error(`compare-images.test: ${fails} failure(s)`); process.exit(1); }
console.log("compare-images.test: all asserts passed");
