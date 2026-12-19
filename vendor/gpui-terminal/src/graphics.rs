//! Kitty Graphics Protocol (APC) and DEC Sixel (DCS) image state & decoders.

use std::collections::{HashMap, VecDeque};
use std::io::Read as _;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use flate2::read::ZlibDecoder;
use gpui_kit::RenderImage;
use image::{Frame, ImageFormat, RgbaImage};

const MAX_STORED_IMAGES: usize = 64;
const MAX_PLACEMENTS: usize = 128;
const MAX_IMAGE_DIM: u32 = 4096;
const MAX_DECODED_BYTES: usize = 32 * 1024 * 1024;
const MAX_TOTAL_CACHE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone)]
struct StoredImage {
    width:      u32,
    height:     u32,
    byte_size:  usize,
    image:      Arc<RenderImage>,
}

#[derive(Clone)]
struct PlacedImage {
    id:           u32,
    placement_id: u32,
    line:         i32,
    col:          usize,
    cols:         usize,
    rows:         usize,
    image:        Arc<RenderImage>,
}

#[derive(Clone)]
pub(crate) struct VisibleImage {
    pub(crate) row_offset: f32,
    pub(crate) col:        usize,
    pub(crate) cols:       usize,
    pub(crate) rows:       usize,
    pub(crate) image:      Arc<RenderImage>,
}

#[derive(Default, Clone, Copy)]
struct KittyParams {
    action:         char,
    format:         u32,
    compression:    Option<char>,
    width:          u32,
    height:         u32,
    cols:           u32,
    rows:           u32,
    id:             u32,
    placement_id:   u32,
    more_chunks:    bool,
    cursor_no_move: bool,
    quiet:          u8,
    delete_mode:    Option<char>,
}

impl KittyParams {
    fn parse(control: &[u8]) -> Self {
        let mut p = Self { action: 'T',
                           format: 32,
                           ..Self::default() };
        let Ok(text) = std::str::from_utf8(control)
        else {
            return p;
        };
        for pair in text.split(',').filter(|s| !s.is_empty()) {
            let Some((k, v)) = pair.split_once('=')
            else {
                continue;
            };
            match k.trim() {
                "a" => p.action = v.chars().next().unwrap_or('T'),
                "f" => p.format = v.parse().unwrap_or(32),
                "o" => p.compression = v.chars().next(),
                "s" => p.width = v.parse().unwrap_or(0),
                "v" => p.height = v.parse().unwrap_or(0),
                "c" => p.cols = v.parse().unwrap_or(0),
                "r" => p.rows = v.parse().unwrap_or(0),
                "i" => p.id = v.parse().unwrap_or(0),
                "p" => p.placement_id = v.parse().unwrap_or(0),
                "m" => p.more_chunks = v == "1",
                "C" => p.cursor_no_move = v == "1",
                "q" => p.quiet = v.parse().unwrap_or(0),
                "d" => p.delete_mode = v.chars().next(),
                _ => {}
            }
        }
        p
    }
}

struct PendingKitty {
    params: KittyParams,
    b64:    Vec<u8>,
}

pub(crate) struct GraphicsState {
    images:         HashMap<u32, StoredImage>,
    image_order:    VecDeque<u32>,
    total_bytes:    usize,
    next_auto_id:   u32,
    pending_kitty:  Option<PendingKitty>,
    placements:     Vec<PlacedImage>,
}

impl Default for GraphicsState {
    fn default() -> Self {
        Self { images:        HashMap::new(),
               image_order:   VecDeque::new(),
               total_bytes:   0,
               next_auto_id:  0x8000_0000,
               pending_kitty: None,
               placements:    Vec::new(), }
    }
}

impl GraphicsState {
    pub(crate) fn clear(&mut self) {
        self.images.clear();
        self.image_order.clear();
        self.total_bytes = 0;
        self.pending_kitty = None;
        self.placements.clear();
    }

    pub(crate) fn shift_lines(&mut self, delta: i32, min_line: i32) {
        if delta <= 0 || self.placements.is_empty() {
            return;
        }
        for img in &mut self.placements {
            img.line -= delta;
        }
        self.placements
            .retain(|img| img.line + img.rows as i32 > min_line);
    }

    pub(crate) fn visible_images(&self, display_offset: usize, screen_rows: usize) -> Vec<VisibleImage> {
        if self.placements.is_empty() || screen_rows == 0 {
            return Vec::new();
        }
        let view_top = -(display_offset as i32);
        let view_bottom = view_top + screen_rows as i32;
        let mut out = Vec::new();
        for img in &self.placements {
            let img_bottom = img.line + img.rows as i32;
            if img_bottom <= view_top || img.line >= view_bottom {
                continue;
            }
            out.push(VisibleImage { row_offset: (img.line - view_top) as f32,
                                    col:        img.col,
                                    cols:       img.cols,
                                    rows:       img.rows,
                                    image:      Arc::clone(&img.image), });
        }
        out
    }

    /// Processes a Kitty graphics APC payload (without the leading `'G'`).
    /// Returns the number of terminal rows to advance when the cursor should move.
    pub(crate) fn handle_kitty(
        &mut self,
        payload: &[u8],
        cursor: (i32, usize),
        cell_px: (u16, u16),
        screen_cols: usize,
        replies: &mut Vec<String>,
    ) -> Option<usize> {
        let (control, data_part) = match payload.iter().position(|&b| b == b';') {
            Some(pos) => (&payload[..pos], &payload[pos + 1..]),
            None => (payload, &[][..]),
        };
        let chunk_params = KittyParams::parse(control);

        let (params, b64_bytes) = if let Some(mut pending) = self.pending_kitty.take() {
            append_b64_filtered(&mut pending.b64, data_part);
            if chunk_params.more_chunks {
                if pending.b64.len() <= MAX_DECODED_BYTES * 2 {
                    self.pending_kitty = Some(pending);
                }
                return None;
            }
            (pending.params, pending.b64)
        }
        else if chunk_params.more_chunks {
            let mut b64 = Vec::with_capacity(data_part.len());
            append_b64_filtered(&mut b64, data_part);
            if b64.len() <= MAX_DECODED_BYTES * 2 {
                self.pending_kitty = Some(PendingKitty { params: chunk_params,
                                                         b64 });
            }
            return None;
        }
        else {
            let mut b64 = Vec::with_capacity(data_part.len());
            append_b64_filtered(&mut b64, data_part);
            (chunk_params, b64)
        };

        match params.action {
            'q' => {
                if params.quiet < 2 {
                    replies.push(kitty_reply(params.id, true, "OK"));
                }
                None
            }
            'd' => {
                let mode = params.delete_mode.unwrap_or('a');
                match mode {
                    'a' | 'A' => self.placements.clear(),
                    'i' | 'I' => self.placements.retain(|p| p.id != params.id),
                    'p' | 'P' => {
                        self.placements
                            .retain(|p| !(p.id == params.id && p.placement_id == params.placement_id));
                    }
                    'c' | 'C' => {
                        self.placements.retain(|p| {
                            !(cursor.0 >= p.line
                              && cursor.0 < p.line + p.rows as i32
                              && cursor.1 >= p.col
                              && cursor.1 < p.col + p.cols)
                        });
                    }
                    _ => self.placements.retain(|p| p.id != params.id),
                }
                None
            }
            'p' => {
                let Some(stored) = self.images.get(&params.id).cloned()
                else {
                    if params.id != 0 && params.quiet < 2 {
                        replies.push(kitty_reply(params.id, false, "ENOENT:image not found"));
                    }
                    return None;
                };
                if params.id != 0 && params.quiet == 0 {
                    replies.push(kitty_reply(params.id, true, "OK"));
                }
                self.place_image(
                    params.id,
                    params.placement_id,
                    &stored,
                    params.cols,
                    params.rows,
                    params.cursor_no_move,
                    cursor,
                    cell_px,
                    screen_cols,
                )
            }
            't' | 'T' => {
                let raw_result = BASE64.decode(&b64_bytes).map_err(|e| format!("EINVAL:{e}")).and_then(
                    |decoded| {
                        let data = if params.compression == Some('z') {
                            let mut decoder = ZlibDecoder::new(decoded.as_slice());
                            let mut out = Vec::new();
                            let _ = decoder
                                .by_ref()
                                .take((MAX_DECODED_BYTES + 1) as u64)
                                .read_to_end(&mut out)
                                .map_err(|e| format!("EINVAL:{e}"))?;
                            if out.len() > MAX_DECODED_BYTES {
                                return Err("EFBIG:decompressed image too large".to_owned());
                            }
                            out
                        }
                        else {
                            decoded
                        };
                        decode_kitty_pixels(data, params.format, params.width, params.height)
                    },
                );
                let (w, h, rgba) = match raw_result {
                    Ok(img) => img,
                    Err(err) => {
                        if params.id != 0 && params.quiet < 2 {
                            replies.push(kitty_reply(params.id, false, &err));
                        }
                        return None;
                    }
                };
                let byte_size = rgba.len();
                let Some(render_image) = rgba_to_render_image(w, h, rgba)
                else {
                    return None;
                };
                let stored = StoredImage { width: w,
                                           height: h,
                                           byte_size,
                                           image: render_image };
                let effective_id = if params.id != 0 {
                    self.store_image(params.id, stored.clone());
                    params.id
                }
                else {
                    self.next_auto_id = self.next_auto_id.wrapping_add(1).max(0x8000_0000);
                    self.next_auto_id
                };
                if params.id != 0 && params.quiet == 0 {
                    replies.push(kitty_reply(params.id, true, "OK"));
                }
                if params.action == 't' {
                    return None;
                }
                self.place_image(
                    effective_id,
                    params.placement_id,
                    &stored,
                    params.cols,
                    params.rows,
                    params.cursor_no_move,
                    cursor,
                    cell_px,
                    screen_cols,
                )
            }
            _ => None,
        }
    }

    pub(crate) fn handle_sixel(
        &mut self,
        data: &[u8],
        cursor: (i32, usize),
        cell_px: (u16, u16),
        screen_cols: usize,
    ) -> Option<usize> {
        let q_pos = data.iter().position(|&b| b == b'q')?;
        let body = &data[q_pos + 1..];
        let (w, h, rgba) = decode_sixel(body)?;
        let byte_size = rgba.len();
        let render_image = rgba_to_render_image(w, h, rgba)?;
        self.next_auto_id = self.next_auto_id.wrapping_add(1).max(0x8000_0000);
        let id = self.next_auto_id;
        let stored = StoredImage { width: w,
                                   height: h,
                                   byte_size,
                                   image: render_image };
        self.place_image(id, 0, &stored, 0, 0, false, cursor, cell_px, screen_cols)
    }

    fn store_image(&mut self, id: u32, image: StoredImage) {
        if let Some(prev) = self.images.remove(&id) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.byte_size);
            self.image_order.retain(|&x| x != id);
        }
        self.total_bytes += image.byte_size;
        self.images.insert(id, image);
        self.image_order.push_back(id);
        while self.images.len() > MAX_STORED_IMAGES || self.total_bytes > MAX_TOTAL_CACHE_BYTES {
            let Some(oldest) = self.image_order.pop_front()
            else {
                break;
            };
            if let Some(removed) = self.images.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place_image(
        &mut self,
        id: u32,
        placement_id: u32,
        stored: &StoredImage,
        req_cols: u32,
        req_rows: u32,
        cursor_no_move: bool,
        cursor: (i32, usize),
        cell_px: (u16, u16),
        screen_cols: usize,
    ) -> Option<usize> {
        let cw = u32::from(cell_px.0.max(1));
        let ch = u32::from(cell_px.1.max(1));
        let max_cols = screen_cols.max(1);
        let cols = if req_cols > 0 {
            req_cols as usize
        }
        else {
            stored.width.div_ceil(cw) as usize
        }
        .clamp(1, max_cols);
        let rows = if req_rows > 0 {
            req_rows as usize
        }
        else {
            stored.height.div_ceil(ch) as usize
        }
        .clamp(1, 256);

        if placement_id != 0 {
            self.placements
                .retain(|p| !(p.id == id && p.placement_id == placement_id));
        }
        if self.placements.len() >= MAX_PLACEMENTS {
            let excess = self.placements.len() - MAX_PLACEMENTS + 1;
            self.placements.drain(..excess);
        }
        self.placements.push(PlacedImage { id,
                                           placement_id,
                                           line: cursor.0,
                                           col: cursor.1,
                                           cols,
                                           rows,
                                           image: Arc::clone(&stored.image) });
        (!cursor_no_move).then_some(rows)
    }
}

fn append_b64_filtered(dst: &mut Vec<u8>, src: &[u8]) {
    for &b in src {
        if !matches!(b, b'\r' | b'\n' | b' ' | b'\t') {
            dst.push(b);
        }
    }
}

fn kitty_reply(id: u32, ok: bool, msg: &str) -> String {
    let status = if ok { "OK" } else { msg };
    if id != 0 {
        format!("\x1b_Gi={id};{status}\x1b\\")
    }
    else {
        format!("\x1b_G;{status}\x1b\\")
    }
}

fn decode_kitty_pixels(
    data: Vec<u8>,
    format: u32,
    width: u32,
    height: u32,
) -> std::result::Result<(u32, u32, Vec<u8>), String> {
    match format {
        100 => {
            let img = image::load_from_memory_with_format(&data, ImageFormat::Png)
                .map_err(|e| format!("EINVAL:{e}"))?;
            let rgba = img.into_rgba8();
            let (w, h) = rgba.dimensions();
            if w == 0 || h == 0 || w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
                return Err("EINVAL:invalid PNG dimensions".to_owned());
            }
            Ok((w, h, rgba.into_raw()))
        }
        24 => {
            if width == 0 || height == 0 || width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
                return Err("EINVAL:invalid RGB dimensions".to_owned());
            }
            let expected = (width as usize) * (height as usize) * 3;
            if data.len() < expected || expected > MAX_DECODED_BYTES {
                return Err("EINVAL:RGB payload size mismatch".to_owned());
            }
            let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
            for rgb in data[..expected].chunks_exact(3) {
                rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
            Ok((width, height, rgba))
        }
        32 | _ => {
            if width == 0 || height == 0 || width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
                return Err("EINVAL:invalid RGBA dimensions".to_owned());
            }
            let expected = (width as usize) * (height as usize) * 4;
            if data.len() < expected || expected > MAX_DECODED_BYTES {
                return Err("EINVAL:RGBA payload size mismatch".to_owned());
            }
            let mut rgba = data;
            rgba.truncate(expected);
            Ok((width, height, rgba))
        }
    }
}

fn rgba_to_render_image(width: u32, height: u32, mut rgba: Vec<u8>) -> Option<Arc<RenderImage>> {
    // GPUI's `RenderImage` uploads pixels as BGRA8.
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let buf = RgbaImage::from_raw(width, height, rgba)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(buf)])))
}

fn default_sixel_palette() -> Vec<[u8; 4]> {
    let base: [[u8; 4]; 16] = [
        [0, 0, 0, 255],
        [51, 51, 204, 255],
        [204, 33, 33, 255],
        [51, 204, 51, 255],
        [204, 51, 204, 255],
        [51, 204, 204, 255],
        [204, 204, 51, 255],
        [135, 135, 135, 255],
        [66, 66, 66, 255],
        [84, 84, 255, 255],
        [255, 66, 66, 255],
        [84, 255, 84, 255],
        [255, 84, 255, 255],
        [84, 255, 255, 255],
        [255, 255, 84, 255],
        [204, 204, 204, 255],
    ];
    let mut pal = vec![[0, 0, 0, 255]; 256];
    for (i, c) in base.iter().enumerate() {
        pal[i] = *c;
    }
    pal
}

fn parse_sixel_numbers(bytes: &[u8], idx: &mut usize) -> Vec<u32> {
    let mut out = Vec::new();
    let mut cur: Option<u32> = None;
    while *idx < bytes.len() {
        let b = bytes[*idx];
        if b.is_ascii_digit() {
            cur = Some(cur.unwrap_or(0).saturating_mul(10).saturating_add(u32::from(b - b'0')));
            *idx += 1;
        }
        else if b == b';' {
            out.push(cur.take().unwrap_or(0));
            *idx += 1;
        }
        else {
            break;
        }
    }
    if let Some(last) = cur {
        out.push(last);
    }
    out
}

fn hls_to_rgb(h_deg: f32, l_pct: f32, s_pct: f32) -> [u8; 4] {
    let l = (l_pct / 100.0).clamp(0.0, 1.0);
    let s = (s_pct / 100.0).clamp(0.0, 1.0);
    if s == 0.0 {
        let v = (l * 255.0).round() as u8;
        return [v, v, v, 255];
    }
    let h = (((h_deg + 240.0) % 360.0) + 360.0) % 360.0 / 360.0;
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue_ch = |t: f32| -> u8 {
        let mut t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            t = p + (q - p) * 6.0 * t;
        }
        else if t < 0.5 {
            t = q;
        }
        else if t < 2.0 / 3.0 {
            t = p + (q - p) * (2.0 / 3.0 - t) * 6.0;
        }
        else {
            t = p;
        }
        (t * 255.0).round().clamp(0.0, 255.0) as u8
    };
    [hue_ch(h + 1.0 / 3.0), hue_ch(h), hue_ch(h - 1.0 / 3.0), 255]
}

fn decode_sixel(body: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut palette = default_sixel_palette();
    let mut color_idx = 0usize;
    let mut x = 0usize;
    let mut band_y = 0usize;
    let mut max_w = 0usize;
    let mut max_h = 0usize;
    let mut width_cap = MAX_IMAGE_DIM as usize;
    let mut height_cap = MAX_IMAGE_DIM as usize;
    let mut pixels: HashMap<(usize, usize), [u8; 4]> = HashMap::new();

    let mut i = 0usize;
    while i < body.len() {
        let b = body[i];
        match b {
            b'"' => {
                i += 1;
                let nums = parse_sixel_numbers(body, &mut i);
                if nums.len() >= 4 && nums[2] > 0 && nums[3] > 0 {
                    width_cap = (nums[2] as usize).clamp(1, MAX_IMAGE_DIM as usize);
                    height_cap = (nums[3] as usize).clamp(1, MAX_IMAGE_DIM as usize);
                    max_w = max_w.max(width_cap);
                    max_h = max_h.max(height_cap);
                }
            }
            b'#' => {
                i += 1;
                let nums = parse_sixel_numbers(body, &mut i);
                if let Some(&pc) = nums.first() {
                    let idx = pc as usize;
                    if idx >= palette.len() && idx < 1024 {
                        palette.resize(idx + 1, [0, 0, 0, 255]);
                    }
                    if idx < palette.len() {
                        color_idx = idx;
                        if nums.len() >= 5 {
                            match nums[1] {
                                2 => {
                                    let ch = |v: u32| ((v.min(100) * 255 + 50) / 100) as u8;
                                    palette[idx] = [ch(nums[2]), ch(nums[3]), ch(nums[4]), 255];
                                }
                                1 => {
                                    palette[idx] =
                                        hls_to_rgb(nums[2] as f32, nums[3] as f32, nums[4] as f32);
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            b'!' => {
                i += 1;
                let nums = parse_sixel_numbers(body, &mut i);
                let repeat = nums.first().copied().unwrap_or(1).max(1) as usize;
                if i < body.len() {
                    let sixel_byte = body[i];
                    i += 1;
                    if (0x3f..=0x7e).contains(&sixel_byte) {
                        let bits = sixel_byte - 0x3f;
                        let rgba = palette.get(color_idx).copied().unwrap_or([255, 255, 255, 255]);
                        for _ in 0..repeat {
                            if x >= width_cap {
                                break;
                            }
                            if bits != 0 {
                                for bit in 0..6 {
                                    if (bits & (1 << bit)) != 0 && band_y + bit < height_cap {
                                        pixels.insert((x, band_y + bit), rgba);
                                        max_w = max_w.max(x + 1);
                                        max_h = max_h.max(band_y + bit + 1);
                                    }
                                }
                            }
                            x += 1;
                        }
                    }
                }
            }
            b'$' => {
                x = 0;
                i += 1;
            }
            b'-' => {
                x = 0;
                band_y += 6;
                i += 1;
            }
            0x3f..=0x7e => {
                let bits = b - 0x3f;
                i += 1;
                if x < width_cap {
                    if bits != 0 {
                        let rgba = palette.get(color_idx).copied().unwrap_or([255, 255, 255, 255]);
                        for bit in 0..6 {
                            if (bits & (1 << bit)) != 0 && band_y + bit < height_cap {
                                pixels.insert((x, band_y + bit), rgba);
                                max_w = max_w.max(x + 1);
                                max_h = max_h.max(band_y + bit + 1);
                            }
                        }
                    }
                    x += 1;
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    if max_w == 0 || max_h == 0 || max_w > MAX_IMAGE_DIM as usize || max_h > MAX_IMAGE_DIM as usize {
        return None;
    }
    let byte_len = max_w.checked_mul(max_h)?.checked_mul(4)?;
    if byte_len > MAX_DECODED_BYTES {
        return None;
    }
    let mut out = vec![0u8; byte_len];
    for ((px_x, px_y), rgba) in pixels {
        if px_x < max_w && px_y < max_h {
            let offset = (px_y * max_w + px_x) * 4;
            out[offset..offset + 4].copy_from_slice(&rgba);
        }
    }
    Some((max_w as u32, max_h as u32, out))
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

    use super::GraphicsState;

    #[test]
    fn kitty_handles_query_single_chunk_multipart_rgb_png_zlib_and_delete() {
        let mut st = GraphicsState::default();
        let mut replies = Vec::new();

        // Query a=q
        assert_eq!(
            st.handle_kitty(b"a=q,i=7,f=24,s=1,v=1;AAAA", (0, 0), (10, 20), 80, &mut replies),
            None
        );
        assert_eq!(replies, ["\x1b_Gi=7;OK\x1b\\"]);
        replies.clear();

        // Multi-chunk f=32 (20x40 pixels -> 2x2 cells at 10x20)
        let raw_rgba = vec![0xffu8, 0x00, 0x00, 0xff].repeat(20 * 40);
        let b64 = BASE64.encode(&raw_rgba);
        let mid = b64.len() / 2;
        assert_eq!(
            st.handle_kitty(
                format!("a=T,f=32,s=20,v=40,i=11,m=1;{}", &b64[..mid]).as_bytes(),
                (0, 0),
                (10, 20),
                80,
                &mut replies
            ),
            None
        );
        let adv = st.handle_kitty(
            format!("m=0;{}", &b64[mid..]).as_bytes(),
            (0, 0),
            (10, 20),
            80,
            &mut replies,
        );
        assert_eq!(adv, Some(2));
        assert_eq!(replies, ["\x1b_Gi=11;OK\x1b\\"]);
        let vis = st.visible_images(0, 10);
        assert_eq!(vis.len(), 1);
        assert_eq!((vis[0].cols, vis[0].rows), (2, 2));

        // PNG + zlib (f=100, o=z) with quiet=1 and C=1 (no cursor move)
        let mut png_bytes = Vec::new();
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(10, 20, Rgba([10, 20, 30, 255])));
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), ImageFormat::Png)
            .unwrap();
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&png_bytes).unwrap();
        let z_b64 = BASE64.encode(enc.finish().unwrap());
        replies.clear();
        let adv_png = st.handle_kitty(
            format!("a=T,f=100,o=z,i=12,q=1,C=1;{z_b64}").as_bytes(),
            (3, 1),
            (10, 20),
            80,
            &mut replies,
        );
        assert_eq!(adv_png, None);
        assert!(replies.is_empty());
        assert_eq!(st.visible_images(0, 10).len(), 2);

        // Delete image 11
        st.handle_kitty(b"a=d,d=i,i=11", (0, 0), (10, 20), 80, &mut replies);
        assert_eq!(st.visible_images(0, 10).len(), 1);

        // Delete all
        st.handle_kitty(b"a=d,d=a", (0, 0), (10, 20), 80, &mut replies);
        assert!(st.visible_images(0, 10).is_empty());
    }

    #[test]
    fn sixel_decodes_palette_and_rle_bands() {
        let mut st = GraphicsState::default();
        // Color #1 = pure red, repeat 10 full 6-pixel columns ('~' = 63 + 63)
        let adv = st.handle_sixel(b"q#1;2;100;0;0#1!10~-", (2, 0), (10, 12), 80);
        assert_eq!(adv, Some(1));
        let vis = st.visible_images(0, 10);
        assert_eq!(vis.len(), 1);
        assert_eq!((vis[0].col, vis[0].cols, vis[0].rows), (0, 1, 1));
    }
}
