//! Writing result files: a file is replaced only once its new content is
//! complete, so an error never leaves a half-written file behind.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// A file being written.  The content goes to a temporary file in the same
/// directory, and [`OutFile::commit`] renames it over the target.  Dropping
/// it without a commit leaves the target as it was.
///
/// Targets that are not regular files (`/dev/null`, a named pipe) are written
/// directly.
pub struct OutFile {
    writer: BufWriter<File>,
    /// The temporary file and the file it replaces.
    rename: Option<(PathBuf, PathBuf)>,
    empty: bool,
}

impl OutFile {
    pub fn create(target: &Path) -> io::Result<OutFile> {
        // Replace the file that a symbolic link points to, not the link.
        let real = fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
        let meta = check_writable(&real)?;
        if meta.as_ref().is_some_and(|m| !m.is_file()) {
            return Ok(OutFile {
                writer: BufWriter::new(OpenOptions::new().write(true).open(&real)?),
                rename: None,
                empty: true,
            });
        }
        let Some(name) = real.file_name() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a file name",
            ));
        };
        let mut temp_name = OsString::from(".");
        temp_name.push(name);
        temp_name.push(format!(".{}.pdxq-tmp", std::process::id()));
        let temp = real.with_file_name(temp_name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        // From here on, dropping `out` removes the temporary file.
        let out = OutFile {
            writer: BufWriter::new(file),
            rename: Some((temp, real)),
            empty: true,
        };
        if let Some(m) = meta {
            out.writer.get_ref().set_permissions(m.permissions())?;
        }
        Ok(out)
    }

    /// Whether nothing has been written yet.
    pub fn is_empty(&self) -> bool {
        self.empty
    }

    pub fn commit(mut self) -> io::Result<()> {
        self.writer.flush()?;
        if let Some((temp, target)) = &self.rename {
            fs::rename(temp, target)?;
            self.rename = None;
        }
        Ok(())
    }
}

impl Write for OutFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.empty &= buf.is_empty();
        self.writer.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

impl Drop for OutFile {
    fn drop(&mut self) {
        if let Some((temp, _)) = &self.rename {
            let _ = fs::remove_file(temp);
        }
    }
}

/// Finds the reasons a file cannot be written that are known beforehand.
/// Returns the metadata of the file if it exists.
///
/// Renaming over a read-only file would succeed on Unix, so that has to be
/// refused here.
pub fn check_writable(target: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::metadata(target) {
        Ok(m) if m.is_dir() => Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "is a directory",
        )),
        Ok(m) if m.permissions().readonly() => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is read-only",
        )),
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let dir = target.parent().filter(|p| !p.as_os_str().is_empty());
            match dir {
                Some(d) if !d.is_dir() => Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "the directory does not exist",
                )),
                _ => Ok(None),
            }
        }
        Err(e) => Err(e),
    }
}
