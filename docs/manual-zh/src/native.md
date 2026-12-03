# 原生构建配置

## 后端选择

对于 `--target native`，macOS AArch64、Linux（AArch64、x86_64）和 Windows x86_64 的 debug
构建默认由 `moonc` 直接生成目标文件。设置 `MOONBIT_NEW_NATIVE=0` 可切换到
生成 C 代码的方式。其他值保持默认行为。
其他平台以及 release 构建使用 C 后端，即使设置 `MOONBIT_NEW_NATIVE=1` 也不例外。
如果选中的可执行包配置了 `link.native.cc-flags`，或 `MOON_CC` 指定了面向其他
目标的编译器，本次构建也会使用 C 后端。

在 x64 Windows 上直接生成目标文件时，编译运行时、C stub 和最终链接所用的工具链
都需要采用 MSVC ABI。可使用 `cl`、`clang-cl`，或使用 GNU 风格命令行、以 x64
Windows MSVC 为目标的 `clang`。如果选中的编译器面向 Windows GNU ABI（MinGW），
Moon 会回退到生成 C 代码的方式。

## Panic 测试

`moon test --target native` 和 `moon test --target llvm` 先跑完该后端的所有普通测试，再用独立进程运行每个选中的同步 panic 测试（名称以 `panic` 开头）。测试体执行期间，进程因 panic、信号或 FFI 显式退出而终止，用例就通过，退出码可以为零。测试体正常返回、抛出 MoonBit 错误或断言失败，用例都失败。模块初始化期间退出会使测试命令失败。预期的进程终止不会中断其他测试。

带有 `#skip` 的 panic 测试默认计为 `skipped`，使用 `--include-skipped` 或显式指定索引时才会运行。所有后端都将异步 panic 测试计为 `unsupported`。

在 JavaScript、Wasm 和 WasmGC 上，同步 JS 异常或 Wasm trap 逸出测试体时，panic 测试通过。例如 `None.unwrap()`、`FixedArray` 越界和 FFI 中的 JS `throw`。断言失败或 `inspect` 不匹配会使用例失败。Node 测试调用 `process.exit(0)` 会终止进程。只要还有选中的用例没有报告结果，Moon 就会报错。

## C 编译缓存

通过 `MOON_CC_WRAPPER` 使用 ccache、sccache 等编译缓存工具：

```sh
MOON_CC_WRAPPER=ccache moon build --target native --release
MOON_CC=clang MOON_CC_WRAPPER=sccache moon test --target native
```

变量值是单个可执行文件名称或路径（路径可以包含空格），不是 shell 命令，不能
附带参数。取消设置或设为空字符串即可禁用。自定义包装程序收到的第一个参数是
所选编译器的路径，后面是编译参数；包装程序自身的选项可通过环境变量或脚本配置。

Moon 对生成的 C、运行时 C 和 C stub 使用包装程序，包括外部库和 LLVM 构建中的
C 编译步骤。每个源文件先单独编译为目标文件，再链接或归档。编译器探测、链接和
归档不经过包装程序。该设置不改变编译器选择、后端选择或默认内存分配器。

`MOON_CC` 仍然是编译器的可执行文件名称或路径；请使用 `MOON_CC_WRAPPER`，而不是
设置 `MOON_CC="ccache clang"`。不同目录之间的缓存复用还取决于缓存工具的路径和
调试信息设置。

## 浮点运算

使用 GCC/Clang 的 Native C 编译默认通过 `-ffp-contract=off` 禁止浮点运算收缩，
保留乘法、加法等各步运算独立舍入的语义。MSVC 兼容编译器保持默认行为。

## 内存分配器

`MOONBIT_ALLOCATOR` 用于选择原生运行时构建所使用的内存分配器：

- `mimalloc`：按 mimalloc 配置编译运行时，并链接工具链提供的
  `libmoonbitrun.o` 支持目标文件。
- `system`：按系统分配器配置编译运行时，不链接 `libmoonbitrun.o`。

编译工具链自带的运行时源码和 `moonc link-core` 生成的 C 代码时都会定义该宏，
以保证程序内联的分配器与其链接的运行时一致。

未设置该变量时，Moon 保留当前平台和工具链的默认行为。如果所选平台或
工具链不提供相应的支持目标文件（包括 Windows、TCC 以及交叉编译），选择
`mimalloc` 将在构建规划阶段报错。

## 交叉编译

将 `MOON_CC`（以及按需设置的 `MOON_AR`）设为面向其他目标的编译器，例如执行
`zig cc -target x86_64-linux-musl "$@"` 的包装脚本。Moon 会以 `-dumpmachine`
运行该编译器以确定其目标。当目标的架构、操作系统或 ABI（例如 glibc Linux
主机上的 `musl`）与主机不同时，Moon 不会链接
MoonBit lib 目录中的预编译目标文件（`libmoonbitrun.o`、SIMDUTF 目标文件以及
`libbacktrace.a`），因为它们是为主机构建的。此时运行时使用系统分配器和标量
UTF 代码路径，且 panic 时不打印调用栈。

交叉编译仅为尽力支持，且只能通过全局的 `MOON_CC` 进行。包级别的 `cc` 不会改变
共享运行时或其他包的 C stub 的目标，因此不能用于交叉编译。在 Windows 与 Linux
或 macOS 之间交叉编译时，`moon check` 和 `moon build` 会按目标平台判断
`#cfg(platform="windows")`。
当 Moon 覆盖编译器的默认平台时，它会从源码构建 core，产物放在项目的构建目录中。
如果编译器 wrapper 在 Windows 目标与 Linux 或 macOS 目标之间切换，可以直接重新构建。
其他情况下，更改 wrapper 的目标时请先运行 `moon clean`。
native 测试的源码编译和测试发现都使用宿主平台条件。如果 `MOON_CC` 报告的目标
OS 与宿主不同，`moon test --target native` 会在规划阶段报错，`--build-only`
也遵循此规则。`--outline` 仍可列出宿主平台的测试。

## 引用环回收

设置 `MOON_COLLECT_REF_CYCLE=1` 可启用实验性的引用环回收：

```sh
MOON_COLLECT_REF_CYCLE=1 moon run main --target native
MOON_COLLECT_REF_CYCLE=1 moon test --target wasm
```

该功能默认关闭。取消设置该变量或将其设为 `0` 即可关闭；只有值 `1` 会启用。

该设置适用于 `build`、`run`、`test` 和 `bench`，包括单文件模式以及 debug 和
release 构建。原生构建的生成 C 代码后端和机器码后端（直接输出目标文件）均支持
引用环回收，也都支持两种原生内存分配器。启用回收不会改变原有的后端选择规则，
包括 `MOONBIT_NEW_NATIVE` 的设置。机器码构建需要支持 trial deletion 的编译器。
Wasm 构建需要支持 `-enable-trial-deletion` 的编译器。
该设置不影响 WasmGC、JavaScript 和 LLVM。
