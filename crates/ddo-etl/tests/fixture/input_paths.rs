use std::path::{Component, Path, PathBuf};

pub(crate) fn input_file(root: &Path, relative: impl AsRef<Path>) -> PathBuf {
    let relative = relative.as_ref();
    assert!(
        !relative.as_os_str().is_empty() && relative.components().all(|part| matches!(part, Component::Normal(_))),
        "test input must be an exact relative path under {}: {}",
        root.display(),
        relative.display()
    );
    let path = root.join(relative);
    assert!(path.is_file(), "test input does not exist or is not a file: {}", path.display());
    path
}
