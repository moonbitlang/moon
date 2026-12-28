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

//! Encoding for host buffers that the guest reads up to a native NUL.

use std::borrow::Cow;
use std::ffi::OsStr;

pub(crate) fn nul_terminated(value: Cow<'_, OsStr>) -> Box<[u8]> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;

        // Reuse the bytes of owned results, including non-UTF-8 names.
        let mut bytes = value.into_owned().into_vec();
        bytes.push(0);
        bytes.into_boxed_slice()
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;

        value
            .encode_wide()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn empty_string_has_one_native_terminator() {
        let bytes = nul_terminated(OsStr::new("").into());
        #[cfg(unix)]
        assert_eq!(bytes.as_ref(), &[0]);
        #[cfg(windows)]
        assert_eq!(bytes.as_ref(), &[0, 0]);
    }

    #[test]
    fn borrowed_and_owned_inputs_preserve_native_units() {
        #[cfg(unix)]
        let (value, expected) = {
            use std::os::unix::ffi::OsStringExt;
            (OsString::from_vec(vec![0xff, b'a']), [0xff, b'a', 0])
        };
        #[cfg(windows)]
        let (value, expected) = {
            use std::os::windows::ffi::OsStringExt;
            (
                OsString::from_wide(&[0xd800, 0x1234]),
                [0, 0xd8, 0x34, 0x12, 0, 0],
            )
        };

        assert_eq!(nul_terminated(Cow::Borrowed(&value)).as_ref(), expected);
        assert_eq!(nul_terminated(Cow::Owned(value)).as_ref(), expected);
    }
}
