use crate::{
    logic::bgr_line,
    video::{self, Target},
};
use std::path::{Path, PathBuf};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::DwmFlush, Gdi::*, Imaging::*},
        System::{Com::*, WinRT::*},
    },
};

pub enum Source {
    Desktop(RECT),
    Window(isize, u32),
}

unsafe fn encode(path: &Path, w: u32, h: u32, stride: usize, data: &[u8]) -> Result<()> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let stream = factory.CreateStream()?;
    stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
    let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
    encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let mut frame = None;
    encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
    let frame = frame.ok_or_else(|| Error::from(E_FAIL))?;
    frame.Initialize(None)?;
    frame.SetSize(w, h)?;
    let mut fmt = GUID_WICPixelFormat24bppBGR;
    frame.SetPixelFormat(&mut fmt)?;
    if fmt != GUID_WICPixelFormat24bppBGR {
        return Err(Error::from(E_FAIL));
    }
    let mut row = vec![0; w as usize * 3];
    for y in 0..h as usize {
        bgr_line(&data[y * stride..y * stride + w as usize * 4], &mut row);
        frame.WritePixels(1, w * 3, &row)?;
    }
    frame.Commit()?;
    encoder.Commit()
}

unsafe fn save(path: &Path, w: u32, h: u32, stride: usize, data: &[u8]) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Reserve a unique filename first. Never truncate a previous screenshot.
    drop(std::fs::File::create_new(path)?);
    let result = encode(path, w, h, stride, data);
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

unsafe fn desktop(path: &Path, rect: RECT) -> Result<()> {
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) {
        return Err(Error::from(E_INVALIDARG));
    }
    let _ = DwmFlush();
    let screen = GetDC(None);
    if screen.is_invalid() {
        return Err(Error::from_win32());
    }
    let dc = CreateCompatibleDC(screen);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut ptr = std::ptr::null_mut();
    let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut ptr, None, 0);
    let status = (|| {
        let bmp = *bitmap.as_ref().map_err(Clone::clone)?;
        let old = SelectObject(dc, bmp);
        if old.is_invalid() {
            return Err(Error::from(E_FAIL));
        }
        let result = BitBlt(
            dc,
            0,
            0,
            w,
            h,
            screen,
            rect.left,
            rect.top,
            SRCCOPY | CAPTUREBLT,
        );
        let _ = GdiFlush();
        SelectObject(dc, old);
        result
    })();
    let _ = DeleteDC(dc);
    ReleaseDC(None, screen);
    let bmp = bitmap?;
    let result = status.and_then(|()| {
        let pixels = std::slice::from_raw_parts(ptr.cast::<u8>(), (w * h * 4) as usize);
        save(path, w as u32, h as u32, w as usize * 4, pixels)
    });
    let _ = DeleteObject(bmp);
    result
}

pub fn take(source: Source, path: PathBuf) -> std::result::Result<PathBuf, String> {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).map_err(|e| e.to_string())?;
        let result = match source {
            Source::Desktop(rect) => desktop(&path, rect),
            Source::Window(id, pid) => {
                video::window_still(Target::Window(id, pid), |w, h, s, pixels| {
                    save(&path, w, h, s, pixels)
                })
            }
        };
        RoUninitialize();
        result.map(|_| path).map_err(|e| e.to_string())
    }
}
