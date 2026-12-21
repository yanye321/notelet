# 第三方声明

Notelet 本身以 Apache-2.0 发布（见 `LICENSE`）。下列内容随程序一起分发，各自的许可如下。

## STIX Two Math 字体

数学公式（Markdown 预览里的 `$…$` 与 `$$…$$`）用 [latex-rust](https://crates.io/crates/latex-rust) 排版，它内嵌了 STIX Two Math 字体。

Copyright (c) 2001-2024 The STIX Fonts Project Authors (https://github.com/stipub/stixfonts)

该字体以 SIL Open Font License 1.1 授权，全文见 <https://openfontlicense.org>。

## LaTeX 颜色名表

latex-rust 里的 dvips 颜色名表取自 LaTeX graphics 包的 `dvipsnam.def`，Copyright 1994 David Carlisle and Sebastian Rahtz; 1995-1999 David Carlisle; 2000-2026 The LaTeX Project，以 LPPL-1.3c 或更新版本授权。

## 其它 Rust 依赖

其余依赖的许可证可用 `cargo metadata` 查到，均为 MIT、Apache-2.0 或与之兼容的许可。