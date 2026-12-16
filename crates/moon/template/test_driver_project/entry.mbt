///|
#cfg(target="native")
#test_entry
fn main {
  // Use exit(1) for runtime panics so the OS skips crash reporting for tests.
  moonbit_test_driver_internal_set_panic_mode(1)
  let async_tests = []
  for arg in moonbit_test_driver_internal_native_parse_args() {
    moonbit_test_driver_internal_do_execute(async_tests, arg.0, arg.1)
  }
  MoonBit_Async_Test_Driver_Impl::run_async_tests(async_tests)
}

///|
#cfg(target="native")
extern "C" fn moonbit_test_driver_internal_set_panic_mode(mode : Int32) -> Unit = "moonbit_rt_set_panic_mode"

///|
#cfg(target="js")
#test_entry
fn main {
  let test_params = moonbit_test_driver_js_parse_args()
  moonbit_test_driver_internal_execute(test_params)
  moonbit_test_driver_finish()
}

///|
#cfg(any(target="wasm", target="wasm-gc"))
#test_entry
fn main {
  ()
}

///|
#cfg(target="js")
extern "js" fn moonbit_test_driver_js_parse_args() -> FixedArray[
  MoonBitTestDriverInternalTestEntry,
] =
  #|() => {
  #|  try {
  #|    const input = process.argv[2] ?? ''
  #|    return input === '' ? [] : input.split('/').flatMap(entry => {
  #|      // Metadata contains basenames; a Unix filename may contain colons.
  #|      const colon = entry.lastIndexOf(':')
  #|      const file = entry.slice(0, colon)
  #|      const tests = []
  #|      for (const range of entry.slice(colon + 1).split(',')) {
  #|        const [start, end] = range.split('-').map(Number)
  #|        for (let i = start; i < end; i++) {
  #|          tests.push([file, i])
  #|        }
  #|      }
  #|      return tests
  #|    })
  #|  } catch (error) {
  #|    console.error('failed to parse args: ', error.message)
  #|    process.exit(1)
  #|  }
  #|}

///|
/// Executes selected JavaScript tests from parsed test entries.
#cfg(target="js")
pub fn moonbit_test_driver_internal_execute(
  tests : FixedArray[MoonBitTestDriverInternalTestEntry],
) -> Unit {
  let async_tests = []
  for i in 0..<tests.length() {
    let entry = tests[i]
    moonbit_test_driver_internal_do_execute(
      async_tests,
      entry.filename(),
      entry.index(),
    )
  }
  MoonBit_Async_Test_Driver_Impl::run_async_tests(async_tests)
}

///|
#cfg(target="wasm")
let moonbit_test_driver_internal_wasm_async_tests : Array[async () -> Unit] = []

///|
/// Executes one selected WebAssembly test and stores async work for finalization.
#cfg(target="wasm")
pub fn moonbit_test_driver_internal_execute(
  filename : MoonbitTestDriverInternalExternString,
  index : Int32,
) -> Unit {
  let filename = moonbit_test_driver_internal_get_file_name(filename)
  moonbit_test_driver_internal_do_execute(
    moonbit_test_driver_internal_wasm_async_tests, filename, index,
  )
}

///|
/// Executes one selected WebAssembly GC test. Async cases report unsupported.
#cfg(target="wasm-gc")
pub fn moonbit_test_driver_internal_execute(
  filename : MoonbitTestDriverInternalExternString,
  index : Int32,
) -> Unit {
  let filename = moonbit_test_driver_internal_get_file_name(filename)
  moonbit_test_driver_internal_do_execute([], filename, index)
}

///|
/// Finishes pending WebAssembly async tests and coverage collection.
#cfg(target="wasm")
pub fn moonbit_test_driver_finish() -> Unit {
  MoonBit_Async_Test_Driver_Impl::run_async_tests(
    moonbit_test_driver_internal_wasm_async_tests,
  )
  // {COVERAGE_END}
}

///|
/// Finishes coverage collection for backends without pending async work.
#cfg(any(target="js", target="wasm-gc"))
pub fn moonbit_test_driver_finish() -> Unit {
  // {COVERAGE_END}
}

///|
fn moonbit_test_driver_internal_do_execute(
  async_tests : Array[async () -> Unit],
  filename : String,
  index : Int32,
) -> Unit {
  let file = moonbit_test_driver_internal_escape_json(filename)

  fn emit(record : String) {
    moonbit_test_driver_internal_write_event(
      "{BEGIN_MOONTEST}\n\{record}\n{END_MOONTEST}",
    )
  }

  fn handle_start() {
    emit(
      "{\"type\":\"start\",\"file\":\{file},\"index\":\{index},\"typed_results\":true}",
    )
  }

  fn emit_result(message : String, outcome : String) {
    let message = moonbit_test_driver_internal_escape_json(message)
    emit(
      "{\"type\":\"result\",\"file\":\{file},\"index\":\{index},\"message\":\{message},\"outcome\":\"\{outcome}\"}",
    )
  }

  fn finish(message : String, outcome : String) {
    if MOONBIT_TEST_DRIVER_INTERNAL_IS_NATIVE {
      // {COVERAGE_END}
    }
    emit_result(message, outcome)
  }

  fn handle_result(message : String) {
    finish(message, "return")
  }

  fn handle_error(failure : MoonBitTestDriverFailure) {
    let err = match failure {
      Panicked(message) => return finish(message, "panic")
      Raised(err) => err
    }
    let message = match err {
      @moonbitlang/core/prelude.Failure::Failure(e)
      | @moonbitlang/core/prelude.InspectError::InspectError(e)
      | @moonbitlang/core/prelude.SnapshotError::SnapshotError(e) => e
      e => moonbit_test_driver_internal_error_to_string(e)
    }
    finish(message, "error")
  }

  try {
    if !(MoonBit_Test_Driver_Internal_No_Args::run_test(
        async_tests, filename, index, handle_start, handle_result, handle_error,
      ) ||
      MoonBit_Test_Driver_Internal_With_Args::run_test(
        async_tests, filename, index, handle_start, handle_result, handle_error,
      ) ||
      MoonBit_Test_Driver_Internal_Async_No_Args::run_test(
        async_tests, filename, index, handle_start, handle_result, handle_error,
      ) ||
      MoonBit_Test_Driver_Internal_Async_With_Args::run_test(
        async_tests, filename, index, handle_start, handle_result, handle_error,
      ) ||
      MoonBit_Test_Driver_Internal_With_Bench_Args::run_test(
        async_tests, filename, index, handle_start, handle_result, handle_error,
      )) {
      // Preserve the result for a direct invocation with an unknown file or index.
      emit_result("skipped test", "error")
    }
  } catch {
    MoonBitTestDriverInternalUnsupported =>
      emit("{\"type\":\"unsupported\",\"file\":\{file},\"index\":\{index}}")
  }
}

///|
#cfg(any(target="native", target="js"))
fn moonbit_test_driver_internal_write_event(section : String) -> Unit {
  @moonbitlang/core/prelude.eprintln(section)
}

///|
#cfg(any(target="wasm", target="wasm-gc"))
fn moonbit_test_driver_internal_write_event(section : String) -> Unit {
  @moonbitlang/core/prelude.println(section)
}
