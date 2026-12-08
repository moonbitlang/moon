///|
fn moonbit_test_driver_internal_error_to_string(x : Error) -> String = "%error.to_string"

///|
// The shared driver must also compile in core's builtin and whitebox tests
// without importing JSON. Use builtin operations rather than MoonBit
// string-literal escaping. Copy unescaped runs in bulk; ASCII escape boundaries
// cannot split a UTF-16 surrogate pair.
fn moonbit_test_driver_internal_escape_json(value : String) -> String {
  let buf = @moonbitlang/core/prelude.StringBuilder(
    capacity=value.length() * 2 + 4,
  )
  buf.write_char('"')
  let mut start = 0
  for i in 0..<value.length() {
    let code = value[i]
    if code == '"' || code == '\\' || code < 0x20 {
      buf.write_substring(value, start, i - start)
      match code {
        '"' => buf.write_string("\\\"")
        '\\' => buf.write_string("\\\\")
        '\b' => buf.write_string("\\b")
        '\t' => buf.write_string("\\t")
        '\n' => buf.write_string("\\n")
        '\u{c}' => buf.write_string("\\f")
        '\r' => buf.write_string("\\r")
        _ => {
          buf.write_string("\\u00")
          buf.write_char(if code < 0x10 { '0' } else { '1' })
          buf.write_substring("0123456789abcdef", code.to_int() & 0xf, 1)
        }
      }
      start = i + 1
    }
  }
  buf.write_substring(value, start, value.length() - start)
  buf.write_char('"')
  buf.to_string()
}

///|
#cfg(target="native")
fn string_get(s : String, index : Int32) -> Int32 = "%string_get"

///|
#cfg(not(target="js"))
fn moonbit_unsafe_char_from_int(x : Int32) -> Char = "%identity"

///|
#cfg(target="native")
const MOONBIT_TEST_DRIVER_INTERNAL_IS_NATIVE = true

///|
#cfg(not(target="native"))
const MOONBIT_TEST_DRIVER_INTERNAL_IS_NATIVE = false

///|
#cfg(target="wasm-gc")
const MOONBIT_TEST_DRIVER_INTERNAL_SUPPORTS_ASYNC = false

///|
#cfg(not(target="wasm-gc"))
const MOONBIT_TEST_DRIVER_INTERNAL_SUPPORTS_ASYNC = true

///|
#cfg(all(target="native", platform="windows"))
priv struct MoonBitTestDriverInternalOsString(String)

///|
#cfg(all(target="native", not(platform="windows")))
priv struct MoonBitTestDriverInternalOsString(Bytes)

///|
#cfg(all(target="native", platform="windows"))
fn MoonBitTestDriverInternalOsString::to_string(
  self : MoonBitTestDriverInternalOsString,
) -> String {
  self.0
}

///|
#cfg(all(target="native", not(platform="windows")))
fn MoonBitTestDriverInternalOsString::to_string(
  self : MoonBitTestDriverInternalOsString,
) -> String {
  let bytes = self.0
  let res = @moonbitlang/core/prelude.StringBuilder()
  let len = bytes.length()
  let mut i = 0
  while i < len {
    let mut c = bytes[i].to_int()
    if c < 0x80 {
      res.write_char(moonbit_unsafe_char_from_int(c))
      i += 1
    } else if c < 0xE0 {
      if i + 1 >= len {
        break
      }
      c = ((c & 0x1F) << 6) | (bytes[i + 1].to_int() & 0x3F)
      res.write_char(moonbit_unsafe_char_from_int(c))
      i += 2
    } else if c < 0xF0 {
      if i + 2 >= len {
        break
      }
      c = ((c & 0x0F) << 12) |
        ((bytes[i + 1].to_int() & 0x3F) << 6) |
        (bytes[i + 2].to_int() & 0x3F)
      res.write_char(moonbit_unsafe_char_from_int(c))
      i += 3
    } else {
      if i + 3 >= len {
        break
      }
      c = ((c & 0x07) << 18) |
        ((bytes[i + 1].to_int() & 0x3F) << 12) |
        ((bytes[i + 2].to_int() & 0x3F) << 6) |
        (bytes[i + 3].to_int() & 0x3F)
      c -= 0x10000
      res.write_char(moonbit_unsafe_char_from_int((c >> 10) + 0xD800))
      res.write_char(moonbit_unsafe_char_from_int((c & 0x3FF) + 0xDC00))
      i += 4
    }
  }
  res.to_string()
}

// =========================================================
// ================== BEGIN WASM SPECIFIC ==================
// =========================================================

///|
#cfg(any(target="wasm", target="wasm-gc"))
fn moonbit_test_driver_internal_get_file_name(
  file_name : MoonbitTestDriverInternalExternString,
) -> String {
  moonbit_test_driver_internal_string_from_extern(file_name)
}

///|
#cfg(any(target="wasm", target="wasm-gc"))
#external
type MoonbitTestDriverInternalStringReadHandle

///|
#cfg(any(target="wasm", target="wasm-gc"))
#external
type MoonbitTestDriverInternalExternString

///|
#cfg(any(target="wasm", target="wasm-gc"))
fn moonbit_test_driver_internal_begin_read_string(
  s : MoonbitTestDriverInternalExternString,
) -> MoonbitTestDriverInternalStringReadHandle = "__moonbit_fs_unstable" "begin_read_string"

///|
#cfg(any(target="wasm", target="wasm-gc"))
fn moonbit_test_driver_internal_string_read_char(
  handle : MoonbitTestDriverInternalStringReadHandle,
) -> Int32 = "__moonbit_fs_unstable" "string_read_char"

///|
#cfg(any(target="wasm", target="wasm-gc"))
fn moonbit_test_driver_internal_finish_read_string(
  handle : MoonbitTestDriverInternalStringReadHandle,
) = "__moonbit_fs_unstable" "finish_read_string"

///|
#cfg(any(target="wasm", target="wasm-gc"))
fn fixedarray_to_bytes(arr : FixedArray[Byte]) -> Bytes = "%identity"

///|
#cfg(any(target="wasm", target="wasm-gc"))
fn moonbit_test_driver_internal_string_from_extern(
  e : MoonbitTestDriverInternalExternString,
) -> String {
  let buf = FixedArray::make(512, b'\x00')
  let mut len = 0
  let handle = moonbit_test_driver_internal_begin_read_string(e)
  while true {
    let ch = moonbit_test_driver_internal_string_read_char(handle)
    if ch == -1 {
      break
    } else {
      let written_bytes_len = buf.set_utf16le_char(
        len,
        moonbit_unsafe_char_from_int(ch),
      )
      len += written_bytes_len
    }
  }
  moonbit_test_driver_internal_finish_read_string(handle)
  fixedarray_to_bytes(buf).to_unchecked_string(offset=0, len~).to_string()
}

// =========================================================
// =================== END WASM SPECIFIC ===================
// =========================================================

// =========================================================
// ============== BEGIN NATIVE/LLVM SPECIFIC ===============
// =========================================================

///|
#cfg(target="native")
fn moonbit_test_driver_internal_native_parse_args() -> @moonbitlang/core/prelude.Array[
  (String, Int32),
] {
  fn moonbit_test_driver_internal_parse_int_(s : String) -> Int32 {
    let mut res = 0
    let len = s.length()
    for i in 0..<len {
      res = res * 10 + (string_get(s, i) - '0')
    }
    res
  }

  fn moonbit_test_driver_internal_split_mbt_string(
    s : String,
    sep : Char,
  ) -> @moonbitlang/core/prelude.Array[String] {
    let res = []
    let mut i = 0
    let mut start = 0
    while i < s.length() {
      if moonbit_unsafe_char_from_int(string_get(s, i)) == sep {
        res.push(s.unsafe_substring(start~, end=i))
        start = i + 1
      }
      i += 1
    }
    if start < s.length() {
      res.push(s.unsafe_substring(start~, end=s.length()))
    }
    res
  }

  let file_and_index = []
  let cli_args = moonbit_test_driver_internal_get_cli_args_ffi()
  let test_args = moonbit_test_driver_internal_split_mbt_string(
    cli_args[1].to_string(),
    '/',
  )
  for arg in test_args {
    // Only the last colon separates ranges from a possibly colon-containing name.
    let mut colon = arg.length() - 1
    while colon >= 0 && string_get(arg, colon) != ':' {
      colon -= 1
    }
    let file = arg.unsafe_substring(start=0, end=colon)
    let ranges = arg.unsafe_substring(start=colon + 1, end=arg.length())
    for range in moonbit_test_driver_internal_split_mbt_string(ranges, ',') {
      let start_and_end = moonbit_test_driver_internal_split_mbt_string(
        range, '-',
      )
      let start = moonbit_test_driver_internal_parse_int_(start_and_end[0])
      let end = moonbit_test_driver_internal_parse_int_(start_and_end[1])
      for i in start..<end {
        file_and_index.push((file, i))
      }
    }
  }
  file_and_index
}

///|
#cfg(target="native")
extern "C" fn moonbit_test_driver_internal_get_cli_args_ffi() -> FixedArray[
  MoonBitTestDriverInternalOsString,
] = "moonbit_rt_get_cli_args"

// =========================================================
// =============== END NATIVE/LLVM SPECIFIC ================
// =========================================================

// =========================================================
// -================== BEGIN JS SPECIFIC ===================
// =========================================================

///|
#cfg(target="js")
#external
type MoonBitTestDriverInternalTestEntry

///|
#cfg(target="js")
extern "js" fn MoonBitTestDriverInternalTestEntry::filename(
  self : Self,
) -> String =
  #| (entry) => entry[0]

///|
#cfg(target="js")
extern "js" fn MoonBitTestDriverInternalTestEntry::index(self : Self) -> Int32 =
  #| (entry) => entry[1]

///|
/// Maybe unused if there's no tests
#cfg(target="js")
#warnings("-unused_value-unnecessary_annotation")
fn moonbit_test_driver_internal_catch_error(
  f : () -> Unit raise,
  on_ok~ : () -> Unit,
  on_err~ : (MoonBitTestDriverFailure) -> Unit,
) -> Unit {
  // Only exceptions escaping the body count as panics. Report its result
  // after the JS catch so a reporter failure cannot satisfy a panic test.
  let failure = moonbit_test_driver_internal_js_catch(
    () => {
      try f() catch {
        err => @moonbitlang/core/builtin.Some(Raised(err))
      } noraise {
        _ => @moonbitlang/core/builtin.None
      }
    },
    message => @moonbitlang/core/builtin.Some(Panicked(message)),
  )
  match failure {
    @moonbitlang/core/builtin.Some(err) => on_err(err)
    @moonbitlang/core/builtin.None => on_ok()
  }
}

///|
#cfg(target="js")
extern "js" fn moonbit_test_driver_internal_js_catch(
  f : () -> MoonBitTestDriverFailure?,
  on_panic : (String) -> MoonBitTestDriverFailure?,
) -> MoonBitTestDriverFailure? =
  #| (f, on_panic) => {
  #|   try {
  #|     return f()
  #|   } catch (err) {
  #|     let message
  #|     try { message = String(err?.stack ?? err) }
  #|     catch { message = "JavaScript threw a value that could not be formatted" }
  #|     return on_panic(message)
  #|   }
  #| }

///|
/// Maybe unused if there's no tests
#cfg(not(target="js"))
#warnings("-unused_value")
fn moonbit_test_driver_internal_catch_error(
  f : () -> Unit raise,
  on_ok~ : () -> Unit,
  on_err~ : (MoonBitTestDriverFailure) -> Unit,
) -> Unit {
  try f() catch {
    err => on_err(Raised(err))
  } noraise {
    _ => on_ok()
  }
}

// =========================================================
// -=================== END JS SPECIFIC ====================
// =========================================================
