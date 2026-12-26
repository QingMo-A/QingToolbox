//! Cached native glyphs/materials, with live DXGI/D3D11 glass presentation.
#![cfg(windows)]
use crate::{
    activity::ActivityState,
    overlay::{Bounds, IslandModel, IslandState},
    settings::{Settings, SurfaceStyle},
};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{POINT, RECT, SIZE},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA},
};

include!("satellite.rs");
mod transfer;

/// Legacy CPU reference cadence, retained for synthetic material tests only.
///
/// A full composited desktop sample is relatively expensive and can briefly
/// disturb the hardware cursor plane on some drivers when requested at frame
/// rate. The foreground (text, pointer highlight and shape animation) still
/// renders at display cadence from a cached backdrop; only the desktop sample
/// is throttled here.
fn background_interval(material: SurfaceStyle, still: u32) -> Duration {
    match material {
        // Frost is deliberately diffuse, so a 10 Hz changing backdrop and a
        // 4 Hz settled backdrop remain visually continuous.
        SurfaceStyle::Frosted if still >= 5 => Duration::from_millis(250),
        SurfaceStyle::Frosted => Duration::from_millis(100),
        // Liquid keeps more of the source image and therefore receives a
        // slightly fresher sample. Pointer-driven light/refraction remains
        // smooth because it does not wait for another capture.
        SurfaceStyle::Liquid if still >= 8 => Duration::from_millis(200),
        SurfaceStyle::Liquid => Duration::from_millis(66),
        _ => Duration::from_millis(250),
    }
}

/// The glass must see the actual composited scene, including translucent and
/// layered application windows. `SRCCOPY` alone silently drops those windows
/// and leaves wallpaper/older pixels under the capsule. The island itself is
/// excluded with `WDA_EXCLUDEFROMCAPTURE`, while the bounded cadence above
/// prevents this path from becoming a frame-rate capture loop.
#[cfg(test)]
const DESKTOP_COPY_ROP: u32 = SRCCOPY | CAPTUREBLT;

#[derive(Default)]
pub struct Renderer {
    pub(crate) transfer:Option<crate::file_drop::Face>,
    pub music_step: u64,
    pub media_alpha: Option<u8>,
    pub media_elapsed: f64,
    pub fold: f64,
    badge: Option<Badge>,
    font_selection: crate::host_font::Selection,
    font_registration: crate::host_font::Registration,
    gpu: Option<crate::gpu_glass::Glass>,
    gpu_retry: Option<Instant>,
    backdrop: Option<Backdrop>,
    /// The pointer in island-local pixels while it hovers liquid glass.
    pub pointer: Option<(f64, f64)>,
    /// The text layer of the last frame and what it was drawn from. A frame
    /// whose words, size and ink did not change reuses it instead of asking
    /// GDI to lay the text out again.
    ink: Option<(String, Vec<u32>)>,
    /// Everything the last presented frame depended on; an identical frame
    /// is skipped before any pixel is touched.
    last_frame: Option<String>,

    halo: Option<Surface>,
    halo_frame: Option<(Bounds, u32, u64, bool, f64, Option<crate::settings::Marquee>)>,
    /// Bumped whenever the processed backdrop changes.
    generation: u64,
    /// Consecutive desktop samples identical to the one before: a still
    /// desktop is polled less often.
    still: u32,
    last_pixels: Vec<u32>,
    last_bounds: Option<Bounds>,
    pub samples: u64,
    pub sample_micros: u64,
}
struct Backdrop {
    /// Which glass this sample was processed for, and its blur.
    kind: SurfaceStyle,
    blur: usize,
    region: Bounds,
    output: Bounds,
    width: usize,
    height: usize,
    raw: Vec<u32>,
    /// The face: the processed sample, possibly at a lower resolution than
    /// `raw` (liquid glass softens its face at half resolution).
    blurred: Vec<u32>,
    face_width: usize,
    face_height: usize,
    /// Liquid glass only: the untouched sample its rim refracts, at the
    /// sample's own resolution. The face reads `blurred`.
    sharp: Vec<u32>,
    /// Mean brightness under the island; liquid glass picks its ink from it.
    mean_luma: f64,
    sampled: Instant,
}
impl Drop for Backdrop {
    fn drop(&mut self) {
        self.raw.fill(0);
        self.blurred.fill(0);
        self.sharp.fill(0);
    }
}
impl Renderer {
    pub fn follow_desktop(&mut self,parent:&Self,window:&crate::win32::IslandWindow,b:Bounds){
        if !window.material().samples_backdrop(){return}
        if let Some(source)=parent.gpu.as_ref().filter(|g|g.matches_output(b)){
            if !self.gpu.as_mut().is_some_and(|g|g.follow(source)){
                self.gpu=unsafe{source.companion(window.handle(),b)};
                if let Some(g)=self.gpu.as_mut(){g.follow(source);}
            }
        }
    }
    pub fn clear(&mut self) {
        self.gpu = None;
        self.gpu_retry = None;
        self.backdrop = None;
        self.ink = None;
        self.last_frame = None;
        self.still = 0;

        self.halo_frame = None;
        self.halo = None;
        self.last_pixels.fill(0);
        self.last_pixels.clear();
        self.last_bounds = None;
    }
    pub fn until_refresh(&self) -> Duration {
        if let Some(gpu) = self.gpu.as_ref() {
            return gpu.until_refresh();
        }
        if let Some(retry) = self.gpu_retry {
            return retry.saturating_duration_since(Instant::now());
        }
        self.backdrop
            .as_ref()
            .map(|b| background_interval(b.kind, self.still).saturating_sub(b.sampled.elapsed()))
            .unwrap_or_default()
    }
    pub fn invalidate_capture(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.invalidate_capture();
        }
    }
    pub fn backend(&self) -> &'static str {
        if self.gpu.is_some() {
            "dxgi-d3d11-directcomposition"
        } else {
            "layered-window"
        }
    }
    pub fn pending_retry(&self) -> bool {
        self.gpu_retry.is_some()
    }
    /// Sample (or keep) the desktop under `cover`: the island's current
    /// bounds, or, during a change of shape, everything it will pass through,
    /// so an animation never waits on a capture per frame.
    #[cfg(test)]
    unsafe fn background(
        &mut self,
        cover: Bounds,
        scale: f64,
        material: SurfaceStyle,
        frost_blur: u32,
    ) -> Result<(), String> {
        let bounds = cover;
        let blur = if material == SurfaceStyle::Liquid {
            liquid_radius(scale)
        } else {
            frost_radius(frost_blur, scale)
        };
        let started = Instant::now();
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };
        // Sample past the island: frosted glass blurs ~28 logical pixels of
        // surroundings into its edge, liquid glass lenses content from just
        // beyond its rim. Either way the edge must see real desktop.
        let liquid = material == SurfaceStyle::Liquid;
        let pad = ((if liquid { 24.0 } else { 48.0 }) * scale)
            .round()
            .clamp(12.0, 160.0) as i32;
        // Frosted works at half resolution (it is about to be blurred anyway);
        // liquid glass keeps every pixel, because it shows the desktop sharp.
        let factor = if liquid { 1 } else { 2 };
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let x = bounds.x.saturating_sub(pad).max(vx);
        let y = bounds.y.saturating_sub(pad).max(vy);
        let right = bounds
            .x
            .saturating_add(bounds.width)
            .saturating_add(pad)
            .min(vx.saturating_add(GetSystemMetrics(SM_CXVIRTUALSCREEN)));
        let bottom = bounds
            .y
            .saturating_add(bounds.height)
            .saturating_add(pad)
            .min(vy.saturating_add(GetSystemMetrics(SM_CYVIRTUALSCREEN)));
        let region = Bounds {
            x,
            y,
            width: right - x,
            height: bottom - y,
        };
        let interval = background_interval(material, self.still);
        if self.backdrop.as_ref().is_some_and(|b| {
            b.kind == material
                && b.blur == blur
                && b.sampled.elapsed() < interval
                && b.region.x <= region.x
                && b.region.y <= region.y
                && b.region.x + b.region.width >= region.x + region.width
                && b.region.y + b.region.height >= region.y + region.height
        }) {
            return Ok(());
        }
        if region.is_empty() {
            return Err("玻璃背景不在可采样的屏幕范围内".into());
        }
        let width = (region.width + factor - 1) / factor;
        let height = (region.height + factor - 1) / factor;
        if (width as usize)
            .checked_mul(height as usize)
            .map_or(true, |n| n > crate::blur::MAX_PIXELS)
        {
            return Err("玻璃材质区域超过安全尺寸限制".into());
        }
        let sample = Surface::new(width, height)?;
        let desktop = GetDC(std::ptr::null_mut());
        if desktop.is_null() {
            return Err("当前桌面不可采样，已回退半透明".into());
        }
        SetStretchBltMode(sample.dc, HALFTONE);
        SetBrushOrgEx(sample.dc, 0, 0, std::ptr::null_mut());
        let copied = StretchBlt(
            sample.dc,
            0,
            0,
            width,
            height,
            desktop,
            region.x,
            region.y,
            region.width,
            region.height,
            DESKTOP_COPY_ROP,
        );
        ReleaseDC(std::ptr::null_mut(), desktop);
        if copied == 0 {
            return Err("背景采样失败，已回退半透明".into());
        }
        GdiFlush();
        let raw = std::slice::from_raw_parts(sample.pixels, (width * height) as usize)
            .iter()
            .map(|p| p & 0xFFFFFF)
            .collect::<Vec<_>>();
        if let Some(previous) = self
            .backdrop
            .as_mut()
            .filter(|b| b.kind == material && b.blur == blur && b.region == region && b.raw == raw)
        {
            // Nothing behind the island moved: keep everything, poll slower.
            previous.sampled = Instant::now();
            self.still = self.still.saturating_add(1);
            self.samples += 1;
            self.sample_micros = started.elapsed().as_micros() as u64;
            return Ok(());
        }
        self.still = 0;
        self.generation = self.generation.wrapping_add(1);
        let processed = process(&raw, width as usize, height as usize, blur, material)?;
        self.samples += 1;
        self.sample_micros = started.elapsed().as_micros() as u64;
        let mut backdrop = Backdrop::new(
            material,
            region,
            bounds,
            width as usize,
            height as usize,
            raw,
            processed,
        );
        backdrop.blur = blur;
        self.backdrop = Some(backdrop);
        Ok(())
    }
    /// Mean brightness of the sampled desktop under the island, if sampled.
    fn backdrop_luma(&self) -> Option<f64> {
        self.backdrop.as_ref().map(|b| b.mean_luma)
    }
    /// The processed backdrop at a continuous screen position (pixel centres
    /// sit at +0.5), bilinearly filtered: half-resolution frost never shows
    /// blocks, and lensed liquid glass bends the desktop smoothly.
    fn sample(&self, sx: f64, sy: f64) -> Option<u32> {
        self.sample_from(sx, sy, false)
    }
    /// The liquid rim's crisp sample; falls back to the soft one.
    fn sample_sharp(&self, sx: f64, sy: f64) -> Option<u32> {
        self.sample_from(sx, sy, true)
    }
    fn sample_from(&self, sx: f64, sy: f64, sharp: bool) -> Option<u32> {
        CpuSample(self.backdrop.as_ref()).sample_from(sx, sy, sharp)
    }
}
/// CPU material workers may borrow the old synthetic backdrop, never COM
/// objects or the D3D immediate context. Keep that boundary explicit.
struct CpuSample<'a>(Option<&'a Backdrop>);
impl CpuSample<'_> {
    fn sample(&self, sx: f64, sy: f64) -> Option<u32> {
        self.sample_from(sx, sy, false)
    }
    fn sample_sharp(&self, sx: f64, sy: f64) -> Option<u32> {
        self.sample_from(sx, sy, true)
    }
    fn sample_from(&self, sx: f64, sy: f64, sharp: bool) -> Option<u32> {
        let b = self.0?;
        let (source, width, height) = if sharp && !b.sharp.is_empty() {
            (&b.sharp, b.width, b.height)
        } else {
            (&b.blurred, b.face_width, b.face_height)
        };
        let fx = (sx - b.region.x as f64) * width as f64 / b.region.width as f64 - 0.5;
        let fy = (sy - b.region.y as f64) * height as f64 / b.region.height as f64 - 0.5;
        let fx = fx.clamp(0.0, (width - 1) as f64);
        let fy = fy.clamp(0.0, (height - 1) as f64);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
        let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
        let at = |x: usize, y: usize| source[y * width + x];
        let top = mix(at(x0, y0), at(x1, y0), tx);
        let bottom = mix(at(x0, y1), at(x1, y1), tx);
        Some(mix(top, bottom, ty))
    }
}
impl Drop for Renderer {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Backdrop {
    fn new(
        kind: SurfaceStyle,
        region: Bounds,
        output: Bounds,
        width: usize,
        height: usize,
        raw: Vec<u32>,
        processed: Processed,
    ) -> Self {
        let Processed {
            face: blurred,
            face_size: (face_width, face_height),
            rim: sharp,
        } = processed;
        // Average over the part of the sample the island actually covers.
        let (mut total, mut count) = (0.0, 0.0);
        for y in 0..face_height {
            for x in 0..face_width {
                let sx =
                    region.x as f64 + (x as f64 + 0.5) * region.width as f64 / face_width as f64;
                let sy =
                    region.y as f64 + (y as f64 + 0.5) * region.height as f64 / face_height as f64;
                if sx >= output.x as f64
                    && sx < (output.x + output.width) as f64
                    && sy >= output.y as f64
                    && sy < (output.y + output.height) as f64
                {
                    total += luma(blurred[y * face_width + x]);
                    count += 1.0;
                }
            }
        }
        Self {
            kind,
            blur: 0,
            region,
            output,
            width,
            height,
            raw,
            blurred,
            face_width,
            face_height,
            sharp,
            mean_luma: if count > 0.0 { total / count } else { 128.0 },
            sampled: Instant::now(),
        }
    }
}

/// Prepare a desktop sample for its glass, as (face, rim) buffers.
///
/// Frosted: flat, hazy, soft. The user's blur (6 logical px by default, so
/// window titles behind stay recognisable), a little vibrancy (1.2) and a 4%
/// lift. No rim buffer, no highlights.
///
/// Liquid: like Apple's regular Liquid Glass, the face is only lightly
/// softened (~3 logical px) so shapes and colours stay legible behind it,
/// while the rim refracts the untouched sample and stays crisp.
/// A processed sample: the face (at `face_size`) and, for liquid glass, the
/// rim copy at the sample's own size.
struct Processed {
    face: Vec<u32>,
    face_size: (usize, usize),
    rim: Vec<u32>,
}

/// Average 2×2 blocks: half the resolution, a quarter of the pixels.
fn halve(raw: &[u32], width: usize, height: usize) -> (Vec<u32>, usize, usize) {
    let (w, h) = (width.div_ceil(2), height.div_ceil(2));
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            let mut n = 0;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = (x * 2 + dx, y * 2 + dy);
                if sx < width && sy < height {
                    let p = raw[sy * width + sx];
                    sum[0] += p & 255;
                    sum[1] += (p >> 8) & 255;
                    sum[2] += (p >> 16) & 255;
                    n += 1;
                }
            }
            out.push((sum[0] / n) | ((sum[1] / n) << 8) | ((sum[2] / n) << 16));
        }
    }
    (out, w, h)
}

fn process(
    raw: &[u32],
    width: usize,
    height: usize,
    radius: usize,
    material: SurfaceStyle,
) -> Result<Processed, String> {
    let vivid = |mut pixels: Vec<u32>, amount: f64| {
        for pixel in pixels.iter_mut() {
            *pixel = saturate(*pixel, amount);
        }
        pixels
    };
    if material == SurfaceStyle::Liquid {
        // `radius` is the face's softening in sample pixels. The face is
        // about to be softened anyway, so it is blurred at half resolution
        // (a quarter of the work); the rim keeps the sample as captured.
        let (half, hw, hh) = halve(raw, width, height);
        let face = crate::blur::gaussian(&half, hw, hh, radius.div_ceil(2).max(1))
            .map_err(str::to_string)?;
        return Ok(Processed {
            face: vivid(face, 1.15),
            face_size: (hw, hh),
            rim: vivid(raw.to_vec(), 1.15),
        });
    }
    let face = if radius == 0 {
        raw.to_vec()
    } else {
        crate::blur::gaussian(raw, width, height, radius).map_err(str::to_string)?
    };
    let mut face = vivid(face, 1.2);
    for pixel in face.iter_mut() {
        *pixel = mix(*pixel, 0xFFFFFF, 0.04);
    }
    Ok(Processed {
        face,
        face_size: (width, height),
        rim: Vec::new(),
    })
}

/// The blur radius in sample pixels: frosted samples at half resolution and
/// uses the user's radius; liquid samples at full resolution and softens
/// its face by about 3 logical pixels.
fn frost_radius(frost_blur: u32, scale: f64) -> usize {
    (frost_blur as f64 * scale / 2.0).round().clamp(0.0, 32.0) as usize
}
fn liquid_radius(scale: f64) -> usize {
    (3.0 * scale).round().clamp(1.0, 8.0) as usize
}

/// Compress a colour's brightness to the side its ink needs, keeping hue:
/// highs fold down under light ink, lows fold up under dark ink. This is
/// what keeps text on clear glass legible over any mix of desktop.
fn legible(color: u32, light_glass: bool) -> u32 {
    let l = luma(color);
    let target = if light_glass {
        if l < 176.0 {
            176.0 - (176.0 - l) * 0.22
        } else {
            l
        }
    } else if l > 92.0 {
        92.0 + (l - 92.0) * 0.22
    } else {
        l
    };
    let shift_by = target - l;
    let mut result = 0;
    for shift in [0, 8, 16] {
        let channel = ((color >> shift) & 255) as f64;
        result |= ((channel + shift_by).round().clamp(0.0, 255.0) as u32) << shift;
    }
    result
}

/// The tint frosted glass lays over its blur: the strength floor (35%) is
/// untinted frost, so what is behind stays visible; the top a 75% veil.
fn frosted_tint(opacity: f64) -> f64 {
    ((opacity - 0.35) / 0.65).clamp(0.0, 1.0) * 0.75
}

/// The tint liquid glass lays over the desktop, from the shared strength
/// setting: its 35% floor is clear glass, its 100% top a 55% veil of colour.
fn liquid_tint(opacity: f64) -> f64 {
    ((opacity - 0.35) / 0.65).clamp(0.0, 1.0) * 0.55
}

/// Whether liquid glass reads as light (dark ink) over this desktop. Like
/// Apple's glass it adapts to what is behind it rather than to a fixed theme.
fn liquid_is_light(backdrop_luma: f64, tint_luma: f64, tint: f64) -> bool {
    backdrop_luma * (1.0 - tint) + tint_luma * tint > 140.0
}

/// The outward unit normal of the rounded rectangle nearest a point, for
/// lensing and edge light. Straight sides point straight out; corners radial.
fn outward_normal(px: f64, py: f64, w: f64, h: f64, radius: f64) -> (f64, f64) {
    let (dx, dy) = (px - w / 2.0, py - h / 2.0);
    let qx = dx.abs() - (w / 2.0 - radius);
    let qy = dy.abs() - (h / 2.0 - radius);
    let (sx, sy) = (
        if dx < 0.0 { -1.0 } else { 1.0 },
        if dy < 0.0 { -1.0 } else { 1.0 },
    );
    if qx > 0.0 && qy > 0.0 {
        let length = qx.hypot(qy).max(1e-6);
        (sx * qx / length, sy * qy / length)
    } else if qx > qy {
        (sx, 0.0)
    } else {
        (0.0, sy)
    }
}

// Oversample only the glyph mask. Scratch is shared across runs on the
// overlay thread, never across threads or with the desktop capture.
const TEXT_SCALE: i32 = 3;
thread_local! {
    static GLYPHS: std::cell::RefCell<Option<Surface>> = const { std::cell::RefCell::new(None) };
}

struct Surface {
    font_family: String,
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u32,
    width: i32,
    height: i32,
}
impl Surface {
    unsafe fn new(width: i32, height: i32) -> Result<Self, String> {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return Err("could not create drawing context".into());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            dc,
            &info,
            DIB_RGB_COLORS,
            &mut pixels,
            std::ptr::null_mut(),
            0,
        );
        if bitmap.is_null() || pixels.is_null() {
            DeleteDC(dc);
            return Err("could not allocate drawing surface".into());
        }
        let previous = SelectObject(dc, bitmap);
        Ok(Self {
            font_family: "Segoe UI Variable".into(),
            dc,
            bitmap,
            previous,
            pixels: pixels.cast(),
            width,
            height,
        })
    }
    unsafe fn label(&self, text: &str, rect: RECT, font_size: f64, bold: bool, color: u32) {
        self.text(
            text,
            rect,
            font_size,
            bold,
            color,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
    #[cfg(test)]
    unsafe fn paragraph(&self, text: &str, rect: RECT, font_size: f64, color: u32) {
        self.text(
            text,
            rect,
            font_size,
            false,
            color,
            DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
    unsafe fn text(
        &self,
        text: &str,
        rect: RECT,
        font_size: f64,
        bold: bool,
        color: u32,
        flags: u32,
    ) {
        self.styled_text(
            text,
            rect,
            font_size,
            crate::rich_text::Style {
                bold,
                ..Default::default()
            },
            color,
            flags,
        );
    }
    unsafe fn styled_text(
        &self,
        text: &str,
        rect: RECT,
        font_size: f64,
        style: crate::rich_text::Style,
        color: u32,
        flags: u32,
    ) {
        // DrawTextW requires a readable text buffer even for an empty string.
        // An empty Vec's as_ptr() is only a Rust dangling sentinel, not a valid
        // Windows string. Empty/temporarily clipped content needs no GDI call.
        if text.is_empty() || rect.right <= rect.left || rect.bottom <= rect.top {
            return;
        }
        let k = TEXT_SCALE;
        let (x0,y0) = (rect.left.max(0),rect.top.max(0));
        let (x1,y1) = (rect.right.min(self.width),rect.bottom.min(self.height));
        if x1 <= x0 || y1 <= y0 { return; }
        let (w,h) = ((x1-x0)*k,(y1-y0)*k);
        GLYPHS.with(|cell| {
            let mut cached = cell.borrow_mut();
            if cached.as_ref().map_or(true, |s| s.width < w || s.height < h) {
                let Ok(next) = Surface::new(w,h) else { return };
                *cached = Some(next);
            }
            let mask = cached.as_ref().unwrap();
            let Some(_font) = Font::styled(mask.dc, font_size*k as f64, style, &self.font_family) else { return };
            mask.bar(RECT {left:0,top:0,right:w,bottom:h},0);
            SetBkMode(mask.dc, TRANSPARENT as i32);
            SetTextColor(mask.dc, color);
            let text = windows_text_buffer(text);
            let mut area = RECT {
                left: (rect.left-x0)*k, top: (rect.top-y0)*k,
                right: (rect.right-x0)*k, bottom: (rect.bottom-y0)*k,
            };
            DrawTextW(mask.dc,text.as_ptr(),(text.len()-1) as i32,&mut area,flags);
            GdiFlush();
            let src = std::slice::from_raw_parts(mask.pixels,(mask.width*mask.height) as usize);
            let dst = std::slice::from_raw_parts_mut(self.pixels,(self.width*self.height) as usize);
            for y in y0..y1 {
                for x in x0..x1 {
                    let mut sum=0;
                    for dy in 0..k {
                        let start=(((y-y0)*k+dy)*mask.width+(x-x0)*k) as usize;
                        for pixel in &src[start..start+k as usize] { sum += pixel & 255; }
                    }
                    let samples=(k*k) as u32;
                    let gray=(sum+samples/2)/samples;
                    dst[(y*self.width+x) as usize]=gray*0x010101;
                }
            }
        });
    }
    /// The pixel size `text` would occupy, wrapped to `width` when `flags`
    /// asks for word breaks. Nothing is drawn.
    unsafe fn measure(
        &self,
        text: &str,
        width: i32,
        font_size: f64,
        bold: bool,
        flags: u32,
    ) -> (i32, i32) {
        self.styled_measure(
            text,
            width,
            font_size,
            crate::rich_text::Style {
                bold,
                ..Default::default()
            },
            flags,
        )
    }
    unsafe fn styled_measure(
        &self,
        text: &str,
        width: i32,
        font_size: f64,
        style: crate::rich_text::Style,
        flags: u32,
    ) -> (i32, i32) {
        if text.is_empty() || width <= 0 {
            return (0, 0);
        }
        let Some(font) = Font::styled(self.dc, font_size * TEXT_SCALE as f64, style, &self.font_family) else {
            return (0, 0);
        };
        let text = windows_text_buffer(text);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: width.saturating_mul(TEXT_SCALE),
            bottom: 0,
        };
        DrawTextW(
            self.dc,
            text.as_ptr(),
            (text.len() - 1) as i32,
            &mut rect,
            flags | DT_CALCRECT | DT_NOPREFIX,
        );
        drop(font);
        let logical = |size: i32| (size + TEXT_SCALE - 1) / TEXT_SCALE;
        (logical(rect.right - rect.left), logical(rect.bottom - rect.top))
    }
    unsafe fn bar(&self, rect: RECT, color: u32) {
        let brush = CreateSolidBrush(color);
        FillRect(self.dc, &rect, brush);
        DeleteObject(brush);
    }
}

/// A GDI font selected into a DC for one call, restored and freed on drop.
///
/// Emphasis uses the Semibold face: GDI maps a 600 weight inside "Segoe UI" to
/// its Bold face, which reads heavy at 12 px on a 32 px capsule.
struct Font {
    dc: HDC,
    font: HFONT,
    old: HGDIOBJ,
}
impl Font {
    unsafe fn select(dc: HDC, font_size: f64, strong: bool, family: &str) -> Option<Self> {
        Self::styled(
            dc,
            font_size,
            crate::rich_text::Style {
                bold: strong,
                ..Default::default()
            },
            family,
        )
    }
    unsafe fn styled(
        dc: HDC,
        font_size: f64,
        style: crate::rich_text::Style,
        family: &str,
    ) -> Option<Self> {
        if !font_size.is_finite() || font_size <= 0.0 {
            return None;
        }
        let face = windows_text_buffer(if style.code { "Consolas" } else { family });
        let font = CreateFontW(
            -(font_size.round() as i32),
            0,
            0,
            0,
            if style.bold { 600 } else { 400 },
            u32::from(style.italic),
            0,
            u32::from(style.strike),
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            DEFAULT_PITCH as u32,
            face.as_ptr(),
        );
        if font.is_null() {
            return None;
        }
        let old = SelectObject(dc, font);
        if old.is_null() || old as isize == GDI_ERROR as isize {
            DeleteObject(font);
            return None;
        }
        Some(Self { dc, font, old })
    }
}
impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.font);
        }
    }
}

fn windows_text_buffer(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// COLORREF is 0x00BBGGRR; the layered DIB uses 0xAARRGGBB.
fn colorref_to_rgb(color: u32) -> u32 {
    ((color & 255) << 16) | (color & 0xFF00) | ((color >> 16) & 255)
}

/// GDI's RGB brightness is not alpha: dark glyphs must be as opaque as white
/// glyphs. Render coverage separately, then store premultiplied ARGB ink.
///
/// `reveal` scales every later stroke's opacity. The capsule's own header is
/// drawn at full strength; content that only exists in the target state fades
/// in while the window is still growing towards it.
struct Foreground {
    surface: Surface,
    coverage: Surface,
    reveal: std::cell::Cell<f64>,
    /// A soft drop shadow under glyphs: (offset in pixels, opacity). Used on
    /// jelly, whose vivid gel can sit close to the text's own brightness.
    shadow: std::cell::Cell<(i32, f64)>,
    widget_scale: std::cell::Cell<(f64, bool)>,
}
mod widgets;
mod now_playing;
impl Foreground {
    unsafe fn run_width(&self, run: &crate::rich_text::Run, size: f64) -> i32 {
        match run {
            crate::rich_text::Run::Widget { data, .. } => {
                let (scale, expanded) = self.widget_scale.get();
                (data.width(expanded) * scale).round() as i32
            }
            crate::rich_text::Run::Icon { .. } => size.ceil() as i32 + 2,
            crate::rich_text::Run::Text { text, style } => {
                self.coverage
                    .styled_measure(text, 16384, size, *style, DT_SINGLELINE)
                    .0
            }
        }
    }
    unsafe fn rich_runs(
        &self,
        runs: &[crate::rich_text::Run],
        mut area: RECT,
        size: f64,
        color: u32,
        accent: u32,
        focus: Option<&crate::activity::LiveActivity>,
    ) {
        let total: i32 = runs.iter().map(|run| self.run_width(run, size)).sum();
        let truncated = total > area.right - area.left;
        let ellipsis = self.run_width(
            &crate::rich_text::Run::Text {
                text: "…".into(),
                style: Default::default(),
            },
            size,
        );
        let end = area.right;
        let start = area.left;
        if truncated {
            area.right = (area.right - ellipsis).max(area.left);
        }
        for run in runs {
            let width = self.run_width(run, size);
            if area.left >= area.right {
                break;
            }
            let draw = RECT {
                right: (area.left + width).min(area.right),
                ..area
            };
            match run {
                crate::rich_text::Run::Text { text, style } => {
                    self.coverage.bar(draw, 0);
                    self.coverage.styled_text(
                        text,
                        draw,
                        size,
                        *style,
                        0xFFFFFF,
                        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    self.paint(draw, color);
                }
                crate::rich_text::Run::Widget { data, .. } if width <= area.right - area.left => {
                    self.draw_widget(data, draw, color);
                }
                crate::rich_text::Run::Icon { name, .. } if width <= area.right - area.left => {
                    let cx = area.left as f64 + width as f64 / 2.0;
                    let cy = (area.top + area.bottom) as f64 / 2.0;
                    if name == "clock" {
                        self.ring((cx, cy), size * 0.41, size * 0.1, 1.0, accent, 1.0);
                        self.segment((cx, cy), (cx, cy - size * 0.22), size * 0.1, accent);
                        self.segment(
                            (cx, cy),
                            (cx + size * 0.16, cy + size * 0.08),
                            size * 0.1,
                            accent,
                        );
                    } else {
                        if focus.is_some_and(|a| {
                            matches!(a.state, ActivityState::Running | ActivityState::Waiting)
                        }) {
                            self.glow(cx, cy, size * 0.45, accent, 0.2);
                        }
                        if let Some(progress) = focus
                            .and_then(|a| a.progress.as_ref())
                            .and_then(|p| p.fraction())
                        {
                            self.ring((cx, cy), size * 0.42, size * 0.11, 1.0, accent, 0.26);
                            self.ring((cx, cy), size * 0.42, size * 0.11, progress, accent, 1.0);
                            self.disc(cx, cy, size * 0.16, accent, 1.0);
                        } else {
                            self.disc(cx, cy, size * 0.27, accent, 1.0);
                        }
                    }
                }
                _ => {}
            }
            area.left += width;
        }
        if truncated {
            self.label(
                "…",
                RECT {
                    left: (end - ellipsis).max(start),
                    right: end,
                    ..area
                },
                size,
                false,
                color,
            );
        }
    }
    unsafe fn rich_line(
        &self,
        line: &crate::rich_text::Line,
        area: RECT,
        size: f64,
        color: u32,
        accent: u32,
        focus: Option<&crate::activity::LiveActivity>,
    ) {
        let width = (area.right - area.left).max(0);
        let mut area = area;
        if line.right.is_empty() && line.left.iter().all(|r| matches!(r, crate::rich_text::Run::Widget { .. })) {
            let used: i32 = line.left.iter().map(|r| self.run_width(r, size)).sum();
            area.left += (width - used).max(0) / 2;
        }
        let right_width: i32 = line.right.iter().map(|run| self.run_width(run, size)).sum();
        let right_width = right_width.min(if line.left.is_empty() {
            width
        } else if line.right.iter().all(|r| matches!(r,crate::rich_text::Run::Widget{..})) {
            width * 3 / 4
        } else {
            width * 3 / 5
        });
        let gap = if !line.right.is_empty() && !line.left.is_empty() {
            (size * 0.65) as i32
        } else {
            0
        };
        self.rich_runs(
            &line.left,
            RECT {
                right: area.right - right_width - gap,
                ..area
            },
            size,
            color,
            accent,
            focus,
        );
        self.rich_runs(
            &line.right,
            RECT {
                left: area.right - right_width,
                ..area
            },
            size,
            color,
            accent,
            focus,
        );
    }
    /// Wrap author runs while keeping their styles; aligned lines stay one row.
    unsafe fn rich_rows(
        &self,
        line: &crate::rich_text::Line,
        width: i32,
        size: f64,
        limit: usize,
    ) -> Vec<crate::rich_text::Line> {
        use crate::rich_text::{Line, Run};
        if !line.right.is_empty() {
            return vec![line.clone()];
        }
        let mut rows = vec![Line::default()];
        let mut used = 0;
        for run in &line.left {
            let mut remaining = run.clone();
            loop {
                let available = (width - used).max(0);
                if self.run_width(&remaining, size) <= available || rows.len() >= limit {
                    used += self.run_width(&remaining, size);
                    rows.last_mut().unwrap().left.push(remaining);
                    break;
                }
                if let Run::Text { text, style } = &remaining {
                    let boundaries: Vec<usize> = text
                        .char_indices()
                        .map(|(i, _)| i)
                        .chain(std::iter::once(text.len()))
                        .collect();
                    let (mut low, mut high) = (0, boundaries.len() - 1);
                    while low < high {
                        let mid = (low + high + 1) / 2;
                        if self
                            .coverage
                            .styled_measure(
                                &text[..boundaries[mid]],
                                16384,
                                size,
                                *style,
                                DT_SINGLELINE,
                            )
                            .0
                            <= available
                        {
                            low = mid;
                        } else {
                            high = mid - 1;
                        }
                    }
                    let mut cut = boundaries[low];
                    if cut == 0 && used == 0 {
                        cut = boundaries[1];
                    }
                    if cut > 0 {
                        // Prefer a word boundary where available; CJK can wrap between glyphs.
                        if let Some((i, ch)) = text[..cut]
                            .char_indices()
                            .rev()
                            .find(|(_, c)| c.is_whitespace())
                        {
                            if i > cut / 2 {
                                cut = i + ch.len_utf8();
                            }
                        }
                        rows.last_mut().unwrap().left.push(Run::Text {
                            text: text[..cut].into(),
                            style: *style,
                        });
                        remaining = Run::Text {
                            text: text[cut..].into(),
                            style: *style,
                        };
                    }
                }
                rows.push(Line::default());
                used = 0;
            }
        }
        rows
    }
    unsafe fn new(width: i32, height: i32) -> Result<Self, String> {
        let surface = Surface::new(width, height)?;
        std::slice::from_raw_parts_mut(surface.pixels, (width * height) as usize).fill(0);
        Ok(Self {
            surface,
            coverage: Surface::new(width, height)?,
            reveal: std::cell::Cell::new(1.0),
            shadow: std::cell::Cell::new((0, 0.0)),
            widget_scale: std::cell::Cell::new((1.0, false)),
        })
    }
    unsafe fn label(&self, text: &str, rect: RECT, font_size: f64, bold: bool, color: u32) {
        self.coverage.bar(rect, 0);
        self.coverage.label(text, rect, font_size, bold, 0xFFFFFF);
        self.paint(rect, color);
    }
    unsafe fn label_right(&self, text: &str, rect: RECT, font_size: f64, bold: bool, color: u32) {
        self.coverage.bar(rect, 0);
        self.coverage.text(
            text,
            rect,
            font_size,
            bold,
            0xFFFFFF,
            DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        self.paint(rect, color);
    }
    unsafe fn paragraph(&self, text: &str, rect: RECT, font_size: f64, bold: bool, color: u32) {
        self.coverage.bar(rect, 0);
        self.coverage.text(
            text,
            rect,
            font_size,
            bold,
            0xFFFFFF,
            DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        self.paint(rect, color);
    }
    unsafe fn measure(
        &self,
        text: &str,
        width: i32,
        font_size: f64,
        bold: bool,
        flags: u32,
    ) -> (i32, i32) {
        self.coverage.measure(text, width, font_size, bold, flags)
    }
    unsafe fn paint(&self, rect: RECT, color: u32) {
        GdiFlush();
        let rgb = colorref_to_rgb(color);
        let reveal = self.reveal.get();
        let coverage_at = |x: i32, y: i32| {
            let coverage = *self
                .coverage
                .pixels
                .add((y * self.surface.width + x) as usize);
            (coverage & 255)
                .max((coverage >> 8) & 255)
                .max((coverage >> 16) & 255)
        };
        let (offset, shadow) = self.shadow.get();
        if shadow > 0.0 && offset > 0 {
            for y in (rect.top + offset).max(0)..(rect.bottom + offset).min(self.surface.height) {
                for x in rect.left.max(0)..rect.right.min(self.surface.width) {
                    let source = y - offset;
                    if source < rect.top.max(0) || source >= rect.bottom.min(self.surface.height) {
                        continue;
                    }
                    // Soft falloff, clipped to this run's mask to avoid stale GDI coverage.
                    let mut weight = 0;
                    for (dy, wy) in [(-offset, 1), (0, 2), (offset, 1)] {
                        let sy = source + dy;
                        if sy < rect.top.max(0) || sy >= rect.bottom.min(self.surface.height) { continue; }
                        for (dx, wx) in [(-offset, 1), (0, 2), (offset, 1)] {
                            let sx = x + dx;
                            if sx >= rect.left.max(0) && sx < rect.right.min(self.surface.width) {
                                weight += coverage_at(sx, sy) * wx * wy;
                            }
                        }
                    }
                    let alpha = (weight as f64 * reveal * shadow / 16.0).round() as u32;
                    if alpha > 0 {
                        let destination = self
                            .surface
                            .pixels
                            .add((y * self.surface.width + x) as usize);
                        *destination = ink_over(*destination, 0, alpha);
                    }
                }
            }
        }
        for y in rect.top.max(0)..rect.bottom.min(self.surface.height) {
            for x in rect.left.max(0)..rect.right.min(self.surface.width) {
                let index = (y * self.surface.width + x) as usize;
                let coverage = *self.coverage.pixels.add(index);
                let alpha = (coverage & 255)
                    .max((coverage >> 8) & 255)
                    .max((coverage >> 16) & 255);
                let alpha = (alpha as f64 * reveal).round() as u32;
                let destination = self.surface.pixels.add(index);
                *destination = ink_over(*destination, rgb, alpha);
            }
        }
    }
    /// Blend analytic coverage, sampled at pixel centres inside a pixel box.
    /// Shapes are resolution independent, so they stay crisp at every DPI.
    unsafe fn shape(
        &self,
        left: f64,
        top: f64,
        right: f64,
        bottom: f64,
        color: u32,
        coverage: impl Fn(f64, f64) -> f64,
    ) {
        let rgb = colorref_to_rgb(color);
        let reveal = self.reveal.get();
        let x0 = (left.floor() as i32).max(0);
        let y0 = (top.floor() as i32).max(0);
        let x1 = (right.ceil() as i32).min(self.surface.width);
        let y1 = (bottom.ceil() as i32).min(self.surface.height);
        for y in y0..y1 {
            for x in x0..x1 {
                let amount = coverage(x as f64 + 0.5, y as f64 + 0.5).clamp(0.0, 1.0) * reveal;
                if amount <= 0.0 {
                    continue;
                }
                let destination = self
                    .surface
                    .pixels
                    .add((y * self.surface.width + x) as usize);
                *destination = ink_over(*destination, rgb, (amount * 255.0).round() as u32);
            }
        }
    }
    unsafe fn disc(&self, cx: f64, cy: f64, radius: f64, color: u32, opacity: f64) {
        let pad = radius + 1.0;
        self.shape(cx - pad, cy - pad, cx + pad, cy + pad, color, |x, y| {
            (radius + 0.5 - (x - cx).hypot(y - cy)) * opacity
        });
    }
    /// A soft light pool behind a status dot; quadratic falloff, no hard edge.
    unsafe fn glow(&self, cx: f64, cy: f64, radius: f64, color: u32, strength: f64) {
        self.shape(
            cx - radius,
            cy - radius,
            cx + radius,
            cy + radius,
            color,
            |x, y| {
                let t = (1.0 - (x - cx).hypot(y - cy) / radius).max(0.0);
                t * t * strength
            },
        );
    }
    /// A ring swept clockwise from twelve o'clock; `sweep` is 0..=1.
    unsafe fn ring(
        &self,
        center: (f64, f64),
        radius: f64,
        thickness: f64,
        sweep: f64,
        color: u32,
        opacity: f64,
    ) {
        let (cx, cy) = center;
        let sweep = sweep.clamp(0.0, 1.0);
        if sweep <= 0.0 {
            return;
        }
        let pad = radius + thickness + 1.0;
        let end = sweep * std::f64::consts::TAU;
        self.shape(cx - pad, cy - pad, cx + pad, cy + pad, color, |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let band = 0.5 - ((dx.hypot(dy) - radius).abs() - thickness / 2.0);
            if band <= 0.0 {
                return 0.0;
            }
            let along = if sweep >= 1.0 {
                1.0
            } else {
                ((end - dx.atan2(-dy).rem_euclid(std::f64::consts::TAU)) * radius + 0.5)
                    .clamp(0.0, 1.0)
            };
            band.min(1.0) * along * opacity
        });
        if sweep < 1.0 && opacity >= 1.0 {
            // Rounded caps, so a short arc reads as a stroke and not a wedge.
            let cap = thickness / 2.0;
            self.disc(cx, cy - radius, cap, color, 1.0);
            self.disc(
                cx + radius * end.sin(),
                cy - radius * end.cos(),
                cap,
                color,
                1.0,
            );
        }
    }
    unsafe fn segment(&self, from: (f64, f64), to: (f64, f64), thickness: f64, color: u32) {
        let pad = thickness + 1.0;
        let (vx, vy) = (to.0 - from.0, to.1 - from.1);
        let length = (vx * vx + vy * vy).max(f64::EPSILON);
        self.shape(
            from.0.min(to.0) - pad,
            from.1.min(to.1) - pad,
            from.0.max(to.0) + pad,
            from.1.max(to.1) + pad,
            color,
            |x, y| {
                let t = (((x - from.0) * vx + (y - from.1) * vy) / length).clamp(0.0, 1.0);
                let d = (x - from.0 - vx * t).hypot(y - from.1 - vy * t);
                thickness / 2.0 + 0.5 - d
            },
        );
    }
    /// A one-pixel rule that fades out at both ends.
    unsafe fn hairline(&self, left: f64, right: f64, y: f64, color: u32, opacity: f64) {
        let fade = ((right - left) / 4.0).clamp(1.0, 28.0);
        self.shape(left, y.floor(), right, y.floor() + 1.0, color, |x, _| {
            ((x - left) / fade).min((right - x) / fade).clamp(0.0, 1.0) * opacity
        });
    }
}

fn ink_over(destination: u32, rgb: u32, alpha: u32) -> u32 {
    let inverse = 255 - alpha;
    let mut result = (alpha + (((destination >> 24) * inverse + 127) / 255)) << 24;
    for shift in [0, 8, 16] {
        result |=
            (((((rgb >> shift) & 255) * alpha + ((destination >> shift) & 255) * inverse + 127)
                / 255)
                .min(255))
                << shift;
    }
    result
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            std::slice::from_raw_parts_mut(self.pixels, (self.width * self.height) as usize)
                .fill(0);
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// Signed distance from a pixel centre to the rounded rectangle's edge,
/// negative inside.
fn edge_distance(x: i32, y: i32, width: i32, height: i32, radius: f64) -> f64 {
    let dx = ((x as f64 + 0.5) - width as f64 / 2.0).abs() - (width as f64 / 2.0 - radius);
    let dy = ((y as f64 + 0.5) - height as f64 / 2.0).abs() - (height as f64 / 2.0 - radius);
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}

/// Signed distance from a point (relative to the centre) to a rounded
/// rectangle of half extents `hw`×`hh`, negative inside.
fn rounded_distance(dx: f64, dy: f64, hw: f64, hh: f64, radius: f64) -> f64 {
    let qx = dx.abs() - (hw - radius);
    let qy = dy.abs() - (hh - radius);
    if qx > 0.0 && qy > 0.0 {
        qx.hypot(qy) - radius
    } else {
        qx.max(qy) - radius
    }
}

pub fn corner_alpha(x: i32, y: i32, width: i32, height: i32, radius: f64) -> u8 {
    ((0.5 - edge_distance(x, y, width, height, radius)).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The corner radius for an island `height` pixels tall: a full pill while
/// compact, a softer card once it grows. Drawing and hit testing share it, so
/// the clickable shape is exactly the painted one at every animation frame.
pub fn island_radius(height: i32, scale: f64) -> f64 {
    (22.0 * scale).min(height as f64 / 2.0)
}

/// Linear blend of two 0x00RRGGBB colours.
fn mix(a: u32, b: u32, t: f64) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mut result = 0;
    for shift in [0, 8, 16] {
        let x = ((a >> shift) & 255) as f64;
        let y = ((b >> shift) & 255) as f64;
        result |= ((x + (y - x) * t).round().clamp(0.0, 255.0) as u32) << shift;
    }
    result
}

fn luma(color: u32) -> f64 {
    ((color >> 16) & 255) as f64 * 0.2126
        + ((color >> 8) & 255) as f64 * 0.7152
        + (color & 255) as f64 * 0.0722
}

/// Push a colour away from (amount > 1) or towards (< 1) its own grey.
fn saturate(color: u32, amount: f64) -> u32 {
    let grey = luma(color);
    let mut result = 0;
    for shift in [0, 8, 16] {
        let channel = ((color >> shift) & 255) as f64;
        result |= ((grey + (channel - grey) * amount).round().clamp(0.0, 255.0) as u32) << shift;
    }
    result
}

/// Lay premultiplied ink *under* existing ink: text drawn earlier stays on top.
fn ink_beneath(ink: u32, rgb: u32, alpha: f64) -> u32 {
    let ink_alpha = (ink >> 24) as f64 / 255.0;
    let weight = alpha.clamp(0.0, 1.0) * (1.0 - ink_alpha);
    let mut result = (((ink_alpha + weight) * 255.0).round().min(255.0) as u32) << 24;
    for shift in [0, 8, 16] {
        let value = ((ink >> shift) & 255) as f64 + ((rgb >> shift) & 255) as f64 * weight;
        result |= (value.round().min(255.0) as u32) << shift;
    }
    result
}

/// Text is composited independently of background opacity. It remains readable
/// even when the background is translucent. All returned channels are premultiplied.
pub fn compose_pixel(foreground: u32, background: u32, opacity: f64, mask: u8) -> u32 {
    let foreground_alpha = (foreground >> 24) as f64 / 255.0;
    let background_weight = opacity * (1.0 - foreground_alpha);
    let mask = mask as f64 / 255.0;
    let alpha = ((foreground_alpha + background_weight) * 255.0 * mask)
        .round()
        .clamp(0.0, 255.0) as u32;
    let mut result = alpha << 24;
    for shift in [0, 8, 16] {
        let value = (((foreground >> shift) & 255) as f64
            + ((background >> shift) & 255) as f64 * background_weight)
            * mask;
        result |= (value.round().clamp(0.0, alpha as f64) as u32) << shift;
    }
    result
}

/// The status colour for an activity state, or the ambient blue without one.
/// Mirrored by `IslandPreview.vue`; keep the two tables identical.
fn accent_color(light: bool, state: Option<ActivityState>) -> u32 {
    match (light, state) {
        (true, Some(ActivityState::Waiting)) => 0x001E6492,
        (true, Some(ActivityState::Failed)) => 0x003839BB,
        (true, Some(ActivityState::Success)) => 0x00426D1C,
        (true, _) => 0x00A96522,
        (false, Some(ActivityState::Waiting)) => 0x0089BBF9,
        (false, Some(ActivityState::Failed)) => 0x008F84F7,
        (false, Some(ActivityState::Success)) => 0x00ABDD71,
        _ => 0x00F0B486,
    }
}

/// Smoothstep from the transition's eased progress to content opacity: the
/// body stays out of the way for the first third of the morph, then settles.
fn content_opacity(progress: f64) -> f64 {
    let t = ((progress - 0.3) / 0.7).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Paint the island into an off-screen premultiplied surface.
///
/// Reads the cached glass backdrop but never touches a window, so every
/// state can be rendered and inspected in a test. All coordinates below are
/// logical pixels, the same ones `IslandPreview.vue` uses for its CSS.
unsafe fn compose(
    renderer: &mut Renderer,
    material: SurfaceStyle,
    bounds: Bounds,
    scale: f64,
    model: &IslandModel,
    settings: &Settings,
    progress: f64,
) -> Result<Foreground, String> {
    let mut surface = Foreground::new(bounds.width, bounds.height)?;
    surface.coverage.font_family = settings.host_font.family.clone();
    let liquid = material == SurfaceStyle::Liquid;
    let tint = {
        let c = settings.background_color;
        (c.r.clamp(0, 255) as u32) << 16
            | (c.g.clamp(0, 255) as u32) << 8
            | c.b.clamp(0, 255) as u32
    };
    let glass_tint = liquid_tint(settings.background_opacity);
    // Liquid glass is clear, so the desktop behind it decides whether its
    // ink is dark or light; every other material follows its own colour.
    let light = if liquid {
        liquid_is_light(
            renderer.backdrop_luma().unwrap_or_else(|| luma(tint)),
            luma(tint),
            glass_tint,
        )
    } else {
        settings.background_color.is_light()
    };
    let primary = if light { 0x00302014 } else { 0x00F5F1EF };
    let jelly = material == SurfaceStyle::Jelly;
    // On clear glass or a coloured gel a grey second line reads as dirt: it
    // is a softened primary instead, and light ink gets a soft shadow.
    let vivid = liquid || jelly;
    let secondary = match (light, vivid) {
        (true, true) => 0x004A3826,
        (false, true) => 0x00E4DEDA,
        (true, false) => 0x00665442,
        (false, false) => 0x00BFB4AA,
    };
    surface.shadow.set(((scale.round() as i32).max(1), if light { 0.26 } else { 0.62 }));
    let caption = if light { secondary } else { 0x00E2D5CC };
    let unit = |value: f64| (value * scale).round() as i32;
    let at = |value: f64| value * scale;
    let rect = |x: f64, y: f64, w: f64, h: f64| RECT {
        left: unit(x),
        top: unit(y),
        right: unit(x + w),
        bottom: unit(y + h),
    };
    let width = bounds.width as f64 / scale;
    let height = bounds.height as f64 / scale;
    let single = DT_SINGLELINE;
    let focus = model.focus();
    // On clear glass the idle clock face takes the text colour: the ambient
    // blue would vanish into whatever is behind. Task states keep theirs.
    let accent = if vivid && focus.is_none() {
        primary
    } else {
        accent_color(light, focus.map(|a| a.state))
    };
    let ambient = model.ambient();
    let header = model.account_header();
    let header_offset = if header.is_some() { 24.0 } else { 0.0 };
    let clock = ambient.and_then(|content| content.clock.as_deref());
    let icon = ambient.and_then(|content| content.icon.as_deref());
    let ink_key = format!(
        "{}x{}@{:.4}|{:.3}|{light}|{vivid}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{icon:?}|{:?}",
        bounds.width,
        bounds.height,
        scale,
        content_opacity(progress),
        model.state(),
        model.compact_label(),
        clock,
        header,
        model.peek_detail(),
        model.expanded_text(),
        model.account(),
        focus.map(|a| a.state),
        focus
            .and_then(|a| a.progress.as_ref())
            .and_then(|p| p.fraction()),
        settings.host_font,
    ) + &format!("|{:?}|{:?}|{}", ambient.and_then(|content| content.rich.as_ref()), model.stats, settings.system_scene);
    let reuse = renderer
        .ink
        .as_ref()
        .filter(|(key, pixels)| {
            *key == ink_key && pixels.len() == (bounds.width * bounds.height) as usize
        })
        .map(|(_, pixels)| pixels.clone());
    if renderer.fold >= 0.42 {
        // No glyph layout on the narrow light strip.
    } else if let Some(face)=&renderer.transfer {
        surface.transfer(face, scale,width,height,primary,secondary,settings.brand.unwrap_or(0x2563eb),light);
    } else if let Some(badge) = renderer.badge {
        badge.paint(&surface, scale, bounds.width, light, primary);
    } else if let Some(track) = &model.music {
        surface.now_playing(track, scale, width, height, primary, secondary, light, renderer.music_step,renderer.media_elapsed);
    } else if let Some(cached) = reuse {
        std::slice::from_raw_parts_mut(surface.surface.pixels, cached.len())
            .copy_from_slice(&cached);
    } else {
        if let Some(rich) = ambient.and_then(|content| content.rich.as_ref()) {
            surface.widget_scale.set((scale, false));
            if let Some(line) = rich.compact.lines.first() {
                surface.rich_line(
                    line,
                    rect(14.0, 0.0, width - 28.0, 32.0),
                    12.0 * scale,
                    primary,
                    accent,
                    focus,
                );
            }
            surface.reveal.set(content_opacity(progress));
            if model.state() == IslandState::Peek {
                if let Some(line) = rich.peek.lines.first() {
                    surface.rich_line(
                        line,
                        rect(14.0, 30.0, width - 28.0, 22.0),
                        11.0 * scale,
                        secondary,
                        accent,
                        focus,
                    );
                }
            }
            if model.state() == IslandState::Expanded {
                surface.hairline(
                    at(16.0),
                    at(width - 16.0),
                    at(40.0),
                    primary,
                    if light { 0.16 } else { 0.14 },
                );
                let mut rows = Vec::new();
                let mut total = 0.0;
                surface.widget_scale.set((scale, true));
                for (index, line) in rich.expanded.lines.iter().enumerate() {
                    let size = if index == 0 { 20.0 } else { 13.0 };
                    let wrapped = surface.rich_rows(
                        line,
                        unit(width - 44.0),
                        size * scale,
                        if index == 0 { 2 } else { 10 },
                    );
                    for row in wrapped {
                        let row_height = row.left.iter().chain(&row.right).fold(size + 6.0, |h, run| match run {
                            crate::rich_text::Run::Widget { data, .. } => h.max(data.height(true)),
                            _ => h,
                        });
                        if total + row_height > 190.0 {
                            break;
                        }
                        total += row_height;
                        rows.push((row, size, row_height, index == 0));
                    }
                    if total >= 171.0 {
                        break;
                    }
                }
                let mut top = (41.0 + (260.0 - 14.0 - 41.0 - total) / 2.0).max(54.0);
                for (row, size, row_height, headline) in rows {
                    surface.rich_line(
                        &row,
                        rect(22.0, top, width - 44.0, row_height),
                        size * scale,
                        if headline { primary } else { secondary },
                        accent,
                        focus,
                    );
                    top += row_height;
                }
                if settings.auto_scenes && settings.system_scene && height > 260. {
                    surface.hairline(at(18.),at(width-18.),at(246.),primary,0.16);
                    let col = (width - 30.) / 3.;
                    for (i, (name, hue)) in [("CPU",0x74afff),("GPU",0xb299ff),("内存",0x52d9b0)].into_iter().enumerate() {
                        let x = 22. + i as f64 * col;
                        let len = col - 14.;
                        let load = model.stats.loads[i];
                        let value = load.map_or_else(||"—".into(), |v|format!("{v}%"));
                        surface.label(name,rect(x,253.,len*0.5,18.),at(11.),false,secondary);
                        surface.label_right(&value,rect(x,253.,len,18.),at(13.),true,primary);
                        let y = at(277.);
                        surface.shape(at(x),y-at(1.5),at(x+len),y+at(1.5),colorref_to_rgb(primary),|_,_|0.16);
                        if let Some(v @ 1..=100) = load {
                            let color = if light { mix(hue,0x143357,0.38) } else { hue };
                            surface.segment((at(x),y),(at(x+len*f64::from(v)/100.),y),at(3.),colorref_to_rgb(color));
                        }
                    }
                    surface.label("开机时长",rect(24.,287.,84.,18.),at(11.),false,secondary);
                    surface.label_right(&model.stats.uptime,rect(24.,287.,width-48.,18.),at(12.),false,primary);
                }
            }
        } else {
            let clock_width = clock
                .map(|text| {
                    surface
                        .measure(text, unit(width), 12.0 * scale, true, single)
                        .0 as f64
                        / scale
                        + 1.0
                })
                .unwrap_or(0.0)
                .min(width * 0.6);
            let icon_width = icon
                .map(|text| {
                    if matches!(text, "{icon.clock}" | "{icon.status}") {
                        14.0
                    } else {
                        (surface
                            .measure(text, unit(64.0), 14.0 * scale, false, single)
                            .0 as f64
                            / scale)
                            .min(64.0)
                    }
                })
                .unwrap_or(0.0);
            let label_x = 14.0
                + if icon.is_some() {
                    icon_width + 8.0
                } else {
                    0.0
                };

            // Status orb: a live dot with a light pool while something is working or
            // waiting, a progress ring around it when the task reports one, and a
            // drawn clock face when the island is only showing the user's own text.
            let (cx, cy) = (at(21.0), at(16.0));
            match icon {
                Some("{icon.status}") => match focus {
                    Some(activity) => {
                        if matches!(
                            activity.state,
                            ActivityState::Running | ActivityState::Waiting
                        ) {
                            surface.glow(cx, cy, at(10.0), accent, 0.34);
                        }
                        match activity.progress.as_ref().and_then(|p| p.fraction()) {
                            Some(fraction) => {
                                surface.ring((cx, cy), at(6.4), at(1.7), 1.0, accent, 0.26);
                                surface.ring((cx, cy), at(6.4), at(1.7), fraction, accent, 1.0);
                                surface.disc(cx, cy, at(2.4), accent, 1.0);
                            }
                            None => surface.disc(cx, cy, at(3.7), accent, 1.0),
                        }
                    }
                    None => {
                        surface.disc(cx, cy, at(3.7), accent, 1.0);
                    }
                },
                Some("{icon.clock}") => {
                    surface.ring((cx, cy), at(5.7), at(1.35), 1.0, accent, 1.0);
                    surface.segment((cx, cy), (cx, cy - at(3.0)), at(1.35), accent);
                    surface.segment((cx, cy), (cx + at(2.2), cy + at(1.1)), at(1.35), accent);
                }
                Some(text) => surface.label(
                    text,
                    rect(14.0, 0.0, icon_width, 32.0),
                    14.0 * scale,
                    false,
                    primary,
                ),
                None => {}
            }
            surface.label(
                &model.compact_label().unwrap_or_default(),
                rect(
                    label_x,
                    0.0,
                    width
                        - label_x
                        - 14.0
                        - if clock.is_some() {
                            clock_width + 8.0
                        } else {
                            0.0
                        },
                    32.0,
                ),
                12.0 * scale,
                true,
                primary,
            );
            if let Some(clock) = clock {
                surface.label_right(
                    clock,
                    rect(width - 14.0 - clock_width, 0.0, clock_width, 32.0),
                    12.0 * scale,
                    true,
                    primary,
                );
            }
            if let Some(header) = header {
                surface.label(
                    header,
                    rect(16.0, 32.0, width - 32.0, 22.0),
                    10.0 * scale,
                    false,
                    caption,
                );
            }

            // Everything below the header belongs to the target state only.
            surface.reveal.set(content_opacity(progress));
            if model.state() == IslandState::Peek {
                if let Some(text) = model.peek_detail() {
                    surface.label(
                        &text,
                        rect(label_x, 30.0 + header_offset, width - label_x - 16.0, 22.0),
                        11.0 * scale,
                        false,
                        secondary,
                    );
                }
            }
            if model.state() == IslandState::Expanded {
                // The card shows only the user's expanded template. Tasks reach it
                // through placeholders ({task}, {tasks}, ...), never as implicit rows.
                surface.hairline(
                    at(16.0),
                    at(width - 16.0),
                    at(40.0 + header_offset),
                    primary,
                    if light { 0.16 } else { 0.14 },
                );
                if let Some(text) = model.expanded_text() {
                    // The first line is the headline; anything after it is body.
                    // The block is centred in the card's settled height, so it does
                    // not slide while the window is still growing.
                    let (lead, rest) = text.split_once('\n').unwrap_or((text, ""));
                    let column = unit(width - 44.0);
                    let lead_height = (surface
                        .measure(lead, column, 20.0 * scale, true, DT_WORDBREAK)
                        .1 as f64
                        / scale)
                        .min(56.0);
                    let rest_height = surface
                        .measure(rest, column, 13.0 * scale, false, DT_WORDBREAK)
                        .1 as f64
                        / scale;
                    let block = lead_height
                        + if rest_height > 0.0 {
                            6.0 + rest_height
                        } else {
                            0.0
                        };
                    let settled = model.state().logical_size().1;
                    let region = 41.0 + header_offset;
                    let top = (region + (settled - 14.0 - region - block) / 2.0)
                        .max(54.0 + header_offset);
                    surface.paragraph(
                        lead,
                        rect(22.0, top, width - 44.0, lead_height.max(1.0)),
                        20.0 * scale,
                        true,
                        primary,
                    );
                    let body = top + lead_height + 6.0;
                    surface.paragraph(
                        rest,
                        rect(22.0, body, width - 44.0, height.min(settled) - body - 14.0),
                        13.0 * scale,
                        false,
                        secondary,
                    );
                }
                // Retired account rows still have a reserved footer for old clients.
                if let Some(account) = model.account() {
                    surface.paragraph(
                        account,
                        rect(17.0, 213.0, width - 34.0, 42.0),
                        10.0 * scale,
                        false,
                        secondary,
                    );
                }
            }
        }
        GdiFlush();
        let drawn = std::slice::from_raw_parts(
            surface.surface.pixels,
            (bounds.width * bounds.height) as usize,
        );
        renderer.ink = Some((ink_key, drawn.to_vec()));
    }

    if renderer.fold > 0.0 {
        let pixels = std::slice::from_raw_parts_mut(surface.surface.pixels,(bounds.width*bounds.height) as usize);
        let alpha = ((1.0-renderer.fold/0.42).max(0.0)*255.0) as u8;
        let glow = ((renderer.fold-0.42).max(0.0)/0.58*245.0) as u32;
        let color = mix(settings.brand.unwrap_or(0x2563eb),0xffffff,0.38);
        for pixel in pixels {
            *pixel=ink_over(compose_pixel(*pixel,0,0.0,alpha),color,glow);
        }
    }
    // For GPU glass this is exclusively our transparent, premultiplied ink.
    // No background capture or blur is ever performed on the CPU.
    if renderer.gpu.is_some() && material.samples_backdrop() {
        return Ok(surface);
    }

    let pixels = std::slice::from_raw_parts_mut(
        surface.surface.pixels,
        (bounds.width * bounds.height) as usize,
    );
    let radius = island_radius(bounds.height, scale);
    let opacity = if material == SurfaceStyle::Solid {
        1.0
    } else {
        settings.background_opacity
    };
    let (w, h) = (bounds.width as f64, bounds.height as f64);
    // Edge light. Flat materials: a hairline lit from above on dark, a quiet
    // ink outline on light. Frosted: one even, thin edge. Liquid glass and
    // jelly draw their own edges below.
    let (rim, rim_top, rim_bottom) = match (material, light) {
        (SurfaceStyle::Liquid | SurfaceStyle::Jelly, _) => (0xFFFFFF, 0.0, 0.0),
        (SurfaceStyle::Frosted, _) => (0xEDF7FF, 0.28, 0.06),
        (_, true) => (0x000000, 0.09, 0.15),
        _ => (0xFFFFFF, 0.24, 0.07),
    };
    let rim_width = if material == SurfaceStyle::Frosted {
        1.0
    } else {
        1.8
    };
    let sheen_depth = 24.0 * scale;

    // Liquid glass sits 2 logical px inside its window, so it can bulge
    // towards the pointer without ever leaving it. A convex bezel as deep as
    // the corner (≤16 logical px) lenses the desktop outward by up to 12
    // logical px at the rim; the face is magnified 2.5% around its thickest
    // point, which drifts towards the pointer.
    let inset = if liquid { 2.0 * scale } else { 0.0 };
    let glass_radius = (radius - inset).max(1.0);
    let (gw, gh) = (w - 2.0 * inset, h - 2.0 * inset);
    let bezel = glass_radius.min(16.0 * scale).max(3.0 * scale);
    let lens = 12.0 * scale;
    let pointer = renderer.pointer.filter(|_| liquid);
    // The light: upper left by default; the pointer while it hovers.
    let (light_x, light_y) = match pointer {
        Some((x, y)) => {
            let (dx, dy) = (x - w / 2.0, y - h / 2.0);
            let length = dx.hypot(dy).max(1.0);
            let (bx, by) = (
                0.35 * -0.55 + 0.65 * dx / length,
                0.35 * -0.835 + 0.65 * dy / length,
            );
            let length = bx.hypot(by).max(1e-6);
            (bx / length, by / length)
        }
        None => (-0.55, -0.835),
    };
    let (thick_x, thick_y) = match pointer {
        Some((x, y)) => (w / 2.0 + (x - w / 2.0) * 0.5, h / 2.0 + (y - h / 2.0) * 0.5),
        None => (w / 2.0, h / 2.0),
    };
    // The bulge and jelly's inner glow are Gaussian, so they factor into a
    // column term and a row term computed once per frame.
    let (bulge_columns, bulge_rows) = match pointer {
        Some((x, y)) => {
            let (bx, by) = (x.clamp(inset, w - inset), y.clamp(inset, h - inset));
            let spread = 2.0 * (16.0 * scale).powi(2);
            (
                (0..bounds.width)
                    .map(|c| inset * 0.95 * (-((c as f64 + 0.5 - bx).powi(2)) / spread).exp())
                    .collect(),
                (0..bounds.height)
                    .map(|r| (-((r as f64 + 0.5 - by).powi(2)) / spread).exp())
                    .collect(),
            )
        }
        None => (Vec::new(), Vec::new()),
    };
    let veil = if light { 0xFFFFFF } else { 0x000000 };

    // Jelly: a vivid inner colour that deepens into a soft, thick rim, an
    // inner glow (light scattered inside the body) and a wide soft highlight.
    let jelly = material == SurfaceStyle::Jelly;
    let gel_depth = (h.min(w) * 0.5).min(14.0 * scale).max(1.0);
    let gel = mix(saturate(tint, 1.12), 0x7053CB, 0.09);
    let (glow_columns, glow_rows) = if jelly {
        (
            (0..bounds.width)
                .map(|c| (-((c as f64 + 0.5 - w * 0.68) / (w * 0.46)).powi(2)).exp())
                .collect(),
            (0..bounds.height)
                .map(|r| (-((r as f64 + 0.5 - h * 0.83) / (h * 0.36)).powi(2)).exp())
                .collect(),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    // Pixels deeper than this inside the shape have no edge effects at all.
    let band = match material {
        SurfaceStyle::Liquid => bezel.max(4.5 * scale) + 1.0,
        SurfaceStyle::Jelly => gel_depth.max(2.6 * scale) + 1.0,
        _ => 2.0,
    };
    let pass = Pass {
        renderer: CpuSample(renderer.backdrop.as_ref()),
        material,
        width: bounds.width,
        origin: (bounds.x as f64, bounds.y as f64),
        w,
        h,
        radius,
        scale,
        opacity,
        light,
        tint,
        glass_tint,
        background: settings.background_color,
        rim,
        rim_top,
        rim_bottom,
        rim_width,
        sheen_depth,
        inset,
        glass_radius,
        gw,
        gh,
        bezel,
        lens,
        light_dir: (light_x, light_y),
        thick: (thick_x, thick_y),
        veil,
        bulge_columns,
        bulge_rows,
        gel_depth,
        gel,
        gel_lit: mix(gel, 0x9FF6FF, 0.42),
        gel_deep: mix(gel, 0x22133D, 0.38),
        gel_core: 0.70 + 0.25 * ((opacity - 0.35) / 0.65).clamp(0.0, 1.0),
        glow_columns,
        glow_rows,
        band,
    };
    pass.run(pixels);
    Ok(surface)
}

/// Everything the per-pixel material pass needs, computed once per frame,
/// so rows can be shaded independently (and in parallel).
struct Pass<'a> {
    renderer: CpuSample<'a>,
    material: SurfaceStyle,
    width: i32,
    origin: (f64, f64),
    w: f64,
    h: f64,
    radius: f64,
    scale: f64,
    opacity: f64,
    light: bool,
    tint: u32,
    glass_tint: f64,
    background: crate::settings::RgbColor,
    rim: u32,
    rim_top: f64,
    rim_bottom: f64,
    rim_width: f64,
    sheen_depth: f64,
    inset: f64,
    glass_radius: f64,
    gw: f64,
    gh: f64,
    bezel: f64,
    lens: f64,
    light_dir: (f64, f64),
    thick: (f64, f64),
    veil: u32,
    bulge_columns: Vec<f64>,
    bulge_rows: Vec<f64>,
    gel_depth: f64,
    gel: u32,
    gel_lit: u32,
    gel_deep: u32,
    gel_core: f64,
    glow_columns: Vec<f64>,
    glow_rows: Vec<f64>,
    band: f64,
}

impl Pass<'_> {
    /// Shade every pixel in place, splitting large frames across threads.
    fn run(&self, pixels: &mut [u32]) {
        let width = self.width.max(1) as usize;
        let rows = pixels.len() / width;
        let threads = if pixels.len() < 30_000 {
            1
        } else {
            std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .clamp(1, 6)
                .min(rows.max(1))
        };
        if threads <= 1 {
            for (y, row) in pixels.chunks_mut(width).enumerate() {
                self.row(y as i32, row);
            }
            return;
        }
        let per = rows.div_ceil(threads);
        std::thread::scope(|scope| {
            for (chunk, block) in pixels.chunks_mut(per * width).enumerate() {
                scope.spawn(move || {
                    for (i, row) in block.chunks_mut(width).enumerate() {
                        self.row((chunk * per + i) as i32, row);
                    }
                });
            }
        });
    }

    fn row(&self, y: i32, row: &mut [u32]) {
        for (x, pixel) in row.iter_mut().enumerate() {
            *pixel = self.shade(x as i32, y, *pixel);
        }
    }

    fn shade(&self, x: i32, y: i32, ink: u32) -> u32 {
        let liquid = self.material == SurfaceStyle::Liquid;
        let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
        let distance = if liquid {
            let bulge = if self.bulge_columns.is_empty() {
                0.0
            } else {
                self.bulge_columns[x as usize] * self.bulge_rows[y as usize]
            };
            rounded_distance(
                px - self.w / 2.0,
                py - self.h / 2.0,
                self.gw / 2.0,
                self.gh / 2.0,
                self.glass_radius,
            ) - bulge
        } else {
            rounded_distance(
                px - self.w / 2.0,
                py - self.h / 2.0,
                self.w / 2.0,
                self.h / 2.0,
                self.radius,
            )
        };
        let a = ((0.5 - distance).clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 0 {
            return 0;
        }
        let depth = py / self.h;
        let inside = (-distance).max(0.0);
        // Deep inside the shape: no rim, bevel, lip or band to compute.
        let deep = inside > self.band;
        let scale = self.scale;
        let mut ink = ink;
        let mut normal = (0.0, 0.0);
        let mut facing = 0.0;
        let mut bevel = 0.0;
        if liquid && !deep {
            bevel = (1.0 - inside / self.bezel).clamp(0.0, 1.0);
            normal = outward_normal(
                px - self.inset,
                py - self.inset,
                self.gw,
                self.gh,
                self.glass_radius,
            );
            facing = normal.0 * self.light_dir.0 + normal.1 * self.light_dir.1;
        }
        match self.material {
            SurfaceStyle::Liquid if !deep => {
                // Thickness: a crisp specular line where the curve faces the
                // light, a secondary reflection on the far side, a soft band
                // of light inside the lit edge. Under the text, never over it.
                let lit = facing.max(0.0);
                let away = (-facing).max(0.0);
                let edge = (1.4 + distance).clamp(0.0, 1.0);
                let specular = edge * (0.18 + 0.8 * lit * lit + 0.3 * away * away * away * away);
                let band = (1.0 - inside / (4.5 * scale)).max(0.0);
                let glow = band * band * 0.26 * lit * lit;
                let b2 = bevel * bevel;
                let held = 0.1 * b2 * b2 * (0.35 + 0.65 * lit);
                ink = ink_beneath(ink, 0xFFFFFF, (specular + glow + held).min(0.94));
            }
            SurfaceStyle::Jelly => {
                // A wide, soft highlight across the upper body.
                let hx = (px - self.w * 0.31) / (self.w * 0.32);
                let hy = (py - self.h * 0.10) / (self.h * 0.11).clamp(3.0 * scale, 10.0 * scale);
                let r = hx * hx + hy * hy;
                if r < 1.0 {
                    let fall = 1.0 - r;
                    ink = ink_beneath(ink, 0xFFF5FD, 0.40 * fall * fall);
                }
                if !deep {
                    // A soft, rounded lip of light along the top edge.
                    let lip = (1.0 - inside / (2.6 * scale)).max(0.0);
                    let lip = lip * lip * (0.53 - 0.42 * depth).max(0.0);
                    if lip > 0.0 {
                        ink = ink_beneath(ink, 0xFFFFFF, lip);
                    }
                }
            }
            SurfaceStyle::Liquid | SurfaceStyle::Frosted => {}
            _ if !self.light => {
                let sheen = 0.05 * (1.0 - py / self.sheen_depth).max(0.0);
                if sheen > 0.0 {
                    ink = ink_over(ink, 0xFFFFFF, (sheen * 255.0).round() as u32);
                }
            }
            _ => {}
        }
        if !deep {
            let rim_alpha = (self.rim_width + distance).clamp(0.0, 1.0)
                * (self.rim_top + (self.rim_bottom - self.rim_top) * depth);
            if rim_alpha > 0.0 {
                ink = ink_over(ink, self.rim, (rim_alpha * 255.0).round() as u32);
            }
        }
        let (ox, oy) = self.origin;
        match self.material {
            SurfaceStyle::Frosted => {
                let backdrop = self.renderer.sample(ox + px, oy + py).unwrap_or(self.tint);
                let grain = ((x.wrapping_mul(7919) ^ y.wrapping_mul(3571)).wrapping_mul(131) & 255) as f64 / 255.;
                let frost = crate::blur::tint(backdrop, self.tint, frosted_tint(self.opacity));
                let haze = 0.026 + 0.085 * (1. - depth) * (1. - 0.45 * px / self.w) + grain * 0.019;
                compose_pixel(
                    ink,
                    mix(frost, 0xE8F7FF, haze),
                    1.0,
                    a,
                )
            }
            SurfaceStyle::Liquid => {
                // Where this pixel looks through the glass: magnified about
                // its thickest point and, inside the bezel, bent outward so
                // the rim shows what lies just beyond it.
                let (tx, ty) = self.thick;
                let base_x = ox + tx + (px - tx) * 0.975;
                let base_y = oy + ty + (py - ty) * 0.975;
                let seen = if deep {
                    self.renderer.sample(base_x, base_y)
                } else {
                    let shift = self.lens * bevel * bevel.sqrt();
                    let look = |amount: f64| {
                        self.renderer
                            .sample_sharp(base_x + normal.0 * amount, base_y + normal.1 * amount)
                    };
                    let face = self
                        .renderer
                        .sample(base_x + normal.0 * shift, base_y + normal.1 * shift);
                    let rim = if shift > 0.05 {
                        // Dispersion: red bends a touch further than blue.
                        match (look(shift * 1.12), look(shift), look(shift * 0.88)) {
                            (Some(r), Some(g), Some(b)) => {
                                Some((r & 0xFF0000) | (g & 0x00FF00) | (b & 0x0000FF))
                            }
                            _ => None,
                        }
                    } else {
                        look(0.0)
                    };
                    // Crisp, lensed content at the rim; softened content
                    // across the face, so busy windows never fight the text.
                    match (face, rim) {
                        (Some(face), Some(rim)) => Some(mix(face, rim, bevel * (2. - bevel))),
                        (face, rim) => face.or(rim),
                    }
                }
                .unwrap_or(self.tint);
                let mut glass = mix(seen, self.tint, self.glass_tint);
                glass = mix(glass, self.veil, 0.035);
                glass = legible(glass, self.light);
                if !deep {
                    // The side away from the light is in the curve's shade.
                    glass = mix(glass, 0x000000, 0.16 * bevel * bevel * (-facing).max(0.0));
                }
                compose_pixel(ink, glass, 1.0, a)
            }
            SurfaceStyle::Jelly => {
                let edge = if deep {
                    0.0
                } else {
                    (1.0 + distance / self.gel_depth).clamp(0.0, 1.0)
                };
                let mut body = if edge > 0.0 {
                    mix(self.gel, self.gel_deep, edge * edge.sqrt())
                } else {
                    self.gel
                };
                // Light scattered inside the body glows below its centre.
                let glow = self.glow_columns[x as usize] * self.glow_rows[y as usize];
                body = mix(body, self.gel_lit, 0.57 * glow);
                let bounce = (1. - (edge - 0.56).abs() * 3.2).max(0.);
                body = mix(body, 0xD4FAFF, 0.20 * depth * depth * bounce * bounce);
                let density =
                    (self.gel_core + (0.97 - self.gel_core).max(0.0) * edge * edge).clamp(0.0, 1.0);
                compose_pixel(ink, body, density, a)
            }
            _ => {
                let grain = if self.material == SurfaceStyle::Solid {
                    0
                } else {
                    ((x.wrapping_mul(17) ^ y.wrapping_mul(31)) & 3) - 1
                };
                let gradient = (5.0 * (1.0 - depth)).round() as i32 + grain;
                let r = (self.background.r + gradient).clamp(0, 255) as u32;
                let g = (self.background.g + gradient).clamp(0, 255) as u32;
                let b = (self.background.b + gradient).clamp(0, 255) as u32;
                compose_pixel(ink, r << 16 | g << 8 | b, self.opacity, a)
            }
        }
    }
}

/// Draw and present one frame. `progress` is the running size transition's
/// eased progress (1.0 when settled); it fades in the target state's body.
/// Where a frame goes: its window `bounds`, the desktop area glass must
/// sample (`cover`: the bounds themselves, or during a change of shape
/// everything the island will pass through) and the pixel scale.
#[derive(Debug, Clone, Copy)]
pub struct Placement {
    pub bounds: Bounds,
    pub cover: Bounds,
    pub scale: f64,
}

// Tile only in space: adjacent keys blend smoothly, with no timed orbit.
fn molten_noise(x: f64, t: f64, cells: i32, seed: u32) -> f64 {
    let x = x * cells as f64;
    let ix = x.floor() as i32;
    let it = t.floor() as i32;
    let smooth = |v: f64| v*v*(3.0-2.0*v);
    let u = smooth(x-x.floor());
    let v = smooth(t-t.floor());
    let row = |j: i32| {
        let hash = |i: i32| {
            let mut n = (i.rem_euclid(cells) as u32).wrapping_mul(0x9e3779b1)
                ^ (j as u32).wrapping_mul(0x85ebca77) ^ seed;
            n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
            n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
            (n ^ (n >> 16)) as f64 / u32::MAX as f64
        };
        hash(ix)*(1.0-u) + hash(ix+1)*u
    };
    row(it)*(1.0-v) + row(it+1)*v
}

fn flare_envelope(age: f64) -> f64 {
    // Each pool gets the same 1.8s rise and 1.8s fall, with zero velocity at both ends.
    let u = (1.0-(age-1.8).abs()/1.8).clamp(0.0,1.0);
    u*u*(3.0-2.0*u)
}

fn molten_light(x: f64, t: f64) -> f64 {
    let warped = x + 0.10*(molten_noise(x,t*0.115,4,17)-0.5);
    let pools = molten_noise(warped,t*0.16,6,31);
    let ripples = molten_noise(warped+0.23,t*0.21,12,53);
    let mut heat = 0.12 + 0.41*pools + 0.11*ripples;
    // Stagger two independent pools; only their position, drift and width vary.
    for phase in [0.0,2.65] {
        let clock = t+phase;
        let event = (clock/5.3).floor();
        let age = clock-event*5.3;
        let seed = event*2.0 + if phase>0.0 {1.0} else {0.0};
        let center = molten_noise(0.0,seed,1,181) + (age-1.8)*0.009*(molten_noise(0.0,seed,1,213)-0.5);
        let width = 0.022+0.053*molten_noise(0.0,seed,1,73);
        let d = ((x-center+0.5).rem_euclid(1.0)-0.5)/width;
        heat += 0.36*flare_envelope(age)*(-d*d).exp();
    }
    heat.min(1.0)
}

// The centre is untouched, so even small text retains its original contrast.
fn rim_key(settings: &Settings) -> Option<(u32, u64)> {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let step = if settings.reduced_motion { 0 } else {
        (START.get_or_init(Instant::now).elapsed().as_millis() / 33) as u64
    };
    settings.flow_border.then_some((settings.brand.unwrap_or(0x2563eb), step))
}

// Arc length, not polar angle: the highlights keep their speed through both caps.
fn spectrum(arc: f64, step: u64, colors: &[u32]) -> (u32, f64) {
    let phase = (arc - (step % 256) as f64 / 256.).rem_euclid(1.);
    let x = phase * colors.len() as f64;
    let i = x.floor() as usize % colors.len();
    let u = x.fract();
    let hue = mix(colors[i], colors[(i+1) % colors.len()], u*u*(3.-2.*u));
    let crest = (0.5 + 0.5*(phase*std::f64::consts::TAU*3.).cos()).powi(3);
    (hue, 0.48 + 0.47*crest)
}

fn paint_rim(pixels: &mut [u32], w: i32, h: i32, scale: f64, key: (u32, u64), pad: i32, liquid: bool, style: Option<&crate::settings::Marquee>) {
    use std::f64::consts::FRAC_PI_2;
    let (thickness,brightness,offset) = style.map_or((1.,1.,0.), |m|
        (m.thickness as f64/100.,m.brightness as f64/100.,m.inset as f64));
    let inset = ((if liquid { 2.0 } else { 0.0 }) + offset) * scale;
    let inset = inset.min((w.min(h) as f64 * 0.5 - 1.).max(0.));
    let r = (island_radius(h, scale) - inset).max(1.0);
    let a = (w as f64 * 0.5 - inset - r).max(0.0);
    let b = (h as f64 * 0.5 - inset - r).max(0.0);
    let quarter = a + b + FRAC_PI_2 * r;
    // Sample once per arc segment rather than evaluating noise per pixel.
    let samples: [(u32,f64); 257] = std::array::from_fn(|i| {
        let arc = i as f64/256.0;
        if let Some(m)=style { spectrum(arc,key.1,&m.colors) } else { (key.0,molten_light(arc,key.1 as f64*0.033)) }
    });
    let stride = w + 2 * pad;
    let band = (7.0 * scale + inset).ceil() as i32;
    pixels.fill(0);
    for y in -pad..h+pad {
        let edge = if y < band || y >= h-band { w+pad } else { (r.ceil() as i32 + band).min(w/2) };
        for x in (-pad..edge).chain((w-edge).max(edge)..w+pad) {
            let dx = (2*x+1-w) as f64 * 0.5;
            let dy = (2*y+1-h) as f64 * 0.5;
            let d = (rounded_distance(dx, dy, a+r, b+r, r) / scale) + 0.55;
            if !(-5.0..11.0).contains(&d) { continue; }
            let u = dx.abs()-a;
            let v = dy.abs()-b;
            let t = if u <= 0.0 { dx.abs() } else if v <= 0.0 {
                quarter-dy.abs()
            } else { a + r*u.atan2(v) };
            let arc = match (dx >= 0.0, dy >= 0.0) {
                (true, false) => t, (true, true) => 2.0*quarter-t,
                (false, true) => 2.0*quarter+t, (false, false) => 4.0*quarter-t,
            } / (4.0*quarter);
            let index = (arc*256.0).clamp(0.0, 256.0);
            let i = (index as usize).min(255);
            let fraction = index-i as f64;
            let shine = samples[i].1 + (samples[i+1].1-samples[i].1)*fraction;
            let line = (0.5 + (0.56 + 1.22*shine)*thickness - d.abs()).clamp(0.0, 1.0);
            let spread = if d > 0.0 { 4.0+6.0*shine.sqrt() } else { 2.5+2.5*shine };
            let halo = (1.0 - d.abs()/spread).max(0.0).powi(2);
            let color = if style.is_some() {
                let hue = mix(samples[i].0,samples[i+1].0,fraction);
                mix(hue,0xffffff,line*(0.05+0.32*shine.powi(3)))
            } else {
                let cold = mix(key.0, 0x87efff, 0.48*shine);
                mix(cold, 0xffffff, line*(0.1 + 0.9*shine))
            };
            let alpha = line*(0.46 + 0.54*shine.sqrt()) + (1.0-line)*halo*(0.14+0.83*shine);
            pixels[((y+pad)*stride+x+pad) as usize] = ink_over(0, color, (255.0*alpha*brightness).round() as u32);
        }
    }
}

impl Renderer {
    pub fn halo_step(&self) -> Option<u64> {
        self.halo_frame.as_ref().map(|f| f.2)
    }

    pub fn update_halo(&mut self, window: &crate::win32::IslandWindow, bounds: Bounds, scale: f64, settings: &Settings) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindowVisible, ShowWindow, SW_SHOWNOACTIVATE};
        let Some(key) = rim_key(settings) else {
            if self.halo_frame.take().is_some() { window.hide_halo(); }
            return;
        };
        let liquid = window.material() == SurfaceStyle::Liquid;
        let frame = (bounds, key.0, key.1, liquid, scale, settings.rgb_border.then(||settings.marquee.clone()));
        if self.halo_frame.as_ref() == Some(&frame) { return; }
        let Some(hwnd) = window.halo_handle() else { return; };
        let pad = (11.0*scale).ceil() as i32;
        let size = SIZE { cx: bounds.width+2*pad, cy: bounds.height+2*pad };
        let position = POINT { x: bounds.x-pad, y: bounds.y-pad };
        let origin = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: self.badge.map_or(self.media_alpha.unwrap_or(255), |b| b.alpha), AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe {
            if self.halo.as_ref().map_or(true, |s| s.width != size.cx || s.height != size.cy) {
                self.halo = Surface::new(size.cx, size.cy).ok();
            }
            let Some(surface) = self.halo.as_ref() else { return; };
            let pixels = std::slice::from_raw_parts_mut(surface.pixels, (size.cx*size.cy) as usize);
            paint_rim(pixels, bounds.width, bounds.height, scale, key, pad, liquid, frame.5.as_ref());
            if UpdateLayeredWindow(hwnd, std::ptr::null_mut(),
                &position,
                &size,
                surface.dc, &origin, 0, &blend, ULW_ALPHA) != 0 {
                if IsWindowVisible(hwnd) == 0 { ShowWindow(hwnd, SW_SHOWNOACTIVATE); }
                self.halo_frame = Some(frame);
            }
        }
    }
}

pub fn draw(
    renderer: &mut Renderer,
    window: &crate::win32::IslandWindow,
    placement: Placement,
    model: &IslandModel,
    settings: &Settings,
    progress: f64,
) -> Result<bool, String> {
    let Placement {
        bounds,
        cover: _,
        scale,
    } = placement;
    if bounds.is_empty() {
        return Ok(false);
    }
    if renderer.font_selection != settings.host_font {
        renderer.font_registration = crate::host_font::Registration::load(&settings.host_font);
        renderer.font_selection = settings.host_font.clone();
        renderer.ink = None;
        renderer.last_frame = None;
    }
    unsafe {
        if renderer
            .gpu_retry
            .is_some_and(|retry| Instant::now() >= retry)
        {
            renderer.gpu_retry = None;
            if window.restore_gpu_material() {
                renderer.last_bounds = None;
                renderer.last_frame = None;
            }
        }
        let requested = window.material();
        if requested.samples_backdrop() {
            renderer.backdrop = None;
            if renderer
                .gpu
                .as_ref()
                .is_some_and(|g| !g.matches_output(bounds))
            {
                renderer.gpu = None;
            }
            if renderer.gpu.is_none() && renderer.badge.is_none() {
                match crate::gpu_glass::Glass::new(window.handle(), bounds) {
                    Ok(gpu) => renderer.gpu = Some(gpu),
                    Err(error) => {
                        window.fallback_to_translucent(&error);
                        renderer.gpu_retry = Some(Instant::now() + Duration::from_secs(10));
                    }
                }
            }
            if renderer.gpu.is_some() {
                let started = Instant::now();
                let ink = compose(
                    renderer, requested, bounds, scale, model, settings, progress,
                )?;
                let pixels = std::slice::from_raw_parts_mut(
                    ink.surface.pixels,
                    (bounds.width * bounds.height) as usize,
                );
                let gpu = renderer.gpu.as_mut().unwrap();
                match gpu.draw(bounds, scale, settings, renderer.pointer, pixels) {
                    Ok(painted) => {
                        renderer.samples = gpu.samples;
                        renderer.sample_micros = started.elapsed().as_micros() as u64;
                        return Ok(painted);
                    }
                    Err(error) => {
                        // Drop DComp before switching the same HWND to a
                        // layered translucent fallback; no stale glass remains.
                        renderer.gpu = None;
                        renderer.last_bounds = None;
                        renderer.last_frame = None;
                        renderer.gpu_retry = Some(Instant::now() + Duration::from_secs(10));
                        window.fallback_to_translucent(&error);
                    }
                }
            }
        } else {
            renderer.backdrop = None;
            renderer.gpu = None;
        }
        // Read after sampling: a failed capture has just downgraded it.
        let material = window.material();
        // Skip the frame outright when nothing it depends on changed: the
        // desktop sample, the shape, the pointer, the words and the tint.
        let frame = format!(
            "{bounds:?}|{scale:.4}|{progress:.3}|{material:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}",
            (renderer.generation,renderer.fold,settings.brand,renderer.music_step,renderer.media_alpha,&model.stats,settings.system_scene,
             model.music.as_ref().map(|t|(&t.title,&t.artist,t.playing,t.position,t.duration,t.controls,t.tint))),
            (renderer.pointer,&renderer.transfer),
            model.state(),
            model.compact_label(),
            model.ambient(),
            model.focus().map(|a| (a.state, a.progress.as_ref().and_then(|p| p.fraction()))),
            settings.background_color,
            settings.background_opacity,
            model.account(),
            renderer.backdrop.as_ref().map_or(0, |b| b.region.x ^ b.region.y << 16),
        );
        if renderer.last_frame.as_deref() == Some(frame.as_str()) { return Ok(false); }
        let foreground = compose(renderer, material, bounds, scale, model, settings, progress)?;
        let surface = &foreground.surface;
        let pixels = std::slice::from_raw_parts(surface.pixels, (bounds.width*bounds.height) as usize);
        if renderer.badge.is_none() && renderer.last_bounds == Some(bounds) && renderer.last_pixels == pixels {
            renderer.last_frame = Some(frame);
            return Ok(false);
        }
        let source = POINT { x: 0, y: 0 };
        let position = POINT {
            x: bounds.x,
            y: bounds.y,
        };
        let size = SIZE {
            cx: bounds.width,
            cy: bounds.height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: renderer.badge.map_or(renderer.media_alpha.unwrap_or(255), |b| b.alpha),
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // A new DIB needs an explicit destination extent even when the
        // capsule has not moved. Null geometry left stale glyphs on screen
        // until the next hover/resize. Identical frames are skipped above.
        if UpdateLayeredWindow(
            window.handle(),
            std::ptr::null_mut(),
            &position,
            &size,
            surface.dc,
            &source,
            0,
            &blend,
            ULW_ALPHA,
        ) == 0
        {
            return Err(format!("灵动岛画面提交失败：{}", std::io::Error::last_os_error()));
        }
        renderer.last_pixels.fill(0);
        renderer.last_pixels.clear();
        renderer.last_pixels.extend_from_slice(pixels);
        renderer.last_bounds = Some(bounds);
        renderer.last_frame = Some(frame);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glass_sampling_is_bounded_and_includes_the_composited_desktop() {
        assert_ne!(DESKTOP_COPY_ROP & CAPTUREBLT, 0);
        assert_eq!(
            background_interval(SurfaceStyle::Frosted, 0),
            Duration::from_millis(100)
        );
        assert_eq!(
            background_interval(SurfaceStyle::Frosted, 5),
            Duration::from_millis(250)
        );
        assert_eq!(
            background_interval(SurfaceStyle::Liquid, 0),
            Duration::from_millis(66)
        );
        assert_eq!(
            background_interval(SurfaceStyle::Liquid, 8),
            Duration::from_millis(200)
        );
    }

    #[test]
    fn windows_text_is_terminated_and_counts_utf16_not_utf8_bytes() {
        assert_eq!(windows_text_buffer(""), vec![0]);
        let text = windows_text_buffer("中文🕒");
        assert_eq!(text.last(), Some(&0));
        assert_eq!(text.len() - 1, 4);
        assert_eq!(
            String::from_utf16(&text[..text.len() - 1]).unwrap(),
            "中文🕒"
        );
    }

    #[test]
    fn glyph_mask_has_smooth_neutral_edges_at_fractional_scale() {
        unsafe {
            let surface = Surface::new(240, 42).unwrap();
            for text in ["灵动岛 充电中", "23:56:08 / 89%"] {
                let rect = RECT { left: 0, top: 0, right: 240, bottom: 42 };
                surface.bar(rect, 0);
                surface.label(text, rect, 12.0 * 1.3, false, 0xffffff);
                let pixels = std::slice::from_raw_parts(surface.pixels, 240 * 42);
                let mut tones = std::collections::BTreeSet::new();
                for &p in pixels {
                    let gray = p & 255;
                    assert_eq!(p & 0xffffff, gray * 0x010101);
                    if gray > 0 && gray < 255 { tones.insert(gray); }
                }
                eprintln!("{text}: {} intermediate grays", tones.len());
                assert!(tones.len() >= 8);
            }
        }
    }

    #[test]
    fn empty_and_clipped_text_never_enters_native_drawing() {
        unsafe {
            let surface = Surface::new(32, 32).unwrap();
            let pixels = std::slice::from_raw_parts_mut(surface.pixels, 32 * 32);
            pixels.fill(0);
            let rect = RECT {
                left: 0,
                top: 0,
                right: 32,
                bottom: 32,
            };
            surface.label("", rect, 12.0, false, 0xFFFFFF);
            surface.paragraph("", rect, 12.0, 0xFFFFFF);
            surface.label("clipped", RECT { right: 0, ..rect }, 12.0, false, 0xFFFFFF);
            surface.label("clipped", RECT { bottom: 0, ..rect }, 12.0, false, 0xFFFFFF);
            surface.label("invalid", rect, f64::NAN, false, 0xFFFFFF);
            GdiFlush();
            assert!(pixels.iter().all(|&p| p == 0));
        }
    }
    /// Explicit desktop integration check. The backdrop covers the complete
    /// sampling rectangle with our own pixels; no other app is captured/exported.
    #[test]
    #[ignore = "requires an unlocked interactive Windows desktop"]
    fn native_glass_blurs_background_not_text_and_does_not_sample_itself() {
        crate::gpu_glass::test_live_capture();
    }
    fn gallery_model(
        state: IslandState,
        focus: Option<crate::activity::LiveActivity>,
    ) -> IslandModel {
        use crate::activity::{ActivityProgress, ActivityState, LiveActivity, ProviderKind};
        let mut model = IslandModel::new();
        model.set_ambient(Some(crate::ambient::AmbientContent {
            icon: Some(
                if focus.is_some() {
                    "{icon.status}"
                } else {
                    "{icon.clock}"
                }
                .into(),
            ),
            clock: Some("12:34".into()),
            date: "2026-10-09 · 周五".into(),
            text: "专注当下 · Focus".into(),
            peek_text: Some("2026-10-09 · 周五 · 剩余 68%".into()),
            expanded_text: Some(
                "周五 · 专注当下\n2026-10-09 12:34\n剩余额度 68%，2 小时 14 分后重置".into(),
            ),
            rich: None,
        }));
        if let Some(focus) = focus {
            let stack = vec![
                focus.clone(),
                LiveActivity::running("w", ProviderKind::Mock, "demo", "Mock approval 2")
                    .with_subtitle("Waiting for you")
                    .with_state(ActivityState::Waiting),
                LiveActivity::running("s", ProviderKind::Mock, "demo", "Mock completion 3")
                    .with_subtitle("Finished")
                    .with_state(ActivityState::Success)
                    .with_progress(ActivityProgress::determinate(20.0, 20.0)),
            ];
            model.set_content(Some(focus), stack, 1, None);
        }
        match state {
            IslandState::Peek => model.set_hovered(true),
            IslandState::Expanded => model.toggle_expanded(),
            _ => {}
        }
        assert_eq!(model.state(), state);
        model
    }

    #[test]
    fn system_strip_renders_below_existing_content() {
        let mut settings = Settings {
            custom_text: "{icon.clock} **10:30**".into(),
            expanded_text: "**12月22日**{space}周二\n{card.codex.remaining}{card.claude.remaining}{card.gemini.remaining}{card.deepseek.remaining}\n主力机 · 38%".into(),
            ..Default::default()
        };
        let mut model = IslandModel::new();
        model.set_ambient(crate::ambient::content_at(&settings, None));
        model.toggle_expanded();
        model.stats = crate::performance::Stats {
            loads: [Some(22),Some(39),Some(87)], uptime: "5天 04时13分".into()
        };
        let monitor = crate::display::MonitorMetrics {x:0,y:0,width:1920,height:1080,scale:1.,primary:true};
        let b = crate::overlay::model_bounds(&model,&monitor,&settings,12.);
        assert_eq!(b.height,324);
        let mut renderer=Renderer::default();
        unsafe {
            compose(&mut renderer, SurfaceStyle::Solid,b,1.,&model,&settings,1.).unwrap();
        }
        let ink=&renderer.ink.as_ref().unwrap().1;
        assert!(ink[287*b.width as usize..].iter().any(|p| *p!=0));
        write_scene("system",b,ink,&|_,_|0x15202D);
        settings.system_scene=false;
        assert_eq!(crate::overlay::model_bounds(&model,&monitor,&settings,12.).height,260);
    }

    #[test]
    fn rich_text_draws_inline_icons_alignment_styles_and_wrapped_unicode() {
        let settings = Settings {
            custom_text: "**专注** {icon.clock}{space}12:34".into(),
            peek_text: "*悬停* {icon.status}{space}75%".into(),
            expanded_text: "**今日** {icon.clock}\n*斜体* 与 ~~删除线~~\n这是很长的一段中文　有全角空格，用来检查自动换行，图标 {icon.status} 也能在文字中间。\n左{space}中{space}右".into(),
            ..Default::default()
        };
        let mut renderer = Renderer::default();
        let mut model = IslandModel::new();
        model.set_ambient(crate::ambient::content_at(&settings, None));
        let bounds = |state: IslandState| {
            let (width, height) = state.logical_size();
            Bounds {
                x: 0,
                y: 0,
                width: width as i32,
                height: height as i32,
            }
        };
        for state in [
            IslandState::Compact,
            IslandState::Peek,
            IslandState::Expanded,
        ] {
            match state {
                IslandState::Peek => model.set_hovered(true),
                IslandState::Expanded => model.toggle_expanded(),
                _ => {}
            }
            let bounds = bounds(state);
            unsafe {
                compose(
                    &mut renderer,
                    SurfaceStyle::Solid,
                    bounds,
                    1.0,
                    &model,
                    &settings,
                    1.0,
                )
                .unwrap();
            }
            let ink = &renderer.ink.as_ref().unwrap().1;
            let pixels = |x0: usize, x1: usize, y0: usize, y1: usize| {
                (y0..y1)
                    .flat_map(|y| (x0..x1).map(move |x| ink[y * bounds.width as usize + x]))
                    .filter(|v| *v >> 24 > 0)
                    .count()
            };
            assert!(pixels(14, 120, 0, 32) > 20, "author content must render");
            assert!(
                pixels(
                    bounds.width as usize - 60,
                    bounds.width as usize - 14,
                    0,
                    32
                ) > 10,
                "spacer aligns right text to the edge"
            );
            assert_eq!(pixels(0, 13, 0, 32), 0, "no fixed prefix icon");
            if state == IslandState::Expanded {
                assert!(pixels(22, bounds.width as usize - 22, 54, 240) > 50);
            }
            write_scene(&format!("rich-{state:?}"), bounds, ink, &|_, _| 0x15202D);
        }
        model.set_hovered(false);
        model.toggle_expanded();
        model.set_ambient(crate::ambient::content_at(&settings, None));
        let compact = bounds(IslandState::Compact);
        unsafe {
            compose(
                &mut renderer,
                SurfaceStyle::Solid,
                compact,
                1.0,
                &model,
                &settings,
                1.0,
            )
            .unwrap();
        }
        let strong = renderer.ink.as_ref().unwrap().clone();
        let plain = Settings {
            custom_text: "专注 {icon.clock}{space}12:34".into(),
            ..settings.clone()
        };
        model.set_ambient(crate::ambient::content_at(&plain, None));
        unsafe {
            compose(
                &mut renderer,
                SurfaceStyle::Solid,
                compact,
                1.0,
                &model,
                &plain,
                1.0,
            )
            .unwrap();
        }
        assert_ne!(
            renderer.ink.as_ref().unwrap(),
            &strong,
            "style-only changes must invalidate glyph cache"
        );
    }

    #[test]
    fn clearing_icon_and_text_leaves_no_hidden_native_ink() {
        let settings = Settings::default();
        let model = gallery_model(IslandState::Compact, None);
        let bounds = Bounds {
            x: 0,
            y: 0,
            width: 232,
            height: 32,
        };
        let mut empty = IslandModel::new();
        empty.set_ambient(Some(Default::default()));
        let mut renderer = Renderer::default();
        unsafe {
            compose(
                &mut renderer,
                SurfaceStyle::Solid,
                bounds,
                1.0,
                &model,
                &settings,
                1.0,
            )
            .unwrap();
        }
        assert!(renderer.ink.as_ref().unwrap().1.iter().any(|v| *v != 0));
        unsafe {
            compose(
                &mut renderer,
                SurfaceStyle::Solid,
                bounds,
                1.0,
                &empty,
                &settings,
                1.0,
            )
            .unwrap();
        }
        assert!(
            renderer.ink.as_ref().unwrap().1.iter().all(|v| *v == 0),
            "cleared text must not restore a clock, date, status dot or module name"
        );
    }

    /// A desktop worth looking at glass over: a dusk wallpaper with soft
    /// colour pools and a sharp light app window crossing the island's top.
    fn wallpaper(x: i32, y: i32) -> u32 {
        let (fx, fy) = (x as f64, y as f64);
        let pool =
            |cx: f64, cy: f64, r: f64| (1.0 - ((fx - cx).hypot(fy - cy) / r)).max(0.0).powi(2);
        let mut c = mix(0x1B2B52, 0x3A2266, ((fx + fy) / 700.0).clamp(0.0, 1.0));
        c = mix(c, 0xF59E0B, pool(40.0, 90.0, 150.0));
        c = mix(c, 0x22D3EE, pool(420.0, 40.0, 170.0));
        c = mix(c, 0xEC4899, pool(260.0, 300.0, 200.0));
        // An app window: white sheet, title bar, coloured lines of "text".
        if (110..360).contains(&x) && (-60..34).contains(&y) {
            c = if y < -42 { 0xE3E8F0 } else { 0xF7F9FC };
            let line = (y + 36).rem_euclid(14);
            if y > -38 && line < 5 {
                let row = (y + 36).div_euclid(14);
                let end = 330 - row * 37 % 120;
                if x > 128 && x < end {
                    c = [0x4F8CFF, 0xF472B6, 0x34D399, 0xF97316, 0x8B5CF6]
                        [(row.rem_euclid(5)) as usize];
                }
            }
        }
        c
    }

    /// With QING_ISLAND_GALLERY set, also write the island composited over
    /// its desktop with a margin, so glass can be judged in context.
    #[test]
    fn media_frames_update_between_samples() {
        let mut model = IslandModel::new();
        model.music = Some(crate::music::Track {
            video:true, app_label:"Microsoft Edge", title:"Video test".into(),
            artist:String::new(),source:"msedge.exe".into(),playing:true,
            duration:8.,position:2.,sampled:std::time::Instant::now(),rate:2.,art:Default::default(),
            tint:0x58adff,controls:[false,true,false],seekable:true,
        });
        model.set_ambient(None);
        let settings=Settings::default();
        let mut renderer=Renderer::default();
        let mut pixels=|model:&IslandModel,w,h,elapsed|{
            renderer.media_elapsed=elapsed;
            let b=Bounds{x:0,y:0,width:w,height:h};
            unsafe {
                let surface=compose(&mut renderer,SurfaceStyle::Solid,b,1.,model,&settings,1.).unwrap();
                std::slice::from_raw_parts(surface.surface.pixels,(w*h) as usize).to_vec()
            }
        };
        assert_ne!(pixels(&model,68,32,0.), pixels(&model,68,32,0.65));
        model.set_hovered(true);
        assert_ne!(pixels(&model,314,132,0.), pixels(&model,314,132,0.65));
        model.toggle_expanded();
        assert_ne!(pixels(&model,362,178,0.), pixels(&model,362,178,0.65));
        let before=pixels(&model,362,178,0.);
        model.music.as_mut().unwrap().playing=false;
        assert_ne!(before,pixels(&model,362,178,0.));
    }

    #[test]
    #[ignore="reads current media session; optionally writes native gallery"]
    fn playing_gallery() {
        let player = crate::music::Player::start((true,true)).unwrap();
        let mut model = IslandModel::new();
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            model.music=player.snapshot();
            if model.music.is_some(){break}
        }
        let track=model.music.as_ref().expect("No active song");
        assert_eq!(track.button(314.,157.,107.),Some(1));
        assert_eq!(crate::music::seek_at(362.,181.,77.),Some(0.5));
        model.set_ambient(None);
        let settings=Settings::default();
        let mut renderer=Renderer::default();
        for (name,w,h) in [("compact",68,32),("peek",314,132),("expanded",362,178)]{
            if name=="peek"{model.set_hovered(true);}
            if name=="expanded"{model.toggle_expanded();}
            let b=Bounds{x:0,y:0,width:w*2,height:h*2};
            unsafe{
                let surface=compose(&mut renderer,SurfaceStyle::Solid,b,2.,&model,&settings,1.).unwrap();
                let pixels=std::slice::from_raw_parts(surface.surface.pixels,(b.width*b.height) as usize);
                write_scene(name,b,pixels,&|_,_|0xffdfe8f4);
            }
        }
    }

    fn write_scene(name: &str, bounds: Bounds, pixels: &[u32], desktop: &dyn Fn(i32, i32) -> u32) {
        let Some(folder) = std::env::var_os("QING_ISLAND_GALLERY") else {
            return;
        };
        let margin = 36;
        let (w, h) = (bounds.width + margin * 2, bounds.height + margin * 2);
        let mut scene = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let (ix, iy) = (x - margin, y - margin);
                let under = desktop(ix, iy);
                let over = if ix >= 0 && iy >= 0 && ix < bounds.width && iy < bounds.height {
                    pixels[(iy * bounds.width + ix) as usize]
                } else {
                    0
                };
                // Premultiplied over: result = over + under * (1 - alpha).
                let inverse = 255 - (over >> 24);
                let mut out = 0xFF000000;
                for shift in [0, 8, 16] {
                    let v =
                        ((over >> shift) & 255) + (((under >> shift) & 255) * inverse + 127) / 255;
                    out |= v.min(255) << shift;
                }
                scene.push(out);
            }
        }
        let path = std::path::Path::new(&folder).join(format!("{name}-scene.bmp"));
        let bytes = 54 + scene.len() * 4;
        let mut bmp = Vec::with_capacity(bytes);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(bytes as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&w.to_le_bytes());
        bmp.extend_from_slice(&(-h).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&32u16.to_le_bytes());
        bmp.extend_from_slice(&[0; 24]);
        for pixel in &scene {
            bmp.extend_from_slice(&pixel.to_le_bytes());
        }
        std::fs::write(path, &bmp).unwrap();
    }

    /// Wide colour stripes: the synthetic desktop most tests stand on.
    fn stripes(x: i32, _y: i32) -> u32 {
        match (x.rem_euclid(36)) / 12 {
            0 => 0xEA78B8,
            1 => 0x50C4D7,
            _ => 0xF6C445,
        }
    }

    fn compose_pixels(
        model: &IslandModel,
        settings: &Settings,
        material: SurfaceStyle,
        scale: f64,
        progress: f64,
        name: &str,
    ) -> (Bounds, Vec<u32>) {
        compose_over(model, settings, material, scale, progress, name, &stripes)
    }

    /// Compose with a synthetic desktop painted in screen coordinates, run
    /// through the same processing a real sample of that glass gets.
    fn compose_over(
        model: &IslandModel,
        settings: &Settings,
        material: SurfaceStyle,
        scale: f64,
        progress: f64,
        name: &str,
        desktop: &dyn Fn(i32, i32) -> u32,
    ) -> (Bounds, Vec<u32>) {
        let (w, h) = model.state().logical_size();
        let bounds = Bounds {
            x: 0,
            y: 0,
            width: (w * scale).round() as i32,
            height: (h * scale).round() as i32,
        };
        let mut renderer = Renderer::default();
        if material.samples_backdrop() {
            let pad = 48;
            let region = Bounds {
                x: -pad,
                y: -pad,
                width: bounds.width + pad * 2,
                height: bounds.height + pad * 2,
            };
            let factor = if material == SurfaceStyle::Liquid {
                1
            } else {
                2
            };
            let (sw, sh) = (
                ((region.width + factor - 1) / factor) as usize,
                ((region.height + factor - 1) / factor) as usize,
            );
            let raw = (0..sw * sh)
                .map(|i| {
                    desktop(
                        region.x + (i % sw) as i32 * factor,
                        region.y + (i / sw) as i32 * factor,
                    )
                })
                .collect::<Vec<u32>>();
            let radius = if material == SurfaceStyle::Liquid {
                liquid_radius(scale)
            } else {
                frost_radius(settings.frost_blur, scale)
            };
            let processed = process(&raw, sw, sh, radius, material).unwrap();
            renderer.backdrop = Some(Backdrop::new(
                material, region, bounds, sw, sh, raw, processed,
            ));
        }
        let pixels = unsafe {
            let surface = compose(
                &mut renderer,
                material,
                bounds,
                scale,
                model,
                settings,
                progress,
            )
            .unwrap();
            std::slice::from_raw_parts(
                surface.surface.pixels,
                (bounds.width * bounds.height) as usize,
            )
            .to_vec()
        };
        if let Some(folder) = std::env::var_os("QING_ISLAND_GALLERY") {
            // Test-only review images of our own composed card.
            let path = std::path::Path::new(&folder).join(format!("{name}.bmp"));
            let bytes = 54 + pixels.len() * 4;
            let mut bmp = Vec::with_capacity(bytes);
            bmp.extend_from_slice(b"BM");
            bmp.extend_from_slice(&(bytes as u32).to_le_bytes());
            bmp.extend_from_slice(&[0; 4]);
            bmp.extend_from_slice(&54u32.to_le_bytes());
            bmp.extend_from_slice(&40u32.to_le_bytes());
            bmp.extend_from_slice(&bounds.width.to_le_bytes());
            bmp.extend_from_slice(&(-bounds.height).to_le_bytes());
            bmp.extend_from_slice(&1u16.to_le_bytes());
            bmp.extend_from_slice(&32u16.to_le_bytes());
            bmp.extend_from_slice(&[0; 24]);
            for pixel in &pixels {
                bmp.extend_from_slice(&pixel.to_le_bytes());
            }
            std::fs::write(path, &bmp).unwrap();
        }
        write_scene(name, bounds, &pixels, desktop);
        (bounds, pixels)
    }

    #[test]
    fn every_state_composes_off_screen_with_orb_rim_and_faded_body() {
        use crate::activity::{ActivityProgress, LiveActivity, ProviderKind};
        let dark = Settings::default();
        let light = Settings {
            background_color: crate::settings::RgbColor {
                r: 240,
                g: 232,
                b: 215,
            },
            ..Settings::default()
        };
        let task = LiveActivity::running("p", ProviderKind::Mock, "demo", "Mock export")
            .with_subtitle("Compressing assets")
            .with_progress(ActivityProgress::determinate(5.0, 20.0));
        let channel = |p: u32, shift: u32| (p >> shift) & 255;
        let lum = |p: u32| channel(p, 16) + channel(p, 8) + channel(p, 0);
        for (tag, settings) in [("dark", &dark), ("light", &light)] {
            for (state, focus) in [
                (IslandState::Compact, None),
                (IslandState::Compact, Some(task.clone())),
                (IslandState::Peek, None),
                (IslandState::Expanded, None),
                (IslandState::Expanded, Some(task.clone())),
            ] {
                let model = gallery_model(state, focus.clone());
                for scale in [1.0, 1.5] {
                    let name = format!(
                        "{tag}-{}-{}-{}",
                        state.as_str(),
                        if focus.is_some() { "task" } else { "ambient" },
                        (scale * 100.0) as i32
                    );
                    let (bounds, pixels) =
                        compose_pixels(&model, settings, SurfaceStyle::Solid, scale, 1.0, &name);
                    let at = |x: i32, y: i32| pixels[(y * bounds.width + x) as usize];
                    // Rounded corners are fully transparent; the body is opaque.
                    assert_eq!(at(0, 0), 0);
                    assert_eq!(at(bounds.width / 2, bounds.height - 3) >> 24, 255);
                    // The rim separates the edge from the body.
                    let edge = at(bounds.width - 1, bounds.height / 2);
                    let inner = at(bounds.width - 4, bounds.height / 2);
                    if tag == "dark" {
                        assert!(lum(edge) > lum(inner) + 20, "{name}: no lit rim");
                    } else {
                        assert!(lum(edge) + 20 < lum(inner), "{name}: no ink rim");
                    }
                }
            }
            // Progress ring: the swept quarter is accent, the rest only a track.
            let model = gallery_model(IslandState::Compact, Some(task.clone()));
            let (bounds, pixels) = compose_pixels(
                &model,
                settings,
                SurfaceStyle::Solid,
                2.0,
                1.0,
                &format!("{tag}-ring-200"),
            );
            let at = |x: f64, y: f64| {
                pixels[((y * 2.0) as i32 * bounds.width + (x * 2.0) as i32) as usize]
            };
            let swept = at(21.0 + 4.5, 16.0 - 4.5);
            let unswept = at(21.0 - 4.5, 16.0 + 4.5);
            let tint = |p: u32| (channel(p, 0) as i32 - channel(p, 16) as i32).abs();
            assert!(
                tint(swept) > tint(unswept) + 25,
                "{tag}: progress ring not swept ({swept:08x} vs {unswept:08x})"
            );
        }
        // The expanded body fades with the morph; the header never does.
        let model = gallery_model(IslandState::Expanded, None);
        let (_, start) = compose_pixels(
            &model,
            &dark,
            SurfaceStyle::Solid,
            1.0,
            0.0,
            "dark-morph-start",
        );
        let (bounds, end) = compose_pixels(
            &model,
            &dark,
            SurfaceStyle::Solid,
            1.0,
            1.0,
            "dark-morph-end",
        );
        let count = |pixels: &[u32], rows: std::ops::Range<i32>, columns: std::ops::Range<i32>| {
            rows.flat_map(|y| {
                columns
                    .clone()
                    .map(move |x| (y * bounds.width + x) as usize)
            })
            .filter(|&i| channel(pixels[i], 8) > 160)
            .count()
        };
        assert_eq!(
            count(&start, 56..213, 22..300),
            0,
            "body visible before the morph"
        );
        assert!(
            count(&end, 56..213, 22..300) > 40,
            "expanded body text missing"
        );
        assert_eq!(
            count(&start, 6..26, 34..140),
            count(&end, 6..26, 34..140),
            "the header must not fade during a morph"
        );
        assert!(count(&end, 6..26, 34..140) > 20, "header text missing");
    }

    #[test]
    fn frosted_glass_is_blurred_vivid_and_keeps_text_crisp() {
        let model = gallery_model(IslandState::Peek, None);
        let settings = Settings {
            surface_style: SurfaceStyle::Frosted,
            background_opacity: 0.45,
            ..Settings::default()
        };
        let (bounds, pixels) = compose_pixels(
            &model,
            &settings,
            SurfaceStyle::Frosted,
            1.5,
            1.0,
            "frosted-peek-150",
        );
        let at = |x: i32, y: i32| pixels[(y * bounds.width + x) as usize];
        let channel = |p: u32, shift: u32| ((p >> shift) & 255) as i32;
        // 12 px stripes (6 px at half resolution) are gone, not merely softened.
        let row = bounds.height - 10;
        let (a, b) = (at(260, row), at(272, row));
        for shift in [0, 8, 16] {
            assert!(
                (channel(a, shift) - channel(b, shift)).abs() <= 14,
                "{a:08x} vs {b:08x}"
            );
        }
        // ...yet the glass is not a flat tint: the desktop's colour survives.
        let spread = (0..bounds.width)
            .map(|x| channel(at(x, row), 16) - channel(at(x, row), 0))
            .fold((i32::MAX, i32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        assert!(spread.1 - spread.0 > 6, "frost lost all colour: {spread:?}");
        assert!(
            pixels
                .iter()
                .any(|&p| channel(p, 0) > 225 && channel(p, 8) > 225 && (p >> 24) == 255),
            "text must stay crisp on top of the frost"
        );
        for &p in &pixels {
            for shift in [0, 8, 16] {
                assert!(((p >> shift) & 255) <= p >> 24, "not premultiplied");
            }
        }
    }

    #[test]
    fn every_material_renders_over_a_real_looking_desktop() {
        for state in [
            IslandState::Compact,
            IslandState::Peek,
            IslandState::Expanded,
        ] {
            let model = gallery_model(state, None);
            for (material, opacity) in [
                (SurfaceStyle::Solid, 1.0),
                (SurfaceStyle::Translucent, 0.6),
                (SurfaceStyle::Frosted, 0.45),
                (SurfaceStyle::Frosted, 0.72),
                (SurfaceStyle::Liquid, 0.35),
                (SurfaceStyle::Liquid, 0.6),
                (SurfaceStyle::Jelly, 0.6),
            ] {
                let settings = Settings {
                    surface_style: material,
                    background_opacity: opacity,
                    ..Settings::default()
                };
                let name = format!(
                    "look-{}-{}-{}",
                    material.as_str(),
                    (opacity * 100.0) as i32,
                    state.as_str()
                );
                let (_, pixels) =
                    compose_over(&model, &settings, material, 1.5, 1.0, &name, &wallpaper);
                assert!(pixels.iter().any(|&p| p >> 24 == 255));
            }
        }
    }

    #[test]
    fn liquid_glass_lenses_the_desktop_at_its_rim() {
        // Red beyond the island's left edge, green everywhere else. Clear
        // glass shows green; only refraction can bring red inside the rim.
        let model = gallery_model(IslandState::Compact, None);
        let settings = Settings {
            surface_style: SurfaceStyle::Liquid,
            background_opacity: 0.35,
            ..Settings::default()
        };
        let (bounds, pixels) = compose_over(
            &model,
            &settings,
            SurfaceStyle::Liquid,
            1.5,
            1.0,
            "liquid-lens-150",
            &|x, _| if x < 0 { 0xFF2020 } else { 0x20C040 },
        );
        let at = |x: i32, y: i32| pixels[(y * bounds.width + x) as usize];
        let red = |p: u32| ((p >> 16) & 255) as i32;
        let green = |p: u32| ((p >> 8) & 255) as i32;
        // The glass sits 3 px (2 logical) inside its window at 150%.
        let rim = at(5, bounds.height / 2);
        assert!(
            red(rim) > green(rim),
            "rim must show what lies beyond it: {rim:08x}"
        );
        let face = at(bounds.width - 6, bounds.height / 2);
        assert!(
            green(face) > red(face) + 60,
            "the far side sees straight through: {face:08x}"
        );
        // Dispersion: across the lensed rim the channels separate.
        assert!((3..11).any(|x| {
            let p = at(x, bounds.height / 2);
            red(p) > 40 && green(p) > 40
        }));
    }

    #[test]
    fn liquid_glass_lights_its_rim_from_above_and_adapts_its_ink() {
        let model = gallery_model(IslandState::Peek, None);
        let settings = Settings {
            surface_style: SurfaceStyle::Liquid,
            background_opacity: 0.35,
            ..Settings::default()
        };
        let lum = |p: u32| ((p >> 16) & 255) + ((p >> 8) & 255) + (p & 255);
        let (bounds, grey) = compose_over(
            &model,
            &settings,
            SurfaceStyle::Liquid,
            1.5,
            1.0,
            "liquid-grey-peek-150",
            &|_, _| 0x707070,
        );
        let at = |x: i32, y: i32| grey[(y * bounds.width + x) as usize];
        let top = at(bounds.width / 2, 3);
        let bottom = at(bounds.width / 2, bounds.height - 4);
        assert!(lum(top) > lum(bottom) + 60, "the light comes from above");
        // Text over a bright desktop turns dark; over a dark one, light.
        let text = |pixels: &[u32], dark: bool| {
            (14..38)
                .flat_map(|y| (60..200).map(move |x| (y * bounds.width + x) as usize))
                .filter(|&i| {
                    if dark {
                        lum(pixels[i]) < 200
                    } else {
                        lum(pixels[i]) > 690
                    }
                })
                .count()
        };
        let (_, white) = compose_over(
            &model,
            &settings,
            SurfaceStyle::Liquid,
            1.5,
            1.0,
            "liquid-white-peek-150",
            &|_, _| 0xF4F4F4,
        );
        let (_, black) = compose_over(
            &model,
            &settings,
            SurfaceStyle::Liquid,
            1.5,
            1.0,
            "liquid-black-peek-150",
            &|_, _| 0x101010,
        );
        assert!(text(&white, true) > 40, "dark ink on a bright desktop");
        assert!(text(&black, false) > 40, "light ink on a dark desktop");
        assert!(liquid_is_light(230.0, 30.0, liquid_tint(0.35)));
        assert!(!liquid_is_light(230.0, 30.0, liquid_tint(1.0)) || liquid_tint(1.0) < 0.6);
        assert_eq!(liquid_tint(0.35), 0.0);
        // Gallery frames with the real stage colours.
        compose_over(
            &model,
            &settings,
            SurfaceStyle::Liquid,
            1.5,
            1.0,
            "liquid-stripes-peek-150",
            &stripes,
        );
        compose_over(
            &gallery_model(IslandState::Expanded, None),
            &settings,
            SurfaceStyle::Liquid,
            1.5,
            1.0,
            "liquid-stripes-expanded-150",
            &stripes,
        );
    }

    #[test]
    fn liquid_glass_follows_the_pointer_with_its_light_and_shape() {
        let model = gallery_model(IslandState::Peek, None);
        let settings = Settings {
            surface_style: SurfaceStyle::Liquid,
            background_opacity: 0.35,
            ..Settings::default()
        };
        let (w, h) = model.state().logical_size();
        let bounds = Bounds {
            x: 0,
            y: 0,
            width: (w * 1.5) as i32,
            height: (h * 1.5) as i32,
        };
        let render = |pointer: Option<(f64, f64)>| {
            let mut renderer = Renderer::default();
            renderer.pointer = pointer;
            unsafe {
                let surface = compose(
                    &mut renderer,
                    SurfaceStyle::Liquid,
                    bounds,
                    1.5,
                    &model,
                    &settings,
                    1.0,
                )
                .unwrap();
                std::slice::from_raw_parts(
                    surface.surface.pixels,
                    (bounds.width * bounds.height) as usize,
                )
                .to_vec()
            }
        };
        let rest = render(None);
        let right = render(Some((
            bounds.width as f64 - 4.0,
            bounds.height as f64 / 2.0,
        )));
        let at = |p: &[u32], x: i32, y: i32| p[(y * bounds.width + x) as usize];
        let lum = |p: u32| ((p >> 16) & 255) + ((p >> 8) & 255) + (p & 255);
        // The glass reaches its window edge only where it bulges to the pointer.
        let (edge_x, mid) = (bounds.width - 2, bounds.height / 2);
        assert_eq!(
            at(&rest, edge_x, mid) >> 24,
            0,
            "at rest the glass sits inside"
        );
        assert!(
            at(&right, edge_x, mid) >> 24 > 0,
            "it bulges towards the pointer"
        );
        assert_eq!(at(&right, 1, mid) >> 24, 0, "and nowhere else");
        // The highlight moves to the side the pointer is on.
        let rim_left = |p: &[u32]| lum(at(p, 4, mid));
        let rim_right = |p: &[u32]| lum(at(p, bounds.width - 5, mid));
        assert!(
            rim_right(&right) > rim_right(&rest),
            "the right edge lights up"
        );
        assert!(
            rim_left(&right) <= rim_left(&rest) + 6,
            "the left edge does not"
        );
    }

    #[test]
    fn jelly_is_a_soft_coloured_body_not_glass() {
        let model = gallery_model(IslandState::Peek, None);
        for (tag, color) in [
            (
                "blue",
                crate::settings::RgbColor {
                    r: 40,
                    g: 120,
                    b: 240,
                },
            ),
            (
                "cherry",
                crate::settings::RgbColor {
                    r: 220,
                    g: 38,
                    b: 82,
                },
            ),
        ] {
            let settings = Settings {
                surface_style: SurfaceStyle::Jelly,
                background_opacity: 0.6,
                background_color: color,
                ..Settings::default()
            };
            let (bounds, pixels) = compose_pixels(
                &model,
                &settings,
                SurfaceStyle::Jelly,
                1.5,
                1.0,
                &format!("jelly-{tag}-peek-150"),
            );
            let at = |x: i32, y: i32| pixels[(y * bounds.width + x) as usize];
            let alpha = |p: u32| (p >> 24) as i32;
            let lum = |p: u32| ((p >> 16) & 255) + ((p >> 8) & 255) + (p & 255);
            // Denser at the rim than in the body: it has volume.
            assert!(
                alpha(at(bounds.width - 2, bounds.height / 2))
                    > alpha(at(bounds.width - 45, bounds.height - 24)) + 25,
                "{tag}"
            );
            // Off-axis reflection stays above the text; compare equal rim depths.
            let y = bounds.height / 10;
            let left = lum(at(bounds.width * 31 / 100, y));
            let middle = lum(at(bounds.width * 47 / 100, y));
            let right = lum(at(bounds.width * 69 / 100, y));
            assert!(left > middle && middle > right && left > right + 40, "{tag}: tapered highlight");
        }
        let settings = Settings {
            surface_style: SurfaceStyle::Jelly,
            background_color: crate::settings::RgbColor {
                r: 40,
                g: 120,
                b: 240,
            },
            ..Settings::default()
        };
        compose_pixels(
            &gallery_model(IslandState::Compact, None),
            &settings,
            SurfaceStyle::Jelly,
            1.5,
            1.0,
            "jelly-blue-compact-150",
        );
        compose_pixels(
            &gallery_model(IslandState::Expanded, None),
            &settings,
            SurfaceStyle::Jelly,
            1.5,
            1.0,
            "jelly-blue-expanded-150",
        );
    }

    /// Frame budget probe: `cargo test --release frame_budget -- --ignored --nocapture`.
    #[test]
    #[ignore = "performance probe; run in release on a desktop"]
    fn frame_budget() {
        use windows_sys::Win32::Graphics::Gdi::*;
        let time = |label: &str, runs: u32, mut work: Box<dyn FnMut()>| {
            work();
            let started = Instant::now();
            for _ in 0..runs {
                work();
            }
            eprintln!(
                "{label:<44} {:>8.2} ms",
                started.elapsed().as_secs_f64() * 1000.0 / runs as f64
            );
        };
        for state in [
            IslandState::Compact,
            IslandState::Peek,
            IslandState::Expanded,
        ] {
            let model = gallery_model(state, None);
            for material in [
                SurfaceStyle::Translucent,
                SurfaceStyle::Frosted,
                SurfaceStyle::Liquid,
                SurfaceStyle::Jelly,
            ] {
                let settings = Settings {
                    surface_style: material,
                    background_opacity: 0.5,
                    ..Settings::default()
                };
                let (w, h) = state.logical_size();
                let bounds = Bounds {
                    x: 0,
                    y: 0,
                    width: (w * 1.5) as i32,
                    height: (h * 1.5) as i32,
                };
                // Backdrop prepared once, as a cached sample would be.
                let mut renderer = Renderer::default();
                if material.samples_backdrop() {
                    let pad = 48;
                    let region = Bounds {
                        x: -pad,
                        y: -pad,
                        width: bounds.width + pad * 2,
                        height: bounds.height + pad * 2,
                    };
                    let factor = if material == SurfaceStyle::Liquid {
                        1
                    } else {
                        2
                    };
                    let (sw, sh) = (
                        ((region.width + factor - 1) / factor) as usize,
                        ((region.height + factor - 1) / factor) as usize,
                    );
                    let raw = (0..sw * sh)
                        .map(|i| {
                            wallpaper(
                                region.x + (i % sw) as i32 * factor,
                                region.y + (i / sw) as i32 * factor,
                            )
                        })
                        .collect::<Vec<u32>>();
                    let label = format!("process {:?} {}", material, state.as_str());
                    let (r2, sw2, sh2) = (raw.clone(), sw, sh);
                    let radius = if material == SurfaceStyle::Liquid {
                        liquid_radius(1.5)
                    } else {
                        frost_radius(settings.frost_blur, 1.5)
                    };
                    time(
                        &label,
                        10,
                        Box::new(move || {
                            let _ = process(&r2, sw2, sh2, radius, material).unwrap();
                        }),
                    );
                    let processed = process(&raw, sw, sh, radius, material).unwrap();
                    renderer.backdrop = Some(Backdrop::new(
                        material, region, bounds, sw, sh, raw, processed,
                    ));
                }
                let label = format!("compose {:?} {}", material, state.as_str());
                let model = model.clone();
                time(
                    &label,
                    10,
                    Box::new(move || unsafe {
                        let _ =
                            compose(&mut renderer, material, bounds, 1.5, &model, &settings, 1.0)
                                .unwrap();
                    }),
                );
            }
        }
        // CPU time (not wall time) of one capture, via GetThreadTimes.
        let cpu = || unsafe {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
            let mut times = [windows_sys::Win32::Foundation::FILETIME::default(); 4];
            let [a, b, c, d] = &mut times;
            GetThreadTimes(GetCurrentThread(), a, b, c, d);
            let k = (c.dwHighDateTime as u64) << 32 | c.dwLowDateTime as u64;
            let u = (d.dwHighDateTime as u64) << 32 | d.dwLowDateTime as u64;
            (k + u) as f64 / 10_000.0
        };
        for flags in [SRCCOPY | CAPTUREBLT, SRCCOPY] {
            let before = cpu();
            let started = Instant::now();
            for _ in 0..60 {
                unsafe {
                    let surface = Surface::new(444, 144).unwrap();
                    let desktop = GetDC(std::ptr::null_mut());
                    BitBlt(surface.dc, 0, 0, 444, 144, desktop, 100, 100, flags);
                    ReleaseDC(std::ptr::null_mut(), desktop);
                    GdiFlush();
                }
            }
            eprintln!(
                "capture 444x144 captureblt={}: wall {:.2} ms, cpu {:.2} ms per frame",
                flags & CAPTUREBLT != 0,
                started.elapsed().as_secs_f64() * 1000.0 / 60.0,
                (cpu() - before) / 60.0
            );
        }
        // Real screen capture of island-sized regions.
        for (w, h) in [(348, 48), (450, 90), (510, 390)] {
            for (label, mode, factor) in
                [("halftone/2", HALFTONE, 2), ("bitblt/1", COLORONCOLOR, 1)]
            {
                let name = format!("capture {label} {w}x{h}+pad");
                time(
                    &name,
                    20,
                    Box::new(move || unsafe {
                        let (rw, rh) = (w + 96, h + 96);
                        let surface = Surface::new(rw / factor, rh / factor).unwrap();
                        let desktop = GetDC(std::ptr::null_mut());
                        SetStretchBltMode(surface.dc, mode);
                        StretchBlt(
                            surface.dc,
                            0,
                            0,
                            rw / factor,
                            rh / factor,
                            desktop,
                            100,
                            100,
                            rw,
                            rh,
                            SRCCOPY | CAPTUREBLT,
                        );
                        ReleaseDC(std::ptr::null_mut(), desktop);
                        GdiFlush();
                    }),
                );
            }
        }
    }

    /// Real frame times on a real layered window:
    /// `cargo test --release live_frame_rate -- --ignored --nocapture`.
    #[test]
    #[ignore = "requires an unlocked interactive Windows desktop"]
    fn live_frame_rate() {
        crate::win32::enable_dpi_awareness();
        let monitor = crate::win32::primary_monitor().unwrap();
        let scale = 1.5;
        for material in [
            SurfaceStyle::Frosted,
            SurfaceStyle::Liquid,
            SurfaceStyle::Jelly,
        ] {
            let window = crate::win32::IslandWindow::create(material).unwrap();
            let settings = Settings {
                surface_style: material,
                ..Settings::default()
            };
            let mut renderer = Renderer::default();
            // A morph from compact to expanded, as the overlay drives it.
            let mut model = gallery_model(IslandState::Compact, None);
            model.toggle_expanded();
            let from = (232.0 * scale, 32.0 * scale);
            let to = (340.0 * scale, 260.0 * scale);
            let mut transition = crate::overlay::Transition::begin_with(
                from,
                to,
                crate::overlay::Motion::for_material(material),
            );
            let target = Bounds {
                x: monitor.x + 200,
                y: monitor.y + 120,
                width: to.0 as i32,
                height: to.1 as i32,
            };
            let cover = Bounds {
                x: target.x - 60,
                y: target.y - 60,
                width: target.width + 120,
                height: target.height + 120,
            };
            let started = Instant::now();
            let mut frames = 0;
            let mut worst = Duration::ZERO;
            while transition.is_active() {
                let (w, h) = transition.advance(Duration::from_millis(16));
                let bounds = Bounds {
                    width: w.round() as i32,
                    height: h.round() as i32,
                    ..target
                };
                let frame = Instant::now();
                window.apply(bounds, true, scale).unwrap();
                draw(
                    &mut renderer,
                    &window,
                    Placement {
                        bounds,
                        cover,
                        scale,
                    },
                    &model,
                    &settings,
                    transition.progress(),
                )
                .unwrap();
                window.set_visible(true);
                worst = worst.max(frame.elapsed());
                frames += 1;
            }
            let morph = started.elapsed();
            // Then a settled island whose background keeps changing: every
            // frame forces a fresh desktop sample, as a video behind would.
            let settled = Instant::now();
            for i in 0..30 {
                if let Some(b) = renderer.backdrop.as_mut() {
                    b.sampled = Instant::now() - Duration::from_secs(1);
                    b.raw[0] ^= 0x10101 * (i + 1);
                }
                draw(
                    &mut renderer,
                    &window,
                    Placement {
                        bounds: target,
                        cover: target,
                        scale,
                    },
                    &model,
                    &settings,
                    1.0,
                )
                .unwrap();
            }
            let refresh = settled.elapsed() / 30;
            window.set_visible(false);
            eprintln!(
                "{material:?}: morph {frames} frames in {:.0} ms (avg {:.1} ms, worst {:.1} ms); live refresh {:.1} ms/frame ({:.0} fps)",
                morph.as_secs_f64() * 1000.0,
                morph.as_secs_f64() * 1000.0 / frames as f64,
                worst.as_secs_f64() * 1000.0,
                refresh.as_secs_f64() * 1000.0,
                1.0 / refresh.as_secs_f64(),
            );
            assert!(
                worst < Duration::from_millis(40),
                "{material:?} morph frame too slow: {worst:?}"
            );
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn live_halo_tracks_capsule_and_hides() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};
        for material in [SurfaceStyle::Solid, SurfaceStyle::Liquid, SurfaceStyle::Frosted] {
            let window = crate::win32::IslandWindow::create(material).unwrap();
            let mut renderer = Renderer::default();
            let mut settings = Settings::default();
            let bounds = Bounds { x: 180, y: 180, width: 240, height: 36 };
            window.apply(bounds, true, 1.0).unwrap();
            window.set_visible(true);
            renderer.update_halo(&window, bounds, 1.0, &settings);
            let hwnd = window.halo_handle().unwrap();
            unsafe {
                let mut rect = RECT::default();
                assert_ne!(GetWindowRect(hwnd, &mut rect), 0);
                assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (169,169,431,227));
                assert_ne!(IsWindowVisible(hwnd), 0);
                settings.flow_border = false;
                renderer.update_halo(&window, bounds, 1.0, &settings);
                assert_eq!(IsWindowVisible(hwnd), 0);
            }
        }
    }

    #[test]
    fn flare_timing_is_symmetric_and_continuous() {
        assert_eq!(flare_envelope(0.0),0.0);
        assert_eq!(flare_envelope(1.8),1.0);
        assert_eq!(flare_envelope(3.6),0.0);
        for i in 0..180 {
            let t=i as f64 / 100.0;
            assert!((flare_envelope(t)-flare_envelope(3.6-t)).abs()<1e-9);
            assert!(flare_envelope(t)<flare_envelope(t+0.01));
        }
        for frame in 0..600 {
            let t=frame as f64*0.033;
            for x in 0..24 {
                let u=x as f64/24.0;
                assert!((molten_light(u,t)-molten_light(u,t+0.033)).abs()<0.03);
            }
        }
    }

    #[test]
    fn molten_rim_is_seamless_and_does_not_repeat_after_an_orbit() {
        for t in [0.0, 0.7, 6.3, 72.4] {
            assert!((molten_light(0.0,t)-molten_light(1.0,t)).abs() < 1e-8);
        }
        let samples = |t| (0..100).map(|i| molten_light(i as f64/100.0,t)).collect::<Vec<_>>();
        assert_ne!(samples(0.0), samples(7.92));
        assert_ne!(samples(0.0)[..50], samples(0.0)[50..]);
    }

    #[test]
    fn marquee_customization_is_bounded_and_moves_light_inward() {
        let mut s=Settings::default();
        s.apply(serde_json::from_str(r#"{"marquee":{"inset":45,"brightness":1,"thickness":200,"colors":[]}}"#).unwrap());
        assert_eq!((s.marquee.inset,s.marquee.brightness,s.marquee.thickness),(5,10,180));
        assert_eq!(s.marquee.colors.len(),8);
        let (w,h,pad)=(520,72,22);
        let b=Bounds{x:0,y:0,width:w+2*pad,height:h+2*pad};
        let paint=|name:&str,brightness,thickness,inset,colors| {
            let style=crate::settings::Marquee{brightness,thickness,inset,colors,..Default::default()};
            let mut pixels=vec![0;(b.width*b.height) as usize];
            paint_rim(&mut pixels,w,h,2.,(0,24),pad,false,Some(&style));
            write_scene(name,b,&pixels,&|x,y| {
                if corner_alpha(x-pad,y-pad,w,h,36.)>128 {0x111527} else {0x202b40}
            });
            (0..h/2).map(|y|pixels[((y+pad)*b.width+b.width/2) as usize]>>24).collect::<Vec<_>>()
        };
        let normal=paint("aurora",100,100,0,vec![0x398aff,0x34edd3,0x93ffab,0x26d6ff]);
        let dim=paint("dusk",55,65,3,vec![0xffac62,0xff5981,0xb45eff,0xff749d]);
        let wide=paint("mono",85,170,5,vec![0x49caff]);
        assert!(dim.iter().max().unwrap() < normal.iter().max().unwrap());
        assert!(wide[11]>wide[0] && dim[7]>dim[0]);
        assert!(wide.iter().filter(|&&a|a>120).count()>normal.iter().filter(|&&a|a>120).count());
    }

    #[test]
    fn rgb_setting_roundtrips_and_renders_with_glow() {
        let mut settings:Settings=serde_json::from_str(r#"{"flowBorder":true}"#).unwrap();
        assert!(!settings.rgb_border);
        settings.apply(serde_json::from_str(r#"{"rgbBorder":true}"#).unwrap());
        let saved=serde_json::to_string(&settings).unwrap();
        assert!(serde_json::from_str::<Settings>(&saved).unwrap().rgb_border);
        let (w,h,pad)=(520,72,22);
        let b=Bounds{x:0,y:0,width:w+2*pad,height:h+2*pad};
        for rgb in [false,true] {
            let mut pixels=vec![0;(b.width*b.height) as usize];
            paint_rim(&mut pixels,w,h,2.,(0x4285ff,24),pad,false,rgb.then_some(&settings.marquee));
            assert!(pixels.iter().any(|p|p>>24>200));
            write_scene(if rgb {"rgb-rim"}else{"theme-rim"},b,&pixels,&|x,y| {
                if corner_alpha(x-pad,y-pad,w,h,36.)>128 {0x111527} else {0x202b40}
            });
        }
    }

    #[test]
    fn spectrum_tracks_perimeter_and_preserves_content() {
        let style=crate::settings::Marquee::default();
        let spectrum=|x,t|spectrum(x,t,&style.colors);
        for step in [0,1,72,255] {
            assert_eq!(spectrum(0.,step),spectrum(1.,step));
            assert_eq!(spectrum(0.25,step),spectrum(0.5,step+64));
        }
        for (w,h) in [(68,32),(286,32),(340,324)] {
            let paint=|step|{
                let mut pixels=vec![0; ((w+22)*(h+22)) as usize];
                paint_rim(&mut pixels,w,h,1.,(0,step),11,false,Some(&style));
                pixels
            };
            let first=paint(0);
            assert_eq!(first[((h/2+11)*(w+22)+w/2+11) as usize],0);
            assert_ne!(first,paint(64));
            assert_eq!(first,paint(256));
        }
    }

    #[test]
    fn flowing_rim_respects_theme_motion_and_content() {
        let mut settings = Settings::default();
        settings.brand = Some(0x00ac64);
        settings.reduced_motion = true;
        assert_eq!(rim_key(&settings), Some((0x00ac64, 0)));
        settings.flow_border = false;
        assert_eq!(rim_key(&settings), None);
        for glass in [true, false] {
            let paint = |color, step| {
                let mut pixels = vec![0; 262 * 62];
                paint_rim(&mut pixels, 240, 40, 1.0, (color, step), 11, glass, None);
                pixels
            };
            let first = paint(0x00ac64, 0);
            let line = (if glass { 13 } else { 11 }) * 262 + 131;
            assert_eq!(first[0], 0);
            assert_eq!(first[131], 0);
            assert_eq!(first[31*262+131], 0);
            assert!(first[line-3*262] >> 24 > first[line-7*262] >> 24);
            assert_ne!(first[line], paint(0x00ac64, 60)[line]);
            assert_ne!(first[line-3*262], paint(0x2563eb, 0)[line-3*262]);
        }
    }

    #[test]
    fn hit_testing_and_drawing_share_one_corner_radius() {
        assert_eq!(island_radius(32, 1.0), 16.0);
        assert_eq!(island_radius(60, 1.0), 22.0);
        assert_eq!(island_radius(390, 1.5), 33.0);
        // Mid-morph heights keep the pill shape until the card radius caps it.
        assert_eq!(island_radius(40, 1.0), 20.0);
    }

    #[test]
    fn translucent_background_does_not_make_text_equally_transparent() {
        let background = compose_pixel(0, 0x171920, 0.35, 255);
        let text = compose_pixel(0xFFF5F1EF, 0x171920, 0.35, 255);
        assert!((background >> 24) < 100);
        assert!((text >> 24) > 245);
        assert_eq!(compose_pixel(0xFFFFFFFF, 0, 0.72, 0), 0);
        for value in [background, text] {
            for shift in [0, 8, 16] {
                assert!(((value >> shift) & 255) <= value >> 24);
            }
        }
    }
    #[test]
    fn dark_and_black_ink_are_opaque_on_light_custom_colors() {
        for rgb in [0, 0x142030, 0xEEF1F5] {
            let ink = ink_over(0, rgb, 255);
            assert_eq!(ink >> 24, 255);
            assert_eq!(compose_pixel(ink, 0xFFFFFF, 0.35, 255), 0xFF000000 | rgb);
        }
        assert_eq!(ink_over(0, 0x142030, 0), 0);
        let ink = ink_over(0, 0x142030, 128);
        assert_eq!(ink >> 24, 128);
        for shift in [0, 8, 16] {
            assert!(((ink >> shift) & 255) <= ink >> 24);
        }
    }
    #[test]
    fn rounded_mask_matches_visible_and_click_through_pixels() {
        assert_eq!(corner_alpha(0, 0, 232, 32, 16.0), 0);
        assert_eq!(corner_alpha(115, 15, 232, 32, 16.0), 255);
    }
}
