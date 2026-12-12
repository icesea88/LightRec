use crate::logic::{Mix, RATE, TICKS};
use std::{collections::BTreeSet, mem::ManuallyDrop, sync::mpsc, time::Duration};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Media::Audio::*,
        System::{Com::*, Variant::VT_BLOB},
    },
};

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completion(mpsc::Sender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(&self, _: Option<&IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}
unsafe fn process(pid: u32) -> Result<IAudioClient> {
    let (send, recv) = mpsc::channel();
    let callback: IActivateAudioInterfaceCompletionHandler = Completion(send).into();
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let mut raw: windows_core::imp::PROPVARIANT = std::mem::zeroed();
    raw.Anonymous.Anonymous.vt = VT_BLOB.0;
    raw.Anonymous.Anonymous.Anonymous.blob = windows_core::imp::BLOB {
        cbSize: std::mem::size_of_val(&params) as u32,
        pBlobData: std::ptr::addr_of_mut!(params).cast(),
    };
    // This PROPVARIANT borrows the activation structure on our stack.
    let pv = ManuallyDrop::new(PROPVARIANT::from_raw(raw));
    let op = ActivateAudioInterfaceAsync(
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        &IAudioClient::IID,
        Some(&*pv),
        &callback,
    )?;
    recv.recv_timeout(Duration::from_secs(8))
        .map_err(|_| Error::new(E_FAIL, "等待应用音频超时"))?;
    let mut status = HRESULT(0);
    let mut obj = None;
    op.GetActivateResult(&mut status, &mut obj)?;
    status.ok()?;
    obj.ok_or(Error::from(E_FAIL))?.cast()
}
unsafe fn devices() -> Result<IMMDeviceEnumerator> {
    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
}
pub unsafe fn session_pids() -> Result<BTreeSet<u32>> {
    let mut out = BTreeSet::new();
    let list = devices()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
    for i in 0..list.GetCount()? {
        let Ok(mgr) = list
            .Item(i)
            .and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
        else {
            continue;
        };
        let Ok(sessions) = mgr.GetSessionEnumerator() else {
            continue;
        };
        for j in 0..sessions.GetCount()? {
            if let Ok(pid) = sessions
                .GetSession(j)
                .and_then(|s| s.cast::<IAudioSessionControl2>())
                .and_then(|s| s.GetProcessId())
            {
                if pid > 0 {
                    out.insert(pid);
                }
            }
        }
    }
    Ok(out)
}
pub enum Source {
    System,
    Mic,
    App(u32),
}
pub struct Input {
    client: IAudioClient,
    reader: IAudioCaptureClient,
    next: Option<i64>,
}
impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
impl Input {
    pub unsafe fn open(source: Source) -> Result<Self> {
        let mic = matches!(source, Source::Mic);
        let client: IAudioClient = match source {
            Source::App(pid) => process(pid)?,
            _ => devices()?
                .GetDefaultAudioEndpoint(if mic { eCapture } else { eRender }, eConsole)?
                .Activate(CLSCTX_ALL, None)?,
        };
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 2,
            nSamplesPerSec: 48000,
            nAvgBytesPerSec: 192000,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
            | if mic { 0 } else { AUDCLNT_STREAMFLAGS_LOOPBACK };
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None)?;
        let reader = client.GetService()?;
        Ok(Self {
            client,
            reader,
            next: None,
        })
    }
    pub unsafe fn start(&self) -> Result<()> {
        self.client.Start()
    }
    pub unsafe fn collect(&mut self, mix: &mut Mix, origin: i64, now: i64) -> Result<()> {
        while self.reader.GetNextPacketSize()? > 0 {
            let (mut data, mut count, mut flags, mut qpc) = (std::ptr::null_mut(), 0, 0, 0);
            self.reader
                .GetBuffer(&mut data, &mut count, &mut flags, None, Some(&mut qpc))?;
            if count == 0 {
                break;
            }
            let mut t = qpc as i64 - origin;
            if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0
                || (now - t).abs() > TICKS / 2
            {
                t = now - count as i64 * TICKS / RATE;
            }
            let estimated = t * RATE / TICKS;
            let first = self
                .next
                .filter(|v| (v - estimated).abs() < 240)
                .unwrap_or(estimated);
            if !data.is_null() && flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                mix.add(
                    first,
                    std::slice::from_raw_parts(data.cast::<i16>(), count as usize * 2),
                );
            }
            self.next = Some(first + count as i64);
            self.reader.ReleaseBuffer(count)?;
        }
        Ok(())
    }
}
