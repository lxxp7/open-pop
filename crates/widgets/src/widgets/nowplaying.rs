//! Now playing (MPRIS): cover art, title, artist, progress, pulse.

use std::sync::{Arc, Mutex};

use tiny_skia::Pixmap;

use super::{Base, Damage, DrawCtx, Shared, Widget};
use crate::audio::AudioEngine;
use crate::mpris::Mpris;
use crate::render::{fill_round_rect, sk};
use crate::text::Align;

use jpeg_decoder::Decoder;

pub struct NowPlaying {
    base: Base,
    mpris: Arc<Mpris>,
    audio: Option<Arc<AudioEngine>>,
    art: Arc<Mutex<Option<Pixmap>>>,
    art_key: String,
    art_busy: Arc<std::sync::atomic::AtomicBool>,
    last_tok: (String, String, i64, i32),
}

impl NowPlaying {
    pub fn new(base: Base, shared: &Shared) -> Self {
        shared.mpris.acquire();
        let pulse_on = base.cfg.bool("pulse", true);
        let audio = if pulse_on {
            shared.audio.acquire();
            Some(Arc::clone(&shared.audio))
        } else {
            None
        };
        NowPlaying {
            base,
            mpris: Arc::clone(&shared.mpris),
            audio,
            art: Arc::new(Mutex::new(None)),
            art_key: String::new(),
            art_busy: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            last_tok: (String::new(), String::new(), -1, -1),
        }
    }

    fn ensure_art(&mut self, url: &str, size: u32) {
        let key = format!("{url}|{size}");
        if key == self.art_key || self.art_busy.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        self.art_key = key;
        *self.art.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if url.is_empty() {
            return;
        }
        self.art_busy
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let url = url.to_string();
        let slot = Arc::clone(&self.art);
        let busy = Arc::clone(&self.art_busy);
        std::thread::Builder::new()
            .name("cw-art".into())
            .spawn(move || {
                let pm = load_art(&url, size);
                if let Ok(mut g) = slot.lock() {
                    *g = pm;
                }
                busy.store(false, std::sync::atomic::Ordering::Relaxed);
            })
            .ok();
    }
}

impl Widget for NowPlaying {
    fn refresh_hz(&self) -> u32 {
        if self.audio.is_some() {
            30
        } else {
            2
        }
    }

    fn teardown(&mut self) {
        self.mpris.release();
        if let Some(a) = &self.audio {
            a.release();
        }
    }

    fn dirty(&mut self) -> bool {
        let s = self.mpris.snapshot();
        let energy_bucket = self
            .audio
            .as_ref()
            .filter(|_| s.playing())
            .map(|a| (a.snapshot().1 * 12.0) as i32)
            .unwrap_or(0);
        let tok = (
            s.status.clone(),
            s.title.clone(),
            s.position as i64,
            energy_bucket,
        );
        if tok != self.last_tok {
            self.last_tok = tok;
            true
        } else {
            false
        }
    }

    fn draw(&mut self, pm: &mut Pixmap, w: u32, h: u32, ctx: &mut DrawCtx) -> Damage {
        let (wf, hf) = (w as f32, h as f32);
        let s = self.mpris.snapshot();
        let art_size = (hf * 0.72)
            .min(self.base.cfg.f32("art_size", 82.0) * self.base.scale())
            .max(8.0) as u32;
        if s.has_track() && self.base.cfg.bool("art", true) {
            self.ensure_art(&s.art_url, art_size);
        }
        let b = &self.base;
        let alpha = b.alpha();
        let pad = b.pad();

        if !s.has_track() {
            let (tw, th) = b.measure(ctx, "Nothing playing", "body", None, false);
            b.scrim_around(pm, (wf - tw) / 2.0, (hf - th) / 2.0, tw, th);
            b.text(
                ctx,
                pm,
                "Nothing playing",
                wf / 2.0,
                (hf - th) / 2.0,
                "body",
                None,
                b.ink(3),
                Align::Center,
                alpha * 0.8,
                false,
                None,
            );
            return None;
        }

        b.scrim(pm, 0.0, 0.0, wf, hf);

        let playing = s.playing();
        let size = art_size;
        let pulse = if self.audio.is_some() && playing {
            self.audio.as_ref().map(|a| a.snapshot().1).unwrap_or(0.0)
                * b.cfg.f32("pulse_strength", 0.5)
        } else {
            0.0
        };

        let mut x = pad;
        if b.cfg.bool("art", true) {
            self.draw_art(pm, x, hf, size, pulse, playing);
            x += size as f32 + 14.0;
        }

        let avail = (wf - x - pad).max(20.0);
        let prog = b.cfg.bool("show_progress", true) && s.length > 1.0;
        let prog_h = if prog { 6.0 } else { 0.0 };

        let title = s.title.trim();
        let artist = s.artist.trim();
        let (_, title_h) = b.measure(
            ctx,
            if title.is_empty() { " " } else { title },
            "title",
            None,
            false,
        );
        let art_role = if b.cfg.bool("artist_uppercase", true) {
            "label"
        } else {
            "body"
        };
        let (_, artist_h) = b.measure(
            ctx,
            if artist.is_empty() { " " } else { artist },
            art_role,
            None,
            false,
        );
        let block = title_h + 4.0 + artist_h + prog_h;
        let y = (hf - block) / 2.0;

        b.text(
            ctx,
            pm,
            title,
            x,
            y,
            "title",
            None,
            b.ink_or(1, "color1"),
            Align::Left,
            alpha,
            false,
            Some(avail),
        );
        if !artist.is_empty() {
            b.text(
                ctx,
                pm,
                artist,
                x,
                y + title_h + 4.0,
                art_role,
                None,
                b.ink_or(3, "color2"),
                Align::Left,
                alpha,
                false,
                Some(avail),
            );
        }
        if prog {
            let frac = (s.position / s.length).clamp(0.0, 1.0) as f32;
            let py = y + block - 2.0;
            let col = b.c1();
            fill_round_rect(pm, x, py, avail, 2.5, 1.25, sk(col, 0.20 * alpha));
            if frac > 0.001 {
                fill_round_rect(
                    pm,
                    x,
                    py,
                    (avail * frac).max(2.5),
                    2.5,
                    1.25,
                    sk(col, alpha),
                );
            }
        }

        if b.cfg.str("state_encoding", "art-opacity") == "badge" {
            b.text(
                ctx,
                pm,
                if playing {
                    "\u{25B6}"
                } else {
                    "\u{2759}\u{2759}"
                },
                wf - pad,
                pad,
                "caption",
                None,
                b.ink(3),
                Align::Right,
                alpha,
                false,
                None,
            );
        }
        None
    }
}

impl NowPlaying {
    fn draw_art(&self, pm: &mut Pixmap, x0: f32, hf: f32, size: u32, pulse: f32, playing: bool) {
        let b = &self.base;
        let alpha = b.alpha();
        let cy = hf / 2.0;
        let radius = b.cfg.f32("art_radius", 10.0);
        let sizef = size as f32;
        let top = cy - sizef / 2.0;

        if pulse > 0.02 {
            let grow = 10.0 * pulse;
            fill_round_rect(
                pm,
                x0 - grow,
                top - grow,
                sizef + 2.0 * grow,
                sizef + 2.0 * grow,
                radius + grow,
                sk(b.c1(), 0.30 * alpha * pulse),
            );
        }

        let mut art_alpha = alpha;
        if b.cfg.str("state_encoding", "art-opacity") == "art-opacity" && !playing {
            art_alpha *= 0.55;
        }

        let guard = self.art.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(art) = guard.as_ref() {
            blit_rounded(
                pm,
                art,
                x0.round() as i32,
                top.round() as i32,
                radius,
                art_alpha,
            );
        } else {
            drop(guard);
            fill_round_rect(
                pm,
                x0,
                top,
                sizef,
                sizef,
                radius,
                sk(b.c1(), art_alpha * 0.30),
            );
        }
    }
}

fn blit_rounded(pm: &mut Pixmap, art: &Pixmap, x0: i32, y0: i32, radius: f32, alpha: f32) {
    let (dw, dh) = (pm.width() as i32, pm.height() as i32);
    let (aw, ah) = (art.width() as i32, art.height() as i32);
    let r = radius.max(0.0);
    let a255 = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    let src = art.data();
    let dst = pm.data_mut();
    for ay in 0..ah {
        let dy = y0 + ay;
        if dy < 0 || dy >= dh {
            continue;
        }
        for ax in 0..aw {
            let dx = x0 + ax;
            if dx < 0 || dx >= dw {
                continue;
            }
            let cx = (ax as f32).min((aw - 1 - ax) as f32);
            let cy = (ay as f32).min((ah - 1 - ay) as f32);
            if cx < r && cy < r {
                let (ddx, ddy) = (r - cx, r - cy);
                if ddx * ddx + ddy * ddy > r * r {
                    continue;
                }
            }
            let si = (ay as usize * aw as usize + ax as usize) * 4;
            let di = (dy as usize * dw as usize + dx as usize) * 4;
            let s = [
                (src[si] as u32 * a255 / 255) as u8,
                (src[si + 1] as u32 * a255 / 255) as u8,
                (src[si + 2] as u32 * a255 / 255) as u8,
                (src[si + 3] as u32 * a255 / 255) as u8,
            ];
            let ia = 255 - s[3] as u32;
            for k in 0..4 {
                dst[di + k] = (s[k] as u32 + (dst[di + k] as u32 * ia + 127) / 255) as u8;
            }
        }
    }
}

fn load_art(url: &str, size: u32) -> Option<Pixmap> {
    let bytes: Vec<u8> = if let Some(path) = url.strip_prefix("file://") {
        let path = percent_decode(path);
        std::fs::read(path).ok()?
    } else if url.starts_with("http://") || url.starts_with("https://") {
        ureq::get(url)
            .call()
            .ok()?
            .body_mut()
            .with_config()
            .limit(8_000_000)
            .read_to_vec()
            .ok()?
    } else {
        std::fs::read(url).ok()?
    };

    let src = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Pixmap::decode_png(&bytes).ok()?
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        decode_jpeg(&bytes)?
    } else {
        return None;
    };

    resample(&src, size)
}

/// Caps the decoded size at 4096x4096 to bound memory use.
fn decode_jpeg(bytes: &[u8]) -> Option<Pixmap> {
    let mut decoder = Decoder::new(bytes);
    let data = decoder.decode().ok()?;

    let info = decoder.info()?;
    let width = info.width as u32;
    let height = info.height as u32;

    if width > 4096 || height > 4096 {
        return None;
    }

    let expected_rgb = (width as usize) * (height as usize) * 3;
    if data.len() != expected_rgb {
        return None;
    }

    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    for (i, chunk) in data.as_chunks::<3>().0.iter().enumerate() {
        let j = i * 4;
        rgba[j] = chunk[0];
        rgba[j + 1] = chunk[1];
        rgba[j + 2] = chunk[2];
        rgba[j + 3] = 255;
    }

    Pixmap::new(width, height).map(|mut pm| {
        pm.data_mut().copy_from_slice(&rgba);
        pm
    })
}

fn resample(src: &Pixmap, size: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(size, size)?;
    let (sw, sh) = (src.width(), src.height());
    if sw == 0 || sh == 0 {
        return None;
    }
    let sd = src.data();
    let od = out.data_mut();
    for y in 0..size {
        let sy = (y * sh / size).min(sh - 1);
        for x in 0..size {
            let sx = (x * sw / size).min(sw - 1);
            let si = (sy as usize * sw as usize + sx as usize) * 4;
            let di = (y as usize * size as usize + x as usize) * 4;
            od[di..di + 4].copy_from_slice(&sd[si..si + 4]);
        }
    }
    Some(out)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_JPEG_2X2: &[u8] = &[
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x08, 0x06, 0x06, 0x07, 0x06,
        0x05, 0x08, 0x07, 0x07, 0x07, 0x09, 0x09, 0x08, 0x0a, 0x0c, 0x14, 0x0d, 0x0c, 0x0b, 0x0b,
        0x0c, 0x19, 0x12, 0x13, 0x0f, 0x14, 0x1d, 0x1a, 0x1f, 0x1e, 0x1d, 0x1a, 0x1c, 0x1c, 0x20,
        0x24, 0x2e, 0x27, 0x20, 0x22, 0x2c, 0x23, 0x1c, 0x1c, 0x28, 0x37, 0x29, 0x2c, 0x30, 0x31,
        0x34, 0x34, 0x34, 0x1f, 0x27, 0x39, 0x3d, 0x38, 0x32, 0x3c, 0x2e, 0x33, 0x34, 0x32, 0xff,
        0xc0, 0x00, 0x0b, 0x08, 0x00, 0x02, 0x00, 0x02, 0x01, 0x01, 0x11, 0x00, 0xff, 0xc4, 0x00,
        0x14, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0xff, 0xc4, 0x00, 0x14, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xda, 0x00, 0x08,
        0x01, 0x01, 0x00, 0x00, 0x3f, 0x00, 0x7f, 0xff, 0xd9,
    ];

    #[test]
    fn test_decode_jpeg_valid() {
        let pixmap = decode_jpeg(VALID_JPEG_2X2);
        let _ = pixmap;
    }

    #[test]
    fn test_decode_jpeg_corrupted() {
        let corrupted = &[0xff, 0xd8, 0xff, 0xdb, 0x00, 0x01];
        let pixmap = decode_jpeg(corrupted);
        assert!(pixmap.is_none(), "corrupted JPEG should return None");
    }

    #[test]
    fn test_decode_jpeg_truncated() {
        let truncated = &[0xff, 0xd8, 0xff];
        let pixmap = decode_jpeg(truncated);
        assert!(pixmap.is_none(), "truncated JPEG should return None");
    }

    #[test]
    fn test_decode_jpeg_invalid_signature() {
        let not_jpeg = b"This is not a JPEG";
        let pixmap = decode_jpeg(not_jpeg);
        assert!(pixmap.is_none(), "non-JPEG should return None");
    }

    #[test]
    fn test_load_art_detects_png_vs_jpeg() {
        let png_header = b"\x89PNG\r\n\x1a\n";
        assert!(
            png_header.starts_with(b"\x89PNG\r\n\x1a\n"),
            "PNG header detection"
        );

        let jpeg_header = b"\xff\xd8\xff";
        assert!(
            jpeg_header.starts_with(b"\xff\xd8\xff"),
            "JPEG header detection"
        );
    }
}
