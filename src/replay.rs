// Each short MP4 starts with its own keyframe. Keep only the segments that
// touch the requested time range. A pending export retains its own Arc handles.
use crate::{logic::*, record::Event};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{mpsc::Sender, Arc},
    thread::JoinHandle,
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Media::MediaFoundation::*,
        System::{SystemInformation::GetLocalTime, WinRT::*},
    },
};

pub struct Request {
    pub seconds: u32,
    pub save: Arc<std::sync::atomic::AtomicBool>,
}
struct Part {
    path: PathBuf,
    start: i64,
    end: i64,
}
impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
pub struct Ring {
    pub request: Request,
    root: PathBuf,
    output: PathBuf,
    parts: VecDeque<Arc<Part>>,
    next: u64,
    export: Option<JoinHandle<()>>,
}
impl Drop for Ring {
    fn drop(&mut self) {
        if let Some(job) = self.export.take() {
            let _ = job.join();
        }
        self.parts.clear();
        // The final unfinished segment can remain after an encoder failure.
        let _ = std::fs::remove_file(self.root.join(format!("{}.mp4", self.next)));
        let _ = std::fs::remove_dir(&self.root);
    }
}
impl Ring {
    pub fn new(request: Request, output: PathBuf) -> Result<Self> {
        let root = std::env::temp_dir().join(format!(
            "LightRec-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir(&root)?;
        Ok(Self {
            request,
            root,
            output,
            parts: VecDeque::new(),
            next: 0,
            export: None,
        })
    }
    pub fn next_file(&mut self) -> Result<PathBuf> {
        ensure_space(&self.root, 256 * 1024 * 1024)?;
        self.next += 1;
        Ok(self.root.join(format!("{}.mp4", self.next)))
    }
    pub fn push(&mut self, path: PathBuf, start: i64, end: i64) {
        self.parts.push_back(Arc::new(Part { path, start, end }));
        let cutoff = keep_after(end, self.request.seconds);
        while self.parts.front().is_some_and(|p| p.end <= cutoff) {
            self.parts.pop_front();
        }
    }
    pub unsafe fn save(&mut self, end: i64, audio: bool, events: &Sender<Event>) {
        let events = events.clone();
        if self.export.as_ref().is_some_and(|job| !job.is_finished()) {
            let _ = events.send(Event::Saved(Err("上一段回放仍在保存".into())));
            return;
        }
        let t = GetLocalTime();
        let path = self.output.join(format!(
            "Replay_{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}.mp4",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        ));
        let parts = self.parts.clone();
        let cutoff = keep_after(end, self.request.seconds);
        self.export = Some(std::thread::spawn(move || {
            let result = RoInitialize(RO_INIT_MULTITHREADED).and_then(|_| {
                let result = export(&parts, &path, cutoff, audio);
                RoUninitialize();
                result
            });
            let _ = events.send(Event::Saved(
                result.map(|_| path).map_err(|e| e.to_string()),
            ));
        }));
    }
}

fn ensure_space(folder: &Path, required: u64) -> Result<()> {
    let mut free = 0;
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            &HSTRING::from(folder.as_os_str()),
            Some(&mut free),
            None,
            None,
        )?;
    }
    if free < required {
        return Err(Error::new(
            E_FAIL,
            format!(
                "回放磁盘可用空间不足。请释放空间后重试。\n{}",
                folder.display()
            ),
        ));
    }
    Ok(())
}

const VID: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const AUD: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
unsafe fn open(path: &Path) -> Result<IMFSourceReader> {
    MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)
}
unsafe fn read(r: &IMFSourceReader, stream: u32) -> Result<Option<IMFSample>> {
    loop {
        let (mut sample, mut flags) = (None, 0);
        r.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err(Error::from(E_FAIL));
        }
        if sample.is_some() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(sample);
        }
    }
}
unsafe fn trim_start(part: &Part, cutoff: i64) -> Result<i64> {
    let wanted = cutoff - part.start;
    if wanted <= 0 {
        return Ok(0);
    }
    let r = open(&part.path)?;
    let mut best = 0;
    while let Some(s) = read(&r, VID)? {
        let pts = s.GetSampleTime()?;
        if pts > wanted {
            break;
        }
        if s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0 {
            best = pts.max(0);
        }
    }
    Ok(best)
}
unsafe fn stream(sink: &IMFSinkWriter, r: &IMFSourceReader, src: u32) -> Result<u32> {
    let native = r.GetNativeMediaType(src, 0)?;
    let id = sink.AddStream(&native)?;
    sink.SetInputMediaType(id, &native, None)?;
    Ok(id)
}
unsafe fn export(parts: &VecDeque<Arc<Part>>, path: &Path, cutoff: i64, audio: bool) -> Result<()> {
    let first = parts.front().ok_or_else(|| Error::from(E_FAIL))?;
    let bytes = parts
        .iter()
        .try_fold(0u64, |n, p| p.path.metadata().map(|m| n + m.len()))?;
    if let Some(dir) = path.parent() {
        ensure_space(dir, bytes + 8 * 1024 * 1024)?;
    }
    let trim = trim_start(first, cutoff)?;
    if path.exists() {
        return Err(Error::from(E_FAIL));
    }
    let partial = path.with_extension("partial.mp4");
    if partial.exists() {
        return Err(Error::from(E_FAIL));
    }
    let result = remux(parts, &partial, trim, audio).and_then(|_| {
        std::fs::rename(&partial, path)?;
        Ok(())
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}
unsafe fn remux(parts: &VecDeque<Arc<Part>>, path: &Path, trim: i64, audio: bool) -> Result<()> {
    let first = &parts[0];
    let r = open(&first.path)?;
    let sink = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, None)?;
    let video = stream(&sink, &r, VID)?;
    let sound = if audio {
        Some(stream(&sink, &r, AUD)?)
    } else {
        None
    };
    drop(r);
    sink.BeginWriting()?;
    let base = first.start + trim;
    let mut written = 0;
    for part in parts {
        let r = open(&part.path)?;
        let mut v = read(&r, VID)?;
        let mut a = if audio { read(&r, AUD)? } else { None };
        let mut started = false;
        while v.is_some() || a.is_some() {
            let vt = v
                .as_ref()
                .map(|s| s.GetSampleTime())
                .transpose()?
                .unwrap_or(i64::MAX);
            let at = a
                .as_ref()
                .map(|s| s.GetSampleTime())
                .transpose()?
                .unwrap_or(i64::MAX);
            let (id, sample, pts) = if vt <= at {
                let s = v.take().unwrap();
                v = read(&r, VID)?;
                (video, s, vt)
            } else {
                let s = a.take().unwrap();
                a = read(&r, AUD)?;
                (sound.unwrap(), s, at)
            };
            let time = part.start + pts - base;
            let left = part.end - part.start - pts;
            if time < 0 || left <= 0 || pts < 0 {
                continue;
            }
            if id == video {
                if !started && trim > 0 && part.start < base && pts != trim {
                    continue;
                }
                started = true;
                written += 1;
            }
            if let Ok(dts) = sample.GetUINT64(&MFSampleExtension_DecodeTimestamp) {
                let dts = (dts as i64).saturating_add(part.start - base).max(0);
                sample.SetUINT64(&MFSampleExtension_DecodeTimestamp, dts as u64)?;
            }
            sample.SetSampleTime(time)?;
            if let Ok(d) = sample.GetSampleDuration() {
                sample.SetSampleDuration(d.min(left).max(1))?;
            }
            sink.WriteSample(id, &sample)?;
        }
        if !started {
            return Err(Error::new(E_FAIL, "回放片段缺少视频帧"));
        }
    }
    if written == 0 {
        return Err(Error::from(E_FAIL));
    }
    sink.Finalize()
}
