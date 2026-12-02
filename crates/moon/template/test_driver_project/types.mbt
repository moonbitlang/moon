// #region Define traits with default implementations

///|
/// is_being_cancelled may be unused if there's no async test
#warnings("-unused_value")
trait MoonBit_Async_Test_Driver {
  fn run_async_tests(@moonbitlang/core/prelude.Array[async () -> Unit]) -> Unit = _
  fn is_being_cancelled() -> Bool = _
}

///|
impl MoonBit_Async_Test_Driver with fn run_async_tests(_) {
  ()
}

///|
impl MoonBit_Async_Test_Driver with fn is_being_cancelled() {
  false
}

///|
trait MoonBit_Test_Driver {
  /// returns if the test is found and executed
  fn run_test(
    @moonbitlang/core/prelude.Array[async () -> Unit],
    String,
    Int32,
    () -> Unit,
    (String) -> Unit,
    (MoonBitTestDriverFailure) -> Unit,
  ) -> Bool raise MoonBitTestDriverInternalUnsupported = _
}

///|
impl MoonBit_Test_Driver with fn run_test(_, _, _, _, _, _) {
  false
}

// #endregion
// #region Define abstract types for namespace with implementation declarations

///|
priv type MoonBit_Test_Driver_Internal_No_Args

///|
impl MoonBit_Test_Driver for MoonBit_Test_Driver_Internal_No_Args

///|
priv type MoonBit_Test_Driver_Internal_With_Args

///|
impl MoonBit_Test_Driver for MoonBit_Test_Driver_Internal_With_Args

///|
priv type MoonBit_Test_Driver_Internal_Async_No_Args

///|
impl MoonBit_Test_Driver for MoonBit_Test_Driver_Internal_Async_No_Args

///|
priv type MoonBit_Test_Driver_Internal_Async_With_Args

///|
impl MoonBit_Test_Driver for MoonBit_Test_Driver_Internal_Async_With_Args

///|
priv type MoonBit_Test_Driver_Internal_With_Bench_Args

///|
impl MoonBit_Test_Driver for MoonBit_Test_Driver_Internal_With_Bench_Args

///|
priv type MoonBit_Async_Test_Driver_Impl

///|
impl MoonBit_Async_Test_Driver for MoonBit_Async_Test_Driver_Impl

///|
extend MoonBit_Test_Driver_Internal_No_Args with MoonBit_Test_Driver::{run_test}

///|
extend MoonBit_Test_Driver_Internal_With_Args with MoonBit_Test_Driver::{
  run_test,
}

///|
extend MoonBit_Test_Driver_Internal_Async_No_Args with MoonBit_Test_Driver::{
  run_test,
}

///|
extend MoonBit_Test_Driver_Internal_Async_With_Args with MoonBit_Test_Driver::{
  run_test,
}

///|
extend MoonBit_Test_Driver_Internal_With_Bench_Args with MoonBit_Test_Driver::{
  run_test,
}

///|
extend MoonBit_Async_Test_Driver_Impl with MoonBit_Async_Test_Driver::{
  run_async_tests,
  is_being_cancelled,
}

///|
// `is_being_cancelled` is only called from async-test templates. This shared
// scaffold is also generated for packages without async tests, so reference
// the method value to keep strict warning lists from treating the explicit
// extend as unused without invoking cancellation logic during initialization.
fn init {
  ignore(MoonBit_Async_Test_Driver_Impl::is_being_cancelled)
}

// #endregion

// #region Utility Types

///|
/// Empty drivers have no test map initializer.
#warnings("-unused_constructor")
priv struct MoonBitTestDriverInternalTestMap[F](
  @moonbitlang/core/prelude.Map[
    String,
    @moonbitlang/core/prelude.Map[Int32, (F, String)],
  ],
)

///|
priv suberror MoonBitTestDriverInternalUnsupported

///|
/// Only the JS driver constructs Panicked. Moonrun reports Wasm traps directly.
#warnings("-unused_constructor")
priv enum MoonBitTestDriverFailure {
  Raised(Error)
  Panicked(String)
}

///|
/// A missing entry lets dispatch try the next test map. A known native panic
/// test is unsupported and ends dispatch before any test body is scheduled.
#warnings("-unused_value")
fn[F] MoonBitTestDriverInternalTestMap::runnable(
  self : MoonBitTestDriverInternalTestMap[F],
  filename : String,
  index : Int32,
) -> (F, String)? raise MoonBitTestDriverInternalUnsupported {
  if self.0.get(filename) is Some(tests) && tests.get(index) is Some(entry) {
    if MOONBIT_TEST_DRIVER_INTERNAL_IS_NATIVE && entry.1.has_prefix("panic") {
      raise MoonBitTestDriverInternalUnsupported
    }
    Some(entry)
  } else {
    None
  }
}

// #endregion
