# imgviewer

A fast JPG/ARW culling viewer for Linux/Wayland. Rust + winit + wgpu + egui.

## Read REQUIREMENTS.md first

**[REQUIREMENTS.md](REQUIREMENTS.md) is the source of truth for this project** — not just
a feature list, but the reasoning behind each decision and the measurements that drove
it. Read it before changing behaviour. Requirements are numbered R1–R9 and the code
references them in comments (e.g. `// R3: inert at the ends`).

Things in there that are easy to "fix" into a bug if you haven't read it:

- **R3 — the hard stop at both ends is a safety feature, not an oversight.** Navigation
  must never wrap and never clamp to the last image. Past the end you get a blank screen
  with a centred message, and the delete key is inert. Making it wrap or stick would
  reintroduce the exact accident the app exists to prevent: a keep/delete rhythm that
  silently keeps deleting photos you already decided to keep.
- **R1 — the ARW's embedded preview is deliberately never used.** It is only 1616×1080,
  which cannot show focus, and judging sharpness is the whole point. ARW means a full
  demosaic.
- **R9 / memory** — one configurable byte budget, filled with as many full-resolution
  frames as fit. The sliding window is not configured anywhere; it falls out of that
  arithmetic. No lossy proxies or compressed tiers: these frames are judged on sharpness.
- **`egui-winit` must keep `default-features = false`.** Its default `clipboard` feature
  pulls in `smithay-clipboard`, which segfaults on every exit under Wayland.

Keep REQUIREMENTS.md in step with the code. If you change behaviour, update the relevant
R-section, and move items between **Known gaps**, **Open questions** and **Resolved** as
they change state.

## Measuring, not guessing

Performance claims in this project are measured, and the numbers in REQUIREMENTS.md came
from a real run. Reproduce with:

```sh
cargo build --release
./target/release/imgviewer ./test-imgs --selftest   # headless; drives the real decode pools
```

`--selftest` reports first-frame latency and throughput per rendition. Prefer it over
reasoning about performance in the abstract — the ARW path already contradicted one
confident projection (it is memory-bandwidth-bound, not CPU-bound).

To exercise the clean-exit path without a keypress (regression check for the segfault
above): `IMGVIEWER_EXIT_AFTER_MS=2000 ./target/release/imgviewer ./test-imgs` should exit 0.

`test-imgs/` is gitignored local sample data (JPG+ARW pairs from a Sony a6000), so a
fresh clone has none — ask the user for a folder to test against rather than assuming
one exists.

## Layout

| File | |
|---|---|
| `src/main.rs` | app state, input, overlay, frame loop |
| `src/decode.rs` | decode pools (priority queue, JPG + ARW develop) |
| `src/cache.rs` | budgeted LRU texture cache |
| `src/gpu.rs` | wgpu setup, the textured-quad pass |
| `src/view.rs` | zoom/pan state, stored resolution-independently |
| `src/index.rs` | folder scan and JPG/ARW pairing |
| `src/config.rs` | optional `imgviewer.conf` keybindings |

GUI screenshots can't be taken from an agent session — GNOME denies the D-Bus screenshot
API. Verify visual changes with `--selftest`, targeted checks, or by asking the user.
