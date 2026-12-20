# 架构设计

## 1. 设计原则

1. **内核 / 外壳分离**：所有与 UI 无关的逻辑（文本处理、会话、设置、文件 IO）放在不依赖 gpui 的 crate 里，用纯单元测试覆盖；UI 层只做事件转发和绘制。换成另一个 Rust UI 框架时，换壳不换芯。
2. **编辑器控件是外购件**：把 GPUI Kit 的编辑器包装成适配器（取 / 设选区、替换文本、订阅变更、焦点），业务代码不直接依赖其内部类型。
3. **一切文本操作可链式**：算子输入「选中的文本」，输出「新文本 + 新选区」或一条可展示的结果，所以连续操作不丢选区。
4. **草稿是第一等公民**：持久化优先，保存为文件只是附加能力。
5. **零后台活动**：无操作时什么都不做；无遥测；v0.1 不做更新检查。

## 2. 分层

```text
┌──────────────────────────────────────────────────────────────┐
│ 外壳层 Shell（GPUI Kit）—— 只做事件转发与绘制                 │
│  窗口/标签栏 │ Editor 适配器 │ Markdown 预览 │ 菜单/命令面板 │ 状态栏 │
└───────────────┬──────────────────────────────▲───────────────┘
                │ 取/设选区、替换文本            │ 内容变更事件
┌───────────────▼──────────────────────────────┴───────────────┐
│ 内核层 Core（纯 Rust，无 UI 依赖，可单测）                     │
│  textops 算子注册表 │ session 会话/草稿模型 │ settings │ fileio │
│  i18n（zh-CN / en-US 词条）                                    │
└───────────────┬──────────────────────────────▲───────────────┘
                │ 变更后防抖、后台线程落盘        │ 启动时同步读取
┌───────────────▼──────────────────────────────┴───────────────┐
│ 本机磁盘：notelet.lock · session.json · drafts/<id>.txt · settings.json · crash.log · 用户另存的文件 │
└──────────────────────────────────────────────────────────────┘
```

## 3. Crate 划分

```text
notelet/
├── crates/
│   ├── core/                 # 无 UI 依赖
│   │   ├── textops/          # 文本处理算子注册表 + 各算子
│   │   ├── session.rs        # Tab / Session 模型、序列化、版本迁移
│   │   ├── settings.rs       # 设置模型
│   │   ├── fileio.rs         # 原子写、读取、实例锁
│   │   ├── i18n.rs           # 词条加载与查找
│   │   └── locales/          # zh-CN.json、en-US.json
│   ├── shell/                # GPUI Kit 适配层
│   │   ├── editor_adapter/   # 封装编辑器：选区读写、替换、变更事件、焦点
│   │   └── mdview/           # Markdown 预览，按需创建
│   └── app/                  # 窗口、标签栏、菜单、命令面板、状态栏、启动流程
└── Cargo.toml                # workspace
```

- 依赖方向只能是 `app → shell → core`，`core` 不依赖任何 UI crate。
- **只有编辑器（Editor）和 Markdown 预览（TextView）必须经 `shell`**。`app` 可以直接用 gpui-kit 的窗口、标签、菜单、按钮等通用组件。
- 适配器先写成具体类型，不预先抽象成 trait；等真有第二种实现时再抽。

## 4. 关键数据模型

### 4.1 会话与标签

```rust
struct Session {
    version: u32,                 // 格式版本，迁移用
    tabs: Vec<Tab>,
    active: Option<TabId>,        // 活动标签的 id，不用下标，重排与关闭时不会错位
    recently_closed: Vec<ClosedTab>,
    window: WindowState,
}

struct Tab {
    id: TabId,                    // 创建时间加随机串，如 20261220-153012-a1b2c3；正文存在 drafts/<id>.txt
    title: String,                // 用户起的名字；为空时显示文件名或「未命名 N」
    number: u32,                  // 草稿编号：打开的草稿里没用过的最小正整数
    kind: TabKind,
    language: String,             // 自动识别或手动指定
    carets: Vec<CaretState>,      // 多光标：锚点与偏移，UTF-8 字节偏移，与编辑器一致
    scroll: Scroll,
    preview: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

enum TabKind {
    Draft,
    File { path: PathBuf, dirty: bool, line_ending: LineEnding }, // LineEnding: Lf | CrLf，定义在 fileio
}

struct Scroll {
    top_line: usize,              // 首个可见行；存行号而不是像素，改字号后仍能对上
    x: f32,                       // 水平滚动，像素
}

struct ClosedTab {
    tab: Tab,
    closed_at: DateTime<Utc>,     // 7 天后在启动时清理
}
```

正文不放进 `session.json`：编辑中的文本由编辑器控件持有，落盘时写 `drafts/<id>.txt`。这样 `session.json` 始终很小，正文也没有 JSON 转义膨胀。

### 4.2 文本处理算子

```rust
trait TextOp: Send + Sync {
    fn id(&self) -> &'static str;
    fn label_key(&self) -> &'static str;   // 词条键，两份词条同时存在
    fn category(&self) -> OpCategory;      // Json | Encode | Time | Lines | Case | Generate，菜单分组用
    fn scope(&self) -> OpScope;
    fn apply(&self, input: OpInput<'_>) -> Result<OpOutput, OpError>;
}

enum OpScope {
    Selection,   // 只处理选区；没有选区时不可用
    Line,        // 没有选区时取当前行
    Document,    // 没有选区时取整篇
    Cursor,      // 不读文本，结果插入光标处（UUID、随机串）
}

struct OpInput<'a> {
    text: &'a str,               // 按 scope 取到的文本；Cursor 为空串
    params: &'a OpParams,        // 算子参数：排序方向、随机串长度等，带默认值
    env: &'a dyn OpEnv,          // 当前时间、本地时区、随机源；测试时替换为固定值
}

trait OpEnv {                    // 生产环境用 SystemEnv
    fn now(&self) -> DateTime<Utc>;
    fn local_offset(&self) -> FixedOffset;
    fn fill_random(&self, buf: &mut [u8]) -> Result<(), OpError>;
}

enum OpOutput {
    /// 替换输入范围。`selection` 相对 `text` 的起点；None 表示选中全部新文本。
    Replace { text: String, selection: Option<Range<usize>> },
    /// 插入光标处，插入后选中插入的内容。
    Insert { text: String },
    /// 只展示，不改文本：统计、时间戳换算（本地 / UTC / ISO 8601）、校验通过。
    Report { items: Vec<ReportItem> },     // ReportItem: 词条键 + 值
    /// 在新标签中打开，如导出的补丁。
    NewTab { text: String, language: Option<String> },
}

struct OpError {
    key: &'static str,                     // 词条键，面向用户的文案走 i18n
    args: Vec<(&'static str, String)>,     // 词条插值参数
    location: Option<TextLocation>,        // 行 / 列（从 1 开始），JSON 校验报错用
}
```

- 算子是纯函数：时间、时区、随机数都从 `env` 取，不直接调用系统接口。
- 错误文案不在算子里拼字符串，只给词条键和参数，由 UI 层用 `i18n` 渲染。
- 两个标签之间的 Diff 不是算子：它有两个输入，输出是一个视图。见 5(f)。

## 5. 关键流程

**(a) 启动与恢复**

数据目录按优先级选择：

1. 环境变量 `NOTELET_DATA_DIR`，测试与性能验证脚本用它隔离用户数据；
2. 便携模式：程序所在目录下有 `portable` 文件或 `data` 目录时，数据存到程序目录下的 `data/`；
3. 平台默认位置：Windows 的 `%LOCALAPPDATA%\Notelet`，macOS 的 `~/Library/Application Support/Notelet`。

便携模式主要面向 Windows 便携版（解压即用，整个目录可以拷走）。macOS 的 `.app` 里程序在 `Contents/MacOS/` 下，规则相同，但一般不这样用。

`main` → 获取实例锁 `notelet.lock` → 同步读取 `session.json`（只有元数据，很小）→ 同步读取活动标签的 `drafts/<id>.txt` → 创建窗口，填充活动标签的内容与光标 → 聚焦 → 进入事件循环 → 其余标签的正文在后台读取，或在切换到该标签时读取。首帧之前不做任何网络请求和多余的磁盘 IO。

- 实例锁已被占用：v0.1 不加载、不写会话，提示「Notelet 已在运行」后退出，避免两个实例互相覆盖草稿。P1 的单实例改为唤起已有窗口。
- 恢复时的不一致：`session.json` 引用的草稿文件不存在 → 跳过该标签并记录日志；`drafts/` 下有未被引用的文件 → 恢复为新标签，宁多勿丢。
- `recently_closed` 中超过 7 天的条目在启动时清理，连同其草稿文件。不为此设定时器。

**(b) 选中 → 处理 → 保持选中（核心流程）**

右键菜单 / 快捷键 / 命令面板触发 → 读取当前选区（无选区时按 `scope` 取当前行或整篇）→ `apply` → 按输出类型处理：

- `Replace`：写回输入范围，重新选中 `selection`（加上输入范围的起点换算为文档偏移），撤销栈合并为一步；
- `Insert`：插入光标处并选中；
- `Report`：在状态栏或浮层展示，不改文本，可一键复制；
- `NewTab`：新建草稿标签。

这样「URL 解码 → JSON 格式化 → 查时间戳」只需要粘贴一次。

多光标时：每个选区独立执行一次，从文档末尾往前写回以保持偏移有效，全部写回合并为一次撤销；`Report` 只取主选区。

「程序化替换某个范围并合并为一步撤销」依赖编辑器控件的能力，GPUI Kit 文档中尚未确认对应的公开 API，列入 M0 验证门。

**(c) 自动保存**

编辑器变更 → 500 ms 防抖 → 取有改动标签的文本快照 → 在后台线程原子写入 `drafts/<id>.txt`，然后原子写入 `session.json` → UI 线程不等待磁盘。光标、滚动等视图状态变化只写 `session.json`。关闭窗口前同步落盘。`persist_drafts` 关闭时不写正文，退出即丢弃。

**(d) Markdown 预览**

段落内的单个换行按硬换行显示，不要求行尾两个空格：预览前在这些行尾补两个空格（`notelet-core::markdown`，围栏代码块内不动），并记下补的位置，滚动同步与任务框点击时把偏移换算回原文。分屏时两边双向同步滚动：以顶层块（段落、标题、列表、表格、代码块）为锚点，顶部是同一块，块内按滚过的比例对齐，所以滚动是连续的。编辑器的位置用带小数的行号表示；预览的滚动由 TextView 自己处理、不发通知，在预览每次重绘时比对列表的滚动位置。程序触发的滚动不再回传，避免两边互相拉扯。在预览里点任务框，改写原文里的 `[ ]` / `[x]`，光标不动。

Markdown 标签有三种显示方式：编辑、分屏、仅预览（`PreviewMode`，存在标签的 `preview` 字段，早期的布尔值 `true` 读作分屏）。切换入口：状态栏右侧的三态按钮（只对 Markdown 标签显示）、`Ctrl` + `Shift` + `V` 循环切换、「视图 → Markdown 预览」、命令面板。预览用 gpui-kit 的 `TextView`，经 `notelet-shell` 的 `MarkdownPreview` 适配，原生渲染 GFM。

预览只为活动标签创建，切回编辑或切走标签即释放；编辑器变更后 300 ms 防抖重新解析。只显示预览时焦点放在预览上，键盘输入不会落到看不见的编辑器里。大文件模式下不提供预览。

状态栏的换行符可以点开选 LF / CRLF，保存时生效；文件标签默认是文件原有的，草稿默认 LF。

标签的语言可以在状态栏点语言名、「视图 → 选择语言…」或命令面板里改，语法高亮随之切换；改成 Markdown 后才能预览。

**(e) 大文件**

总长度 > 5 MB，或任意一行 > 256 KB（如压缩的 JSON）时，自动以大文件模式打开：关闭 tree-sitter 语法高亮与软换行，状态栏提示。依据是 M0 实测：大文本的内存主要花在语法高亮上（见 [M0 验证报告](./m0-report.md)）。判定在 `notelet-core::large`。 大文件模式仍用 gpui-kit 编辑器，内存随行数线性增长（132 万行约 200 MB）；更低内存需要自写控件，v0.1 不做，分析见 [M0 验证报告](./m0-report.md)第 10 节。

**(f) Diff**

右键点另一个标签选「与当前标签对比」，或命令面板选「与其它标签对比…」再挑一个标签 → 以被选标签为原版、当前标签为新版，用 `similar` 算行级差异，生成统一格式补丁（`notelet-core::diff`）→ 交给 gpui-kit 的只读 Diff 视图展示，代替编辑器显示，默认并排、可切换统一视图 → 可导出补丁到新草稿标签。对比是一次性快照，不随编辑更新，切换标签即关闭；内容相同时只在状态栏提示。

**(k) 窗口外框与菜单**

系统标题栏隐藏，标题栏自绘（gpui-kit `TitleBar`，`app::workbench::chrome`）：左起菜单按钮、标签（浏览器式的 folder 标签）、新建标签按钮、可拖动的空白、主题按钮、窗口按钮。整条标题栏是拖动区，可点的部分各自 `occlude()` 挡住拖动区；空白处可拖动窗口、双击最大化。

菜单只定义一份（`app::workbench::menus`），生成两处入口：菜单按钮弹出的菜单，以及菜单栏（gpui-kit `AppMenuBar`，读 `cx.set_menus`）。菜单栏默认折叠，单独按一下 `Alt` 临时展开，`Esc` 或点别处收起；「视图 → 菜单栏」可常驻展开。勾选项与「最近关闭」随状态变化，变化后重新安装菜单。

工具栏默认隐藏，放高频操作（JSON 格式化、对比、自动换行、显示空白符、命令面板）。状态栏左侧是消息，右侧是光标位置与选区、语言、换行符、编码。三者的显示开关都在「视图」菜单，写回 `settings.json`（`show_toolbar`、`show_menu_bar`、`show_status_bar`）。

标签名不取正文：草稿显示「未命名 N」，文件标签显示文件名，右键「重命名…」可以起名字，留空恢复默认。会话格式从版本 1 迁移时清空自动生成的标题。

编辑区右键菜单是系统原生菜单（gpui-kit `NativeMenu`，跟随亮暗主题）：剪切、复制、粘贴、全选，然后是按分类的算子子菜单；没有选区时，剪切、复制与只处理选区的算子置灰；Windows 上菜单项右侧显示快捷键。不放 gpui-kit 默认菜单里的「转到定义」等 LSP 项。

TODO(macOS)：标题栏左侧给红绿灯留位置，菜单走系统菜单栏，标题栏不放菜单按钮。

**(j) 命令面板**

`Ctrl` + `Shift` + `P` 或 `F1` 打开，列出常用命令、视图开关与按分类分组的全部算子，输入即过滤；算子的英文 id 也作为搜索关键词。面板在对话框里，焦点不在主视图内，所以确认后先关闭对话框、把焦点还给编辑器，再派发条目的 Action，和菜单、快捷键走同一条路径。右键菜单用同样的分类做子菜单。

**(g) 打开与保存文件**

打开：读取字节 → 校验 UTF-8（容忍 BOM，非 UTF-8 明确报错，见[技术选型](./tech-selection.md)）→ 记录原换行符 → 编辑器内统一用 `\n`。保存：按记录的换行符还原后原子写入，不悄悄改掉用户文件的换行符。文件写入成功后删除该标签的草稿；文件标签未保存的修改照常写进草稿，重启后不丢。入口：快捷键、拖入窗口、命令行参数。

**(h) 设置**

`Ctrl` + `,`（macOS 上 `⌘` + `,`）打开设置页（`app::workbench::settings_page`，gpui-kit `Settings`）：覆盖编辑区显示，标签栏最后出现一个「设置」标签，和对比视图一样不进会话；切到别的标签后设置标签还在，点它回来，`Esc`、`Ctrl` + `W` 或标签上的关闭按钮关掉它。左侧分页：外观（主题、等宽字体、字号、界面语言、工具栏 / 菜单栏 / 状态栏）、编辑器（自动换行、显示空白符、制表符宽度）、草稿与存储（保存草稿、自动保存延迟、数据目录）、快捷键（可改，见下文）、关于。改动立即生效并写回 `settings.json`，文件仍是唯一的数据源；页头的「以 JSON 编辑」把它作为文件标签打开，保存后重新加载。界面语言重启后生效；制表符宽度对之后打开的标签生效；`line_height` 不在设置页出现，编辑器的行高由 gpui-kit 固定为字号的 1.5 倍。关闭「保存草稿」时立即删除已写盘的草稿，之后只写会话元数据，退出即丢弃。解析失败时取默认值，原文件保留，由用户修正。

设置页随主视图每次重绘重建，字段读构建时拷贝的设置快照；字段的写回调只拿得到 `App`，推迟到当前事件处理完，再经窗口句柄更新主视图，避免重入。

**(i) 快捷键**

`Ctrl` 在 macOS 上换成 `⌘`。下表是默认快捷键，可以在设置页的「快捷键」里改：点击快捷键后按下新的按键，Esc 取消；要带 `Ctrl`、`Alt` 或 `⌘`，功能键可以单独用。改过的命令标「已修改」，可以单独或全部恢复默认；和别的命令用了同一个按键时提示冲突。

改动写进 `settings.json` 的 `shortcuts`：命令 id → gpui 写法的按键（如 `"new_tab": "ctrl-alt-n"`），空字符串表示不绑定，没列出的命令用默认值。命令表在 `app::keymap::COMMANDS`。gpui 的键位表只能整体清空，所以第一次安装时先存下 gpui-kit 注册的绑定，之后每次改动都清空重建：gpui-kit 的绑定（去掉被改过的命令，如撤销、查找）在前，本应用的绑定在后。写法无效或不认识的 id 用默认值，并在状态信息里提示。

| 快捷键 | 动作 |
| --- | --- |
| `Ctrl` + `T` | 新建标签 |
| `Ctrl` + `W` | 关闭标签（进入「最近关闭」，不确认；清空了的未命名草稿直接丢弃） |
| `Ctrl` + `Shift` + `T` | 重新打开最近关闭的标签 |
| `Ctrl` + `Tab` / `Ctrl` + `Shift` + `Tab` | 下一个 / 上一个标签 |
| `Ctrl` + `O` | 打开文件 |
| `Ctrl` + `S` / `Ctrl` + `Shift` + `S` | 保存 / 另存为 |
| `Ctrl` + `,` | 打开设置页 |
| `Ctrl` + `Shift` + `P` / `F1` | 命令面板 |
| `Ctrl` + `Shift` + `V` | Markdown：编辑 → 分屏 → 仅预览 循环切换 |

## 6. 性能与内存要点

- 启动路径不等待：先出窗口，再补齐非活动标签与非必要内容。
- 预览视图按需创建、及时销毁；算子只在触发时读取选区文本，不随按键复制整篇文本。
- 自动保存的序列化与写盘在后台线程完成，`fsync` 不阻塞 UI。
- 撤销栈限制步数和总字节数；语法解析保持增量。
- 空闲时无定时器；光标闪烁只在窗口激活时运行。
- M0 建立基线数据（冷启动、空闲内存、最小化后 CPU、10 MB 文本滚动、包体），之后每次发布对比，防止退化。
