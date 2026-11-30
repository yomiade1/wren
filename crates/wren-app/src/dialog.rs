//! Windows' own Open and Save As dialogs (IFileOpenDialog, IFileSaveDialog), owned by a Wren
//! window so they are modal to it. Each runs on its own thread with COM initialised there.

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
    SIGDN_FILESYSPATH,
};

/// One "Name (*.a;*.b)" filter.
pub struct Filter<'a> {
    pub name: &'a str,
    /// Patterns joined with `;`, for example `*.wav;*.mp3`.
    pub patterns: &'a str,
}

/// Shows an Open dialog. `Ok(None)` when the person cancels.
pub fn open(owner: isize, title: &str, filters: &[Filter<'_>]) -> Result<Option<PathBuf>, String> {
    run(owner, title, filters, None, true)
}

/// Shows a Save As dialog that asks before replacing a file. `Ok(None)` when cancelled.
pub fn save(
    owner: isize,
    title: &str,
    filters: &[Filter<'_>],
    file_name: &str,
) -> Result<Option<PathBuf>, String> {
    run(owner, title, filters, Some(file_name), false)
}

fn run(
    owner: isize,
    title: &str,
    filters: &[Filter<'_>],
    file_name: Option<&str>,
    open: bool,
) -> Result<Option<PathBuf>, String> {
    let title = title.to_owned();
    let owned: Vec<(HSTRING, HSTRING)> = filters
        .iter()
        .map(|f| (HSTRING::from(f.name), HSTRING::from(f.patterns)))
        .collect();
    let file_name = file_name.map(HSTRING::from);
    let job = move || -> Result<Option<PathBuf>, String> {
        // SAFETY: COM initialised and uninitialised on this thread only.
        let _com =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let result = show(owner, &title, &owned, file_name.as_ref(), open);
        // SAFETY: paired with the call above.
        unsafe { CoUninitialize() };
        result
    };
    std::thread::spawn(job)
        .join()
        .map_err(|_| "the file dialog failed".to_owned())?
}

fn show(
    owner: isize,
    title: &str,
    filters: &[(HSTRING, HSTRING)],
    file_name: Option<&HSTRING>,
    open: bool,
) -> Result<Option<PathBuf>, String> {
    let specs: Vec<COMDLG_FILTERSPEC> = filters
        .iter()
        .map(|(name, spec)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        })
        .collect();
    let title = HSTRING::from(title);
    let owner = (owner != 0).then_some(HWND(owner as *mut _));
    let err = |e: windows::core::Error| e.message().to_string();
    // SAFETY: COM objects created and used on this STA thread; the strings outlive the calls.
    unsafe {
        let item: IShellItem = if open {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            let options = dialog.GetOptions().map_err(err)?;
            dialog
                .SetOptions(options | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST)
                .map_err(err)?;
            dialog.SetTitle(PCWSTR(title.as_ptr())).map_err(err)?;
            if !specs.is_empty() {
                dialog.SetFileTypes(&specs).map_err(err)?;
            }
            if dialog.Show(owner).is_err() {
                return Ok(None); // cancelled
            }
            dialog.GetResult().map_err(err)?
        } else {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            let options = dialog.GetOptions().map_err(err)?;
            dialog
                .SetOptions(options | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_OVERWRITEPROMPT)
                .map_err(err)?;
            dialog.SetTitle(PCWSTR(title.as_ptr())).map_err(err)?;
            if !specs.is_empty() {
                dialog.SetFileTypes(&specs).map_err(err)?;
            }
            if let Some(name) = file_name {
                dialog.SetFileName(PCWSTR(name.as_ptr())).map_err(err)?;
                if let Some(ext) = Path::new(&name.to_string_lossy()).extension() {
                    let ext = HSTRING::from(ext.to_string_lossy().as_ref());
                    dialog
                        .SetDefaultExtension(PCWSTR(ext.as_ptr()))
                        .map_err(err)?;
                }
            }
            if dialog.Show(owner).is_err() {
                return Ok(None);
            }
            dialog.GetResult().map_err(err)?
        };
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).map_err(err)?;
        let text = path.to_string().map_err(|e| e.to_string());
        windows::Win32::System::Com::CoTaskMemFree(Some(path.0 as *const _));
        Ok(Some(PathBuf::from(text?)))
    }
}
