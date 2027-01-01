use super::RenderedPdfPage;
use std::{
    ffi::{c_char, c_void, CStr, CString},
    fs::Metadata,
    io::{self, Cursor},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::OnceLock,
};

pub fn is_link(metadata: &Metadata) -> bool {
    metadata.file_type().is_symlink()
}

pub fn volume_identity(path: &Path) -> io::Result<String> {
    let path_bytes = CString::new(path.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    if unsafe { libc::statfs(path_bytes.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let stat = unsafe { stat.assume_init() };
    let kind = unsafe { CStr::from_ptr(stat.f_fstypename.as_ptr()) }.to_string_lossy();
    let source = unsafe { CStr::from_ptr(stat.f_mntfromname.as_ptr()) }.to_string_lossy();
    if kind == "smbfs" {
        let share = source.trim_start_matches('/');
        let host_start = share.find('/').unwrap_or(share.len());
        let share = share[..host_start]
            .rfind('@')
            .map_or(share, |index| &share[index + 1..]);
        return Ok(format!("smbfs:{share}"));
    }
    if let Some(uuid) = volume_uuid(path) {
        return Ok(format!("{kind}:{uuid}"));
    }
    Ok(format!("{kind}:{source}"))
}

pub fn move_to_trash(path: &Path) -> io::Result<()> {
    use objc2_foundation::{NSFileManager, NSURL};
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| io::Error::other("対象のパスを確認できません。"))?;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|failure| io::Error::other(failure.to_string()))
    })
}

pub fn rename(source: &Path, destination: &Path, replace: bool) -> io::Result<()> {
    if replace {
        return std::fs::rename(source, destination);
    }
    let source = CString::new(source.as_os_str().as_bytes())?;
    let destination = CString::new(destination.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(source.as_ptr(), destination.as_ptr(), libc::RENAME_EXCL) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if matches!(
        error.raw_os_error(),
        Some(libc::ENOTSUP | libc::EOPNOTSUPP | libc::ENOSYS)
    ) {
        return Err(io::Error::new(io::ErrorKind::Unsupported, error));
    }
    Err(error)
}

pub fn start_drag(
    window: &tauri::WebviewWindow,
    paths: Vec<PathBuf>,
    finished: impl Fn() + Send + 'static,
) -> Result<(), String> {
    drag::start_drag(
        window,
        drag::DragItem::Files(paths),
        drag::Image::Raw(drag_icon().to_vec()),
        move |_, _| finished(),
        drag::Options {
            mode: drag::DragMode::Copy,
            ..Default::default()
        },
    )
    .map_err(|failure| failure.to_string())
}

fn drag_icon() -> &'static [u8] {
    static ICON: OnceLock<Vec<u8>> = OnceLock::new();
    const SOURCE: &[u8] = include_bytes!("../../icons/icon.png");
    ICON.get_or_init(|| {
        let mut png = Cursor::new(Vec::new());
        let encoded = image::load_from_memory_with_format(SOURCE, image::ImageFormat::Png)
            .and_then(|image| {
                image
                    .thumbnail(48, 48)
                    .write_to(&mut png, image::ImageFormat::Png)
            });
        if encoded.is_ok() {
            png.into_inner()
        } else {
            SOURCE.to_vec()
        }
    })
}

type CfRef = *const c_void;

struct Cf(NonNull<c_void>);

impl Cf {
    fn new(reference: CfRef) -> Option<Self> {
        NonNull::new(reference.cast_mut()).map(Self)
    }
    fn get(&self) -> CfRef {
        self.0.as_ptr()
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        unsafe { CFRelease(self.get()) };
    }
}

const UTF8: u32 = 0x0800_0100;

fn file_url(path: &Path) -> Option<Cf> {
    let bytes = path.as_os_str().as_bytes();
    Cf::new(unsafe {
        CFURLCreateFromFileSystemRepresentation(
            ptr::null(),
            bytes.as_ptr(),
            bytes.len() as isize,
            false,
        )
    })
}

fn volume_uuid(path: &Path) -> Option<String> {
    let url = file_url(path)?;
    let mut uuid = ptr::null();
    if !unsafe {
        CFURLCopyResourcePropertyForKey(
            url.get(),
            kCFURLVolumeUUIDStringKey,
            &mut uuid,
            ptr::null_mut(),
        )
    } {
        return None;
    }
    let uuid = Cf::new(uuid)?;
    let mut buffer = [0 as c_char; 128];
    if unsafe { CFStringGetCString(uuid.get(), buffer.as_mut_ptr(), buffer.len() as isize, UTF8) } {
        return Some(
            unsafe { CStr::from_ptr(buffer.as_ptr()) }
                .to_string_lossy()
                .into_owned(),
        );
    }
    None
}

pub fn render_pdf_page(path: &Path, index: u32, max_side: u32) -> Option<RenderedPdfPage> {
    let url = file_url(path)?;
    let source = Cf::new(unsafe { CGImageSourceCreateWithURL(url.get(), ptr::null()) })?;
    let page_count = u32::try_from(unsafe { CGImageSourceGetCount(source.get()) }).ok()?;
    if index >= page_count {
        return None;
    }
    let size = max_side as i32;
    let number = Cf::new(unsafe { CFNumberCreate(ptr::null(), 3, (&size as *const i32).cast()) })?;
    let options = unsafe {
        let keys = [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceThumbnailMaxPixelSize,
            kCGImageSourceCreateThumbnailWithTransform,
        ];
        let values = [kCFBooleanTrue, number.get(), kCFBooleanTrue];
        Cf::new(CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            keys.len() as isize,
            ptr::null(),
            ptr::null(),
        ))
    }?;
    let image = Cf::new(unsafe {
        CGImageSourceCreateThumbnailAtIndex(source.get(), index as usize, options.get())
    })?;
    let data = Cf::new(unsafe { CFDataCreateMutable(ptr::null(), 0) })?;
    let png =
        Cf::new(unsafe { CFStringCreateWithCString(ptr::null(), c"public.png".as_ptr(), UTF8) })?;
    let destination = Cf::new(unsafe {
        CGImageDestinationCreateWithData(data.get(), png.get(), 1, ptr::null())
    })?;
    unsafe {
        CGImageDestinationAddImage(destination.get(), image.get(), ptr::null());
        if !CGImageDestinationFinalize(destination.get()) {
            return None;
        }
        let length = usize::try_from(CFDataGetLength(data.get())).ok()?;
        if length == 0 {
            return None;
        }
        let png = std::slice::from_raw_parts(CFDataGetBytePtr(data.get()), length).to_vec();
        Some(RenderedPdfPage { page_count, png })
    }
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: CfRef;
    static kCFURLVolumeUUIDStringKey: CfRef;
    fn CFRelease(reference: CfRef);
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: CfRef,
        bytes: *const u8,
        length: isize,
        is_directory: bool,
    ) -> CfRef;
    fn CFURLCopyResourcePropertyForKey(
        url: CfRef,
        key: CfRef,
        value: *mut CfRef,
        error: *mut CfRef,
    ) -> bool;
    fn CFStringGetCString(string: CfRef, buffer: *mut c_char, size: isize, encoding: u32) -> bool;
    fn CFStringCreateWithCString(allocator: CfRef, string: *const c_char, encoding: u32) -> CfRef;
    fn CFNumberCreate(allocator: CfRef, kind: isize, value: CfRef) -> CfRef;
    fn CFDictionaryCreate(
        allocator: CfRef,
        keys: *const CfRef,
        values: *const CfRef,
        count: isize,
        key_callbacks: CfRef,
        value_callbacks: CfRef,
    ) -> CfRef;
    fn CFDataCreateMutable(allocator: CfRef, capacity: isize) -> CfRef;
    fn CFDataGetLength(data: CfRef) -> isize;
    fn CFDataGetBytePtr(data: CfRef) -> *const u8;
}

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: CfRef;
    static kCGImageSourceThumbnailMaxPixelSize: CfRef;
    static kCGImageSourceCreateThumbnailWithTransform: CfRef;
    fn CGImageSourceCreateWithURL(url: CfRef, options: CfRef) -> CfRef;
    fn CGImageSourceGetCount(source: CfRef) -> usize;
    fn CGImageSourceCreateThumbnailAtIndex(source: CfRef, index: usize, options: CfRef) -> CfRef;
    fn CGImageDestinationCreateWithData(
        data: CfRef,
        kind: CfRef,
        count: usize,
        options: CfRef,
    ) -> CfRef;
    fn CGImageDestinationAddImage(destination: CfRef, image: CfRef, properties: CfRef);
    fn CGImageDestinationFinalize(destination: CfRef) -> bool;
}
