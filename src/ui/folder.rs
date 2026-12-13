use super::*;
use std::{io, os::windows::fs::OpenOptionsExt};

unsafe fn pick(owner: HWND, current: &std::path::Path) -> Result<Option<PathBuf>> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
    dialog.SetOptions(
        dialog.GetOptions()?
            | FOS_PICKFOLDERS
            | FOS_FORCEFILESYSTEM
            | FOS_PATHMUSTEXIST
            | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT,
    )?;
    dialog.SetTitle(w!("选择录像保存目录"))?;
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
            ),
        )
    }
    pub(super) unsafe fn save(&self) {
        if let Err(e) = self.write_settings() {
            message(self.hwnd, &format!("无法保存设置。\n{e}"));
        }
    }
    pub(super) unsafe fn select_folder(&mut self) {
        if self.run.is_some() {
            return;
        }
        let folder = match pick(self.hwnd, &self.folder) {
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
                &format!("无法在此目录写入录像，请选择其他目录。\n{e}"),
            );
            return;
        }
        let old = std::mem::replace(&mut self.folder, folder);
        if let Err(e) = self.write_settings() {
            self.folder = old;
            message(self.hwnd, &format!("无法保存设置，已保留原目录。\n{e}"));
        } else {
            self.note = "已更改保存目录，下一次录制生效".into();
        }
    }
    pub(super) unsafe fn open_folder(&self) {
        if let Err(e) = std::fs::create_dir_all(&self.folder).and_then(|_| {
            std::process::Command::new("explorer.exe")
                .arg(&self.folder)
                .spawn()
        }) {
            message(
                self.hwnd,
                &format!("无法打开目录。\n{}\n{e}", self.folder.display()),
            );
        }
    }
}
