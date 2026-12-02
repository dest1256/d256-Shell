//! Packing files and folders into one `tar.gz` on this computer: an upload of a folder or of many small files goes much faster
//! as a single file. The archive is only made here; unpacking it on the server is a command that the user lets the program
//! type into their own terminal (SFTP cannot unpack anything).
use flate2::write::GzEncoder;
use flate2::Compression;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::time::UNIX_EPOCH;

const MAX_DEPTH: usize = 64;

/// What was packed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Packed {
    pub files: u64,
    pub dirs: u64,
    /// Links and special files that were left out.
    pub skipped: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

fn mtime(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(unix)]
fn mode_of(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o7777
}

#[cfg(not(unix))]
fn mode_of(meta: &fs::Metadata) -> u32 {
    if meta.is_dir() {
        0o755
    } else {
        0o644
    }
}

fn header(meta: &fs::Metadata, kind: tar::EntryType, size: u64) -> tar::Header {
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(kind);
    h.set_size(size);
    h.set_mode(mode_of(meta));
    h.set_mtime(mtime(meta));
    // not the owner of this computer: what is unpacked belongs to whoever unpacks it
    h.set_uid(0);
    h.set_gid(0);
    h
}

type Tar = tar::Builder<GzEncoder<BufWriter<File>>>;

fn walk(
    b: &mut Tar,
    real: &Path,
    name: &str,
    depth: usize,
    out: &mut Packed,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("Nesting is too deep.".into());
    }
    let io = |e: std::io::Error| format!("{name}: {e}");
    let meta = fs::symlink_metadata(real).map_err(io)?;
    let ft = meta.file_type();
    if ft.is_dir() {
        let mut h = header(&meta, tar::EntryType::Directory, 0);
        b.append_data(&mut h, format!("{name}/"), std::io::empty())
            .map_err(io)?;
        out.dirs += 1;
        let mut kids: Vec<_> = fs::read_dir(real)
            .map_err(io)?
            .flatten()
            .map(|e| e.file_name())
            .collect();
        kids.sort();
        for k in kids {
            let kn = format!("{name}/{}", k.to_string_lossy());
            walk(b, &real.join(&k), &kn, depth + 1, out)?;
        }
    } else if ft.is_file() {
        let mut h = header(&meta, tar::EntryType::Regular, meta.len());
        let f = File::open(real).map_err(io)?;
        b.append_data(&mut h, name, f).map_err(io)?;
        out.files += 1;
        out.bytes_in += meta.len();
    } else if ft.is_symlink() {
        #[cfg(unix)]
        {
            let target = fs::read_link(real).map_err(io)?;
            let mut h = header(&meta, tar::EntryType::Symlink, 0);
            b.append_link(&mut h, name, target).map_err(io)?;
            out.files += 1;
            return Ok(());
        }
        #[cfg(not(unix))]
        {
            out.skipped += 1; // a link on Windows: no privilege to recreate it, and a copy could be a whole disk
        }
    } else {
        out.skipped += 1;
    }
    Ok(())
}

/// Pack `items` (each one becomes a top-level entry named after the file or folder) into the `tar.gz` at `out`.
pub fn pack(items: &[&Path], out: &Path) -> Result<Packed, String> {
    let file = File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut b: Tar = tar::Builder::new(GzEncoder::new(BufWriter::new(file), Compression::new(6)));
    let mut total = Packed::default();
    for p in items {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .ok_or_else(|| format!("Cannot pack {}", p.display()))?;
        walk(&mut b, p, &name, 0, &mut total)?;
    }
    b.into_inner()
        .and_then(|g| g.finish())
        .and_then(|mut w| std::io::Write::flush(&mut w))
        .map_err(|e| format!("{}: {e}", out.display()))?;
    total.bytes_out = fs::metadata(out).map(|m| m.len()).unwrap_or(0);
    Ok(total)
}

/// A file name that is safe on every system (and in a shell command): letters, digits and `-_.` only; ends with `.tar.gz`.
pub fn archive_name(wanted: &str) -> String {
    let base: String = wanted
        .trim_end_matches(".tar.gz")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let base = base.trim_matches('.');
    format!("{}.tar.gz", if base.is_empty() { "files" } else { base })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("d256shell-arch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn names_are_safe_for_a_shell() {
        assert_eq!(archive_name("My folder (1)"), "My_folder__1_.tar.gz");
        assert_eq!(archive_name("zone-20261202.tar.gz"), "zone-20261202.tar.gz");
        assert_eq!(archive_name("a'b;c"), "a_b_c.tar.gz");
        assert_eq!(archive_name("..."), "files.tar.gz");
        assert_eq!(archive_name("юникод"), "______.tar.gz");
    }

    #[test]
    fn folders_and_files_are_packed_with_their_content_and_unpack_again() {
        let d = tmp("pack");
        fs::create_dir_all(d.join("zone/sub")).unwrap();
        fs::write(d.join("zone/a.txt"), "alpha").unwrap();
        fs::write(d.join("zone/sub/b.bin"), vec![7u8; 100_000]).unwrap();
        fs::write(d.join("lone.txt"), "lone").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("a.txt", d.join("zone/link")).unwrap();
        let out = d.join("out.tar.gz");
        let (zone, lone) = (d.join("zone"), d.join("lone.txt"));
        let r = pack(&[zone.as_path(), lone.as_path()], &out).unwrap();
        assert_eq!((r.dirs, r.skipped), (2, 0));
        #[cfg(unix)]
        assert_eq!(r.files, 4);
        #[cfg(not(unix))]
        assert_eq!(r.files, 3);
        assert_eq!(r.bytes_in, 5 + 100_000 + 4);
        assert!(
            r.bytes_out > 0 && r.bytes_out < 5_000,
            "the zeros compress: {}",
            r.bytes_out
        );
        // read it back like `tar -xzf` would
        let mut a = tar::Archive::new(flate2::read::GzDecoder::new(File::open(&out).unwrap()));
        let mut names = Vec::new();
        for e in a.entries().unwrap() {
            let mut e = e.unwrap();
            let name = e.path().unwrap().to_string_lossy().into_owned();
            assert_eq!(e.header().uid().unwrap(), 0, "{name}");
            if name == "zone/a.txt" {
                let mut s = String::new();
                e.read_to_string(&mut s).unwrap();
                assert_eq!(s, "alpha");
                assert!(e.header().mtime().unwrap() > 1_600_000_000);
            }
            names.push(name);
        }
        names.sort();
        assert!(
            names.contains(&"zone/".to_string()) && names.contains(&"zone/sub/b.bin".to_string())
        );
        assert!(names.contains(&"lone.txt".to_string()));
        // the nesting limit and a missing file are errors, not panics
        assert!(pack(&[d.join("nope").as_path()], &d.join("x.tar.gz")).is_err());
        let _ = fs::remove_dir_all(&d);
    }
}
