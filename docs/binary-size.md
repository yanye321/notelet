# 体积与外挂语法

记录 exe 体积的构成、编译参数的试验结果，以及「把 tree-sitter 语法外挂」的设计。外挂语法**暂不做**，这里只留方案，等体积真成问题时再启用。

## 1. 现状（v0.9.3，Windows x64，release）

exe 约 50.4 MB（发布 zip 压缩后约 12 MB，预算 20 MB 指的是包）。用 `cargo bloat --release --crates`（需要 `CARGO_PROFILE_RELEASE_STRIP=false`）与 PE 节表量得：

| 部分 | 大小 | 主要内容 |
| --- | --- | --- |
| 代码 `.text` | 26 MB | gpui 3.1 MB、Rust 标准库 3.0 MB、gpui-base 2.0 MB、gpui-component 1.7 MB；Mermaid（merman 系列）合计约 3.8 MB；LaTeX 约 0.8 MB；JPEG 解码 0.8 MB；notelet 自己约 1.1 MB |
| 只读数据 `.rdata` | 24.9 MB | 内置字体约 4.3 MB（cosmic-text 的 Inter、Noto，latex-rust 的 STIX 数学字体）；其余绝大部分是 tree-sitter 语法表 |

cargo-bloat 只统计代码段，量不出数据，所以语法表的大小是**估算**：按各语法库 `parser.c` 的源码大小排序，再用加入 PowerShell 与批处理两个语法时 exe 实际多出的约 1.1 MB 反推（约为源码大小的 20%），所有语法合计约 20 MB。

| 语法库 | `parser.c` 源码 | 估计占 exe |
| --- | --- | --- |
| tree-sitter-sequel（SQL） | 44.8 MB | 约 9 MB |
| tree-sitter-typescript（含 TSX） | 16.7 MB | 约 3 MB |
| tree-sitter-bash | 9.7 MB | 约 2 MB |
| tree-sitter-rust | 6.2 MB | 约 1.2 MB |
| tree-sitter-powershell | 4.6 MB | 约 0.9 MB |
| tree-sitter-md | 4.2 MB | 约 0.8 MB |
| 其余（python、java、javascript、go、yaml、batch、css、xml、toml、html、json、ini） | 合计约 13 MB | 约 3 MB |

结论：新增一种语法通常只加 0.1 到 1 MB，PowerShell 约占 2%；真正的大头是 SQL。

### 新增语法的实测（2026-12-28，Windows x64，release，均从零构建）

当时 exe 50.9 MB，zip 15.7 MB。同一份代码上额外开 13 个 gpui-kit 自带的语法（c、cpp、csharp、lua、php、kotlin、ruby、make、cmake、diff、swift、zig、scala），exe 变成 76.7 MB（+25.8 MB），zip 17.9 MB（+2.2 MB）。语法表是只读数据，压缩比很高：exe 增加的部分压缩后只剩约 8.5%，所以预算（20 MB 指 zip）基本不受影响，变大的是解压后的 exe。

每种语法的增量按编译产物（rlib）大小估算，exe 约为 rlib 的 0.8 倍：

| 语法 | 估计占 exe | 决定 |
| --- | --- | --- |
| lua、cmake、make、diff | 各不到 0.3 MB | 已加入 |
| c | 约 0.7 MB | 已加入 |
| cpp | 约 3.0 MB | 已加入 |
| php | 约 2.1 MB | 已加入 |
| zig | 约 0.7 MB | 暂不加 |
| ruby | 约 1.8 MB | 暂不加 |
| scala | 约 3.2 MB | 暂不加 |
| csharp | 约 4.4 MB | 暂不加 |
| swift | 约 4.5 MB | 暂不加 |
| kotlin | 约 4.8 MB | 暂不加 |

已加入的 7 种合计约 6.7 MB（zip 约 +0.6 MB）。想再加别的，在根 `Cargo.toml` 的 gpui-kit features 里开 `tree-sitter-<名字>`，再补语言列表、扩展名、注释符号与词条（见 `workbench/preview.rs` 的 `LANGUAGES`）。

### 能不能在 exe 里把语法再压缩一遍

不做。语法表是 tree-sitter 生成的 C 静态数组，解析器直接按地址读，不能原样压缩着用：要在运行时先解压到内存再让解析器用，需要改语法库的生成代码，等于自己维护每个语法的分支。

可行的只有两条，收益都不值得：

- 给整个 exe 加壳（UPX 之类）：磁盘上小，但启动时要整体解压、映射的页变成私有内存（空闲内存上升、没法按需换页），还会被杀毒软件当作可疑文件，违背「打开不用等、空闲内存小」。而且 zip 本来就把这部分压到了约 8.5%，下载包不会更小。
- 按语言单独压缩、用到再解压：上面说的需要自己改语法库；比这更直接的是第 3 节的外挂动态库，两者能省下的东西相同，外挂不用改语法库。

所以「工程类语言（java、cpp、php）降低优先级」靠的是外挂方案里的分层：常驻内置的放小而常用的，这类大语法归到外挂一类，到触发条件（exe 超过 70 MB 等）再做。
## 2. 编译参数

已经开启：`opt-level = 3`、`lto = "thin"`、`codegen-units = 1`、`panic = "abort"`（省约 8.7 MB）、`strip = true`。

不能指望编译参数缩小语法表：它们是数据，不受优化等级影响。`opt-level` 只影响 `.text`，而渲染相关的 gpui、gpui-base 必须保持 3（M0 实测降到 `z` 每帧耗时翻倍）。

### 试验（2026-12-24，Windows x64，同一份代码，均为从零构建）

| 配置 | exe 字节 | 相对基线 |
| --- | --- | --- |
| 基线：`lto = "thin"` | 53,058,560（50.6 MiB） | |
| `lto = "fat"` | 52,118,528 | −0.94 MB（−1.8%） |
| `lto = "fat"` + 下列依赖 `opt-level = "s"` | 49,757,696 | −3.30 MB（−6.2%） |

第三行的依赖是不在按键与绘制热路径上的：merman 系列（Mermaid）、latex-rust、image 与各图片解码器（zune-*、png、gif、qoi、exr、tiff、ravif、rav1e、image-webp）、resvg、usvg、tiny-skia、svgtypes。只对它们降到 `s`，gpui、gpui-base、gpui-component、文本排版与字体库仍是 3。

没有量的：这些依赖降级后的运行速度（Mermaid 图、LaTeX 公式、大图解码与 SVG 渲染的耗时），以及 `scripts/idle-wakeups.ps1` 和绘制耗时的复测；采用前要补。`fat` 与基线的差别主要在编译时间（每次从零构建约 8 分钟，两种配置相近）。

要采用时写进根 `Cargo.toml` 的 `[profile.release]` 与 `[profile.release.package."<crate>"]`，名单见上，改完更新本节。

### 已采用：merman 与 latex-rust 降到 `s`（2026-12-31，Windows x64，release，`lto = "thin"`）

Mermaid 换成完整引擎（只带流程图与时序图）时做的。只降 merman 系列（`merman`、`merman-core*`、`merman-render*`、`merman-layout-shoal`、`merman-markup`、`merman-model`、`merman-theme-contract`、`merman-unicode-linebreak`）与 `latex-rust`，名单在根 `Cargo.toml`。zip 用 PowerShell 的 `Compress-Archive` 只压 exe，v0.9.7 的 exe 这样压出 16.96 MB，与 CI 的包相差不到 0.1 MB。

| 配置 | exe 字节 | zip 字节 |
| --- | --- | --- |
| v0.9.7 发布包（精简引擎） | 58,711,040 | 16,964,208 |
| 完整引擎，全部 `opt-level = 3` | 67,844,608 | 20,968,097（超出 20 MB 预算） |
| 完整引擎，上述依赖 `s` | 63,707,136 | 19,102,876 |

merman 的代码压缩率远低于语法表：exe 多出的 9.1 MB 压缩后还有 4 MB。

排版耗时（`cargo test --release` 计时，同一台机器，3 → `s`）：小流程图 171 → 175 µs，60 个节点的流程图 1.21 → 1.10 ms（暗色 1.15 → 1.15 ms），80 条消息的时序图 0.69 → 0.82 ms；块级公式 341 → 369 µs，行内公式 60 → 66 µs。都在 1 ms 上下，而且只在解析时算一次，所以采用。

Cargo 的按包配置不支持通配符，名单要一个个写；升级 merman 后用 `cargo tree -p merman` 重新对一遍，新增的子 crate 不会报错，只会悄悄留在 3，被删的名字 Cargo 会警告。只降列出的包，它们依赖的第三方库（html5ever、cssparser 等）仍是 3。

剩下的图片解码器、resvg、usvg、tiny-skia 仍是 3：resvg 也画界面图标，图片解码的耗时还没量。离预算只剩约 0.9 MB，下次加依赖前先量 zip。

## 3. 外挂语法（暂不做）

### 做法

- 把语法编译成动态库（Windows 的 dll，macOS 的 dylib），放在 exe 旁边的 `grammars/` 目录，第一次用到某种语言时才用 `libloading` 加载，取符号 `tree_sitter_<name>`，包成 `tree_sitter::Language` 后注册到 gpui-kit 的 `LanguageRegistry`。注册要从启动时一次性改成按语言名延迟进行：创建编辑器前先确保这种语言已加载。
- 高亮规则（`highlights.scm` 等）随语法放在同一目录，是数据文件，不是代码。
- 没有这个动态库时退回纯文本，状态栏提示一次。
- 常驻内置：体积小又总会用到的（JSON、Markdown、TOML、YAML、INI、CSS、HTML、XML）。外挂：SQL、TypeScript、JavaScript、Bash、Rust、Python、Java、Go、PowerShell、批处理。预计 exe 缩到约 30 MB。

### 不选的做法

- WASM 语法：tree-sitter 支持，但要带 WASM 运行时（wasmtime），比省下的体积还大。
- 不做 Lite 与 Full 两个发布版本：维护成本高，用户要选。

### 边界与代价

- **不是插件系统**：只加载 exe 同目录里随版本发布的官方动态库，不开放用户自己添加、不从数据目录或别的位置加载。exe 里记下每个动态库的 SHA-256，加载前校验。便携版的目录本来就是用户可写的，攻击者能改动态库也就能换 exe，所以这没有引入新的信任边界。
- **ABI**：加载后要检查语法的 ABI 版本在 tree-sitter 支持的范围内；升级 tree-sitter 时语法要一起重编。
- **CI**：Windows 与 macOS 各自编译全部外挂语法；macOS 的每个 dylib 要单独 ad-hoc 签名，放进 `.app` 的资源目录，`bundle-macos.sh` 要改。
- **包大小不变**：下载包里仍要带这些动态库，省下的是 exe 大小、冷启动时的映射与内存（不用的语法不加载）。想缩小下载包只能删语言。
- **首次延迟**：第一次打开某种外挂语言的文件时要读动态库，SQL 这类大库要测量；常用的 SQL 可以考虑启动后在后台预加载。

### 启用的触发条件

满足任一项再做：exe 超过 70 MB；要新增的语法单个超过 3 MB；冷启动被 exe 体积拖慢（实测超过 300 ms 的门槛）。