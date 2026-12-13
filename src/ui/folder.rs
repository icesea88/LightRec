use super::*;
use std::{io, os::windows::fs::OpenOptionsExt};

unsafe fn pick(owner: HWND, current: &std::path::Path, kind: Kind) -> Result<Option<PathBuf>> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
    dialog.SetOptions(
        dialog.GetOptions()?
            | FOS_PICKFOLDERS
            | FOS_FORCEFILESYSTEM
            | FOS_PATHMUSTEXIST
            | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT,
    )?;
    dialog.SetTitle(match kind {
        Kind::Shot => w!("选择截图保存目录"),
        Kind::Video => w!("选择录像保存目录"),
        Kind::Replay => w!("选择回放保存目录"),
    })?;
    if let Ok(item) =
        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(current.as_os_str()), None)
    {
        let _ = dialog.SetFolder(&item);
    }
    if let Err(e) = dialog.Show(owner) {
        if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
            return Ok(None);
        }
        return Err(e);
    }
    let raw = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let name = raw.to_string();
    CoTaskMemFree(Some(raw.0.cast()));
    Ok(Some(PathBuf::from(name?)))
}

impl Ui {
    pub(super) fn folder_for(&self, kind: Kind) -> &PathBuf {
        match kind {
            Kind::Shot => &self.shots.folder,
            Kind::Replay => &self.replay.folder,
            Kind::Video => &self.folder,
        }
    }
    fn change_path(&mut self, kind: Kind, path: PathBuf) -> PathBuf {
        std::mem::replace(
            match kind {
                Kind::Shot => &mut self.shots.folder,
                Kind::Replay => &mut self.replay.folder,
                Kind::Video => &mut self.folder,
            },
            path,
        )
    }
    unsafe fn write_settings(&self) -> io::Result<()> {
        let file = prefs();
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(
            file,
            settings_text(
                self.fps,
                self.level,
                self.key,
                &self.folder.to_string_lossy(),
            ) + &shot_settings(
                self.shots.key,
                self.shots.mode as u32,
                &self.shots.folder.to_string_lossy(),
            ) + &rolling_text(
                self.replay.seconds,
                self.replay.key,
                &self.replay.folder.to_string_lossy(),
            ),
        )
    }
    pub(super) unsafe fn save(&self) {
        if let Err(e) = self.write_settings() {
            message(self.hwnd, &format!("无法保存设置。\n{e}"));
        }
    }
    pub(super) unsafe fn select_folder(&mut self, kind: Kind) {
        if self.run.is_some() || self.shots.busy() {
            return;
        }
        let folder = match pick(self.hwnd, self.folder_for(kind), kind) {
            Ok(Some(p)) => p,
            Ok(None) => return,
            Err(e) => {
                message(self.hwnd, &format!("无法选择保存目录。\n{e}"));
                return;
            }
        };
        // FILE_FLAG_DELETE_ON_CLOSE removes only the newly created probe.
        let probe = folder.join(format!(
            ".lightrec-{}-{}.tmp",
            std::process::id(),
            GetTickCount64()
        ));
        if let Err(e) = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(0x04000000)
            .open(probe)
        {
            message(
                self.hwnd,
                &format!("无法在此目录写入文件，请选择其他目录。\n{e}"),
            );
            return;
        }
        let old = self.change_path(kind, folder);
        if let Err(e) = self.write_settings() {
            self.change_path(kind, old);
            message(self.hwnd, &format!("无法保存设置，已保留原目录。\n{e}"));
        } else if kind == Kind::Replay {
            self.replay.note = "已更改回放保存目录".into();
        } else if kind == Kind::Shot {
            self.shots.note = "已更改截图保存目录".into();
        } else {
            self.note = "已更改保存目录，下一次录制生效".into();
        }
    }
    pub(super) unsafe fn open_folder(&self, kind: Kind) {
        let folder = self.folder_for(kind);
        if let Err(e) = std::fs::create_dir_all(folder).and_then(|_| {
            std::process::Command::new("explorer.exe")
                .arg(folder)
                .spawn()
        }) {
            message(
                self.hwnd,
                &format!("无法打开目录。\n{}\n{e}", folder.display()),
            );
        }
    }
}
