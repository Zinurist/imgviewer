# imgviewer

A simple, fast image viewer for culling camera photos on Linux.

I shoot a lot of continuous-burst photos, which leaves folders full of near-identical
frames. This exists to go through them quickly and trash the ones that aren't the best,
keeping only the keeper from each burst.

> [!WARNING]
> **This project is vibe coded** — I wrote it largely with an AI coding assistant.
>
> I only run it **built from source** on my own machine (Fedora, GNOME on Wayland, x86_64). The
> **release binaries** and the **`.deb` and `.rpm` packages** are built automatically, but I don't
> use them; they are provided for convenience only — **use them at your own risk**.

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

## Install

Linux only (Wayland, or X11). The [GitHub releases](https://github.com/Zinurist/imgviewer/releases)
have a `.deb`, an `.rpm` and a plain binary tarball for x86_64 and arm64 (glibc 2.35 or newer);
builds of the latest `main` are in the rolling `nightly` pre-release. Nothing to install
beyond what a Linux desktop already has (Wayland/X11 client libraries, a Vulkan or OpenGL driver).

Or build from source with a recent stable Rust:

```sh
cargo build --release
```

## Run

```sh
imgviewer ~/Pictures/some-shoot      # or ./target/release/imgviewer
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
