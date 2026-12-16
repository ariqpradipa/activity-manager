//! Extract an application's large icon on a GPUI asset worker. Never load a process
//! executable as a DLL or request a shell icon from a UNC location.
use gpui::RenderImage;
use std::{mem::size_of, ptr};
use windows_sys::Win32::{
    Graphics::Gdi::{
        BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW, HBITMAP,
    },
    UI::{
        Shell::ExtractIconExW,
        WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO},
    },
};

pub(super) fn load(path: &str) -> Option<RenderImage> {
    if !matches!(
        path.as_bytes(),
        [b'A'..=b'Z' | b'a'..=b'z', b':', b'\\', ..]
    ) {
        return None;
    }
    let wide: Vec<_> = path.encode_utf16().chain([0]).collect();
    let mut icon = ptr::null_mut();
    let mut info = ICONINFO::default();
    // SAFETY: the path is NUL terminated, and the output storage is valid for one icon.
    unsafe {
        if ExtractIconExW(wide.as_ptr(), 0, &mut icon, ptr::null_mut(), 1) != 1 || icon.is_null() {
            return None;
        }
        let ok = GetIconInfo(icon, &mut info);
        DestroyIcon(icon);
        if ok == 0 {
            return None;
        }
        let result = bitmap(info.hbmColor);
        // GetIconInfo allocates independent copies of both bitmaps.
        for handle in [info.hbmColor, info.hbmMask] {
            if !handle.is_null() {
                DeleteObject(handle);
            }
        }
        result
    }
}

fn bitmap(handle: HBITMAP) -> Option<RenderImage> {
    let mut data = BITMAP::default();
    // SAFETY: the caller keeps the color bitmap alive. Both structures and the
    // top-down, tightly packed BGRA destination match the requested dimensions.
    unsafe {
        if handle.is_null()
            || GetObjectW(handle, size_of::<BITMAP>() as i32, (&raw mut data).cast()) == 0
        {
            return None;
        }
        let (w, h) = (data.bmWidth, data.bmHeight);
        if !(1..=256).contains(&w) || !(1..=256).contains(&h) {
            return None;
        }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = image::RgbaImage::new(w as u32, h as u32);
        let dc = CreateCompatibleDC(ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let rows = GetDIBits(
            dc,
            handle,
            0,
            h as u32,
            pixels.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        );
        DeleteDC(dc);
        // Legacy mask-only icons use the shared vector fallback.
        if rows != h || pixels.pixels().all(|p| p[3] == 0) {
            return None;
        }
        Some(RenderImage::new([image::Frame::new(pixels)]))
    }
}
