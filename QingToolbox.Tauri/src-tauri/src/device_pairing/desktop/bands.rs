// Independent baseline JPEG restart intervals. Each strip begins at a whole
// 8x8 MCU row (4:4:4). Unchanged strips reuse entropy data, not stale pixels.
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

#[derive(Default)]
pub(super) struct Bands {
    parts: Vec<Vec<u8>>,
}

fn strip(pixels: &[u8], width: u16, height: u16, interval: u16) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, 91);
    encoder.set_sampling_factor(SamplingFactor::F_1_1);
    encoder.set_restart_interval(interval);
    encoder
        .encode(pixels, width, height, ColorType::Bgra)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn header(bytes: &[u8]) -> Result<(usize, usize), String> {
    let mut pos = 2;
    let mut height = None;
    while let Some(chunk) = bytes.get(pos..pos + 4) {
        let len = u16::from_be_bytes([chunk[2], chunk[3]]) as usize;
        if chunk[0] != 255 || len < 2 || pos + 2 + len > bytes.len() {
            break;
        }
        if chunk[1] == 0xc0 && len >= 8 {
            height = Some(pos + 5);
        }
        pos += 2 + len;
        if chunk[1] == 0xda {
            return Ok((height.ok_or("JPEG 缺少尺寸")?, pos));
        }
    }
    Err("JPEG 头异常".into())
}

impl Bands {
    pub(super) fn encode(
        &mut self,
        pixels: &[u8],
        previous: &[u8],
        w: u16,
        h: u16,
    ) -> Result<Vec<u8>, String> {
        let rows = h.div_ceil(8).div_ceil(8);
        let interval = rows * w.div_ceil(8);
        let stride = usize::from(w) * 4;
        let chunk = usize::from(rows) * 8 * stride;
        let count = pixels.len().div_ceil(chunk);
        self.parts.resize_with(count, Vec::new);
        let mut changed = false;
        std::thread::scope(|scope| -> Result<(), String> {
            let mut jobs = Vec::new();
            for (i, (src, part)) in pixels.chunks(chunk).zip(&mut self.parts).enumerate() {
                let offset = i * chunk;
                if !part.is_empty() && previous.get(offset..offset + src.len()) == Some(src) {
                    continue;
                }
                changed = true;
                jobs.push(
                    std::thread::Builder::new()
                        .spawn_scoped(scope, move || -> Result<(), String> {
                            *part = strip(src, w, (src.len() / stride) as u16, interval)?;
                            Ok(())
                        })
                        .map_err(|e| e.to_string())?,
                );
            }
            for job in jobs {
                job.join().map_err(|_| "编码线程异常")??;
            }
            Ok(())
        })?;
        if !changed {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(self.parts.iter().map(Vec::len).sum());
        for (i, part) in self.parts.iter().enumerate() {
            let (height, start) = header(part)?;
            if i == 0 {
                out.extend_from_slice(&part[..start]);
                out[height..height + 2].copy_from_slice(&h.to_be_bytes());
            } else {
                out.extend_from_slice(&[255, 0xd0 + ((i - 1) % 8) as u8]);
            }
            out.extend_from_slice(&part[start..part.len() - 2]);
        }
        out.extend_from_slice(&[255, 217]);
        Ok(out)
    }
}

#[test]
fn matches_serial_encoder_after_partial_update() {
    for (w, h) in [(1u16, 1u16), (123, 97), (320, 180), (1920, 1080)] {
        let mut cache = Bands::default();
        let mut src: Vec<u8> = (0..usize::from(w) * usize::from(h) * 4)
            .map(|i| (i / 57) as u8)
            .collect();
        let interval = h.div_ceil(8).div_ceil(8) * w.div_ceil(8);
        assert_eq!(
            cache.encode(&src, &[], w, h).unwrap() == strip(&src, w, h, interval).unwrap(),
            true
        );
        assert!(cache.encode(&src, &src, w, h).unwrap().is_empty());
        let old = src.clone();
        src[0] ^= 255;
        assert!(cache.encode(&src, &old, w, h).unwrap() == strip(&src, w, h, interval).unwrap());
    }
}
