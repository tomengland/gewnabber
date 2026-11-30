use eframe::egui::{Color32, ColorImage};
use std::{io::Cursor, num::NonZeroU64, sync::Arc, time::Duration};

pub struct Animation {
    reader: gif::Decoder<Cursor<Arc<[u8]>>>,
    screen: gif_dispose::Screen,
}
impl Animation {
    pub fn new(bytes: Arc<[u8]>) -> Option<Self> {
        let mut options = gif::DecodeOptions::new();
        options.check_frame_consistency(true);
        options.set_memory_limit(gif::MemoryLimit::Bytes(NonZeroU64::new(2 * 1024 * 1024)?));
        let reader = options.read_info(Cursor::new(bytes)).ok()?;
        let pixels = usize::from(reader.width()) * usize::from(reader.height());
        if pixels == 0 || pixels > 512 * 1024 {
            return None;
        }
        let screen = gif_dispose::Screen::new_decoder(&reader);
        Some(Self { reader, screen })
    }
    pub fn frame(&mut self) -> Option<(ColorImage, Duration)> {
        let frame = self.reader.read_next_frame().ok()??;
        if frame.width == 0 || frame.height == 0 {
            return None;
        }
        let delay = Duration::from_millis((u64::from(frame.delay) * 10).max(70));
        self.screen.blit_frame(frame).ok()?;
        let src = self.screen.pixels_rgba();
        let w = src.width();
        let h = src.height();
        let scale = (768.0 / w as f32).min(480.0 / h as f32).min(1.);
        let size = [
            (w as f32 * scale).round().max(1.) as usize,
            (h as f32 * scale).round().max(1.) as usize,
        ];
        let mut pixels = Vec::with_capacity(size[0] * size[1]);
        for y in 0..size[1] {
            for x in 0..size[0] {
                let p = src.buf()[(y * h / size[1]) * src.stride() + x * w / size[0]];
                pixels.push(Color32::from_rgba_unmultiplied(p.r, p.g, p.b, p.a));
            }
        }
        Some((ColorImage::new(size, pixels), delay))
    }
}
