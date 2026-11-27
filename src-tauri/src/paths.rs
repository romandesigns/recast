use std::path::{Path, PathBuf};

/// `<dir>/<stem><suffix>.<ext>`, numbered ` (2)`, ` (3)`… until it is free.
///
/// Outputs never overwrite anything — least of all the source, which is the
/// natural collision when converting `a.jpg` to JPG into its own folder.
pub fn output_path(input: &Path, out_dir: Option<&str>, suffix: &str, ext: &str) -> PathBuf {
    let dir = match out_dir {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => input.parent().map(Path::to_path_buf).unwrap_or_default(),
    };
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("output");
    let mut candidate = dir.join(format!("{stem}{suffix}.{ext}"));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem}{suffix} ({n}).{ext}"));
        n += 1;
    }
    candidate
}

/// Deletes the half-written output if the encode doesn't finish: dropped
/// on every early return, error and cancellation. Set `.0 = None` once the
/// file is complete to keep it.
pub struct Partial(pub Option<PathBuf>);

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_returns_the_source() {
        let dir = std::env::temp_dir().join("recast-paths-test");
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("photo.jpg");
        std::fs::write(&src, b"x").unwrap();
        let out = output_path(&src, None, "", "jpg");
        assert_eq!(out, dir.join("photo (2).jpg"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
