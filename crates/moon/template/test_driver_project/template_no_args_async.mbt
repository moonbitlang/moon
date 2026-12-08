// This file is introduced when tests without args is needed but when async is needed
// This also introduces the dependency on async package

///|
let moonbit_test_driver_internal_async_tests : MoonBitTestDriverInternalTestMap[
  async () -> Unit,
] = MoonBitTestDriverInternalTestMap(
  @moonbitlang/core/prelude.Default::default(),
) // REPLACE ME: moonbit_test_driver_internal_async_tests

///|
#warnings("-unnecessary_annotation")
impl MoonBit_Test_Driver for MoonBit_Test_Driver_Internal_Async_No_Args with fn run_test(
  async_tests,
  filename,
  index,
  handle_start,
  handle_result,
  handle_error,
) {
  if moonbit_test_driver_internal_async_tests.runnable(
      filename,
      index,
      is_async=true,
    )
    is @moonbitlang/core/builtin.Some((f, _)) {
    async_tests.push(() => {
      handle_start()
      try f() catch {
        err if MoonBit_Async_Test_Driver_Impl::is_being_cancelled() => raise err
        err => handle_error(Raised(err))
      } noraise {
        _ => handle_result("")
      }
    })
    true
  } else {
    false
  }
}
