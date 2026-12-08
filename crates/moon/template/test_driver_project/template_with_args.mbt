// This file is introduced when tests with test arg is needed
// This also introduces the dependency on @moonbitlang/core/test package

///|
let moonbit_test_driver_internal_with_args_tests : MoonBitTestDriverInternalTestMap[
  (@moonbitlang/core/test.Test) -> Unit raise,
] = MoonBitTestDriverInternalTestMap(
  @moonbitlang/core/prelude.Default::default(),
) // REPLACE ME: moonbit_test_driver_internal_with_args_tests

///|
#warnings("-unnecessary_annotation")
impl MoonBit_Test_Driver for MoonBit_Test_Driver_Internal_With_Args with fn run_test(
  _,
  filename,
  index,
  handle_start,
  handle_result,
  handle_error,
) {
  if moonbit_test_driver_internal_with_args_tests.runnable(
      filename,
      index,
      is_async=false,
    )
    is @moonbitlang/core/builtin.Some((f, name)) {
    handle_start()
    moonbit_test_driver_internal_catch_error(
      () => f(@moonbitlang/core/test.Test(name)),
      on_ok=() => handle_result(""),
      on_err=handle_error,
    )
    true
  } else {
    false
  }
}
