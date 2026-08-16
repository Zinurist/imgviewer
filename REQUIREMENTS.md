# imgviewer — Requirements

A minimal Linux GUI for culling camera photos: step through a shoot with the arrow
keys and trash the bad ones. Built for the continuous-shot workflow, where a folder
holds long bursts of near-identical frames and the job is to keep the best one of
each burst.

Not a photo manager, not an editor, not a RAW developer. One folder, one image on
screen, keep or trash.

## Target environment

- A Linux desktop on **Wayland** (must not depend on X11-only APIs).
- Reference data: `./test-imgs` — Sony a6000 `DSC*.JPG` (6000×4000, ~5–8 MB) paired with
  `DSC*.ARW` (~25 MB) of the same basename. Gitignored, so it is local only; all measured
  numbers below come from it.

## Core requirements

### R1 — File pairing and display source

- Images are identified by **basename** (e.g. `DSC07531`). A basename may have a
  JPG, an ARW, or both.
- Display the **JPG when available**; fall back to rendering the **ARW** when the
  JPG is missing. (Overridable — see R8.)
- Case-insensitive extension matching (`.JPG`/`.jpg`, `.ARW`/`.arw`).
- The pair is one unit in the navigation order — one entry per basename, never two.
- **The JPG is the default rendition** — it is the fast path and the common case.
- The ARW rendition is a **full demosaic**, not the embedded preview. Measured on the
  reference α6000 files, the embedded preview is only **1616×1080** — enough to judge
  framing, useless for judging focus, and already upscaled when fit to a 4K display.
  Since the entire purpose is deciding which frame of a burst is sharpest, a rendition
  you cannot judge focus on has no value here.
  - The demosaic is a **display decode only** — no RAW development controls, no
    exposure/WB adjustment, camera-neutral defaults.
  - **The embedded preview is never decoded at all.** While a demosaic is in flight the
    placeholder is the *other rendition of the same frame* (i.e. the JPG) when it is
    already cached — which is both sharper than the preview and free, since the JPG
    window is warm anyway. If neither rendition is cached the screen stays empty.
- **The demosaiced ARW is 6000×4000 — the same size as the JPG.** (The sensor reads
  6048×4024; the camera's default crop is applied during develop, landing exactly on
  the JPG's dimensions.) So the B2 toggle is a pixel-aligned A/B compare of the same
  frame, and zoom/pan persistence across it is exact.

### R2 — Delete trashes the whole pair

- Deleting the current entry removes **every file of that basename** — JPG and ARW
  together.
- Files go to the **freedesktop trash**, not `unlink()`. Recoverable from the
  desktop Trash / restorable to their original path.
- Deletion must work per-file-system correctly (trash on the same mount as the
  file, not blindly `~/.local/share/Trash`).

### R3 — Hard stop at the ends (no wrap, no clamp)

This is a safety requirement, not a UX nicety.

- Advancing past the **last** entry must show a distinct **end-of-list state** —
  blank screen or an explicit message — *not* the last image again, *not* the first
  image.
- Same at the **beginning** when navigating backwards.
- Rationale: when the viewer silently stays on the final image, a keypress-and-delete
  rhythm keeps deleting photos that were already decided as keepers. Reaching the end
  must be visually unmistakable.
- The delete key must do nothing while in the end-of-list state.
- Navigating back from the end state returns to the last real entry.

### R4 — Zero perceptible latency on navigation

- Arrow-key navigation must feel instant — no visible decode delay, no spinner, no
  progressive paint.
- Loading the entire folder into memory is acceptable; a **sliding window** of
  decoded neighbours ahead/behind is the expected implementation.
- Decoding happens **off the UI thread**; the window is prefetched in the direction
  of travel (and behind) so held-down arrow keys stay smooth.
- ARW decode is slow enough that ARW-only entries need the same prefetch treatment.
- Holding an arrow key down must not queue up a backlog of stale renders.

### R5 — Zoom and pan

- **Scroll wheel zooms** into the photo (zoom toward the cursor position).
- **Left-click drag pans** the zoomed image.
- A way to reset to fit-to-window.

### R6 — Zoom/pan persists across navigation

The key feature for burst culling: pixel-peep one frame, then flick through the rest
of the burst at the same magnification and the same spot to compare sharpness.

- Moving to the next/previous image **keeps the current zoom level and pan position**.
- Same-resolution frames — the normal case for a burst — must land on the exact same
  crop region, so the subject stays put and only sharpness/pose differ.
- **The view state is stored resolution-independently**: a zoom factor plus a centre
  point in normalised (0..1) image coordinates. The demosaiced ARW happens to match the
  JPG exactly at 6000×4000, so the B2 toggle is pixel-aligned, but normalised state is
  still the right representation — it keeps the view put across *any* size change
  instead of resetting, and reduces the reset rule to a single aspect-ratio check.
- With normalised state, a **different resolution no longer needs to reset** the view:
  the same relative crop is shown at the same relative magnification. Reset only when
  the **aspect ratio or orientation** changes (e.g. a portrait frame mid-burst), where
  the old framing is genuinely meaningless.

### R7 — On-screen indication of what is being shown

- The **filename** of the current entry is always visible.
- When the displayed pixels come from an **ARW**, there must be an **extra, obvious
  indicator** — visually distinct enough that it cannot be mistaken for the normal
  JPG case at a glance (e.g. a coloured `ARW` badge, not just a changed file
  extension in a corner label).
- **One state only.** The badge answers exactly one question: *am I looking at a raw
  image?* It does not need to explain why. The reason it matters is that the ARW
  preview may lack the in-camera post-processing the JPG has, so the frame should not
  be judged as if it were the JPG — that caveat applies identically whether the ARW
  is shown by fallback or by choice.
- Rationale: an ARW preview and a JPG of the same frame look nearly identical, so
  without a loud marker there is no way to tell which one is on screen.
- Also worth surfacing: position in the folder (`7 / 12`), current zoom level, and the
  ARW warm-up progress indicator (R9).

### R8 — Manual JPG ↔ ARW switching

Two independent controls, at two different scopes.

**B1 — Global preference: "prefer ARW"**

- A **checkbox / persistent setting**, plus **its own keybind** to toggle it.
- When enabled, ARW is the default rendition for **every** entry instead of JPG.
- It is a **preference, not a filter**: entries that have only a JPG still display the
  JPG, no entry is ever unviewable, and the navigation order never changes (R1).
  Symmetrically, with it disabled, ARW-only entries still display the ARW.
- Persists across sessions.

**B2 — Per-image override**

- A **separate keybind** that flips the rendition of **the current entry only**,
  against whatever B1 would have chosen.
- Discarded when navigating away — the next entry follows the B1 preference again.
  *(A single toggle-key press is a "let me peek at the raw of this one" action, not a
  mode change; if you want it to stick for every frame, that's what B1 is for.)*
- Also self-consistent with R7's single-state badge: a per-image override that
  silently persisted across frames would leave you needing the badge to explain
  itself, which is exactly what the one-state badge no longer does.

**Shared rules**

- Both toggles are a **no-op when only one of the two files exists**, and this should
  be evident rather than silent (e.g. the badge flashes / the toggle shows disabled).
- Switching rendition must stay within R4's latency budget — as instant as
  navigation — which means the alternate rendition of at least the current entry is
  decoded and held alongside the displayed one.
- Switching rendition must **not** disturb zoom or pan. Both renditions are 6000×4000,
  so via R6's normalised view state the crop and magnification are identical and only
  the pixels change. That is what makes B2 useful: a flicker A/B compare of the camera
  JPG against the raw rendering of the same crop, at the same magnification.
- A B2 switch must never block the keypress. If the requested rendition is not yet
  decoded, the other one keeps displaying (flagged as such, R7) until the real frame
  lands.

### R9 — ARW decode is a background pass with visible progress

Entering ARW mode (R8 B1) requires demosaicing, which is ~6× the cost of a JPG decode.
It must be **warmed in the background**, never decoded in response to a keypress.

- On entering ARW mode, a background pass demosaics the folder's ARWs, filling
  **outward from the current position** (nearest frames first, biased in the direction
  of travel) so the frames you are about to reach are always ready first.
- **A progress indicator is visible** while the pass runs, showing how much of the
  folder is warm. It must be visible without being intrusive.
- All renditions are held **uncompressed at full resolution** — no lossy proxy or
  GPU-compressed tier. Fidelity is not traded away, because these frames are being
  judged on sharpness.
- Consequently the resident set is **bounded by a RAM budget**, not by folder size, and
  the cache is LRU-evicted on the far side as the position moves. See Implementation
  for the numbers.
- Navigation within the warm region is instant. Only a **large random jump** past the
  warm region can wait on a demosaic; that case keeps showing the JPG of the same frame
  when it is cached, and swaps in the raw when it lands.
- The pass must not starve the UI. Panning and zooming stay smooth at full frame rate
  while the pass runs, because they are a uniform update on already-resident textures
  and never touch the decode pool. (Worker threads run at normal priority — no explicit
  de-prioritisation; the render thread is simply almost never busy.)
- Leaving ARW mode does not discard the warm cache — toggling back is instant.

## Interaction summary

| Input | Action |
|---|---|
| `→` / `←` | Next / previous entry (no wrap; hard stop at both ends) |
| Delete key | Trash current entry's JPG + ARW, advance |
| Scroll wheel | Zoom in/out at cursor |
| Left-click drag | Pan |
| `F` / `0` | Fit to window |
| `A` | Switch rendition JPG ↔ ARW for **this image only** (resets on navigate) |
| `Shift+A` | Toggle the global **"prefer ARW"** preference (sticks within the session) |
| `O` / toolbar button | Open a different folder |

Always on screen: filename, `n / total`, an unmissable **ARW** badge whenever a raw
image is what's being displayed, zoom level.

## Non-goals

- No editing, rating, tagging, star ratings, or sidecar files.
- No library/catalog, no thumbnails grid, no recursive folder scan.
- No RAW development controls (exposure, white balance, …). The ARW is decoded only to
  be *looked at*, with camera-neutral defaults — never adjusted.
- No cloud, no network.

## Implementation

**Stack: Rust + `winit` (Wayland) + `wgpu`, with `egui` for the overlay chrome.**

Chosen because the measured decode cost (139 ms/frame against a 7 ms budget at 144 Hz)
makes prefetching the architecture rather than an optimisation — so what the UI layer
must provide is control over a decode pool, a GPU texture cache, and a frame loop that
can discard stale work. What is actually drawn is one textured quad plus a few labels.
A widget toolkit would charge for chrome this app barely has, and get in the way of the
parts that are hard.

| Concern | Choice |
|---|---|
| Window, input, Wayland | `winit` — native `wayland-client`, no XWayland, handles `wp_fractional_scale_v1` (needed: multi-monitor setups that mix HiDPI and standard-DPI displays, where the scale factor changes live as a window is dragged between them) |
| Render, zoom/pan | `wgpu` — zoom/pan is a uniform update; GPU samples for free |
| Filename, ARW badge, checkbox | `egui` + `egui-wgpu` + `egui-winit`, same render pass |
| JPEG decode | `zune-jpeg` (SIMD, pure Rust); `mozjpeg-sys` if libjpeg-turbo proves faster |
| ARW preview + demosaic | `rawler`; `libraw-rs` via FFI if wider format coverage is ever needed |
| Trash (R2) | `trash` — implements the XDG spec incl. per-mount `.Trash-1000` and restore info, so files are restorable from GNOME Trash |

Resolved versions: `wgpu` 30.0, `winit` 0.30.13 (0.31 is still beta), `egui` 0.36.1,
`zune-jpeg` 0.5, `rawler` 0.7.2, `trash` 5.2.

**`egui-winit` must keep `default-features = false`.** Its default `clipboard` feature
pulls in `smithay-clipboard`, whose worker thread races the main thread destroying
Wayland proxies at exit and **segfaults on every quit**. This app has no text input, so
the feature is pure liability — do not re-enable it.

### Architecture

- Folder scan → group by basename → immutable index (one entry per basename, R1).
- **Entry ids are process-global and never reused.** Opening a second folder leaves
  decodes from the first still in flight; if a rescan restarted ids at 0, those results
  would be filed under the new folder's entries and display the wrong photo. Results
  whose id matches no current entry are discarded on arrival.
- The folder picker runs on its own thread — the portal is a separate process and can
  stay open indefinitely, which must not stall rendering or the decode pools.
- **Decode pool** — 12 workers for JPG, 4 for ARW, pulling from a priority queue
  centred on the current index and biased in the direction of travel. Measured JPG
  throughput 34.6 frames/s, comfortably ahead of a held-down arrow key (~30 repeats/s),
  which is what satisfies R4. ARW manages 3.0 frames/s and does not (see below).
- **Texture cache** keyed by `(basename, rendition)`, LRU-evicted outside the window,
  sized by an explicit **RAM budget** (below) rather than a fixed frame count.
- Main loop: input → update target index → upload whatever finished → draw quad + egui.
  Stale decodes are dropped rather than rendered, satisfying R4's no-backlog rule.
- View state is a zoom factor + normalised centre point (R6), so it survives every
  resolution difference between renditions.

### Memory budget — the binding constraint

**The rule, in one line: a configurable max-memory setting is filled with as many
full-resolution frames as fit, which yields a sliding window centred on the current
position.** No proxies, no compression tiers, no per-rendition caps — one budget, one
LRU cache, window size falls out of the arithmetic.

Measured on the reference files and this machine:

| Quantity | Value |
|---|---|
| JPG decode | 139 ms → 6000×4000 → **96 MB** RGBA |
| ARW total (measured, `rawler`) | **895 ms** single-threaded → 6000×4000 → **96 MB** RGBA |
| ‣ raw unpack | 65 ms |
| ‣ PPG demosaic + calibrate + sRGB | 528 ms |
| ‣ f32 → RGBA8 | 302 ms (naive scalar loop; parallelisable) |
| **ARW transient peak** | **288 MB** f32 intermediate *per in-flight decode*, plus the 96 MB result |
| JPG pool throughput | **34.6 frames/s** measured, 12 workers |
| ARW pool throughput | **3.0 frames/s** measured, 4 workers |
| RAM available for decoded frames | room for ~100 full-res frames, not several hundred |
| Disk cache | rejected — full-fidelity frames would need tens of GB per shoot |

Measured end-to-end through the real pools (`imgviewer <dir> --selftest`):

| | first frame ready | whole window resident |
|---|---|---|
| JPG | **124 ms** | 173 ms (6 frames) |
| ARW | **1059 ms** | 1988 ms (6 frames) |

**ARW develop turned out to be memory-bandwidth-bound, not CPU-bound.** This was the
one projection that missed: parallelising across frames scales badly, because each
in-flight develop churns a 288 MB f32 intermediate and concurrent develops fight for
bandwidth. Measured worker sweep: 1 worker 1.7 frames/s, 4 workers 3.2, 8 workers 3.5 —
only 9% more throughput for 8 than 4, while making the frame *you are waiting for* 29%
slower to appear (1162 ms vs 904 ms). Since entering ARW mode is judged by how fast the
current frame sharpens, **4 workers** is the chosen balance, and it halves transient
memory as a bonus.

Two easy wins were taken along the way: rawler's `flatten()` was allocating and copying
a second 288 MB buffer for nothing (iterate `p.data` instead), and the f32→RGBA8
conversion was a third of the frame cost (now parallelised). Together they cut
single-worker first-frame latency from 848 ms to 640 ms.

The consequence, stated plainly: **uncompressed full-resolution frames cost ~97 MB
each, so a few hundred of them cannot be resident at once.** 300 frames is 29 GB
against the memory a desktop can reasonably spare. Holding the whole folder in memory is only possible for
folders of roughly ≤100 frames.

This is fine for the JPG path, which sustains 34.6 frames/s — the prefetcher outruns any
held-down arrow key, so every frame about to be reached is already resident. It does not
need every frame resident, only the ones ahead.

**The ARW path is the honest weak spot.** At 3.0 frames/s it roughly matches unhurried
culling speed but cannot outrun fast arrow-keying, so sustained fast navigation in ARW
mode will occasionally wait. This is a property of demosaicing 24 MP, not of the
architecture. If it proves annoying in practice the options are, in order of appeal:
a half-resolution demosaic for the warm-up pass (~4× faster, still enough to judge
focus), or accepting the embedded preview as a placeholder until the full frame lands.

Therefore:

- A **configurable RAM budget** (default ~10 GB, leaving headroom for the rest of the
  desktop) governs the resident set: ~100 full-res frames of either rendition.
- The budget is shared across renditions and LRU-evicted, so a JPG window and an ARW
  window coexist without a separate cap each.
- Encoded source bytes are cheap to hold in full — 500 JPGs at ~7 MB is 3.5 GB — so the
  *encoded* folder can be fully resident even when the *decoded* set cannot.
- Only a random jump beyond the warm region can stall, and it degrades gracefully by
  keeping the other rendition of the same frame on screen while the decode runs (R1, R9).

**Still-unvalidated assumption:** that ~10 GB of GPU textures can actually be allocated
on an integrated GPU via GTT (shared system memory) rather than a small VRAM carveout. Everything
built so far works, but only ~1 GB has ever been resident in practice, so the budget has
never been driven to its ceiling. A folder of 100+ frames is the test that would prove
or break it.

### Keybinds

Defaults, configurable. Navigation and culling sit under the left hand too, so the
right hand can stay on the mouse for zoom/pan.

| Key | Action |
|---|---|
| `←` `→` | Previous / next entry |
| `Delete`, `X` | Trash current entry (both files) |
| `F`, `0` | Fit to window |
| `A` | Toggle rendition, **this image only** (R8 B2) |
| `Shift+A` | Toggle global **prefer ARW** (R8 B1) |
| `O` | Open a different folder (same as the top-left toolbar button) |
| `Tab` | Hide/show overlay chrome (ARW badge and end-of-list message stay) |
| `Esc`, `Q` | Quit |

Bindings are configurable via an optional `imgviewer.conf`, searched for at
`--config <path>` / `$IMGVIEWER_CONFIG`, then next to the executable, then the current
directory. Deliberately **not** in `~/.config` or any XDG location, and **never created
automatically** — no file means the built-in defaults. Startup prints the source used.

```conf
# action = key[, key...]                     # '#' comments
next              = Right, d
prev              = Left, s
trash             = Delete, x
fit               = f, 0
toggle_rendition  = a          # this image only (B2)
toggle_prefer_arw = shift+a    # global preference (B1)
hide_chrome       = Tab
open_folder       = o
quit              = Escape, q
```

Named keys: `Right` `Left` `Up` `Down` `Delete` `Backspace` `Tab` `Escape` `Enter`
`Space` `Home` `End` `PageUp` `PageDown`, or any single character, optionally prefixed
`shift+` / `ctrl+`. Characters match case-insensitively with shift checked as a modifier,
so Caps Lock cannot change which action fires. Named actions replace that action's
defaults; unnamed actions keep theirs. Unknown actions/keys warn on stderr and are
skipped rather than voiding the file.

### Runtime tuning

| Env var | Default | Meaning |
|---|---|---|
| `IMGVIEWER_BUDGET_GB` | `10` | The R9 memory budget — filled with as many full-resolution frames as fit. |
| `IMGVIEWER_ARW_WORKERS` | `4` | ARW develop concurrency (honoured by `--selftest`). |

`imgviewer <dir> --selftest` drives the real decode pools headlessly and reports
first-frame latency and throughput; this is how the numbers above were measured.

## Known gaps

Implemented and working except for the following, none of which crash — they are
visible-quality or completeness shortfalls:

- **No mipmaps.** Fit-to-window minifies 6000 px to ~1900 px with a single bilinear tap,
  which aliases on fine detail (feathers, foliage). Noticeable on the 1080p monitors,
  milder on the 4K. A mip chain costs ~33% more memory per frame.
- **EXIF orientation is ignored** — a portrait-rotated frame displays sideways. Harmless
  for all-landscape bursts, wrong for mixed folders. Note this also interacts with R6,
  which resets the view on an aspect-ratio change.
- **No undo** (open question 1). Recovery is via the desktop Trash, which does restore to
  the original path.
- **ARW mode cannot outrun fast arrow-keying** at 3.0 frames/s, per the measurements
  above.
- **Sort order is filename** (open question 2), not EXIF capture time.
- **`prefer ARW` does not survive a restart**, though R8 B1 says it should
  (open question 3).
- **The 10 GB budget has never actually been filled** — see the unvalidated GTT
  assumption above. Worth watching the first time a 100+ frame folder is culled.

## Open questions

Everything else has been decided and built; these are the ones still genuinely open.

1. **Undo** — is a single-step "undelete the last trashed pair" wanted, or is the
   desktop Trash enough recovery?
2. **Sort order** — filename, or capture time from EXIF? (Filenames from one camera
   sort correctly; two cameras or a counter rollover would not.)
3. **Does `prefer ARW` need to survive a restart?** R8 B1 says it persists across
   sessions; as built it resets to JPG on every launch. Persisting it means writing
   state somewhere, and the config file is deliberately read-only/never-created — so
   this needs a decision on *where*, not just whether.
4. **Is the RAM budget default right?** 10 GB is a guess that leaves desktop headroom.
   Could also be auto-derived from available memory at startup.
5. **Should warm-up run opportunistically at idle**, so the first ARW toggle is already
   warm? As built, the pass starts when ARW mode is entered (plus the current frame's
   alternate rendition, always kept warm so a single toggle is instant). Idle warm-up
   would cost background CPU on every folder, including ones never viewed as raw.

## Resolved

- **ARW rendering source** → a full demosaic via `rawler`. The 1616×1080 embedded preview
  is never decoded, because focus cannot be judged from it. (R1)
- **Filename display** → always on screen, plus a loud ARW indicator. (R7)
- **ARW badge states** → one, not two. It flags "this is raw, may lack the JPG's
  post-processing"; it does not explain why the raw is being shown. (R7)
- **Toggle scope** → both scopes exist, on separate keybinds: per-image (transient)
  and global preference (persistent). (R8)
- **Toolkit** → Rust + winit + wgpu + egui. See Implementation.
- **Keybinds** → assigned, see Implementation.
- **Zoom persistence across resolutions** → solved by normalised view state rather than
  a reset; measurement showed no two renditions share a pixel size. (R6)
- **ARW warm-up** → background pass, position-outward, with a visible progress
  indicator. (R9)
- **Fidelity** → uncompressed full resolution everywhere; no lossy or GPU-compressed
  tier. The cost is a bounded resident set, not reduced quality. (R9)
- **Placeholder while a demosaic is in flight** → the other rendition of the same frame,
  not the embedded preview. Sharper, and free because it is already cached. (R1)
- **Delete key** → `Delete` and `X`, both rebindable.
- **Folder selection** → both. A CLI argument opens a folder at startup, and an
  **Open folder** button (top left, also `O`) switches folders at runtime via the XDG
  desktop portal — the native GNOME dialog, with no GTK dependency linked in.
- **Overlay chrome** → hideable with `Tab`; the ARW badge and the end-of-list message are
  exempt, since hiding either would defeat its purpose. (R7, R3)
- **RAM budget exposure** → `IMGVIEWER_BUDGET_GB`, default 10.
- **Empty folder / unreadable file** → an empty folder opens directly in the end-of-list
  state; a file that fails to decode is reported in the overlay and not retried.
- **ARW without an embedded preview** → moot. The preview is never used, so its absence
  cannot matter.
