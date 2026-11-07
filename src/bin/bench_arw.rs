//! Throughput probe for the ARW path (R9). Measures what rawler actually costs
//! on this machine, since R9's warm-up budget depends on it.

use rawler::imgop::develop::{Intermediate, RawDevelop};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let path = std::env::args()
        .nth(1)
        .expect("usage: bench_arw <file.ARW>");

    let t = Instant::now();
    let raw = rawler::decode_file(&path)?;
    let t_decode = t.elapsed();
    println!(
        "raw unpack:   {:>7.0} ms  ({}x{}, cpp={})",
        t_decode.as_secs_f64() * 1000.0,
        raw.width,
        raw.height,
        raw.cpp
    );

    let t = Instant::now();
    let dev = RawDevelop::default();
    let inter = dev.develop_intermediate(&raw)?;
    let t_dev = t.elapsed();

    let (w, h, planes) = match &inter {
        Intermediate::Monochrome(p) => (p.width, p.height, 1usize),
        Intermediate::ThreeColor(p) => (p.width, p.height, 3),
        Intermediate::FourColor(p) => (p.width, p.height, 4),
    };
    println!(
        "develop:      {:>7.0} ms  ({}x{}, {} planes, f32 intermediate = {} MB)",
        t_dev.as_secs_f64() * 1000.0,
        w,
        h,
        planes,
        w * h * planes * 4 / 1_000_000
    );

    // f32 -> RGBA8, which is what actually gets cached.
    let t = Instant::now();
    let rgba = match &inter {
        Intermediate::ThreeColor(p) => {
            let flat = p.flatten();
            let mut out = vec![0u8; w * h * 4];
            for (px, chunk) in out
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(flat.as_chunks::<3>().0)
            {
                px[0] = (chunk[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                px[1] = (chunk[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                px[2] = (chunk[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                px[3] = 255;
            }
            out
        }
        _ => anyhow::bail!("unexpected intermediate for a CFA raw"),
    };
    let t_conv = t.elapsed();
    println!(
        "f32->rgba8:   {:>7.0} ms  ({} MB cached per frame)",
        t_conv.as_secs_f64() * 1000.0,
        rgba.len() / 1_000_000
    );

    let total = t_decode + t_dev + t_conv;
    println!(
        "TOTAL:        {:>7.0} ms/frame  =>  {:.1} frames/s on 1 thread",
        total.as_secs_f64() * 1000.0,
        1.0 / total.as_secs_f64()
    );
    Ok(())
}
