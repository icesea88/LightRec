use std::mem::ManuallyDrop;
use windows::{
    core::*,
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, IDXGIDevice},
            Gdi::HMONITOR,
        },
        System::WinRT::{Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop},
        UI::WindowsAndMessaging::*,
    },
};
const PIX: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
#[derive(Clone, Copy)]
pub enum Target {
    Screen(isize, Option<(i32, i32, u32, u32)>),
    Window(isize, u32),
}
impl Target {
    pub unsafe fn valid(self) -> bool {
        if let Self::Window(id, pid) = self {
            let mut found = 0;
            GetWindowThreadProcessId(HWND(id as _), Some(&mut found));
            return found == pid && pid != 0;
        }
        true
    }
}
unsafe fn texture(
    dev: &ID3D11Device,
    w: u32,
    h: u32,
    format: DXGI_FORMAT,
    cpu: bool,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if cpu {
            D3D11_USAGE_STAGING
        } else {
            D3D11_USAGE_DEFAULT
        },
        BindFlags: if cpu {
            0
        } else {
            D3D11_BIND_RENDER_TARGET.0 as u32
        },
        CPUAccessFlags: if cpu {
            D3D11_CPU_ACCESS_READ.0 as u32
        } else {
            0
        },
        MiscFlags: 0,
    };
    let mut tex = None;
    dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
    tex.ok_or(Error::from(E_FAIL))
}
struct Processor {
    proc: ID3D11VideoProcessor,
    vc: ID3D11VideoContext,
    input: ID3D11Texture2D,
    iv: ID3D11VideoProcessorInputView,
    output: ID3D11Texture2D,
    ov: ID3D11VideoProcessorOutputView,
}
impl Processor {
    unsafe fn new(
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        iw: u32,
        ih: u32,
        w: u32,
        h: u32,
        fps: u32,
    ) -> Result<Self> {
        let vd: ID3D11VideoDevice = dev.cast()?;
        let vc: ID3D11VideoContext = ctx.cast()?;
        let rate = DXGI_RATIONAL {
            Numerator: fps,
            Denominator: 1,
        };
        let spec = vd.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: iw,
            InputHeight: ih,
            OutputFrameRate: rate,
            OutputWidth: w,
            OutputHeight: h,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        })?;
        let proc = vd.CreateVideoProcessor(&spec, 0)?;
        let input = texture(dev, iw, ih, DXGI_FORMAT_B8G8R8A8_UNORM, false)?;
        let output = texture(dev, w, h, DXGI_FORMAT_NV12, false)?;
        let (mut iv, mut ov) = (None, None);
        vd.CreateVideoProcessorInputView(
            &input,
            &spec,
            &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                ..Default::default()
            },
            Some(&mut iv),
        )?;
        vd.CreateVideoProcessorOutputView(
            &output,
            &spec,
            &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                ..Default::default()
            },
            Some(&mut ov),
        )?;
        let (x, y, dw, dh) = crate::logic::fit(iw as usize, ih as usize, w as usize, h as usize);
        let dst = RECT {
            left: x as i32,
            top: y as i32,
            right: (x + dw) as i32,
            bottom: (y + dh) as i32,
        };
        vc.VideoProcessorSetStreamDestRect(&proc, 0, true, Some(&dst));
        vc.VideoProcessorSetOutputBackgroundColor(
            &proc,
            false,
            &D3D11_VIDEO_COLOR {
                Anonymous: D3D11_VIDEO_COLOR_0 {
                    RGBA: D3D11_VIDEO_COLOR_RGBA {
                        R: 0.,
                        G: 0.,
                        B: 0.,
                        A: 1.,
                    },
                },
            },
        );
        vc.VideoProcessorSetStreamAutoProcessingMode(&proc, 0, false);
        vc.VideoProcessorSetStreamFrameFormat(&proc, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
        vc.VideoProcessorSetStreamColorSpace(
            &proc,
            0,
            &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 4 },
        );
        vc.VideoProcessorSetOutputColorSpace(
            &proc,
            &D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                _bitfield: 4 | (1 << 4),
            },
        );
        Ok(Self {
            proc,
            vc,
            input,
            iv: iv.ok_or(Error::from(E_FAIL))?,
            output,
            ov: ov.ok_or(Error::from(E_FAIL))?,
        })
    }
    unsafe fn convert(&self) -> Result<()> {
        let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: TRUE,
            pInputSurface: ManuallyDrop::new(Some(self.iv.clone())),
            ..Default::default()
        }];
        let r = self.vc.VideoProcessorBlt(&self.proc, &self.ov, 0, &streams);
        ManuallyDrop::drop(&mut streams[0].pInputSurface);
        r
    }
}
pub struct Capture {
    device: IDirect3DDevice,
    window: bool,
    fps: u32,
    _item: GraphicsCaptureItem,
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    area: D3D11_BOX,
    processor: Option<Processor>,
    stage: ID3D11Texture2D,
    pub w: u32,
    pub h: u32,
    pub pixels: Vec<u8>,
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
impl Capture {
    pub unsafe fn open(target: Target, fps: u32) -> Result<Self> {
        let item = capture_item(target)?;
        let size = item.Size()?;
        let (x, y, w, h) = match target {
            Target::Screen(_, Some(r)) => r,
            _ => (
                0,
                0,
                size.Width.max(0) as u32 & !1,
                size.Height.max(0) as u32 & !1,
            ),
        };
        if x < 0
            || y < 0
            || w < 64
            || h < 64
            || w > 8192
            || h > 8192
            || x as i64 + w as i64 > size.Width as i64
            || y as i64 + h as i64 > size.Height as i64
        {
            return Err(Error::new(
                E_FAIL,
                "画面尺寸无效，请重新选择至少 64 × 64 的范围",
            ));
        }
        let area = D3D11_BOX {
            left: x as u32,
            top: y as u32,
            right: x as u32 + w,
            bottom: y as u32 + h,
            front: 0,
            back: 1,
        };
        let (dev, ctx, device) = d3d_device()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, PIX, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetMinUpdateInterval(windows::Foundation::TimeSpan {
            Duration: 10_000_000 / fps as i64,
        });
        let processor = Processor::new(&dev, &ctx, w, h, w, h, fps).ok();
        let stage = texture(
            &dev,
            w,
            h,
            if processor.is_some() {
                DXGI_FORMAT_NV12
            } else {
                DXGI_FORMAT_B8G8R8A8_UNORM
            },
            true,
        )?;
        session.StartCapture()?;
        Ok(Self {
            device,
            window: matches!(target, Target::Window(..)),
            fps,
            _item: item,
            dev,
            ctx,
            pool,
            session,
            size,
            area,
            processor,
            stage,
            w,
            h,
            pixels: vec![0; (w * h * 3 / 2) as usize],
        })
    }
    pub unsafe fn read(&mut self) -> Result<bool> {
        let mut latest = None;
        for _ in 0..2 {
            match self.pool.TryGetNextFrame() {
                Ok(frame) => {
                    if let Some(old) = latest.replace(frame) {
                        old.Close()?;
                    }
                }
                Err(e) if e.code() == Error::empty().code() => break,
                Err(e) => return Err(e),
            }
        }
        let Some(frame) = latest else {
            return Ok(false);
        };
        let size = frame.ContentSize()?;
        if size.Width <= 0 || size.Height <= 0 {
            frame.Close()?;
            return Ok(false);
        }
        if size != self.size {
            frame.Close()?;
            drop(frame);
            if !self.window {
                return Err(Error::new(E_FAIL, "显示器分辨率已更改，请重新选择范围。"));
            }
            if size.Width < 2 || size.Height < 2 {
                return Ok(false);
            }
            if size.Width > 8192 || size.Height > 8192 {
                return Err(Error::new(E_FAIL, "窗口尺寸超过捕获上限"));
            }
            self.pool.Recreate(&self.device, PIX, 2, size)?;
            self.size = size;
            return Ok(false);
        }
        // Rebuild the conversion textures only when we have a stable frame.
        if self.window {
            let (iw, ih) = (size.Width as u32 & !1, size.Height as u32 & !1);
            if (self.area.right, self.area.bottom) != (iw, ih) {
                self.area.right = iw;
                self.area.bottom = ih;
                let old_gpu = self.processor.take().is_some();
                self.processor =
                    Processor::new(&self.dev, &self.ctx, iw, ih, self.w, self.h, self.fps).ok();
                if self.processor.is_none() {
                    self.stage = texture(&self.dev, iw, ih, DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
                } else if !old_gpu {
                    self.stage = texture(&self.dev, self.w, self.h, DXGI_FORMAT_NV12, true)?;
                }
            }
        }
        let iw = self.area.right - self.area.left;
        let ih = self.area.bottom - self.area.top;
        let tex: ID3D11Texture2D = frame
            .Surface()?
            .cast::<IDirect3DDxgiInterfaceAccess>()?
            .GetInterface()?;
        if let Some(p) = &self.processor {
            self.ctx
                .CopySubresourceRegion(&p.input, 0, 0, 0, 0, &tex, 0, Some(&self.area));
            if p.convert().is_ok() {
                self.ctx.CopyResource(&self.stage, &p.output)
            } else {
                self.processor = None;
                self.stage = texture(&self.dev, iw, ih, DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
            }
        }
        if self.processor.is_none() {
            self.ctx
                .CopySubresourceRegion(&self.stage, 0, 0, 0, 0, &tex, 0, Some(&self.area));
        }
        drop(tex);
        frame.Close()?;
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        self.ctx
            .Map(&self.stage, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let (ptr, pitch, w, h) = (
            map.pData.cast::<u8>(),
            map.RowPitch as usize,
            self.w as usize,
            self.h as usize,
        );
        if self.processor.is_some() {
            for (y, row) in self.pixels.chunks_exact_mut(w).enumerate() {
                std::ptr::copy_nonoverlapping(ptr.add(y * pitch), row.as_mut_ptr(), w);
            }
        } else {
            crate::logic::nv12(
                std::slice::from_raw_parts(ptr, pitch * (ih as usize - 1) + iw as usize * 4),
                pitch,
                iw as usize,
                ih as usize,
                w,
                h,
                &mut self.pixels,
            )
        }
        self.ctx.Unmap(&self.stage, 0);
        Ok(true)
    }
}

unsafe fn capture_item(target: Target) -> Result<GraphicsCaptureItem> {
    if !GraphicsCaptureSession::IsSupported()? {
        return Err(Error::new(E_FAIL, "当前会话不支持 Windows 图形捕获"));
    }
    let interop: IGraphicsCaptureItemInterop = factory::<GraphicsCaptureItem, _>()?;
    let item: GraphicsCaptureItem = match target {
        Target::Window(id, _) => {
            if !target.valid() || IsIconic(HWND(id as _)).as_bool() {
                return Err(Error::new(E_FAIL, "请先还原窗口或重新选择窗口"));
            }
            interop.CreateForWindow(HWND(id as _))?
        }
        Target::Screen(id, _) => interop.CreateForMonitor(HMONITOR(id as _))?,
    };
    Ok(item)
}
unsafe fn d3d_device() -> Result<(ID3D11Device, ID3D11DeviceContext, IDirect3DDevice)> {
    let (mut dev, mut ctx) = (None, None);
    D3D11CreateDevice(
        None,
        D3D_DRIVER_TYPE_HARDWARE,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        None,
        D3D11_SDK_VERSION,
        Some(&mut dev),
        None,
        Some(&mut ctx),
    )?;
    let dev = dev.ok_or(Error::from(E_FAIL))?;
    let ctx = ctx.ok_or(Error::from(E_FAIL))?;
    let device: IDirect3DDevice =
        CreateDirect3D11DeviceFromDXGIDevice(&dev.cast::<IDXGIDevice>()?)?.cast()?;
    Ok((dev, ctx, device))
}

// A still uses the original BGRA surface, with no NV12 conversion or resizing.
pub unsafe fn window_still(
    target: Target,
    save: impl FnOnce(u32, u32, usize, &[u8]) -> Result<()>,
) -> Result<()> {
    let item = capture_item(target)?;
    let size = item.Size()?;
    if size.Width < 1 || size.Height < 1 || size.Width > 16384 || size.Height > 16384 {
        return Err(Error::new(E_FAIL, "窗口尺寸无效，请还原窗口后重试。"));
    }
    let (dev, ctx, device) = d3d_device()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, PIX, 1, size)?;
    let session = pool.CreateCaptureSession(&item)?;
    let result = (|| {
        let _ = session.SetIsCursorCaptureEnabled(false);
        session.StartCapture()?;
        let start = std::time::Instant::now();
        let frame = loop {
            if !target.valid() {
                return Err(Error::new(E_FAIL, "窗口已经关闭，请重新选择。"));
            }
            match pool.TryGetNextFrame() {
                Ok(f) => break f,
                Err(e) if e.code() == Error::empty().code() => (),
                Err(e) => return Err(e),
            }
            if start.elapsed().as_secs() >= 3 {
                return Err(Error::new(E_FAIL, "没有收到窗口画面，请还原窗口后重试。"));
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        };
        if frame.ContentSize()? != size || !target.valid() {
            frame.Close()?;
            return Err(Error::new(E_FAIL, "窗口发生变化，请重试。"));
        }
        let (w, h) = (size.Width as u32, size.Height as u32);
        let source: ID3D11Texture2D = frame
            .Surface()?
            .cast::<IDirect3DDxgiInterfaceAccess>()?
            .GetInterface()?;
        let stage = texture(&dev, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
        ctx.CopyResource(&stage, &source);
        drop(source);
        frame.Close()?;
        Ok((stage, w, h))
    })();
    let _ = session.Close();
    let _ = pool.Close();
    let (stage, w, h) = result?;
    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
    ctx.Map(&stage, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
    let stride = map.RowPitch as usize;
    let pixels = std::slice::from_raw_parts(
        map.pData.cast::<u8>(),
        stride * (h as usize - 1) + w as usize * 4,
    );
    let result = save(w, h, stride, pixels);
    ctx.Unmap(&stage, 0);
    result
}
