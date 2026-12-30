use std::os::raw::{c_int, c_void};

use openh264_sys2::source::APILoader;
use openh264_sys2::*;

const MAX_THREADS: usize = 4;

pub struct H264 {
    encoder: *mut ISVCEncoder,
    width: usize,
    height: usize,
    yuv: Vec<u8>,
    info: Box<SFrameBSInfo>,
}

pub fn fits(width: u32, height: u32) -> bool {
    width.max(height) <= 3840 && width.min(height) <= 2160
}

impl H264 {
    pub fn new(width: u32, height: u32, fps: u32) -> Result<H264, String> {
        if !fits(width, height) {
            // fixme: placeholder copy
            return Err(format!("the video would be {width}x{height} pixels; H.264 videos can be at most 3840x2160 (use a smaller terminal or scale)"));
        }
        let threads = threads();
        match H264::open(width, height, fps, threads) {
            // openh264 rejects more than one slice for frames with few 16px rows, such as a wide terminal a few rows tall.
            Err(_) if threads > 1 => H264::open(width, height, fps, 1),
            opened => opened,
        }
    }

    fn open(width: u32, height: u32, fps: u32, threads: usize) -> Result<H264, String> {
        let mut encoder = std::ptr::null_mut();
        if unsafe { APILoader::WelsCreateSVCEncoder(&mut encoder) } != 0 || encoder.is_null() {
            // fixme: placeholder copy
            return Err("couldn't create the H.264 encoder".into());
        }
        let h264 = H264 {
            encoder,
            width: width as usize,
            height: height as usize,
            yuv: Vec::new(),
            info: Box::new(SFrameBSInfo::default()),
        };
        let mut params = SEncParamExt::default();
        h264.call(|vtbl, e| unsafe { vtbl.GetDefaultParams.unwrap()(e, &mut params) })?;
        let bitrate = (width * height * 6).clamp(2_000_000, 20_000_000) as c_int;
        params.iUsageType = SCREEN_CONTENT_REAL_TIME;
        params.iPicWidth = width as c_int;
        params.iPicHeight = height as c_int;
        params.iRCMode = RC_QUALITY_MODE;
        params.iTargetBitrate = bitrate;
        params.fMaxFrameRate = fps as f32;
        params.bEnableFrameSkip = false;
        params.eSpsPpsIdStrategy = CONSTANT_ID;
        params.iComplexityMode = MEDIUM_COMPLEXITY;
        params.bEnableAdaptiveQuant = false;
        params.bEnableBackgroundDetection = false;
        params.iMultipleThreadIdc = threads as u16;
        params.iSpatialLayerNum = 1;
        params.iTemporalLayerNum = 1;
        let layer = &mut params.sSpatialLayers[0];
        layer.iVideoWidth = width as c_int;
        layer.iVideoHeight = height as c_int;
        layer.fFrameRate = fps as f32;
        layer.iSpatialBitrate = bitrate;
        layer.iMaxSpatialBitrate = bitrate;
        layer.sSliceArgument.uiSliceMode = if threads > 1 { SM_FIXEDSLCNUM_SLICE } else { SM_SINGLE_SLICE };
        layer.sSliceArgument.uiSliceNum = threads as u32;
        let mut quiet = WELS_LOG_QUIET as c_int;
        h264.call(|vtbl, e| unsafe { vtbl.SetOption.unwrap()(e, ENCODER_OPTION_TRACE_LEVEL, &mut quiet as *mut c_int as *mut c_void) })?;
        h264.call(|vtbl, e| unsafe { vtbl.InitializeExt.unwrap()(e, &params) })?;
        let mut format = videoFormatI420 as c_int;
        h264.call(|vtbl, e| unsafe { vtbl.SetOption.unwrap()(e, ENCODER_OPTION_DATAFORMAT, &mut format as *mut c_int as *mut c_void) })?;
        Ok(h264)
    }

    fn call(&self, f: impl FnOnce(&ISVCEncoderVtbl, *mut ISVCEncoder) -> c_int) -> Result<(), String> {
        match f(unsafe { &**self.encoder }, self.encoder) {
            0 => Ok(()),
            // fixme: placeholder copy
            code => Err(format!("the H.264 encoder failed (error {code})")),
        }
    }

    pub fn encode(&mut self, rgba: &[u8]) -> Result<Vec<&[u8]>, String> {
        i420(rgba, self.width, self.height, &mut self.yuv);
        let (w, h) = (self.width, self.height);
        let (y, chroma) = self.yuv.split_at_mut(w * h);
        let (u, v) = chroma.split_at_mut(w * h / 4);
        let picture = SSourcePicture {
            iColorFormat: videoFormatI420 as c_int,
            iStride: [w as c_int, (w / 2) as c_int, (w / 2) as c_int, 0],
            pData: [y.as_mut_ptr(), u.as_mut_ptr(), v.as_mut_ptr(), std::ptr::null_mut()],
            iPicWidth: w as c_int,
            iPicHeight: h as c_int,
            ..Default::default()
        };
        let info: *mut SFrameBSInfo = &mut *self.info;
        self.call(|vtbl, e| unsafe { vtbl.EncodeFrame.unwrap()(e, &picture, info) })?;
        let mut units = Vec::new();
        if self.info.eFrameType == videoFrameTypeSkip {
            return Ok(units);
        }
        for layer in &self.info.sLayerInfo[..self.info.iLayerNum as usize] {
            let lengths = unsafe { std::slice::from_raw_parts(layer.pNalLengthInByte, layer.iNalCount as usize) };
            let mut data = unsafe { std::slice::from_raw_parts(layer.pBsBuf, lengths.iter().map(|&n| n as usize).sum()) };
            for &length in lengths {
                let (unit, rest) = data.split_at(length as usize);
                data = rest;
                let start = unit.iter().position(|&b| b != 0).map_or(unit.len(), |i| i + 1);
                units.push(&unit[start..]);
            }
        }
        Ok(units)
    }
}

impl Drop for H264 {
    fn drop(&mut self) {
        unsafe {
            ((**self.encoder).Uninitialize.unwrap())(self.encoder);
            APILoader::WelsDestroySVCEncoder(self.encoder);
        }
    }
}

// openh264 encodes a frame's slices in parallel, one per thread, and uses at most 4 threads.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(MAX_THREADS)
}

// BT.601 limited-range RGBA to I420, averaging each 2x2 block for chroma. Width and height must be even.
fn i420(rgba: &[u8], width: usize, height: usize, out: &mut Vec<u8>) {
    let (cw, ch) = (width / 2, height / 2);
    out.resize(width * height + 2 * cw * ch, 0);
    let (y_plane, chroma) = out.split_at_mut(width * height);
    let (u_plane, v_plane) = chroma.split_at_mut(cw * ch);
    for row in 0..ch {
        let top = &rgba[2 * row * width * 4..][..width * 4];
        let bottom = &rgba[(2 * row + 1) * width * 4..][..width * 4];
        let (y_top, y_bottom) = y_plane[2 * row * width..][..2 * width].split_at_mut(width);
        for (pixel, y) in top.chunks_exact(4).zip(y_top) {
            *y = luma(pixel);
        }
        for (pixel, y) in bottom.chunks_exact(4).zip(y_bottom) {
            *y = luma(pixel);
        }
        let blocks = top.chunks_exact(8).zip(bottom.chunks_exact(8));
        for (((t, b), u), v) in blocks.zip(&mut u_plane[row * cw..][..cw]).zip(&mut v_plane[row * cw..][..cw]) {
            let average = |i: usize| (t[i] as i32 + t[i + 4] as i32 + b[i] as i32 + b[i + 4] as i32 + 2) >> 2;
            let (r, g, b) = (average(0), average(1), average(2));
            *u = (((-38 * r - 74 * g + 112 * b) >> 8) + 128) as u8;
            *v = (((112 * r - 94 * g - 18 * b) >> 8) + 128) as u8;
        }
    }
}

fn luma(pixel: &[u8]) -> u8 {
    (((66 * pixel[0] as u32 + 129 * pixel[1] as u32 + 25 * pixel[2] as u32) >> 8) + 16) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy_frame(width: usize, height: usize, seed: usize) -> Vec<u8> {
        let mut rgba = vec![0u8; width * height * 4];
        for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % width, i / width);
            let cell = (x / 9 + (y / 18) * 131 + seed) * 2654435761;
            let ink = (x % 9) * (y % 18) % 5 < 2 && cell % 7 != 0;
            let color = if ink { [(cell >> 8) as u8 | 0x40, (cell >> 16) as u8 | 0x40, (cell >> 24) as u8 | 0x40] } else { [16, 16, 20] };
            pixel.copy_from_slice(&[color[0], color[1], color[2], 255]);
        }
        rgba
    }

    fn decode(decoder: *mut ISVCDecoder, units: &[Vec<u8>]) -> Option<(Vec<u8>, usize, usize)> {
        let mut stream = Vec::new();
        for unit in units {
            stream.extend([0, 0, 0, 1]);
            stream.extend(unit);
        }
        let mut planes = [std::ptr::null_mut(); 3];
        let mut info = SBufferInfo::default();
        let vtbl = unsafe { &**decoder };
        assert_eq!(unsafe { vtbl.DecodeFrameNoDelay.unwrap()(decoder, stream.as_ptr(), stream.len() as c_int, planes.as_mut_ptr(), &mut info) }, 0);
        if info.iBufferStatus != 1 {
            return None;
        }
        let buffer = unsafe { info.UsrData.sSystemBuffer };
        let (width, height, stride) = (buffer.iWidth as usize, buffer.iHeight as usize, buffer.iStride[0] as usize);
        let luma = (0..height).flat_map(|row| unsafe { std::slice::from_raw_parts(planes[0].add(row * stride), width) }.to_vec()).collect();
        Some((luma, width, height))
    }

    #[test]
    fn a_busy_frame_is_split_into_one_slice_per_thread_and_decodes_to_the_picture() {
        let (width, height) = (640, 480);
        let mut encoder = H264::new(width as u32, height as u32, 30).unwrap();
        let mut decoder = std::ptr::null_mut();
        assert_eq!(unsafe { APILoader::WelsCreateDecoder(&mut decoder) }, 0);
        let params = SDecodingParam { sVideoProperty: SVideoProperty { eVideoBsType: VIDEO_BITSTREAM_AVC, ..Default::default() }, ..Default::default() };
        assert_eq!(unsafe { (**decoder).Initialize.unwrap()(decoder, &params) }, 0);
        for seed in 0..3 {
            let rgba = busy_frame(width, height, seed);
            let units: Vec<Vec<u8>> = encoder.encode(&rgba).unwrap().into_iter().map(<[u8]>::to_vec).collect();
            let slices = units.iter().filter(|unit| matches!(unit[0] & 0x1f, 1 | 5)).count();
            assert_eq!(slices, threads(), "frame {seed}: {slices} slices for {} threads", threads());
            let (luma, w, h) = decode(decoder, &units).expect("a decoded picture");
            assert_eq!((w, h), (width, height));
            let mut expected = Vec::new();
            i420(&rgba, width, height, &mut expected);
            let error = luma.iter().zip(&expected).map(|(a, b)| (*a as i64 - *b as i64).pow(2)).sum::<i64>() as f64 / luma.len() as f64;
            let psnr = 10.0 * (255.0f64.powi(2) / error.max(1e-9)).log10();
            assert!(psnr > 25.0, "frame {seed}: luma PSNR {psnr:.1}dB");
        }
        unsafe {
            (**decoder).Uninitialize.unwrap()(decoder);
            APILoader::WelsDestroyDecoder(decoder);
        }
    }

    #[test]
    fn a_wide_frame_too_short_for_several_slices_still_encodes() {
        // 100x2 cells at the default font and scale: 7 rows of 16px blocks, too few for openh264 to split.
        let (width, height) = (1632, 100);
        let mut encoder = H264::new(width as u32, height as u32, 30).unwrap();
        let units = encoder.encode(&busy_frame(width, height, 0)).unwrap();
        assert!(units.iter().any(|unit| unit[0] & 0x1f == 5), "an IDR slice");
    }

    #[test]
    fn a_frame_larger_than_h264_allows_is_refused() {
        let error = H264::new(3856, 1000, 30).err().unwrap();
        assert!(error.contains("3856x1000") && error.contains("3840x2160"), "{error}");
    }

    #[test]
    fn rgba_converts_to_bt601_limited_range() {
        let [k, w, r, b] = [[0, 0, 0, 255], [255, 255, 255, 255], [255, 0, 0, 255], [0, 0, 255, 255]];
        let rgba = [[k, k, w, w], [k, k, w, w], [r, r, b, b], [r, r, b, b]].concat().concat();
        let mut yuv = Vec::new();
        i420(&rgba, 4, 4, &mut yuv);
        assert_eq!(&yuv[..16], &[16, 16, 235, 235, 16, 16, 235, 235, 81, 81, 40, 40, 81, 81, 40, 40]);
        assert_eq!(&yuv[16..20], &[128, 128, 90, 239]);
        assert_eq!(&yuv[20..24], &[128, 128, 239, 110]);
    }

    #[test]
    fn a_still_frame_costs_much_less_than_a_scrolled_one() {
        let (width, height, line) = (1280, 720, 36);
        let page = busy_frame(width, height + 8 * line, 0);
        // One thread, so all of the encoder's work counts as this thread's.
        let cheapest = |step: usize| {
            let mut encoder = H264::open(width as u32, height as u32, 30, 1).unwrap();
            let mut encode = |n: usize| {
                let cpu = || {
                    let mut time: libc::timespec = unsafe { std::mem::zeroed() };
                    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
                    time.tv_sec as i64 * 1_000_000_000 + time.tv_nsec as i64
                };
                let start = cpu();
                encoder.encode(&page[n * step * width * 4..][..width * height * 4]).unwrap();
                cpu() - start
            };
            encode(0);
            (1..8).map(encode).min().unwrap()
        };
        let (still, scrolled) = (cheapest(0), cheapest(line));
        assert!(still * 2 < scrolled, "a still frame took {still}ns, a scrolled one {scrolled}ns");
    }
}
