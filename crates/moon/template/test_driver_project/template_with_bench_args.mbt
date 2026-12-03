// This file is introduced when tests with bench arg is needed
// This also introduces the dependency on @moonbitlang/core/bench package

///|
let moonbit_test_driver_internal_with_bench_args_tests : MoonBitTestDriverInternalTestMap[
  (@moonbitlang/core/bench.T) -> Unit raise,
] = MoonBitTestDriverInternalTestMap(
  @moonbitlang/core/prelude.Default::default(),
) // REPLACE ME: moonbit_test_driver_internal_with_bench_args_tests

///|
#warnings("-unnecessary_annotation")
impl MoonBit_Test_Driver for MoonBit_Test_Driver_Internal_With_Bench_Args with fn run_test(
  _,
  filename,
  index,
  handle_start,
  handle_result,
  handle_error,
) {
  if moonbit_test_driver_internal_with_bench_args_tests.runnable(
      filename,
      index,
      is_async=false,
    )
    is @moonbitlang/core/builtin.Some((f, _)) {
    let bench = @moonbitlang/core/bench.Bench()
    handle_start()
    moonbit_test_driver_internal_catch_error(
      () => f(bench),
      on_ok=() => {
        let s = bench.dump_summaries()
        handle_result("@BATCH_BENCH { \"summaries\": \{s} }")
      },
      on_err=handle_error,
    )
    true
  } else {
    false
  }
}
