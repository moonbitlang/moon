async test "panic before suspension" {
  abort("unsupported test body ran")
}

#skip("exercise explicit selection")
async test "panic after suspension" (_t : @test.Test) {
  @async.pause()
  abort("unsupported test body ran")
}

async test {
  @async.pause()
  println("ran async test")
}

async test "ordinary with argument" (_t : @test.Test) {
  @async.pause()
}

test "synchronous sibling" {}
