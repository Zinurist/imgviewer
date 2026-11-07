//! Background decode pools (R4, R9).
//!
//! Work is a priority queue, not a FIFO: on every position change the main
//! thread replaces the job set, so a held-down arrow key cannot build a backlog
//! of stale decodes. Jobs nearest the cursor position win.

use crate::index::Rendition;
use anyhow::{Result, bail};
use crossbeam_channel::Sender;
use rayon::prelude::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

/// JPG decode is ~139 ms and scales freely with cores.
pub const JPG_WORKERS: usize = 12;

/// ARW develop is memory-bandwidth-bound, not CPU-bound: each in-flight develop
/// churns a 288 MB f32 intermediate, so concurrent develops fight each other.
/// Measured on this machine, 8 workers buy only 9% more throughput than 4 while
/// making the frame you are actually waiting for 29% slower to appear (1162 ms vs
/// 904 ms). Since entering ARW mode is judged by how fast the *current* frame
/// sharpens, 4 is the balance — and it halves transient memory too.
pub const ARW_WORKERS: usize = 4;

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub id: u64,
    pub rend: Rendition,
}

pub struct Decoded {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Decoded {
    pub fn bytes(&self) -> usize {
        self.rgba.len()
    }
}

pub struct Job {
    pub key: Key,
    pub path: PathBuf,
    /// Higher wins. Main thread sets this from distance to current position.
    pub score: i64,
}

struct QState {
    jobs: Vec<Job>,
    running: HashSet<Key>,
    stop: bool,
}

struct Queue {
    m: Mutex<QState>,
    cv: Condvar,
}

pub struct Pool {
    q: Arc<Queue>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

impl Pool {
    pub fn new(
        rend: Rendition,
        n_workers: usize,
        results: Sender<(Key, Result<Decoded>)>,
        wake: impl Fn() + Send + Clone + 'static,
    ) -> Self {
        let q = Arc::new(Queue {
            m: Mutex::new(QState {
                jobs: Vec::new(),
                running: HashSet::new(),
                stop: false,
            }),
            cv: Condvar::new(),
        });

        let mut workers = Vec::new();
        for _ in 0..n_workers {
            let q = Arc::clone(&q);
            let results = results.clone();
            let wake = wake.clone();
            workers.push(std::thread::spawn(move || {
                loop {
                    let job = {
                        let mut st = q.m.lock().unwrap();
                        loop {
                            if st.stop {
                                return;
                            }
                            if let Some(i) = best(&st.jobs) {
                                let job = st.jobs.swap_remove(i);
                                st.running.insert(job.key);
                                break job;
                            }
                            st = q.cv.wait(st).unwrap();
                        }
                    };

                    let out = match rend {
                        Rendition::Jpg => decode_jpg(&job.path),
                        Rendition::Arw => develop_arw(&job.path),
                    };

                    q.m.lock().unwrap().running.remove(&job.key);
                    if results.send((job.key, out)).is_err() {
                        return;
                    }
                    wake();
                }
            }));
        }

        Self { q, workers }
    }

    /// Replace the pending job set. Already-running keys are skipped so work is
    /// never duplicated, and dropped jobs simply vanish — nothing leaks, because
    /// the main thread re-requests whatever it still wants on the next change.
    pub fn request(&self, jobs: Vec<Job>) {
        let mut st = self.q.m.lock().unwrap();
        let running = st.running.clone();
        st.jobs = jobs
            .into_iter()
            .filter(|j| !running.contains(&j.key))
            .collect();
        self.q.cv.notify_all();
    }

    /// Jobs queued or in flight — drives the R9 progress indicator.
    pub fn pending(&self) -> usize {
        let st = self.q.m.lock().unwrap();
        st.jobs.len() + st.running.len()
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        {
            let mut st = self.q.m.lock().unwrap();
            st.stop = true;
            st.jobs.clear();
        }
        self.q.cv.notify_all();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

fn best(jobs: &[Job]) -> Option<usize> {
    jobs.iter()
        .enumerate()
        .max_by_key(|(_, j)| j.score)
        .map(|(i, _)| i)
}

fn decode_jpg(path: &Path) -> Result<Decoded> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;

    let bytes = std::fs::read(path)?;
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut dec = JpegDecoder::new_with_options(ZCursor::new(bytes), opts);
    let rgba = dec.decode().map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let info = dec
        .info()
        .ok_or_else(|| anyhow::anyhow!("no jpeg header in {}", path.display()))?;
    Ok(Decoded {
        w: info.width as u32,
        h: info.height as u32,
        rgba,
    })
}

/// Full demosaic (R1). Deliberately not the 1616x1080 embedded preview, which
/// cannot show focus. Camera-neutral defaults; no RAW development controls.
fn develop_arw(path: &Path) -> Result<Decoded> {
    use rawler::imgop::develop::{Intermediate, RawDevelop};

    let raw = rawler::decode_file(path)?;
    let inter = RawDevelop::default().develop_intermediate(&raw)?;

    let Intermediate::ThreeColor(p) = inter else {
        bail!("{}: unexpected non-RGB raw", path.display());
    };
    let (w, h) = (p.width, p.height);
    // Iterate `p.data` directly rather than `flatten()`, which would allocate and
    // copy a second 288 MB buffer for nothing. Parallelised because this
    // conversion was a third of the frame's total cost.
    let mut rgba = vec![0u8; w * h * 4];
    rgba.par_chunks_exact_mut(4)
        .zip(p.data.par_iter())
        .for_each(|(px, c)| {
            px[0] = (c[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            px[1] = (c[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            px[2] = (c[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            px[3] = 255;
        });
    Ok(Decoded {
        w: w as u32,
        h: h as u32,
        rgba,
    })
}
