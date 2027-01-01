use std::{
    ffi::{CStr, CString},
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Component, Path},
};

pub fn delete_directory(root: &Path, target: &Path) -> io::Result<()> {
    let relative = target.strip_prefix(root).map_err(io::Error::other)?;
    let mut parent = File::open(root)?;
    let device = parent.metadata()?.dev();
    let mut parts = relative.components().peekable();
    loop {
        let Some(Component::Normal(part)) = parts.next() else {
            return Err(io::Error::other("削除するフォルダのパスを確認できません。"));
        };
        let name = CString::new(part.as_bytes())?;
        let child = open_directory(&parent, &name, device)?;
        if parts.peek().is_none() {
            return remove_directory(&parent, &name, child, device);
        }
        parent = child;
    }
}

fn open_directory(parent: &File, name: &CStr, device: u64) -> io::Result<File> {
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let directory = unsafe { File::from_raw_fd(fd) };
    if directory.metadata()?.dev() != device {
        return Err(io::Error::other(
            "別のボリューム上にあるフォルダは削除できません。",
        ));
    }
    Ok(directory)
}

struct DirectoryStream(*mut libc::DIR);

impl Drop for DirectoryStream {
    fn drop(&mut self) {
        unsafe { libc::closedir(self.0) };
    }
}

fn directory_names(directory: &File) -> io::Result<Vec<CString>> {
    let fd = unsafe { libc::fcntl(directory.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let stream = unsafe { libc::fdopendir(fd) };
    if stream.is_null() {
        let failure = io::Error::last_os_error();
        unsafe { libc::close(fd) };
        return Err(failure);
    }
    let stream = DirectoryStream(stream);
    let mut names = Vec::new();
    loop {
        let entry = unsafe {
            *libc::__error() = 0;
            libc::readdir(stream.0)
        };
        if entry.is_null() {
            let failure = io::Error::last_os_error();
            if failure.raw_os_error() == Some(0) {
                return Ok(names);
            }
            return Err(failure);
        }
        let child_name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        if !matches!(child_name.to_bytes(), b"." | b"..") {
            names.push(child_name.to_owned());
        }
    }
}

fn remove_directory(parent: &File, name: &CStr, directory: File, device: u64) -> io::Result<()> {
    for child_name in directory_names(&directory)? {
        let child_name = child_name.as_c_str();
        let metadata = entry_metadata(&directory, child_name)?;
        if metadata.st_mode & libc::S_IFMT == libc::S_IFDIR {
            let child = open_directory(&directory, child_name, device)?;
            remove_directory(&directory, child_name, child, device)?;
        } else {
            // unlinkat removes the link itself and cannot recurse into a replacement directory.
            unlink(&directory, child_name, 0)?;
        }
    }
    if entry_metadata(parent, name)?.st_ino != directory.metadata()?.ino() {
        return Err(io::Error::other("削除対象のフォルダが変更されました。"));
    }
    unlink(parent, name, libc::AT_REMOVEDIR)
}

fn entry_metadata(parent: &File, name: &CStr) -> io::Result<libc::stat> {
    let mut stat = std::mem::MaybeUninit::uninit();
    if unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } == 0
    {
        Ok(unsafe { stat.assume_init() })
    } else {
        Err(io::Error::last_os_error())
    }
}

fn unlink(parent: &File, name: &CStr, flags: libc::c_int) -> io::Result<()> {
    if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
