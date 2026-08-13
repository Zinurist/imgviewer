//! Zoom/pan state (R5) held resolution-independently so it survives navigation
//! and rendition switches (R6): a zoom factor relative to fit, plus a centre
//! point in normalised image coordinates.

/// Fit-to-window is the most zoomed-out state there is: zooming out past it would
/// only shrink the photo inside an empty frame, which is never useful for culling.
pub const MIN_ZOOM: f32 = 1.0;
pub const MAX_ZOOM: f32 = 64.0;

#[derive(Clone, Copy, Debug)]
pub struct View {
    /// 1.0 == fit to window, and also the minimum (see [`MIN_ZOOM`]).
    pub zoom: f32,
    /// Image point currently at the centre of the window, in 0..1.
    pub cx: f32,
    pub cy: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            cx: 0.5,
            cy: 0.5,
        }
    }
}

/// Pixels of screen per pixel of image at fit.
fn fit_scale(img: (u32, u32), win: (u32, u32)) -> f32 {
    let (iw, ih) = (img.0 as f32, img.1 as f32);
    let (ww, wh) = (win.0 as f32, win.1 as f32);
    if iw <= 0.0 || ih <= 0.0 {
        return 1.0;
    }
    (ww / iw).min(wh / ih)
}

impl View {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Screen pixels per image pixel. 1.0 means 100% (one image pixel per
    /// physical pixel) — the magnification at which focus is judged.
    pub fn scale(&self, img: (u32, u32), win: (u32, u32)) -> f32 {
        fit_scale(img, win) * self.zoom
    }

    fn displayed(&self, img: (u32, u32), win: (u32, u32)) -> (f32, f32) {
        let s = self.scale(img, win);
        (img.0 as f32 * s, img.1 as f32 * s)
    }

    /// Top-left of the image in window pixels.
    fn origin(&self, img: (u32, u32), win: (u32, u32)) -> (f32, f32) {
        let (dw, dh) = self.displayed(img, win);
        (
            win.0 as f32 / 2.0 - self.cx * dw,
            win.1 as f32 / 2.0 - self.cy * dh,
        )
    }

    /// Keep the image anchored: centred when smaller than the window, and never
    /// pulled past its own edges when larger.
    pub fn clamp(&mut self, img: (u32, u32), win: (u32, u32)) {
        let (dw, dh) = self.displayed(img, win);
        let (ww, wh) = (win.0 as f32, win.1 as f32);

        if dw <= ww {
            self.cx = 0.5;
        } else {
            let m = ww / (2.0 * dw);
            self.cx = self.cx.clamp(m, 1.0 - m);
        }
        if dh <= wh {
            self.cy = 0.5;
        } else {
            let m = wh / (2.0 * dh);
            self.cy = self.cy.clamp(m, 1.0 - m);
        }
    }

    /// Zoom toward the cursor (R5): the image point under the cursor stays put.
    pub fn zoom_at(&mut self, factor: f32, cursor: (f32, f32), img: (u32, u32), win: (u32, u32)) {
        let (dw, dh) = self.displayed(img, win);
        let (ox, oy) = self.origin(img, win);
        // Image-normalised coordinate currently under the cursor.
        let u = if dw > 0.0 { (cursor.0 - ox) / dw } else { 0.5 };
        let v = if dh > 0.0 { (cursor.1 - oy) / dh } else { 0.5 };

        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);

        let (ndw, ndh) = self.displayed(img, win);
        if ndw > 0.0 && ndh > 0.0 {
            self.cx = u + (win.0 as f32 / 2.0 - cursor.0) / ndw;
            self.cy = v + (win.1 as f32 / 2.0 - cursor.1) / ndh;
        }
        self.clamp(img, win);
    }

    /// Drag-pan by a window-pixel delta (R5); the image follows the cursor.
    pub fn pan(&mut self, dx: f32, dy: f32, img: (u32, u32), win: (u32, u32)) {
        let (dw, dh) = self.displayed(img, win);
        if dw > 0.0 {
            self.cx -= dx / dw;
        }
        if dh > 0.0 {
            self.cy -= dy / dh;
        }
        self.clamp(img, win);
    }

    /// Quad rect in NDC: [left_x, top_y, width, height].
    pub fn ndc_rect(&self, img: (u32, u32), win: (u32, u32)) -> [f32; 4] {
        let (dw, dh) = self.displayed(img, win);
        let (ox, oy) = self.origin(img, win);
        let (ww, wh) = (win.0 as f32, win.1 as f32);
        [
            2.0 * ox / ww - 1.0,
            1.0 - 2.0 * oy / wh,
            2.0 * dw / ww,
            2.0 * dh / wh,
        ]
    }
}

/// R6: the view survives a resolution change, but not an aspect-ratio change,
/// where the old framing is meaningless.
pub fn aspect_compatible(a: (u32, u32), b: (u32, u32)) -> bool {
    if a.1 == 0 || b.1 == 0 {
        return false;
    }
    let ra = a.0 as f32 / a.1 as f32;
    let rb = b.0 as f32 / b.1 as f32;
    (ra - rb).abs() < 0.01
}
