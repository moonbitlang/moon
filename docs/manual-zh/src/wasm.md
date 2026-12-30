# Wasm 构建配置

## 分离编译

默认情况下，Moon 将各个包编译为可复用的目标文件，再用 `moonc wasm-ld`
链接符合条件的 `wasm` 可执行文件。设置 `MOON_SEPARATE_COMPILATION=0`
可让所有 `wasm` 可执行文件都使用 `moonc link-core` 进行整程序链接。
此设置不影响 `wasm-gc`。

## 内存分配器

设置 `MOON_WASM_NEW_ALLOCATOR=1` 可启用 MoonBit 实现的 TLSF 内存分配器：

```sh
MOON_WASM_NEW_ALLOCATOR=1 moon build --target wasm
```

此设置适用于 `moon build`、`moon run`、`moon test` 和 `moon bench` 的 `wasm`
后端，包括 `--output-wat` 输出。Moon 会向 `moonc link-core` 传递
`-allocator tlsf-mbt`，分离编译时也会向 `moonc wasm-ld` 传递该选项。

未设置此变量或值不为 `1` 时，使用编译器的默认分配器。其他后端不受影响。

## Release 优化和 WAT

`moon build --target wasm --release` 会用
`moon-wasm-opt -O2 --skip-pass=inlining-optimizing --skip-pass=coalesce-locals`
优化链接后的模块。Moon 跳过 Binaryen 的内联优化，运行时仍可根据调用频率决定是否内联。
Moon 还会跳过局部变量合并。对于有大量局部变量的函数，这能缩短构建时间，但可能增大模块体积。
使用 release 配置运行程序、测试和基准测试时也会应用同样的设置。优化器会保留链接器写入的模块名，
以及优化后仍然存在的函数的名称。
设置 `MOON_WASM_OPT=0` 可关闭该优化步骤并直接使用链接器输出；未设置或设为其他值时，
release 构建保持默认开启。
对于显式指定 `-wide-arithmetic` 的构建，随工具链分发的优化器暂时无法读取这类指令，Moon 也会直接使用链接结果。

`wasm` 和 `wasm-gc` 后端均已弃用 `--output-wat`。请在构建时去掉该选项，
再用 `wasm-tools print` 反汇编生成的二进制文件。

```sh
wasm-tools print main.wasm -o main.wat
```

在 `--target wasm-gc` 下，`--output-wat` 仍由编译器直接生成 WAT。
反汇编无法还原 `source_pos` 等仅存在于编译器文本输出中的注释。

在 `--target wasm` 下，`--output-wat` 仍会将最终的 `.wasm` 反汇编为同目录下的 `.wat`。
debug、release 和分包编译都从同一次链接生成这两个文件。
`moon build` 报告请求的 `.wat` 路径。使用同一选项时，
`moon run`、`moon test` 和 `moon bench` 会执行二进制并额外生成 WAT。
WAT 按二进制 `name` 段中保留的名称显示符号。旧版由 `moonc` 直接输出 WAT，
即使启用 `--strip` 也会显示内部名称。现在匿名项用数字索引引用。
旧版在 `--no-strip` 下还会输出带有 MoonBit 文件名、行号和列号的 `source_pos` 注释。
这些注释只存在于编译器的文本输出中。release 优化还可能移除局部变量名。

## 异步测试

`moon test --target wasm-gc` 会将选中的每个 `async test` 计为 `unsupported`。
可以使用 `--target wasm` 运行普通异步测试。所有后端都会将带有 `#panic` 注解
或名称以 `panic` 开头的异步测试计为 `unsupported`。
