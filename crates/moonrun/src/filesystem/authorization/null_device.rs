// moon: The build system and package manager for MoonBit.
// Copyright (C) 2026 International Digital Economy Academy
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND,
// either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
// For inquiries, you can contact us via e-mail at jichuruanjian@idea.edu.cn.

//! Built-in read/write grant for the platform null device (`/dev/null` on Unix,
//! `NUL` on Windows). Keep the inventory in `docs/dev/system-access.md` in sync.

use super::{CreateMode, FsOperation, FsTarget, OpenAccess};
use std::ffi::OsStr;
use std::path::Path;

#[cfg(unix)]
const UNIX_NULL_DEVICE: &str = "/dev/null";

pub(super) fn allows(
    operation: &FsOperation<'_>,
    target: FsTarget<'_>,
    requested: Option<&Path>,
    resolved: Option<&Path>,
) -> bool {
    if !allows_operation(operation) {
        return false;
    }
    #[cfg(unix)]
    {
        let _ = target;
        matches!(
            (requested, resolved),
            (Some(requested), Some(resolved)) if is_unix_null_device(requested, resolved)
        )
    }
    #[cfg(windows)]
    {
        let _ = (requested, resolved);
        matches!(
            target,
            FsTarget::Path(super::FsPath::Cwd(raw)) if is_windows_null_device(raw)
        )
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target, requested, resolved);
        false
    }
}

fn allows_operation(operation: &FsOperation<'_>) -> bool {
    matches!(
        *operation,
        FsOperation::Read(_)
            | FsOperation::Write(_)
            | FsOperation::WriteFile(_)
            | FsOperation::Kind(FsTarget::Path(_))
            | FsOperation::Metadata(FsTarget::Path(_))
            | FsOperation::AccessCheck { access: 0..=2, .. } // F_OK, R_OK, W_OK
            | FsOperation::Open {
                access: Some(
                    OpenAccess::Read
                        | OpenAccess::Write
                        | OpenAccess::ReadWrite
                        | OpenAccess::Attributes,
                ),
                create: Some(
                    CreateMode::Open
                        | CreateMode::Truncate
                        | CreateMode::Create
                        | CreateMode::CreateOrTruncate,
                ),
                ..
            }
    )
}

/// Returns true only for exact Windows null-device paths (`NUL`, `\\.\NUL`,
/// `//./NUL`, `\\?\NUL`, `//?/NUL`, ASCII case-insensitive). Rejects extensions,
/// ADS suffixes, directory prefixes, and other DOS device names.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_windows_null_device(path: &OsStr) -> bool {
    let Some(text) = path.to_str() else {
        return false;
    };
    text.eq_ignore_ascii_case("nul")
        || text.eq_ignore_ascii_case(r"\\.\nul")
        || text.eq_ignore_ascii_case("//./nul")
        || text.eq_ignore_ascii_case(r"\\?\nul")
        || text.eq_ignore_ascii_case("//?/nul")
}

#[cfg(unix)]
fn is_unix_null_device(requested: &Path, resolved: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;

    if requested.as_os_str() != OsStr::new(UNIX_NULL_DEVICE)
        || resolved != Path::new(UNIX_NULL_DEVICE)
    {
        return false;
    }
    let Ok(dev_meta) = std::fs::symlink_metadata("/dev") else {
        return false;
    };
    if dev_meta.file_type().is_symlink() || !dev_meta.file_type().is_dir() {
        return false;
    }
    let Ok(null_meta) = std::fs::symlink_metadata(resolved) else {
        return false;
    };
    !null_meta.file_type().is_symlink() && null_meta.file_type().is_char_device()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::FsPath;

    #[test]
    fn windows_null_device_names_accept_only_exact_device_forms() {
        for allowed in [
            "NUL", "nul", "Nul", r"\\.\NUL", r"\\.\nul", "//./NUL", r"\\?\NUL", "//?/nul",
        ] {
            assert!(is_windows_null_device(OsStr::new(allowed)), "{allowed:?}");
        }
        for denied in [
            "",
            "NUL.txt",
            "NUL:",
            "NUL ",
            " NUL",
            "NUL.",
            "dir/NUL",
            r"C:\tmp\NUL",
            "../NUL",
            r"\\.\NUL\child",
            r"\\?\C:\NUL",
            "CON",
            "PRN",
            "AUX",
            "/dev/null",
        ] {
            assert!(!is_windows_null_device(OsStr::new(denied)), "{denied:?}");
        }
    }

    #[test]
    fn null_device_operation_filter_matches_only_safe_rw_and_metadata_ops() {
        let path = FsPath::Cwd(OsStr::new("/dev/null"));
        for allowed in [
            FsOperation::Read(path),
            FsOperation::Write(path),
            FsOperation::WriteFile(path),
            FsOperation::Kind(FsTarget::Path(path)),
            FsOperation::Metadata(FsTarget::Path(path)),
            FsOperation::AccessCheck { path, access: 0 },
            FsOperation::AccessCheck { path, access: 1 },
            FsOperation::AccessCheck { path, access: 2 },
            FsOperation::Open {
                path,
                access: Some(OpenAccess::Read),
                create: Some(CreateMode::Open),
                append: false,
                read_metadata: false,
            },
            FsOperation::Open {
                path,
                access: Some(OpenAccess::Write),
                create: Some(CreateMode::Open),
                append: false,
                read_metadata: true,
            },
            FsOperation::Open {
                path,
                access: Some(OpenAccess::ReadWrite),
                create: Some(CreateMode::CreateOrTruncate),
                append: true,
                read_metadata: true,
            },
            FsOperation::Open {
                path,
                access: Some(OpenAccess::Attributes),
                create: Some(CreateMode::Open),
                append: false,
                read_metadata: true,
            },
        ] {
            assert!(allows_operation(&allowed));
        }

        for denied in [
            FsOperation::AccessCheck { path, access: 3 },
            FsOperation::AccessCheck { path, access: -1 },
            FsOperation::UnlinkFile(path),
            FsOperation::RemoveDirectory(path),
            FsOperation::RemoveEntry(path),
            FsOperation::Chmod(path),
            FsOperation::CreateDirectory { path, mode: None },
            FsOperation::CreateDirectories(path),
            FsOperation::CreateSymlink {
                path,
                target: OsStr::new("x"),
                force_symlink: false,
            },
            FsOperation::ListDirectory(FsTarget::Path(path)),
            FsOperation::InspectEntry(path),
            FsOperation::Watch(FsTarget::Path(path)),
            FsOperation::Open {
                path,
                access: Some(OpenAccess::Delete),
                create: Some(CreateMode::Open),
                append: false,
                read_metadata: false,
            },
            FsOperation::Open {
                path,
                access: Some(OpenAccess::ListDirectory),
                create: Some(CreateMode::Open),
                append: false,
                read_metadata: false,
            },
            FsOperation::Open {
                path,
                access: Some(OpenAccess::Write),
                create: Some(CreateMode::Exclusive),
                append: false,
                read_metadata: false,
            },
            FsOperation::Open {
                path,
                access: None,
                create: Some(CreateMode::Open),
                append: false,
                read_metadata: false,
            },
            FsOperation::Open {
                path,
                access: Some(OpenAccess::Read),
                create: None,
                append: false,
                read_metadata: false,
            },
        ] {
            assert!(!allows_operation(&denied));
        }
    }

    #[cfg(unix)]
    #[test]
    fn unix_null_device_rejects_symlinks_and_regular_files() {
        assert!(is_unix_null_device(
            Path::new("/dev/null"),
            Path::new("/dev/null")
        ));
        assert!(!is_unix_null_device(
            Path::new("/dev/null/"),
            Path::new("/dev/null")
        ));
        assert!(!is_unix_null_device(
            Path::new("/dev/../dev/null"),
            Path::new("/dev/null")
        ));
        let tmp = tempfile::NamedTempFile::new().unwrap();
        assert!(!is_unix_null_device(Path::new("/dev/null"), tmp.path()));
        assert!(!is_unix_null_device(tmp.path(), Path::new("/dev/null")));
    }
}
