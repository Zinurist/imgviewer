//! imgviewer — fast JPG/ARW culling viewer. See REQUIREMENTS.md.

mod cache;
mod config;
mod decode;
mod gpu;
mod index;
mod view;

use anyhow::{Result, bail};
use cache::Cache;
use config::{Action, Keymap};
use decode::{ARW_WORKERS, Decoded, JPG_WORKERS, Key, Pool};
use index::{Entry, Rendition};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use view::View;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowId};

/// Default cache budget. Deliberately below available RAM so the rest of the
/// desktop keeps working; see REQUIREMENTS.md for the arithmetic.
const DEFAULT_BUDGET: usize = 10 * 1024 * 1024 * 1024;
/// Nominal decoded frame size, used only to size the prefetch window. The byte
/// budget is the real enforcement.
const NOMINAL_FRAME: usize = 6000 * 4000 * 4;

/// R3: the ends of the list are explicit states, not clamped positions.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pos {
    At(usize),
    PastEnd,
    BeforeStart,
}

struct App {
    entries: Vec<Entry>,
    pos: Pos,
    /// R8 B1, persistent preference.
    prefer_arw: bool,
    /// R8 B2, transient per-image override; cleared on navigation.
    override_rend: Option<Rendition>,
    view: View,
    last_dims: Option<(u32, u32)>,
    show_chrome: bool,

    gfx: Option<gpu::Gfx>,
    window: Option<Arc<Window>>,
    cache: Cache,
    pool_jpg: Pool,
    pool_arw: Pool,
    results: crossbeam_channel::Receiver<(Key, Result<Decoded>)>,
    failed: std::collections::HashSet<Key>,

    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    egui_renderer: Option<egui_wgpu::Renderer>,

    cursor: (f32, f32),
    dragging: bool,
    status: Option<String>,

    keymap: Keymap,
    mods: ModifiersState,
    /// Folder currently open, and the picker plumbing.
    dir: PathBuf,
    proxy: EventLoopProxy<()>,
    folder_tx: crossbeam_channel::Sender<Option<PathBuf>>,
    folder_rx: crossbeam_channel::Receiver<Option<PathBuf>>,
    picker_open: bool,
    /// When egui has asked for a future repaint (animations, hover fades).
    next_repaint: Option<Instant>,
    exit_after: Option<Instant>,
}

impl App {
    fn new(
        dir: PathBuf,
        entries: Vec<Entry>,
        budget: usize,
        keymap: Keymap,
        proxy: EventLoopProxy<()>,
    ) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        let (folder_tx, folder_rx) = crossbeam_channel::unbounded();
        let wake = {
            let proxy = proxy.clone();
            move || {
                let _ = proxy.send_event(());
            }
        };
        Self {
            pos: if entries.is_empty() {
                Pos::PastEnd
            } else {
                Pos::At(0)
            },
            entries,
            prefer_arw: false,
            override_rend: None,
            view: View::default(),
            last_dims: None,
            show_chrome: true,
            gfx: None,
            window: None,
            cache: Cache::new(budget),
            pool_jpg: Pool::new(Rendition::Jpg, JPG_WORKERS, tx.clone(), wake.clone()),
            pool_arw: Pool::new(Rendition::Arw, ARW_WORKERS, tx, wake),
            results: rx,
            failed: Default::default(),
            egui_ctx: egui::Context::default(),
            egui_state: None,
            egui_renderer: None,
            cursor: (0.0, 0.0),
            dragging: false,
            status: None,
            keymap,
            mods: ModifiersState::empty(),
            dir,
            proxy,
            folder_tx,
            folder_rx,
            picker_open: false,
            next_repaint: None,
            exit_after: std::env::var("IMGVIEWER_EXIT_AFTER_MS")
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .and_then(|ms| Instant::now().checked_add(std::time::Duration::from_millis(ms))),
        }
    }

    fn cur(&self) -> Option<&Entry> {
        match self.pos {
            Pos::At(i) => self.entries.get(i),
            _ => None,
        }
    }

    /// Which rendition an entry should display: the per-image override if set,
    /// else the global preference, falling back to whichever file exists (R8).
    fn rend_for(&self, e: &Entry) -> Rendition {
        let want = self.override_rend.unwrap_or(if self.prefer_arw {
            Rendition::Arw
        } else {
            Rendition::Jpg
        });
        if e.has(want) { want } else { want.other() }
    }

    fn key_for(&self, e: &Entry) -> Key {
        Key {
            id: e.id,
            rend: self.rend_for(e),
        }
    }

    /// Ask the desktop for a folder. Runs on its own thread: the XDG portal is a
    /// separate process and can sit open indefinitely, which must not freeze
    /// rendering or the decode pools.
    fn open_picker(&mut self) {
        if self.picker_open {
            return;
        }
        self.picker_open = true;
        let tx = self.folder_tx.clone();
        let proxy = self.proxy.clone();
        let start = self.dir.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Open photo folder")
                .set_directory(&start)
                .pick_folder();
            let _ = tx.send(picked);
            let _ = proxy.send_event(());
        });
    }

    /// Switch to a different folder, discarding everything tied to the old one.
    fn load_folder(&mut self, dir: PathBuf) {
        let entries = match index::scan(&dir) {
            Ok(e) => e,
            Err(e) => {
                self.status = Some(format!("cannot open folder: {e}"));
                return;
            }
        };

        // Decoded frames belong to the old folder; entry ids are globally unique so
        // nothing can be mismatched, but none of it is reachable any more either.
        self.cache.clear();
        self.failed.clear();
        self.entries = entries;
        self.pos = if self.entries.is_empty() {
            Pos::PastEnd
        } else {
            Pos::At(0)
        };
        self.override_rend = None;
        self.view.reset();
        self.last_dims = None;
        self.status = None;
        self.dir = dir;
        self.set_title();
        self.request_window();
    }

    fn set_title(&self) {
        if let Some(w) = &self.window {
            let name = self
                .dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.dir.display().to_string());
            w.set_title(&format!("{name} — imgviewer"));
        }
    }

    /// R3: navigation never wraps and never clamps — it falls off both ends into
    /// an explicit state so a keep/delete rhythm cannot silently continue.
    fn navigate(&mut self, delta: i64) {
        let n = self.entries.len() as i64;
        self.pos = match self.pos {
            Pos::At(i) => {
                let next = i as i64 + delta;
                if next < 0 {
                    Pos::BeforeStart
                } else if next >= n {
                    Pos::PastEnd
                } else {
                    Pos::At(next as usize)
                }
            }
            // Coming back from an end state returns to the adjacent real entry.
            Pos::PastEnd if delta < 0 && n > 0 => Pos::At((n - 1) as usize),
            Pos::BeforeStart if delta > 0 && n > 0 => Pos::At(0),
            other => other,
        };
        self.override_rend = None;
        self.status = None;
    }

    /// R2: trash every file of this basename together, recoverably.
    fn trash_current(&mut self) {
        let Pos::At(i) = self.pos else { return }; // R3: inert at the ends
        let Some(e) = self.entries.get(i).cloned() else {
            return;
        };

        let paths = e.all_paths();
        match trash::delete_all(&paths) {
            Ok(()) => {
                self.cache.forget_id(e.id);
                self.entries.remove(i);
                let n = self.entries.len();
                // R3: deleting the last photo (or the only one) lands past the end, never
                // on its predecessor — that one was already judged a keeper.
                self.pos = if i >= n { Pos::PastEnd } else { Pos::At(i) };
                self.override_rend = None;
                self.status = Some(format!(
                    "trashed {} ({} file{})",
                    e.stem,
                    paths.len(),
                    if paths.len() == 1 { "" } else { "s" }
                ));
            }
            Err(err) => self.status = Some(format!("trash failed: {err}")),
        }
    }

    /// Ask the pools for what should be resident: nearest-first around the
    /// current position, out to what the budget can hold. Called on every change,
    /// which is what keeps a held-down arrow key from building a backlog.
    fn request_window(&mut self) {
        let Pos::At(cur) = self.pos else {
            return;
        };
        let cap = self.cache.capacity_frames(NOMINAL_FRAME);
        let radius = (cap / 2).max(1);

        let mut jpg = Vec::new();
        let mut arw = Vec::new();

        // Nearest first; a small forward bias since culling moves forward.
        let mut order: Vec<usize> = Vec::new();
        order.push(cur);
        for d in 1..=radius {
            if cur + d < self.entries.len() {
                order.push(cur + d);
            }
            if let Some(k) = cur.checked_sub(d) {
                order.push(k);
            }
        }

        for (rank, i) in order.iter().enumerate() {
            let e = &self.entries[*i];
            let mut wanted = vec![self.rend_for(e)];
            // Keep the alternate rendition of the current frame warm so the B2
            // toggle is instant (R8).
            if *i == cur {
                let alt = wanted[0].other();
                if e.has(alt) {
                    wanted.push(alt);
                }
            }
            for rend in wanted {
                let key = Key { id: e.id, rend };
                if self.cache.contains(&key) || self.failed.contains(&key) {
                    continue;
                }
                let Some(path) = e.path(rend) else { continue };
                let job = decode::Job {
                    key,
                    path: path.to_path_buf(),
                    score: (self.entries.len() as i64 * 2) - rank as i64,
                };
                match rend {
                    Rendition::Jpg => jpg.push(job),
                    Rendition::Arw => arw.push(job),
                }
            }
        }

        // Re-rank what is already cached by distance from the cursor: walking
        // nearest-last leaves the nearest frames most-recently-used, so eviction
        // always takes the frame furthest from where you are.
        for i in order.iter().rev() {
            let id = self.entries[*i].id;
            for rend in [Rendition::Jpg, Rendition::Arw] {
                let k = Key { id, rend };
                let _ = self.cache.get(&k);
            }
        }

        self.pool_jpg.request(jpg);
        self.pool_arw.request(arw);
    }

    fn drain_folder_pick(&mut self) {
        while let Ok(picked) = self.folder_rx.try_recv() {
            self.picker_open = false;
            if let Some(p) = picked {
                self.load_folder(p);
            }
        }
    }

    fn drain_results(&mut self) {
        let protect: Vec<Key> = self
            .cur()
            .map(|e| {
                let k = self.key_for(e);
                vec![
                    k,
                    Key {
                        id: e.id,
                        rend: k.rend.other(),
                    },
                ]
            })
            .unwrap_or_default();

        while let Ok((key, out)) = self.results.try_recv() {
            if !self.entries.iter().any(|e| e.id == key.id) {
                continue; // belongs to a folder that is no longer open
            }
            match out {
                Ok(d) => {
                    if let Some(gfx) = &self.gfx {
                        let tex = gfx.upload(&d);
                        self.cache.insert(key, tex, &protect);
                    }
                }
                Err(e) => {
                    self.failed.insert(key);
                    self.status = Some(format!("decode failed: {e}"));
                }
            }
        }
    }

    /// What is actually on screen right now, and whether it is a stand-in for the
    /// rendition that was asked for.
    ///
    /// The requested rendition may not be decoded yet — a full ARW develop takes
    /// ~1 s. Rather than going blank (which R3 reserves for the ends of the list),
    /// fall back to the other rendition of the same frame as a placeholder and swap
    /// in the real one when it lands. The badge follows *this* result, so it always
    /// describes the pixels you can see rather than the pixels you asked for.
    fn displayed(&self) -> Option<(Key, bool)> {
        let e = self.cur()?;
        let want = self.key_for(e);
        if self.cache.contains(&want) {
            return Some((want, false));
        }
        let alt = Key {
            id: e.id,
            rend: want.rend.other(),
        };
        if e.has(alt.rend) && self.cache.contains(&alt) {
            return Some((alt, true));
        }
        None
    }

    fn img_dims(&self) -> Option<(u32, u32)> {
        let (key, _) = self.displayed()?;
        let t = self.cache.peek(&key)?;
        Some((t.w, t.h))
    }

    fn overlay(&mut self, ctx: &egui::Context) {
        let arw_pending = self.pool_arw.pending();
        let warm_arw = self.cache.warm_count(Rendition::Arw);
        let total_arw = self.entries.iter().filter(|e| e.arw.is_some()).count();

        // The badge tracks the rendition actually being displayed — including a
        // per-image toggle (R8 B2), not just the global preference.
        let shown = self.displayed();
        let developing = shown.map(|(_, placeholder)| placeholder).unwrap_or(false)
            && self
                .cur()
                .map(|e| matches!(self.rend_for(e), Rendition::Arw))
                .unwrap_or(false);

        let (title, badge, zoom_pct, end) = match self.pos {
            Pos::At(i) => {
                let e = &self.entries[i];
                let z = self
                    .img_dims()
                    .zip(self.gfx.as_ref())
                    .map(|(d, g)| self.view.scale(d, g.win()) * 100.0);
                (
                    Some(format!("{}   {} / {}", e.stem, i + 1, self.entries.len())),
                    matches!(shown.map(|(k, _)| k.rend), Some(Rendition::Arw)),
                    z,
                    None,
                )
            }
            Pos::PastEnd => (None, false, None, Some(("end of folder", "←  go back"))),
            Pos::BeforeStart => (
                None,
                false,
                None,
                Some(("start of folder", "→  go forward")),
            ),
        };

        // R3: the end-of-list message sits in the centre of the blank screen, and
        // is exempt from Tab-hiding — it is the safety signal that stops a
        // keep/delete rhythm running past the last photo, so hiding it would
        // defeat its purpose.
        if let Some((msg, hint)) = end {
            egui::Area::new("end".into())
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(msg)
                                .color(egui::Color32::from_gray(230))
                                .size(34.0),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{}  ·  {} photo{} remaining",
                                hint,
                                self.entries.len(),
                                if self.entries.len() == 1 { "" } else { "s" }
                            ))
                            .color(egui::Color32::from_gray(130))
                            .size(15.0),
                        );
                    });
                });
        }

        // The ARW badge stays visible even with chrome hidden (R7).
        if badge {
            egui::Area::new("badge".into())
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0])
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(200, 60, 20))
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("ARW  ·  RAW")
                                    .color(egui::Color32::WHITE)
                                    .strong()
                                    .size(15.0),
                            );
                        });
                });
        }

        // Honest about the placeholder: the frame on screen is not the one asked
        // for yet, and this is the only case where that can happen.
        if developing {
            egui::Area::new("developing".into())
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, 46.0])
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(egui::Color32::from_black_alpha(170))
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("developing RAW…")
                                    .color(egui::Color32::LIGHT_YELLOW)
                                    .size(12.0),
                            );
                        });
                });
        }

        if !self.show_chrome {
            return;
        }

        // Top-left toolbar. Shown regardless of position, including at the ends of
        // the folder — finishing a cull is exactly when you want the next folder.
        let mut open_clicked = false;
        egui::Area::new("toolbar".into())
            .anchor(egui::Align2::LEFT_TOP, [12.0, 12.0])
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_black_alpha(160))
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        let btn = ui.add_enabled(
                            !self.picker_open,
                            egui::Button::new(
                                egui::RichText::new("📂  Open folder")
                                    .color(egui::Color32::WHITE)
                                    .size(14.0),
                            ),
                        );
                        if btn.clicked() {
                            open_clicked = true;
                        }
                    });
            });
        if open_clicked {
            self.open_picker();
        }

        if let Some(title) = &title {
            egui::Area::new("info".into())
                .anchor(egui::Align2::LEFT_TOP, [12.0, 52.0])
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(egui::Color32::from_black_alpha(160))
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(title)
                                    .color(egui::Color32::WHITE)
                                    .size(15.0),
                            );
                            if let Some(z) = zoom_pct {
                                ui.label(
                                    egui::RichText::new(format!("{z:.0}%"))
                                        .color(egui::Color32::LIGHT_GRAY)
                                        .size(13.0),
                                );
                            }
                        });
                });
        }

        egui::Area::new("ctl".into())
            .anchor(egui::Align2::LEFT_BOTTOM, [12.0, -12.0])
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_black_alpha(160))
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        let mut prefer = self.prefer_arw;
                        if ui.checkbox(&mut prefer, "prefer ARW").changed() {
                            self.prefer_arw = prefer;
                            self.override_rend = None;
                        }
                        // R9: warm-up progress, visible while the pass runs.
                        if arw_pending > 0 {
                            ui.add(
                                egui::ProgressBar::new(warm_arw as f32 / total_arw.max(1) as f32)
                                    .desired_width(190.0)
                                    .text(format!("warming RAW {warm_arw}/{total_arw}")),
                            );
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "cache {:.1} / {:.0} GB",
                                self.cache.bytes() as f64 / 1e9,
                                self.cache.budget as f64 / 1e9
                            ))
                            .color(egui::Color32::GRAY)
                            .size(11.0),
                        );
                        if let Some(s) = &self.status {
                            ui.label(
                                egui::RichText::new(s)
                                    .color(egui::Color32::LIGHT_YELLOW)
                                    .size(12.0),
                            );
                        }
                    });
            });
    }

    fn redraw(&mut self) -> Result<()> {
        self.drain_folder_pick();
        self.drain_results();

        let Some(window) = self.window.clone() else {
            return Ok(());
        };
        if self.gfx.is_none() || self.egui_state.is_none() || self.egui_renderer.is_none() {
            return Ok(());
        }

        // Everything needing `&self` as a whole happens up front, before the
        // per-field borrows of gfx/egui below.
        let win = self.gfx.as_ref().unwrap().win();

        // R6: keep zoom/pan across navigation, resetting only when the aspect
        // ratio changes.
        let dims = self.img_dims();
        if let Some(d) = dims {
            match self.last_dims {
                Some(prev) if view::aspect_compatible(prev, d) => {}
                Some(_) => self.view.reset(),
                None => {}
            }
            self.last_dims = Some(d);
            self.view.clamp(d, win);
        }

        // Only draw an image when the position is a real entry: at the ends the
        // screen must go blank rather than repeat a frame (R3).
        let draw = match (self.pos, dims) {
            (Pos::At(_), Some(d)) => self
                .displayed()
                .map(|(k, _)| (k, self.view.ndc_rect(d, win))),
            _ => None,
        };

        use wgpu::CurrentSurfaceTexture as Cst;
        let frame = match self.gfx.as_ref().unwrap().surface.get_current_texture() {
            Cst::Success(f) | Cst::Suboptimal(f) => f,
            // Transient states (compositor reconfigure, occluded window): skip
            // this frame rather than tearing down.
            Cst::Timeout | Cst::Occluded | Cst::Outdated | Cst::Lost => return Ok(()),
            Cst::Validation => bail!("surface validation error"),
        };
        let target = frame.texture.create_view(&Default::default());

        let raw_input = self.egui_state.as_mut().unwrap().take_egui_input(&window);
        let egui_ctx = self.egui_ctx.clone();
        let full = egui_ctx.run_ui(raw_input, |ctx| self.overlay(ctx));

        let gfx = self.gfx.as_ref().unwrap();
        let state = self.egui_state.as_mut().unwrap();
        let renderer = self.egui_renderer.as_mut().unwrap();
        state.handle_platform_output(&window, full.platform_output.clone());

        let tris = egui_ctx.tessellate(full.shapes.clone(), full.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [gfx.config.width, gfx.config.height],
            pixels_per_point: full.pixels_per_point,
        };
        for (id, deltas) in &full.textures_delta.set {
            for delta in deltas {
                renderer.update_texture(&gfx.device, &gfx.queue, *id, delta);
            }
        }

        let mut encoder = gfx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        let user_bufs =
            renderer.update_buffers(&gfx.device, &gfx.queue, &mut encoder, &tris, &screen);

        let tex_bind = draw.and_then(|(key, rect)| {
            gfx.set_rect(rect);
            self.cache.peek(&key)
        });

        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("frame"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.05,
                                g: 0.05,
                                b: 0.06,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();

            if let Some(tex) = tex_bind {
                gfx.draw_image(&mut pass, tex);
            }
            renderer.render(&mut pass, &tris, &screen);
        }

        gfx.queue
            .submit(user_bufs.into_iter().chain(Some(encoder.finish())));
        gfx.queue.present(frame);

        for id in &full.textures_delta.free {
            renderer.free_texture(id);
        }

        // egui is a two-phase UI: a widget must be laid out in one frame before it
        // can be interacted with in the next, and it signals that it needs another
        // frame via repaint_delay. Ignoring it left the checkbox unclickable and
        // let hover/fade animations strand the overlay mid-transition.
        self.next_repaint = match full
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
        {
            Some(d) if d.is_zero() => {
                window.request_redraw();
                None
            }
            Some(d) => Instant::now().checked_add(d),
            None => None,
        };
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("imgviewer")
            .with_inner_size(winit::dpi::LogicalSize::new(1600.0, 1000.0));
        let window = Arc::new(el.create_window(attrs).expect("create window"));

        let gfx = pollster::block_on(gpu::Gfx::new(window.clone())).expect("gpu init");
        let egui_state = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            None,
            None,
            None,
        );
        let egui_renderer = egui_wgpu::Renderer::new(
            &gfx.device,
            gfx.config.format,
            egui_wgpu::RendererOptions::default(),
        );

        self.egui_state = Some(egui_state);
        self.egui_renderer = Some(egui_renderer);
        self.gfx = Some(gfx);
        self.window = Some(window);
        self.set_title();
        self.request_window();
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // Test hook: exercise the real clean-exit path without needing a keypress.
        if let Some(deadline) = self.exit_after {
            if Instant::now() >= deadline {
                el.exit();
                return;
            }
            el.set_control_flow(ControlFlow::WaitUntil(deadline));
            return;
        }
        el.set_control_flow(match self.next_repaint {
            Some(t) => ControlFlow::WaitUntil(t),
            None => ControlFlow::Wait,
        });
    }

    /// Woken by a finished decode: upload it and repaint.
    fn user_event(&mut self, _el: &ActiveEventLoop, _: ()) {
        self.drain_folder_pick();
        self.drain_results();
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Let egui claim events first (so the checkbox works), but never let it
        // swallow the keyboard.
        if let (Some(state), Some(window)) = (self.egui_state.as_mut(), self.window.clone()) {
            let r = state.on_window_event(&window, &event);
            // Repaint whenever egui asks, even for events we go on to handle
            // ourselves — hover state and click detection depend on it.
            if r.repaint {
                window.request_redraw();
            }
            if r.consumed && !matches!(event, WindowEvent::KeyboardInput { .. }) {
                return;
            }
        }

        match event {
            WindowEvent::CloseRequested => el.exit(),

            WindowEvent::Resized(size) => {
                if let Some(g) = self.gfx.as_mut() {
                    g.resize(size.width, size.height);
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }

            WindowEvent::RedrawRequested => {
                if let Err(e) = self.redraw() {
                    eprintln!("redraw: {e}");
                }
            }

            WindowEvent::CursorMoved { position, .. } => {
                let new = (position.x as f32, position.y as f32);
                if self.dragging {
                    let (dx, dy) = (new.0 - self.cursor.0, new.1 - self.cursor.1);
                    if let (Some(d), Some(g)) = (self.img_dims(), self.gfx.as_ref()) {
                        self.view.pan(dx, dy, d, g.win());
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                    }
                }
                self.cursor = new;
            }

            WindowEvent::MouseInput { state, button, .. } => {
                if button == MouseButton::Left {
                    self.dragging = state == ElementState::Pressed;
                }
            }

            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
                };
                if steps != 0.0
                    && let (Some(d), Some(g)) = (self.img_dims(), self.gfx.as_ref())
                {
                    let factor = 1.15f32.powf(steps);
                    self.view.zoom_at(factor, self.cursor, d, g.win());
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }

            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),

            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                let Some(action) = self.keymap.action(&event.logical_key, self.mods) else {
                    return;
                };
                let mut dirty = true;
                match action {
                    Action::Next => self.navigate(1),
                    Action::Prev => self.navigate(-1),
                    Action::Trash => self.trash_current(),
                    Action::Fit => self.view.reset(),
                    // R8 B2: this image only, cleared on navigation.
                    Action::ToggleRendition => {
                        let alt = self
                            .cur()
                            .map(|e| (self.rend_for(e).other(), e.clone()))
                            .map(|(alt, e)| (alt, e.has(alt)));
                        match alt {
                            Some((alt, true)) => self.override_rend = Some(alt),
                            Some((_, false)) => {
                                self.override_rend = None;
                                self.status = Some("only one rendition available".into());
                            }
                            None => {}
                        }
                    }
                    // R8 B1: global preference.
                    Action::TogglePreferArw => {
                        self.prefer_arw = !self.prefer_arw;
                        self.override_rend = None;
                    }
                    Action::HideChrome => self.show_chrome = !self.show_chrome,
                    Action::OpenFolder => self.open_picker(),
                    Action::Quit => {
                        el.exit();
                        dirty = false;
                    }
                }
                if dirty {
                    self.request_window();
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }
}

/// Headless check of the claim that matters (R4): how fast the pools can make a
/// window of frames resident, and how big those frames are. No window needed.
fn selftest_decode(entries: &[Entry]) -> Result<()> {
    use std::time::Instant;

    for rend in [Rendition::Jpg, Rendition::Arw] {
        let jobs: Vec<decode::Job> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                e.path(rend).map(|p| decode::Job {
                    key: Key { id: e.id, rend },
                    path: p.to_path_buf(),
                    score: (entries.len() - i) as i64,
                })
            })
            .collect();
        let want = jobs.len();
        if want == 0 {
            continue;
        }

        let (tx, rx) = crossbeam_channel::unbounded();
        let workers = match rend {
            Rendition::Jpg => JPG_WORKERS,
            Rendition::Arw => std::env::var("IMGVIEWER_ARW_WORKERS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(ARW_WORKERS),
        };
        let pool = Pool::new(rend, workers, tx, || {});

        let t0 = Instant::now();
        pool.request(jobs);

        let mut got = 0usize;
        let mut bytes = 0usize;
        let mut first = None;
        let mut dims = (0u32, 0u32);
        while got < want {
            let (_, out) = rx.recv()?;
            let d = out?;
            if first.is_none() {
                first = Some(t0.elapsed());
            }
            dims = (d.w, d.h);
            bytes += d.bytes();
            got += 1;
        }
        let total = t0.elapsed();

        println!(
            "\n{:?} x{} via {} workers\n  first frame ready : {:>7.0} ms\n  all {} resident    : {:>7.0} ms\n  throughput        : {:>7.1} frames/s\n  frame size        : {}x{} = {:.0} MB\n  window total      : {:.2} GB",
            rend,
            want,
            workers,
            first.unwrap_or(total).as_secs_f64() * 1000.0,
            want,
            total.as_secs_f64() * 1000.0,
            want as f64 / total.as_secs_f64(),
            dims.0,
            dims.1,
            bytes as f64 / want as f64 / 1e6,
            bytes as f64 / 1e9,
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();

    // Versions are X.Y (releases are tagged vX.Y); Cargo's patch number is always 0.
    if argv.iter().any(|a| a == "--version" || a == "-V") {
        println!(
            "imgviewer {}.{}",
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR")
        );
        return Ok(());
    }

    let explicit_config = argv
        .iter()
        .position(|a| a == "--config")
        .and_then(|i| argv.get(i + 1))
        .cloned()
        .or_else(|| std::env::var("IMGVIEWER_CONFIG").ok())
        .map(PathBuf::from);

    let dir = argv
        .iter()
        .enumerate()
        .find(|(i, a)| {
            !a.starts_with("--")
                && argv
                    .get(i.wrapping_sub(1))
                    .map(|p| p != "--config")
                    .unwrap_or(true)
        })
        .map(|(_, a)| PathBuf::from(a))
        .unwrap_or_else(|| PathBuf::from("."));
    if !dir.is_dir() {
        bail!("{} is not a directory", dir.display());
    }

    let keymap = Keymap::load(explicit_config.as_deref().map(Path::new))?;
    match &keymap.source {
        Some(p) => println!("keybindings: {}", p.display()),
        None => println!(
            "keybindings: built-in defaults (no {} found)",
            config::FILENAME
        ),
    }

    let budget = std::env::var("IMGVIEWER_BUDGET_GB")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .map(|gb| (gb * 1024.0 * 1024.0 * 1024.0) as usize)
        .unwrap_or(DEFAULT_BUDGET);

    let selftest = std::env::args().any(|a| a == "--selftest");

    let entries = index::scan(&dir)?;
    println!(
        "{}: {} entries ({} with JPG, {} with ARW), budget {:.1} GB",
        dir.display(),
        entries.len(),
        entries.iter().filter(|e| e.jpg.is_some()).count(),
        entries.iter().filter(|e| e.arw.is_some()).count(),
        budget as f64 / 1e9,
    );

    if selftest {
        return selftest_decode(&entries);
    }

    let el = EventLoop::<()>::with_user_event().build()?;
    el.set_control_flow(ControlFlow::Wait);
    let proxy = el.create_proxy();
    let mut app = App::new(dir, entries, budget, keymap, proxy);
    el.run_app(&mut app)?;
    Ok(())
}
