test "panic normal return" {}

test "panic raised error" {
  raise Failure("ordinary error")
}

test "panic empty error" {
  raise Failure("")
}

test "panic failed assertion" {
  assert_eq(1, 2)
}

test "panic inspect mismatch" {
  inspect(1, content="2")
}

test "panic unwrap" {
  let _ : Int = Option::None.unwrap()
}

test "panic array bounds" (_t : @test.Test) {
  let items : Array[Int] = []
  ignore(items[0])
}

#cfg(target="js")
extern "js" fn foreign_failure() -> Unit =
  #|() => { throw "foreign failure" }

#cfg(any(target="wasm", target="wasm-gc"))
extern "wasm" fn foreign_failure() -> Unit =
  #|(func unreachable)

#cfg(any(target="js", target="wasm", target="wasm-gc"))
test "panic foreign failure" {
  foreign_failure()
}

test "panic fixed array bounds" {
  let items : FixedArray[Int] = []
  ignore(items[0])
}

test "panic bigint division by zero" {
  ignore(BigInt::from_int(1) / BigInt::from_int(0))
}

test "panic bigint remainder by zero" {
  ignore(BigInt::from_int(1) % BigInt::from_int(0))
}

test "panic handled raise" {
  try { raise Failure("handled") } catch { _ => () }
}

#cfg(any(target="js", target="wasm", target="wasm-gc"))
test "ordinary foreign failure" {
  foreign_failure()
}

test "sibling still runs" {}
