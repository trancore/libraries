pub struct RenderedPdfPage {
    pub page_count: u32,
    pub png: Vec<u8>,
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("Libraries supports macOS and Windows");
