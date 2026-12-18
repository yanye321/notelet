# Notelet

**面向开发者与运维的临时文本工作台。** 粘贴、处理、看一眼、关掉——没有工作区，没有文件树。

简体中文 | [English](./README.en.md)

<img alt="Rust" src="https://img.shields.io/badge/Rust-100%25-b7410e?style=flat-square&logo=rust&logoColor=white" />
<img alt="GPUI Kit" src="https://img.shields.io/badge/UI-GPUI%20Kit-6e56cf?style=flat-square" />
<img alt="No WebView" src="https://img.shields.io/badge/WebView-none-2ea44f?style=flat-square" />
<img alt="Windows" src="https://img.shields.io/badge/Windows-priority-0078d4?style=flat-square&logo=windows&logoColor=white" />
<img alt="macOS" src="https://img.shields.io/badge/macOS-priority-000000?style=flat-square&logo=apple&logoColor=white" />
<img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square" />

> 状态：设计完成，处于 M0 技术验证阶段，尚无可下载的安装包。

## 为什么做它

改完一份配置想和原版对一下、攒几段日志上下文、把接口返回的 JSON 排版后看一眼、给 AI 对话写一段提示词草稿——这类事只需要几秒钟，不应该为此打开一个「项目」，更不应该为此打开一个常驻几百兆内存的编辑器。

Notelet 的目标可以概括成一句话：**打开不用等，关掉不可惜，忘了关也不碍事。**

- **点开即可输入**：不选项目、不命名文件、没有启动页。
- **常驻几乎零负担**：空闲时不占 CPU，内存小到可以一直开着。
- **草稿自动保存**：重开时标签、内容、光标和滚动位置都在。

## 核心能力（规划）

| 能力 | 说明 |
| --- | --- |
| 多标签草稿 | 标签就是草稿，不绑定文件；重启后完整恢复 |
| 文本处理工具箱 | JSON 格式化、文本对比、URL / Base64、时间戳、去重排序……处理后保持选区，可以连续处理 |
| 编辑核心 | 常用语言高亮、多光标、列选择、正则查找替换，键位与 VS Code 一致 |
| Markdown 预览 | 分屏或切换预览，原生渲染，不嵌入 WebView |
| 轻量 | 单个原生程序，无 WebView，无额外运行时 |

## 技术栈

- **Rust + [GPUI Kit](https://gpui-kit.com/)**：Rust 原生 UI 框架，由 GPU 直接绘制，不加载浏览器内核。
- **内核与外壳分离**：文本处理、会话、设置和文件 IO 位于不依赖 UI 框架的 `notelet-core`，可以单独测试；UI 层可整体替换。
- **平台**：Windows 与 macOS 优先。
- **语言**：界面提供简体中文与 English，默认跟随系统语言。

## 仓库结构

```text
crates/
  core/      # 内核：文本处理算子、会话模型、设置、文件 IO、中英文词条（不依赖 UI）
  shell/     # gpui-kit 适配层：编辑器控件与 Markdown 预览，业务代码只经这里使用这两个控件
  app/       # 应用外壳：窗口、标签栏、菜单、命令面板、状态栏、启动流程
docs/        # 需求、技术选型、架构、路线图、国际化与平台策略
```

## 开发

需要 Rust 工具链（版本见 `rust-toolchain.toml`）。

```bash
cargo run -p notelet-app                       # 运行（M0 前为占位程序）
cargo fmt                                      # 格式化
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

编码约定见 [AGENTS.md](./AGENTS.md)，它是所有编码工具（包括 AI）的单一规则来源。

## 文档

- [需求梳理](./docs/requirements.md)
- [技术选型](./docs/tech-selection.md)
- [架构设计](./docs/architecture.md)
- [路线图与验证门](./docs/roadmap.md)
- [国际化策略](./docs/i18n.md)
- [平台支持策略](./docs/platforms.md)

## 许可证

[Apache-2.0](./LICENSE)
