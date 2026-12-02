use super::*;

pub(super) fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(from)?;
    let ft = m.file_type();
    if ft.is_symlink() {
        symlink(fs::read_link(from)?, to)
    } else if ft.is_dir() {
        fs::create_dir(to)?;
        for e in fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        fs::set_permissions(to, m.permissions())
    } else if ft.is_file() {
        fs::copy(from, to).map(|_| ())
    } else {
        Err(io::Error::other(format!(
            "special file cannot be copied: {}",
            from.display()
        )))
    }
}

/// Are the two trees identical (names, links, sizes, SHA-256)?
pub(super) fn same_tree(a: &Path, b: &Path) -> Result<(), String> {
    let (ma, mb) = (
        fs::symlink_metadata(a).map_err(|e| format!("{}: {e}", a.display()))?,
        fs::symlink_metadata(b).map_err(|e| format!("{}: {e}", b.display()))?,
    );
    let (fa, fb) = (ma.file_type(), mb.file_type());
    if fa.is_symlink() || fb.is_symlink() {
        return match (fs::read_link(a), fs::read_link(b)) {
            (Ok(x), Ok(y)) if x == y => Ok(()),
            _ => Err(format!("link differs: {}", b.display())),
        };
    }
    if fa.is_dir() && fb.is_dir() {
        let names = |d: &Path| -> Result<Vec<_>, String> {
            let mut v: Vec<_> = fs::read_dir(d)
                .map_err(|e| format!("{}: {e}", d.display()))?
                .flatten()
                .map(|e| e.file_name())
                .collect();
            v.sort();
            Ok(v)
        };
        let n = names(a)?;
        if n != names(b)? {
            return Err(format!("content differs: {}", b.display()));
        }
        return n
            .iter()
            .try_for_each(|name| same_tree(&a.join(name), &b.join(name)));
    }
    if fa.is_file() && fb.is_file() {
        let (x, y) = (sha256::hex_of_file(a), sha256::hex_of_file(b));
        return match (x, y) {
            (Ok(x), Ok(y)) if x == y => Ok(()),
            _ => Err(format!("copy differs: {}", b.display())),
        };
    }
    Err(format!("type differs: {}", b.display()))
}

pub(super) fn is_cross_device(e: &io::Error) -> bool {
    e.raw_os_error() == Some(18) // EXDEV
}

/// Points the link `link` at `target` (new link + `rename`: never missing).
pub(super) fn retarget(link: &Path, target: &Path) -> io::Result<()> {
    let tmp = link.with_file_name(format!(
        ".{}.relocate-{}",
        link.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp);
    symlink(target, &tmp)?;
    fs::rename(&tmp, link).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

pub(super) fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
