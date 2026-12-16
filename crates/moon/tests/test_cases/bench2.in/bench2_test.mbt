///|
test "fib" {
  let array = [1, 2, 3, 4, 5].map(fib)

  // `inspect` is used to check the output of the function
  // Just write `inspect(value)` and execute `moon test --update`
  // to update the expected output, and verify them afterwards
  inspect(array, content="[1, 2, 3, 5, 8]")
}

///|
test "sum" {
  let array = [1, 2, 3, 4, 5]
  inspect(sum(data=array), content="15")
  inspect(sum(data=array, start=1), content="14")
  inspect(sum(data=array, length=3), content="6")
  let length = None
  // Use `?` for punning
  inspect(sum(data=array, length?), content="15")
}

///|
test (b : @bench.T) {
  b.bench(fn() { b.keep(fib(20)) }, count=20)
}

///|
test "panic before measurement" (_b : @bench.T) {
  fail("panic benchmark body ran")
}

///|
#panic
test (_b : @bench.T) {
  fail("annotated panic benchmark body ran")
}
