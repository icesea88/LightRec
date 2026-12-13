use crate::{
    audio::{Input, Source},
    logic::*,
    video::{Capture, Target},
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Media::{timeBeginPeriod, timeEndPeriod, MediaFoundation::*},
        System::{Performance::*, WinRT::*},
    },
};
pub struct Config {
    pub target: Target,
    pub fps: u32,
    pub level: usize,
    pub sources: Vec<Source>,
    pub path: PathBuf,
    pub replay: Option<crate::replay::Request>,
}
pub enum Event {
    Started(Instant),
    Saved(std::result::Result<PathBuf, String>),
    Finished(std::result::Result<(), String>),
}
struct Writer {
    sink: IMFSinkWriter,
    v: u32,
    a: Option<u32>,
    base: i64,
}
unsafe fn video_type(w: u32, h: u32, fps: u32, kind: &GUID) -> Result<IMFMediaType> {
    let t = MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    t.SetGUID(&MF_MT_SUBTYPE, kind)?;
    t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64)?;
    t.SetUINT64(&MF_MT_FRAME_RATE, (fps as u64) << 32 | 1)?;
    t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
    t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
    Ok(t)
}
unsafe fn audio_type(aac: bool) -> Result<IMFMediaType> {
    let t = MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    t.SetGUID(
        &MF_MT_SUBTYPE,
        if aac {
            &MFAudioFormat_AAC
        } else {
            &MFAudioFormat_PCM
        },
    )?;
    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000)?;
    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    t.SetUINT32(
        &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
        if aac { 24000 } else { 192000 },
    )?;
    if aac {
        t.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
    } else {
        t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
    }
    Ok(t)
}
impl Writer {
    unsafe fn new(
        c: &Config,
        w: u32,
        h: u32,
        hw: bool,
        audio: bool,
        base: i64,
        rolling: bool,
    ) -> Result<Self> {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 3)?;
        let attrs = attrs.ok_or(Error::from(E_FAIL))?;
        attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hw as u32)?;
        if hw {
            attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;
        }
        let sink = MFCreateSinkWriterFromURL(&HSTRING::from(c.path.as_os_str()), None, &attrs)?;
        let out = video_type(w, h, c.fps, &MFVideoFormat_H264)?;
        out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate(w, h, c.fps, c.level))?;
        out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        if rolling {
            out.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, c.fps)?;
        }
        let v = sink.AddStream(&out)?;
        let a = if !audio {
            None
        } else {
            Some(sink.AddStream(&audio_type(true)?)?)
        };
        let input = video_type(w, h, c.fps, &MFVideoFormat_NV12)?;
        input.SetUINT32(&MF_MT_DEFAULT_STRIDE, w)?;
        sink.SetInputMediaType(v, &input, None)?;
        if let Some(id) = a {
            sink.SetInputMediaType(id, &audio_type(false)?, None)?;
        }
        sink.BeginWriting()?;
        Ok(Self { sink, v, a, base })
    }
    unsafe fn write(&self, id: u32, pts: i64, end: i64, data: &[u8]) -> Result<()> {
        let b = MFCreateMemoryBuffer(data.len() as u32)?;
        let mut ptr = std::ptr::null_mut();
        b.Lock(&mut ptr, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
        b.Unlock()?;
        b.SetCurrentLength(data.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&b)?;
        sample.SetSampleTime((pts - self.base).max(0))?;
        sample.SetSampleDuration(end - pts)?;
        self.sink.WriteSample(id, &sample)
    }
    unsafe fn drain(&self, mix: &mut Mix, t: i64, last: bool) -> Result<()> {
        if let Some(id) = self.a {
            let end = t * RATE / TICKS;
            while end - mix.head >= if last { 1 } else { 960 } {
                let start = sample_time(mix.head);
                let data = mix.take((end - mix.head).min(960) as usize);
                self.write(id, start, sample_time(mix.head), &data)?;
            }
        }
        Ok(())
    }
}
unsafe fn qpc(freq: i64) -> Result<i64> {
    let mut now = 0;
    QueryPerformanceCounter(&mut now)?;
    Ok((now as i128 * TICKS as i128 / freq as i128) as i64)
}
unsafe fn session(mut c: Config, stop: &AtomicBool, events: &Sender<Event>) -> Result<()> {
    let mut inputs = Vec::new();
    let sources = std::mem::take(&mut c.sources);
    for src in sources {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let name = match src {
            Source::Mic => "麦克风",
            Source::System => "系统声音",
            Source::App(_) => "应用声音",
        };
        inputs.push(
            Input::open(src).map_err(|e| {
                Error::new(e.code(), format!("无法打开{name}，请检查权限和设备。{e}"))
            })?,
        );
    }
    let mut cap = Capture::open(c.target, c.fps)?;
    let wait = Instant::now();
    while !cap.read()? {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        if wait.elapsed().as_secs() >= 5 {
            return Err(Error::new(
                E_FAIL,
                "未收到画面，请还原窗口并确认应用允许录屏",
            ));
        }
        thread::sleep(Duration::from_millis(5));
    }
    let mut freq = 0;
    QueryPerformanceFrequency(&mut freq)?;
    let mut mix = Mix::new();
    let mut ring = c
        .replay
        .take()
        .map(|req| crate::replay::Ring::new(req, c.path.clone()))
        .transpose()?;
    if let Some(buf) = &mut ring {
        c.path = buf.next_file()?;
    }
    let (w, h, audio) = (cap.w, cap.h, !inputs.is_empty());
    let rolling = ring.is_some();
    let build = |config: &Config, t| {
        Writer::new(config, w, h, true, audio, t, rolling)
            .or_else(|_| Writer::new(config, w, h, false, audio, t, rolling))
            .map_err(|e| {
                Error::new(
                    e.code(),
                    format!("编码初始化失败。请尝试降低帧率或缩小范围。{e}"),
                )
            })
    };
    let mut current = Some(build(&c, 0)?);
    let run = (|| -> Result<()> {
        let origin = qpc(freq)?;
        for input in &inputs {
            input.start()?;
        }
        let _ = events.send(Event::Started(Instant::now()));
        let mut next = 0;
        loop {
            let now = qpc(freq)? - origin;
            for input in &mut inputs {
                input.collect(&mut mix, origin, now)?;
            }
            let stopping = next > 0 && (stop.load(Ordering::Relaxed) || !c.target.valid());
            let mut first = false;
            if let Some(buf) = &mut ring {
                let base = current.as_ref().unwrap().base;
                // Allow enough audio to emit an AAC packet when saving just after rotation.
                let save = next > 0
                    && (stopping || now - base >= TICKS / 10)
                    && buf.request.save.swap(false, Ordering::AcqRel);
                let rotate = now - base >= segment_ticks(buf.request.seconds);
                if next > 0 && (save || rotate || stopping) {
                    let old = current.take().unwrap();
                    let cut = now.max(base + 1);
                    old.drain(&mut mix, cut, true)?;
                    old.sink.Finalize()?;
                    drop(old);
                    buf.push(c.path.clone(), base, cut);
                    if save {
                        buf.save(cut, audio, events);
                    }
                    if stopping {
                        break;
                    }
                    c.path = buf.next_file()?;
                    current = Some(build(&c, cut)?);
                    first = true;
                }
            }
            let writer = current.as_ref().unwrap();
            if stopping {
                writer.drain(&mut mix, now, true)?;
                break;
            }
            if first || now >= frame_time(next, c.fps) {
                if next > 0 {
                    cap.read()?;
                    next = next.max(now * c.fps as i64 / TICKS);
                }
                let pts = if first {
                    writer.base
                } else {
                    frame_time(next, c.fps)
                };
                writer.write(
                    writer.v,
                    pts,
                    frame_time(next + 1, c.fps).max(pts + 1),
                    &cap.pixels,
                )?;
                next += 1;
            }
            writer.drain(&mut mix, now - 800_000, false)?;
            let remain = frame_time(next, c.fps) - (qpc(freq)? - origin);
            if remain > 0 {
                thread::sleep(Duration::from_nanos(
                    (remain.min(if inputs.is_empty() { 200000 } else { 60000 }) * 100) as u64,
                ));
            }
        }
        Ok(())
    })();
    drop(inputs);
    drop(cap);
    if let Some(writer) = current {
        writer
            .sink
            .Finalize()
            .map_err(|e| Error::new(e.code(), format!("MP4 写入未完成，请检查磁盘空间。{e}")))?;
    }
    run
}
pub fn spawn(c: Config, stop: Arc<AtomicBool>, events: Sender<Event>) {
    thread::spawn(move || unsafe {
        let res = (|| -> Result<()> {
            RoInitialize(RO_INIT_MULTITHREADED)?;
            let result = MFStartup(MF_VERSION, MFSTARTUP_FULL).and_then(|_| {
                let period = timeBeginPeriod(1);
                let r = session(c, &stop, &events);
                if period == 0 {
                    timeEndPeriod(1);
                }
                let _ = MFShutdown();
                r
            });
            RoUninitialize();
            result
        })();
        let _ = events.send(Event::Finished(res.map_err(|e| e.to_string())));
    });
}
