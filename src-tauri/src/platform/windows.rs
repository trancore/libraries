use super::RenderedPdfPage;
use std::{
    ffi::OsStr,
    fs::Metadata,
    io,
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Component, Path, PathBuf, Prefix},
    ptr,
};
use windows::{
    core::{implement, w, BOOL, HRESULT, PCWSTR, PWSTR},
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Graphics::Imaging::BitmapEncoder,
    Storage::Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream},
    Win32::{
        Foundation::{
            GlobalFree, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, E_FAIL,
            WIN32_ERROR,
        },
        NetworkManagement::WNet::WNetGetConnectionW,
        Storage::FileSystem::{
            GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, MoveFileExW,
            FILE_ATTRIBUTE_REPARSE_POINT, MOVEFILE_REPLACE_EXISTING, MOVE_FILE_FLAGS,
        },
        System::{
            Com::{
                IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
            },
            DataExchange::RegisterClipboardFormatW,
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
            Ole::{
                DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize,
                CF_HDROP, DROPEFFECT, DROPEFFECT_COPY,
            },
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
            WinRT::{
                CreateRandomAccessStreamOnFile, RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED,
            },
        },
        UI::Shell::{SHCreateDataObject, DROPFILES},
    },
};

pub fn is_link(metadata: &Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn from_wide_null(buffer: &[u16]) -> String {
    String::from_utf16_lossy(buffer.split(|item| *item == 0).next().unwrap_or_default())
}

pub fn volume_identity(path: &Path) -> io::Result<String> {
    if let Some(Component::Prefix(prefix)) = path.components().next() {
        match prefix.kind() {
            Prefix::UNC(host, share) | Prefix::VerbatimUNC(host, share) => {
                return Ok(share_identity(&format!(
                    "\\\\{}\\{}",
                    host.to_string_lossy(),
                    share.to_string_lossy()
                )));
            }
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                let drive = [u16::from(drive), u16::from(b':'), 0];
                let mut remote = vec![0; 32768];
                let mut length = remote.len() as u32;
                let result = unsafe {
                    WNetGetConnectionW(
                        PCWSTR(drive.as_ptr()),
                        Some(PWSTR(remote.as_mut_ptr())),
                        &mut length,
                    )
                };
                if result == WIN32_ERROR(0) {
                    return Ok(share_identity(&from_wide_null(&remote)));
                }
            }
            _ => {}
        }
    }
    let path = wide(path.as_os_str());
    let mut mount = vec![0; 32768];
    let mut volume = [0; 256];
    unsafe {
        GetVolumePathNameW(PCWSTR(path.as_ptr()), &mut mount).map_err(io_error)?;
        GetVolumeNameForVolumeMountPointW(PCWSTR(mount.as_ptr()), &mut volume).map_err(io_error)?;
    }
    Ok(from_wide_null(&volume).to_ascii_lowercase())
}

fn share_identity(share: &str) -> String {
    format!("smb:{}", share.trim_end_matches('\\').to_lowercase())
}

fn io_error(failure: windows::core::Error) -> io::Error {
    let code = failure.code().0 as u32;
    if code & 0xffff_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xffff) as i32)
    } else {
        io::Error::other(failure)
    }
}

pub fn delete_directory(root: &Path, target: &Path) -> io::Result<()> {
    use std::fs;
    if volume_identity(root)? != volume_identity(target)? {
        return Err(io::Error::other(
            "別のボリューム上にあるフォルダは削除できません。",
        ));
    }
    let mut directories = vec![target.to_path_buf()];
    while let Some(path) = directories.pop() {
        if is_link(&fs::symlink_metadata(&path)?) {
            return Err(io::Error::other(
                "リンクやジャンクションを含むフォルダは削除できません。",
            ));
        }
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                directories.push(entry.path());
            }
        }
    }
    fs::remove_dir_all(target)
}

pub fn rename(source: &Path, destination: &Path, replace: bool) -> io::Result<()> {
    let source = wide(source.as_os_str());
    let destination = wide(destination.as_os_str());
    let flags = if replace {
        MOVEFILE_REPLACE_EXISTING
    } else {
        MOVE_FILE_FLAGS(0)
    };
    unsafe { MoveFileExW(PCWSTR(source.as_ptr()), PCWSTR(destination.as_ptr()), flags) }
        .map_err(io_error)
}

#[implement(IDropSource)]
struct FileDropSource;

impl IDropSource_Impl for FileDropSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.contains(MK_LBUTTON) {
            HRESULT(0)
        } else {
            DRAGDROP_S_DROP
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

struct Ole;
impl Drop for Ole {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

pub fn start_drag(
    _window: &tauri::WebviewWindow,
    paths: Vec<PathBuf>,
    finished: impl Fn() + Send + 'static,
) -> Result<(), String> {
    let result = drag_copy(&paths).map_err(|failure| failure.to_string());
    finished();
    result
}

fn drag_copy(paths: &[PathBuf]) -> windows::core::Result<()> {
    unsafe {
        OleInitialize(None)?;
        let _ole = Ole;
        let object: IDataObject = SHCreateDataObject(None, None, None::<&IDataObject>)?;
        let files = drop_payload(paths);
        set_clipboard_data(&object, CF_HDROP.0, &files)?;
        let preferred = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if preferred != 0 {
            set_clipboard_data(&object, preferred as u16, &DROPEFFECT_COPY.0.to_le_bytes())?;
        }
        let source: IDropSource = FileDropSource.into();
        let mut effect = DROPEFFECT::default();
        DoDragDrop(&object, &source, DROPEFFECT_COPY, &mut effect).ok()
    }
}

fn drop_payload(paths: &[PathBuf]) -> Vec<u8> {
    let header_size = size_of::<DROPFILES>();
    let mut data = vec![0; header_size];
    data[..4].copy_from_slice(&(header_size as u32).to_le_bytes());
    data[16..20].copy_from_slice(&1u32.to_le_bytes()); // DROPFILES.fWide
    for path in paths {
        let path = wide(path.as_os_str());
        let verbatim_unc = [92, 92, 63, 92, 85, 78, 67, 92];
        let verbatim_disk = [92, 92, 63, 92];
        if let Some(path) = path.strip_prefix(&verbatim_unc) {
            data.extend([92, 0, 92, 0]);
            data.extend(path.iter().flat_map(|unit| unit.to_le_bytes()));
        } else if let Some(path) = path
            .strip_prefix(&verbatim_disk)
            .filter(|path| path.get(1) == Some(&58))
        {
            data.extend(path.iter().flat_map(|unit| unit.to_le_bytes()));
        } else {
            data.extend(path.iter().flat_map(|unit| unit.to_le_bytes()));
        }
    }
    data.extend([0, 0]);
    data
}

unsafe fn set_clipboard_data(
    object: &IDataObject,
    format: u16,
    bytes: &[u8],
) -> windows::core::Result<()> {
    let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
    let destination = GlobalLock(memory).cast::<u8>();
    if destination.is_null() {
        let _ = GlobalFree(Some(memory));
        return Err(E_FAIL.into());
    }
    ptr::copy_nonoverlapping(bytes.as_ptr(), destination, bytes.len());
    let _ = GlobalUnlock(memory);
    let format = FORMATETC {
        cfFormat: format,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    let medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: memory },
        ..Default::default()
    };
    let result = object.SetData(&format, &medium, true);
    if result.is_err() {
        let _ = GlobalFree(Some(memory));
    }
    result
}

struct WinRt;
impl Drop for WinRt {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub fn render_pdf_page(path: &Path, index: u32, max_side: u32) -> Option<RenderedPdfPage> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.ok()?;
    let _runtime = WinRt;
    let path = wide(path.as_os_str());
    let input: IRandomAccessStream =
        unsafe { CreateRandomAccessStreamOnFile(PCWSTR(path.as_ptr()), 0) }.ok()?;
    let document = PdfDocument::LoadFromStreamAsync(&input).ok()?.join().ok()?;
    let page_count = document.PageCount().ok()?;
    let page = document.GetPage(index).ok()?;
    let size = page.Size().ok()?;
    let scale = max_side as f32 / size.Width.max(size.Height);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let options = PdfPageRenderOptions::new().ok()?;
    options
        .SetDestinationWidth((size.Width * scale).round().max(1.0) as u32)
        .ok()?;
    options
        .SetDestinationHeight((size.Height * scale).round().max(1.0) as u32)
        .ok()?;
    options
        .SetBitmapEncoderId(BitmapEncoder::PngEncoderId().ok()?)
        .ok()?;
    let stream = InMemoryRandomAccessStream::new().ok()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)
        .ok()?
        .join()
        .ok()?;
    let size = u32::try_from(stream.Size().ok()?).ok()?;
    if size == 0 || size > 10 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
    if reader.LoadAsync(size).ok()?.join().ok()? != size {
        return None;
    }
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(RenderedPdfPage {
        page_count,
        png: bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_receives_plain_unc_utf16() {
        let paths = [PathBuf::from(r"\\?\UNC\server\share\日本語.pdf")];
        let payload = drop_payload(&paths);
        let utf16 = payload[20..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        assert_eq!(
            String::from_utf16(&utf16).unwrap(),
            "\\\\server\\share\\日本語.pdf\0\0"
        );
    }
}
