# 架构设计

## 1. 设计原则

1. **内核 / 外壳分离**：所有与 UI 无关的逻辑（文本处理、会话、设置、文件 IO）放在不依赖 gpui 的 crate 里，用纯单元测试覆盖；UI 层只做事件转发和绘制。换成另一个 Rust UI 框架时，换壳不换芯。
2. **编辑器控件是外购件**：把 GPUI Kit 的编辑器包装成适配器（取 / 设选区、替换文本、订阅变更、焦点），业务代码不直接依赖其内部类型。
3. **一切文本操作可链式**：算子输入「选中的文本」，输出「新文本 + 新选区」或一条可展示的结果，所以连续操作不丢选区。
4. **草稿是第一等公民**：持久化优先，保存为文件只是附加能力。
5. **零后台活动**：无操作时什么都不做；无遥测；更新检查只在用户点「关于」页按钮时请求一次，不自动检查。

## 2. 分层

```text
┌──────────────────────────────────────────────────────────────┐
│ 外壳层 Shell（GPUI Kit）—— 只做事件转发与绘制                 │
│  窗口/标签栏 │ Editor 适配器 │ Markdown 预览 │ 菜单/命令面板 │ 状态信息 │ 托盘 │
└───────────────┬──────────────────────────────▲───────────────┘
                │ 取/设选区、替换文本            │ 内容变更事件
┌───────────────▼──────────────────────────────┴───────────────┐
│ 内核层 Core（纯 Rust，无 UI 依赖，可单测）                     │
│  textops 算子注册表 │ editing 行命令 │ session 会话/草稿模型 │ settings │
│  store 数据目录 │ fileio │ instance 单实例 │ i18n（zh-CN / en-US 词条）│
│  search 查找替换 │ md_image 图片地址 │ math 公式排版 │ mermaid 图表排版   │
└───────────────┬──────────────────────────────▲───────────────┘
                │ 变更后防抖、后台线程落盘        │ 启动时同步读取
┌───────────────▼──────────────────────────────┴───────────────┐
│ 本机磁盘：notelet.lock · notelet.port · session.json · drafts/<id>.txt · settings.json · crash.log · 用户另存的文件 │
└──────────────────────────────────────────────────────────────┘
```

## 3. Crate 划分

```text
notelet/
├── crates/
│   ├── core/                 # 无 UI 依赖
│   │   ├── textops/          # 文本处理算子注册表 + 各算子
│   │   ├── editing.rs        # IDE 行命令：注释、移动 / 复制 / 删除行、选中下一个、括号匹配
│   │   ├── session.rs        # Tab / Session 模型与序列化
│   │   ├── settings.rs       # 设置模型
│   │   ├── store.rs          # 数据目录：会话、草稿、设置的读写，实例锁
│   │   ├── fileio.rs         # 原子写、读取、换行符
│   │   ├── instance.rs       # 单实例：本机端口 + 令牌，把再次启动的请求交给已有实例
│   │   ├── search.rs         # 查找替换：普通 / 扩展 / 正则，匹配与替换展开都是纯函数
│   │   ├── md_image.rs       # Markdown 图片地址解析：本地、相对、file://、data:，网络图片暂不加载
│   │   ├── imgcache.rs       # 网络图片：下载（ureq，只收真正是图片的响应）、磁盘缓存、按大小与天数清理
│   │   ├── math.rs           # 公式：latex-rust 把 LaTeX 转成 SVG（内嵌 STIX Two Math）
│   │   ├── mermaid.rs        # Mermaid：merman 完整引擎（只带流程图与时序图）转成 SVG，暗色按主题色编主题
│   │   ├── large.rs / diff.rs / markdown.rs
│   │   ├── i18n.rs           # 词条加载与查找
│   │   └── locales/          # zh-CN.json、en-US.json
│   ├── shell/                # GPUI Kit 适配层
│   │   ├── editor.rs         # 封装编辑器：选区读写、替换、变更事件、焦点、行命令、括号高亮
│   │   ├── mdview.rs         # Markdown 预览，按需创建；缩放、图片来源、插件接入
│   │   ├── imgcache.rs       # 网络图片：下载（ureq，只收真正是图片的响应）、磁盘缓存、按大小与天数清理
│   │   ├── math.rs           # 公式插件：行内 $…$ 与块 $$…$$，按公式缓存
│   │   └── mermaid.rs        # Mermaid 插件：```mermaid 代码块，按源码与配色缓存
│   └── app/
│       ├── main.rs           # 启动流程：数据目录、单实例、读会话、开窗口
│       ├── keymap.rs         # 可改键的命令表，按设置重建键位表
│       ├── tray.rs           # Windows 托盘图标与菜单
│       ├── window_ops.rs     # 置顶、摆放窗口（Win32）
│       └── workbench/        # 主视图：标题栏与标签、工具栏、状态信息、菜单、命令面板、设置页、查找替换、历史、结果浮窗、窗口材质、缩放、对比、预览、小窗、关闭询问
├── vendor/gpui_platform_windows/  # 打了空闲唤醒补丁的 gpui Windows 平台层（[patch.crates-io]）
├── scripts/                  # 验证脚本，如 idle-wakeups.ps1
└── Cargo.toml                # workspace
```

- 依赖方向只能是 `app → shell → core`，`core` 不依赖任何 UI crate。
- **只有编辑器（Editor）和 Markdown 预览（TextView）必须经 `shell`**。`app` 可以直接用 gpui-kit 的窗口、标签、菜单、按钮等通用组件。
- 适配器先写成具体类型，不预先抽象成 trait；等真有第二种实现时再抽。

## 4. 关键数据模型

### 4.1 会话与标签

```rust
struct Session {
    version: u32,                 // 格式版本；v0.1 前格式变了直接改，不写迁移
    tabs: Vec<Tab>,
    active: Option<TabId>,        // 活动标签的 id，不用下标，重排与关闭时不会错位
    recently_closed: Vec<ClosedTab>,
    recent_files: Vec<RecentFile>,  // 打开过的文件，最多 100 条，按路径去重
    favorites: Vec<FavoriteFile>,   // 收藏的文件，不受 100 条上限与「清空历史」影响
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
    preview: PreviewMode,         // Markdown：编辑 / 分屏 / 仅预览
    line_ending: LineEnding,      // 草稿另存为文件时用的换行符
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
    closed_at: DateTime<Utc>,     // 超过保留天数（closed_draft_days，默认 7）后清理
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

`main` → 获取实例锁 `notelet.lock`，在 `127.0.0.1` 的随机端口上监听，端口与随机令牌写进 `notelet.port` → 同步读取 `session.json`（只有元数据，很小）→ 同步读取活动标签的 `drafts/<id>.txt` → 创建窗口，填充活动标签的内容与光标 → 聚焦 → 进入事件循环 → 其余标签的正文在后台读取，或在切换到该标签时读取。首帧之前不做任何网络请求和多余的磁盘 IO。

- 实例锁已被占用（单实例，`notelet-core::instance`）：读 `notelet.port`，带上令牌把命令行里要打开的文件发给已有实例，由它唤起窗口并打开文件，自己不加载、不写会话就退出；连不上时提示「Notelet 已在运行」后退出。始终只有一个进程写草稿；目前是单窗口，以后做多窗口也在这个进程里开。
- 恢复时的不一致：`session.json` 引用的草稿文件不存在 → 跳过该标签并记录日志；`drafts/` 下有未被引用的文件 → 恢复为新标签，宁多勿丢。
- `recently_closed` 中超过保留天数的条目连同草稿文件一起删除：启动、关闭标签、改保留天数时各检查一次，不设定时器；打开着的标签不受影响。保留天数为 0 表示永久保留。

**(b) 选中 → 处理 → 保持选中（核心流程）**

右键菜单 / 快捷键 / 命令面板触发 → 读取当前选区（无选区时按 `scope` 取当前行或整篇）→ `apply` → 按输出类型处理：

- `Replace`：写回输入范围，重新选中 `selection`（加上输入范围的起点换算为文档偏移），撤销栈合并为一步；
- `Insert`：插入光标处并选中；
- `Report`：在浮层展示，不改文本，可一键复制；
- `NewTab`：新建草稿标签。

这样「URL 解码 → JSON 格式化 → 查时间戳」只需要粘贴一次。

多光标时：每个选区独立执行一次，从文档末尾往前写回以保持偏移有效，全部写回合并为一次撤销；`Report` 只取主选区。

「程序化替换某个范围并合并为一步撤销」依赖编辑器控件的能力，GPUI Kit 文档中尚未确认对应的公开 API，列入 M0 验证门。

**(c) 自动保存**

编辑器变更 → 500 ms 防抖 → 取有改动标签的文本快照 → 在后台线程原子写入 `drafts/<id>.txt`，然后原子写入 `session.json` → UI 线程不等待磁盘。光标、滚动等视图状态变化只写 `session.json`。关闭窗口前同步落盘。`persist_drafts` 关闭时不写正文，退出即丢弃。

**(d) Markdown 预览**

段落内的单个换行按硬换行显示，不要求行尾两个空格：预览前在这些行尾补两个空格（`notelet-core::markdown`，围栏代码块内不动），并记下补的位置，滚动同步与任务框点击时把偏移换算回原文。分屏时两边双向同步滚动：以顶层块（段落、标题、列表、表格、代码块）为锚点，顶部是同一块，块内按滚过的比例对齐，所以滚动是连续的。编辑器的位置用带小数的行号表示；预览的滚动由 TextView 自己处理、不发通知，在预览每次重绘时比对列表的滚动位置。程序触发的滚动不再回传，避免两边互相拉扯。在预览里点任务框，改写原文里的 `[ ]` / `[x]`，光标不动。

Markdown 标签有三种显示方式：编辑、分屏、仅预览（`PreviewMode`，存在标签的 `preview` 字段）。切换入口：状态信息里的三态按钮（只对 Markdown 标签显示）、`Ctrl` + `Shift` + `V` 循环切换、「视图 → Markdown 预览」、命令面板。预览用 gpui-kit 的 `TextView`，经 `notelet-shell` 的 `MarkdownPreview` 适配，原生渲染 GFM。

预览的扩展都走 gpui-kit 的 `MarkdownPlugin`，不换渲染器，也不用 WebView：

- **图片**：`TextView::image_source` 把文档里的地址交给 `notelet_core::md_image::resolve_image`。相对路径按当前文件所在目录解析（草稿没有目录，相对路径显示为破图），支持 `file://`、绝对路径与内嵌 `data:`；网络图片现在不加载。
- **网络图片**：默认关闭，Settings.network_images 打开后才会联网。预览（shell::netimg）遇到 http(s) 图片时先查磁盘缓存，没有就在后台线程下载（最多 4 个并发，每个地址每次运行只试一次），下载好之前显示替代文字，完成后通过通道让预览重绘。缓存与清理在 
otelet_core::imgcache，本次运行第一次写缓存前清理一次，没有定时器。
- **数学公式**：`$…$` 与 `$$…$$` 由 `latex-rust` 排成 SVG，颜色取周围文字的颜色，字号跟随周围文字，所以随主题与缩放变化；按（公式、字号、颜色）缓存，写错的公式显示原文。
- **Mermaid**：围栏语言为 `mermaid` 的代码块在解析阶段（后台）由 `merman` 排成 SVG（完整引擎，只带流程图与时序图两种），其它图种或语法错误不接管，照常显示代码块。解析阶段用浅色默认配色；暗色主题下第一次显示时用主题色编出 merman 主题再渲染一遍（一张图不到 1 ms），按源码与配色缓存。
- **缩放**：编辑区缩放的比例也交给预览：给预览容器设正文字号，标题、列表、表格按正文字号等比，公式与图表按同一比例缩放，代码块字号由主题的等宽字号决定。

预览只为活动标签创建，切回编辑或切走标签即释放；编辑器变更后 300 ms 防抖重新解析。只显示预览时焦点放在预览上，键盘输入不会落到看不见的编辑器里。大文件模式下不提供预览。

状态信息里的换行符可以点开选 LF / CRLF，保存时生效；文件标签默认是文件原有的，草稿默认 LF。

标签的语言可以在状态信息里点语言名、「视图 → 选择语言…」或命令面板里改，语法高亮随之切换；改成 Markdown 后才能预览。

**(e) 大文件**

总长度 > 5 MB，或任意一行 > 256 KB（如压缩的 JSON）时，自动以大文件模式打开：关闭 tree-sitter 语法高亮与软换行，并给出提示。依据是 M0 实测：大文本的内存主要花在语法高亮上（见 [M0 验证报告](./archive/m0-report.md)）。判定在 `notelet-core::large`。 大文件模式仍用 gpui-kit 编辑器。原版的换行层即使不换行也给每行建一条记录（每行约 95 字节，132 万行约 125 MB）；v0.7 起 `vendor/gpui-base` 的补丁让不换行时只保留 rope，同一文件进程内存从约 200 MB 降到约 50 MB（说明见 `vendor/README.md`）。GB 级文件仍要整份读进内存，那需要自写 mmap 控件，不做。

**(f) Diff**

右键点另一个标签选「与当前标签对比」，或命令面板选「与其它标签对比…」再挑一个标签 → 以被选标签为原版、当前标签为新版，用 `similar` 算行级差异，生成统一格式补丁（`notelet-core::diff`）→ 交给 gpui-kit 的只读 Diff 视图展示，代替编辑器显示，默认并排、可切换统一视图 → 可导出补丁到新草稿标签。对比是一次性快照，不随编辑更新，切换标签即关闭；内容相同时只给出提示。

**(k) 窗口外框与菜单**

系统标题栏隐藏，标题栏自绘（gpui-kit `TitleBar`，`app::workbench::chrome`）：左起菜单按钮、标签、新建标签按钮、可拖动的空白、小窗按钮、主题按钮、窗口按钮。整条标题栏是拖动区，可点的部分各自 `occlude()` 挡住拖动区；空白处可拖动窗口、双击最大化。标题栏的内容放在绝对定位的一层里，标签再多也不会把窗口按钮挤出窗口。

标签条是自绘的：活动标签用编辑区的底色、上方圆角、两侧外翻圆角，与下方连成一片；其余标签透明，之间用细竖线分隔，悬停时显出淡底色。放不下时横向滚动，右端出现下拉按钮列出全部标签。可以拖动排序，中键关闭；双击重命名或关闭（设置里选，默认重命名）。打开设置页时标签条最后多一个「设置」标签。

动效（`app::workbench::motion`）：新标签从零宽展开并淡入，切换标签时新旧活动背景交叉淡入淡出，悬停背景淡入淡出。动画只在过渡期间出帧；设置里打开「减少动效」时全部关闭。

菜单只定义一份（`app::workbench::menus`），生成两处入口：菜单按钮弹出的菜单，以及菜单栏（gpui-kit `AppMenuBar`，读 `cx.set_menus`）。菜单栏默认折叠，单独按一下 `Alt` 临时展开，`Esc` 或点别处收起；「视图 → 菜单栏」可常驻展开。被快捷键处理掉的 `Alt` 组合键、把窗口带到前台时 gpui 模拟的 `Alt` 都不算单独按下。勾选项与「最近关闭」随状态变化，变化后重新安装菜单。

macOS 上只用系统菜单栏（与 Zed、VS Code 一致）：标题栏不放菜单按钮，左侧由 `TitleBar` 给红绿灯留位，`Option` 键不展开菜单栏，设置页与命令面板里没有「菜单栏」开关。菜单按 macOS 习惯排：应用菜单（关于、设置…、服务、隐藏 Notelet / 隐藏其他 / 全部显示、退出 Notelet）、文件、编辑、视图、工具、窗口（最小化、缩放）、帮助；剪切、复制、粘贴、全选走系统命令，系统的打开 / 保存对话框里也能用。`⌘Q`、`⌘H`、`⌥⌘H`、`⌘M` 是固定快捷键，不进设置页的可改键列表。菜单项右侧的快捷键由系统按键位表显示。

工具栏默认显示，前面是打开 / 保存、撤销 / 重做、查找 / 替换，后面是 JSON 格式化、对比、自动换行、显示空白符和命令面板；按钮提示里带快捷键。状态信息浮在编辑区右下角：光标位置与选区（点开转到行）、Markdown 预览切换、语言、换行符、编码、缩放比例（点开是带拖动条的浮窗）；消息（如「已保存」）浮在左下角，5 秒后自动消失。三者的显示开关都在「视图」菜单，写回 `settings.json`（`show_toolbar`、`show_menu_bar`、`show_status_bar`）。

标签名不取正文：草稿显示「未命名 N」，文件标签显示文件名，右键「重命名…」或双击可以起名字，留空恢复默认。文件标签的名字只是 Notelet 里的别名，不改磁盘上的文件名。标签名左侧按语言显示图标（`notelet-core::language`）。悬停提示两行：标签名，以及文件的完整路径（有未保存修改时注明）或「草稿」。标签右键菜单还有关闭、关闭其他、关闭右侧、与当前标签对比、复制文件路径、打开所在目录；草稿也能复制路径和打开目录（指向草稿文件）。

关闭窗口（`close_action`）：默认弹窗询问「退出」还是「隐藏到托盘」，可勾选「记住我的选择」写回设置；也可以在设置里直接选。隐藏后托盘图标（`app::tray`，Windows 的 `Shell_NotifyIconW`）单击显示窗口，右键菜单有显示、新建标签、退出。托盘图标按需创建，创建失败时改为最小化。最小化照常留在任务栏。

小窗（`Ctrl` + `Shift` + `M`，`app::workbench::mini`）：同一个窗口缩成 360×440 的便签，放在原窗口右上角附近，默认置顶，只显示当前标签和一条小标题栏（标签名、置顶开关、退出小窗、关闭）。退出时恢复原来的位置与大小（包括最大化），小窗状态不跨重启保留。不开新窗口。
编辑区右键菜单是系统原生菜单（gpui-kit `NativeMenu`，跟随亮暗主题）：剪切、复制、粘贴、全选，然后是按分类的算子子菜单；没有选区时，剪切、复制与只处理选区的算子置灰；Windows 上菜单项右侧显示快捷键。不放 gpui-kit 默认菜单里的「转到定义」等 LSP 项。

macOS 上关闭窗口的「隐藏到托盘」换成「保留在程序坞」（隐藏应用，点程序坞图标恢复），不做菜单栏图标。不经过「退出」命令的退出（程序坞菜单、注销、关机）由 `on_app_quit` 先写盘。小窗在 macOS 上用 NSWindow 的浮动层级置顶、`setFrame` 摆放；左侧仍有红绿灯，小窗标题栏不放自己的关闭按钮。

**(j) 命令面板**

`Ctrl` + `Shift` + `P` 或 `F1` 打开，列出常用命令、视图开关与按分类分组的全部算子，输入即过滤；算子的英文 id 也作为搜索关键词。面板在对话框里，焦点不在主视图内，所以确认后先关闭对话框、把焦点还给编辑器，再派发条目的 Action，和菜单、快捷键走同一条路径。右键菜单用同样的分类做子菜单。

**(g) 打开与保存文件**

打开：读取字节 → 判断编码（BOM、合法 UTF-8，否则按 GBK；也可手动指定，见 `fileio::decode_as`）→ 解码为 UTF-8 并记录原编码与原换行符 → 编辑器内统一用 `\n`。保存：按记录的换行符与编码还原后原子写入，不悄悄改掉用户文件的换行符与编码；文本里有目标编码表示不了的字符时拒绝保存，不做替换。文件写入成功后删除该标签的草稿；文件标签未保存的修改照常写进草稿，重启后不丢。入口：快捷键、拖入窗口、命令行参数。

**(h) 设置**

`Ctrl` + `,`（macOS 上 `⌘` + `,`）打开设置页（`app::workbench::settings_page`，gpui-kit `Settings`）：覆盖编辑区显示，标签栏最后出现一个「设置」标签，和对比视图一样不进会话；切到别的标签后设置标签还在，点它回来，`Esc`、`Ctrl` + `W` 或标签上的关闭按钮关掉它。左侧分页：通用（界面语言、关闭窗口时、双击标签；系统集成里是资源管理器右键菜单）、外观（主题、界面字体、编辑器字体、字号；布局里是工具栏 / 菜单栏 / 状态信息、减少动效）、编辑器（自动换行、显示空白符、制表符宽度、滚轮缩放）、草稿与存储（保存草稿、自动保存延迟、最近关闭保留天数、数据目录）、快捷键（可改，见下文）、关于。改动立即生效并写回 `settings.json`，文件仍是唯一的数据源；页头的「以 JSON 编辑」把它作为文件标签打开，保存后重新加载。界面语言重启后生效；制表符宽度对之后打开的标签生效；`line_height` 不在设置页出现，编辑器的行高由 gpui-kit 固定为字号的 1.5 倍。关闭「保存草稿」时立即删除已写盘的草稿，之后只写会话元数据，退出即丢弃。解析失败时取默认值，原文件保留，由用户修正。

设置页随主视图每次重绘重建，字段读构建时拷贝的设置快照；字段的写回调只拿得到 `App`，推迟到当前事件处理完，再经窗口句柄更新主视图，避免重入。

资源管理器右键菜单（`app::explorer_menu`，仅 Windows）：设置页「通用 → 系统集成」里添加或删除，写 `HKCU\Software\Classes\*\shell\Notelet`（菜单文字用添加时的界面语言，命令是 `"程序路径" "%1"`），不需要管理员权限。打开设置页时读一次注册表，按命令里的程序路径判断：没有、已添加，或指向别处（便携版挪过位置，提示重新添加）。在 Explorer 里选多个文件时每个文件启动一次程序，由单实例交给已有窗口打开。Windows 11 的新右键菜单只列 MSIX 打包应用注册的项，所以这一项在「显示更多选项」里。

文件关联（`app::file_assoc`，Windows）：同一组里一项，说明里列出已关联的扩展名；「选择文件类型…」打开弹窗（`workbench::file_assoc_dialog`），按类别分组勾选（只列文本类，见 `GROUPS`），点「确定」才一次写入，取消勾选即撤销；以注册表为准、不另存设置。写在 `HKCU`：所有扩展名共用 ProgID `Notelet.File`（命令同上），挂在 `.<扩展名>\OpenWithProgids` 下；`Software\Notelet\Capabilities` 加 `RegisteredApplications` 向「默认应用」登记，写完发 `SHCNE_ASSOCCHANGED`。不写 `UserChoice`（有哈希保护），「设为默认…」打开 `ms-settings:defaultapps?registeredAppUser=Notelet` 让用户确认。macOS：文件类型在 `.app` 的 Info.plist（`scripts/bundle-macos.sh`）里声明，`LSHandlerRank` 为 `Alternate`，只出现在「打开方式」里；系统发来的打开文件事件（`on_open_urls`，`file://` 地址经 `instance::path_from_file_url` 换成路径）走和其它实例请求同一条通道。

**(i) 快捷键**

`Ctrl` 在 macOS 上换成 `⌘`，设置页与提示里的快捷键按 macOS 习惯写成 `⇧⌘P` 这样的符号。下表是默认快捷键，可以在设置页的「快捷键」里改：点击快捷键后按下新的按键，Esc 取消；要带 `Ctrl`、`Alt` 或 `⌘`，功能键可以单独用。改过的命令标「已修改」，可以单独或全部恢复默认；和别的命令用了同一个按键时提示冲突。

改动写进 `settings.json` 的 `shortcuts`：命令 id → gpui 写法的按键（如 `"new_tab": "ctrl-alt-n"`），空字符串表示不绑定，没列出的命令用默认值。命令表在 `app::keymap::COMMANDS`。gpui 的键位表只能整体清空，所以第一次安装时先存下 gpui-kit 注册的绑定，之后每次改动都清空重建：gpui-kit 的绑定（去掉被改过的命令，如撤销、查找）在前，本应用的绑定在后。写法无效或不认识的 id 用默认值，并在状态信息里提示。

| 快捷键 | 动作 |
| --- | --- |
| `Ctrl` + `T` | 新建标签 |
| `Ctrl` + `W` | 关闭标签（进入「最近关闭」，不确认；清空了的未命名草稿直接丢弃；同一个文件在「最近关闭」里只留一条，带修改的优先） |
| `Ctrl` + `Shift` + `T` | 重新打开最近关闭的标签 |
| `Ctrl` + `Tab` / `Ctrl` + `Shift` + `Tab` | 下一个 / 上一个标签 |
| `Ctrl` + `O` | 打开文件 |
| `Ctrl` + `S` / `Ctrl` + `Shift` + `S` | 保存 / 另存为 |
| `Ctrl` + `,` | 打开设置页 |
| `Ctrl` + `Shift` + `P` / `F1` | 命令面板 |
| `Ctrl` + `Shift` + `V` | Markdown：编辑 → 分屏 → 仅预览 循环切换 |
| `Ctrl` + `Shift` + `M` | 进入 / 退出小窗 |
| `Ctrl` + `=` / `Ctrl` + `-` / `Ctrl` + `0` | 放大 / 缩小 / 重置编辑区字体；按住 `Ctrl` 滚动滚轮也能缩放（设置里可关） |
| `Ctrl` + `G` | 转到行（macOS 上也是 `Ctrl`，与 VS Code 一致） |
| `Ctrl` + `Z` / `Ctrl` + `Y` | 撤销 / 重做（gpui-kit 默认键位） |
| `Ctrl` + `F` / `Ctrl` + `H` | 查找 / 替换（gpui-kit 默认键位） |
| `Ctrl` + `/` | 切换行注释 |
| `Alt` + `↑` / `↓` | 上移 / 下移行 |
| `Shift` + `Alt` + `↑` / `↓` | 向上 / 向下复制行（加光标改用 `Ctrl` + `Alt` + `↑` / `↓`） |
| `Ctrl` + `Shift` + `K` | 删除行 |
| `Ctrl` + `D` / `Ctrl` + `Shift` + `L` | 选中下一个 / 全部相同内容 |

缩放（`app::workbench::zoom`）只改编辑区的等宽字体，50%–300%，每档 10%，只在本次运行有效，不写回设置；改设置里的字号时按当前比例重新换算。滚轮缩放是铺在编辑器上的一层，在捕获阶段拦下按住主修饰键的滚轮，预览照常滚动。

行命令（`notelet-core::editing`）只改光标所在的行及其上下各一行，作为一次替换写回，多光标时撤销也是一步。光标在括号旁时高亮配对的括号，只在光标前后 64 KB 内查找。

## 6. 性能与内存要点

- 启动路径不等待：先出窗口，再补齐非活动标签与非必要内容。
- 预览视图按需创建、及时销毁；算子只在触发时读取选区文本，不随按键复制整篇文本。
- 自动保存的序列化与写盘在后台线程完成，`fsync` 不阻塞 UI。
- 撤销栈限制步数和总字节数；语法解析保持增量。
- 空闲时无定时器；光标停止操作 10 秒后停闪，窗口失去焦点时常亮；动画只在过渡期间出帧。
- gpui-pre 的 Windows 平台层打了补丁（`vendor/gpui_platform_windows`）：没有帧需求时出帧线程休眠。用 `scripts/idle-wakeups.ps1` 测，激活、最小化、失去焦点三种状态下空闲唤醒都在每秒 3 次以内、CPU 为 0。
- M0 建立基线数据（冷启动、空闲内存、最小化后 CPU、10 MB 文本滚动、包体），之后每次发布对比，防止退化。
