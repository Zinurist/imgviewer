# imgviewer

A simple, fast image viewer for culling camera photos on Linux.

I shoot a lot of continuous-burst photos, which leaves folders full of near-identical
frames. This exists to go through them quickly and trash the ones that aren't the best,
keeping only the keeper from each burst.

![imgviewer showing a photo, with the filename, position in the folder and zoom level
in the corner](imgs/example.jpg)

## Features

- **JPG or ARW** — shows the JPG when there is one, the ARW when there isn't.
- **Deletes both** — trashing a photo trashes its JPG *and* its ARW, to the desktop
  Trash so it's recoverable.
- **Hard stop at the end** — past the last photo you get a blank screen saying so, not
  the first or last image again, so you can't keep deleting keepers without noticing.
- **No waiting** — photos are decoded ahead into memory, so arrow keys are instant.
- **Zoom and pan** — scroll to zoom, hold left-click to drag around.
- **Zoom sticks between photos** — pixel-peep one frame, then flick through the rest of
  the burst at the same magnification on the same spot to compare sharpness.
- **RAW is clearly marked** — a red `ARW` badge whenever you're looking at a raw file,
  which may not have the JPG's in-camera processing. Toggle per photo, or prefer raw
  everywhere.
- **Open another folder** without restarting — button in the top left, or `O`.
- **Rebindable keys** via an optional config file.

## Run

```sh
cargo build --release
./target/release/imgviewer ~/Pictures/some-shoot
```

| Key | |
|---|---|
| `←` `→` | previous / next |
| `Delete`, `X` | trash this photo (both files) |
| scroll / left-drag | zoom / pan |
| `F` | fit to window |
| `A` / `Shift+A` | show raw for this photo / prefer raw everywhere |
| `O` | open a different folder (or click **Open folder**, top left) |
| `Tab` | hide overlay |
| `Esc` | quit |

Full requirements, design rationale, measured performance, config format and known gaps:
[REQUIREMENTS.md](REQUIREMENTS.md).
