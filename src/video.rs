//! 视频文件识别与首帧缩略图提取（Media Foundation）。

use std::path::Path;

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSourceReader, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE,
    MF_MT_GEOMETRIC_APERTURE, MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_VERSION, MFCreateAttributes,
    MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video, MFSTARTUP_FULL, MFShutdown,
    MFStartup, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::PCWSTR;

use crate::image::encode_rgba;
use crate::platform::wide;

const MAX_THUMBNAIL_EDGE: u32 = 480;

pub fn is_video_file(path: &str) -> bool {
    let Some(extension) = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
    else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "mp4"
            | "m4v"
            | "mov"
            | "avi"
            | "mkv"
            | "webm"
            | "wmv"
            | "asf"
            | "mpg"
            | "mpeg"
            | "mts"
            | "m2ts"
            | "3gp"
            | "3g2"
    )
}

pub fn extract_first_frame(video_path: &Path, output_png: &Path) -> bool {
    let Some((width, height, rgba)) = decode_first_frame(video_path) else {
        return false;
    };
    let png = encode_rgba(width, height, &rgba);
    if png.is_empty() {
        return false;
    }
    if let Some(parent) = output_png.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(output_png, png).is_ok()
}

fn decode_first_frame(video_path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED);
        let initialized_com = com.is_ok();
        let com_usable = initialized_com || com == RPC_E_CHANGED_MODE;
        if !com_usable {
            return None;
        }
        let result = if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_ok() {
            let frame = decode_with_reader(video_path);
            let _ = MFShutdown();
            frame
        } else {
            None
        };
        if initialized_com {
            CoUninitialize();
        }
        result
    }
}

unsafe fn decode_with_reader(video_path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let url = wide(&video_path.to_string_lossy());
        let reader = create_reader(PCWSTR(url.as_ptr()))?;
        let native_type = reader
            .GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)
            .ok()?;
        let native_size = native_type.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
        let native_width = (native_size >> 32) as u32;
        let native_height = (native_size & 0xffff_ffff) as u32;
        let output_type = MFCreateMediaType().ok()?;
        configure_rgb32(&output_type)?;
        reader
            .SetCurrentMediaType(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                None,
                &output_type,
            )
            .ok()?;
        read_first_frame(&reader, native_width, native_height)
    }
}

unsafe fn create_reader(url: PCWSTR) -> Option<IMFSourceReader> {
    unsafe {
        let mut attributes: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attributes, 1).ok()?;
        let attributes = attributes?;
        attributes
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .ok()?;
        MFCreateSourceReaderFromURL(url, &attributes).ok()
    }
}

unsafe fn configure_rgb32(media_type: &IMFMediaType) -> Option<()> {
    unsafe {
        media_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .ok()?;
        media_type
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .ok()?;
        Some(())
    }
}

unsafe fn read_first_frame(
    reader: &IMFSourceReader,
    native_width: u32,
    native_height: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        for _ in 0..64 {
            let mut actual_stream = 0u32;
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample = None;
            reader
                .ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    Some(&mut actual_stream),
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )
                .ok()?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0
                || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0
            {
                return None;
            }
            let Some(sample) = sample else {
                continue;
            };
            let current_type = reader
                .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
                .ok()?;
            let frame_size = current_type.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
            let frame_width = (frame_size >> 32) as u32;
            let frame_height = (frame_size & 0xffff_ffff) as u32;
            if frame_width == 0 || frame_height == 0 {
                return None;
            }
            let stride = current_type
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|value| value as i32)
                .unwrap_or((frame_width * 4) as i32);
            let crop = display_crop(&current_type, frame_width, frame_height).unwrap_or((
                0,
                0,
                native_width.min(frame_width),
                native_height.min(frame_height),
            ));
            let buffer = sample.ConvertToContiguousBuffer().ok()?;
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut max_length = 0u32;
            let mut current_length = 0u32;
            buffer
                .Lock(&mut data, Some(&mut max_length), Some(&mut current_length))
                .ok()?;
            let frame = if data.is_null() || current_length == 0 {
                None
            } else {
                let bytes = std::slice::from_raw_parts(data, current_length as usize);
                rgb32_to_thumbnail(bytes, frame_width, frame_height, stride, crop)
            };
            let _ = buffer.Unlock();
            if frame.is_some() {
                return frame;
            }
        }
        None
    }
}

unsafe fn display_crop(
    media_type: &IMFMediaType,
    frame_width: u32,
    frame_height: u32,
) -> Option<(u32, u32, u32, u32)> {
    unsafe {
        for key in [&MF_MT_MINIMUM_DISPLAY_APERTURE, &MF_MT_GEOMETRIC_APERTURE] {
            let mut bytes = [0u8; 16];
            if media_type.GetBlob(key, &mut bytes, None).is_err() {
                continue;
            }
            let value = |offset: usize| {
                u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap_or([0; 4]))
            };
            let (left, top, right, bottom) = (value(0), value(4), value(8), value(12));
            if right > left && bottom > top && right <= frame_width && bottom <= frame_height {
                return Some((left, top, right, bottom));
            }
        }
        None
    }
}

fn rgb32_to_thumbnail(
    bytes: &[u8],
    frame_width: u32,
    frame_height: u32,
    signed_stride: i32,
    crop: (u32, u32, u32, u32),
) -> Option<(u32, u32, Vec<u8>)> {
    let stride = signed_stride.unsigned_abs() as usize;
    let (left, top, right, bottom) = crop;
    let crop_width = right.saturating_sub(left);
    let crop_height = bottom.saturating_sub(top);
    let row_bytes = frame_width as usize * 4;
    if frame_width == 0
        || frame_height == 0
        || crop_width == 0
        || crop_height == 0
        || right > frame_width
        || bottom > frame_height
        || stride < row_bytes
        || bytes.len() < stride * frame_height as usize
    {
        return None;
    }
    let scale = (MAX_THUMBNAIL_EDGE as f32 / crop_width.max(crop_height) as f32).min(1.0);
    let target_w = ((crop_width as f32 * scale).round() as u32).max(1);
    let target_h = ((crop_height as f32 * scale).round() as u32).max(1);
    let mut rgba = vec![0u8; target_w as usize * target_h as usize * 4];
    for dy in 0..target_h {
        let sy0 = top + dy * crop_height / target_h;
        let sy1 = (top + (dy + 1) * crop_height / target_h)
            .max(sy0 + 1)
            .min(bottom);
        for dx in 0..target_w {
            let sx0 = left + dx * crop_width / target_w;
            let sx1 = (left + (dx + 1) * crop_width / target_w)
                .max(sx0 + 1)
                .min(right);
            let (mut red, mut green, mut blue, mut count) = (0u32, 0u32, 0u32, 0u32);
            for sy in sy0..sy1 {
                let source_row = if signed_stride >= 0 {
                    sy
                } else {
                    frame_height - 1 - sy
                } as usize;
                let row = source_row * stride;
                for sx in sx0..sx1 {
                    let offset = row + sx as usize * 4;
                    blue += u32::from(bytes[offset]);
                    green += u32::from(bytes[offset + 1]);
                    red += u32::from(bytes[offset + 2]);
                    count += 1;
                }
            }
            let offset = ((dy * target_w + dx) * 4) as usize;
            rgba[offset] = (red / count) as u8;
            rgba[offset + 1] = (green / count) as u8;
            rgba[offset + 2] = (blue / count) as u8;
            rgba[offset + 3] = 255;
        }
    }
    Some((target_w, target_h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_video_file_extensions() {
        assert!(is_video_file("C:\\clips\\demo.MP4"));
        assert!(is_video_file("movie.mov"));
        assert!(is_video_file("clip.mkv"));
        assert!(!is_video_file("photo.png"));
        assert!(!is_video_file("no-extension"));
    }

    #[test]
    fn scales_rgb32_frame_without_changing_aspect_ratio() {
        let (width, height) = (16u32, 9u32);
        let mut bytes = vec![0u8; width as usize * height as usize * 4];
        for (index, pixel) in bytes.chunks_exact_mut(4).enumerate() {
            let x = index as u32 % width;
            let y = index as u32 / width;
            pixel[0] = (x * 16) as u8;
            pixel[1] = (y * 28) as u8;
            pixel[2] = 200;
            pixel[3] = 0;
        }
        let (w, h, rgba) = rgb32_to_thumbnail(
            &bytes,
            width,
            height,
            (width * 4) as i32,
            (0, 0, width, height),
        )
        .unwrap();
        assert_eq!((w, h), (16, 9));
        assert_eq!(rgba.len(), 16 * 9 * 4);
        assert_eq!(&rgba[0..4], &[200, 0, 0, 255]);
    }

    #[test]
    fn crops_padded_video_frame_to_display_aperture() {
        let (frame_width, frame_height) = (16u32, 12u32);
        let mut bytes = vec![0u8; frame_width as usize * frame_height as usize * 4];
        for pixel in bytes.chunks_exact_mut(4) {
            pixel[0] = 0;
            pixel[1] = 0;
            pixel[2] = 200;
            pixel[3] = 255;
        }
        for row in 9..12 {
            let start = row as usize * frame_width as usize * 4;
            bytes[start..start + frame_width as usize * 4].fill(0);
        }
        let (w, h, rgba) = rgb32_to_thumbnail(
            &bytes,
            frame_width,
            frame_height,
            (frame_width * 4) as i32,
            (0, 0, frame_width, 9),
        )
        .unwrap();
        assert_eq!((w, h), (16, 9));
        assert_eq!(rgba.len(), 16 * 9 * 4);
        assert_eq!(&rgba[0..4], &[200, 0, 0, 255]);
        assert_eq!(&rgba[rgba.len() - 4..], &[200, 0, 0, 255]);
    }

    #[test]
    fn scales_large_frame_proportionally() {
        let (width, height) = (1280u32, 720u32);
        let bytes = vec![255u8; width as usize * height as usize * 4];
        let (w, h, rgba) = rgb32_to_thumbnail(
            &bytes,
            width,
            height,
            (width * 4) as i32,
            (0, 0, width, height),
        )
        .unwrap();
        assert_eq!((w, h), (480, 270));
        assert_eq!(rgba.len(), 480 * 270 * 4);
    }

    #[test]
    #[ignore = "需要 NONSCLIP_TEST_VIDEO 指向本地视频"]
    fn extracts_first_frame_from_local_video() {
        let input = std::env::var_os("NONSCLIP_TEST_VIDEO").expect("NONSCLIP_TEST_VIDEO");
        let output = std::env::temp_dir().join("nonsclip-test-thumbnail.png");
        assert!(extract_first_frame(Path::new(&input), &output));
        let bytes = std::fs::read(&output).expect("thumbnail");
        let bitmap = cpui::Bitmap::from_png(&bytes).expect("valid png");
        let (width, height) = bitmap.size();
        assert_eq!((width, height), (320, 180));
        let rgba = bitmap.rgba();
        let center = ((height as usize / 2) * width as usize + width as usize / 2) * 4;
        assert!(rgba[center] > 180, "first frame should be red");
        assert!(rgba[center + 2] < 80, "first frame should be red");
        let _ = std::fs::remove_file(output);
    }
}
