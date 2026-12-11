fn panic() -> Unit = "%panic"

test "panic" {
  ()
}

test "panic_xxx" {
  panic()
}

test "ordinary test mentioning panic" {
  println("ordinary test ran")
}

#skip("run explicitly to check failure reporting")
test "ordinary failure" {
  raise Failure("skipped test")
}

#skip("run explicitly")
test "panic with skip attribute" {
  panic()
}

#panic
test {
  panic()
}
