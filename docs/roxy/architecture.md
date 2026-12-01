# 桌宠输入与本地 LLM 架构

## 目标

构建一个本地桌宠：监听全局键盘输入，对按键活动实时做出反应（参考 `docs/reference/BongoCat` 的按压反馈），并已接入本机 Ollama（`qwen3:0.6b`）说陪伴台词。

本文把“转移”定义为：将用户明确提交的内容，交给 LLM 模块处理。输入采集、文本转发、模型调用彼此分离，方便逐步实现和测试。

## 边界与约定

- 监听全局键盘：窗口不在前台、焦点在其他应用时也能收到按键，只上报「某个键按下 / 抬起」的边沿。
- 不回显用户的原始按键：字母只用于在引擎内部组合拼音，只有提交后的汉字才会交给模型；不读窗口标题、不读剪贴板。
- 拼音由内置引擎组合：字母进入组合态，空格 / 回车提交首选、数字键盲选同音词、Esc 取消、`-` / `=` 翻页；只提交汉字，没有中英文切换。**界面不显示候选条**——这是陪伴软件，选词界面只在引擎内部存在，打错了也没关系。引擎只读按键，不拦截、不回写、不把汉字注入到其他应用。
- 用户提交文字后停顿约 1.2 秒，把这段文字发给本机 Ollama，让洛琪希说一句 30 字以内的回应；回复带淡出，只显示在气泡里。
- 这些内容只存在进程内存里用于当场显示；不写日志、不落盘、不联网。
- LLM 默认连接本机模型服务；未经用户明确配置，不将内容发送到远程服务。
- 平台差异只放在 `src/keys/` 的适配层里，UI 只消费与平台无关的 `KeyEvent`。

## 三个模块

### 1. 全局键盘采集与桌宠显示

负责全局按键采集、桌宠窗口和可视反馈。

- 采集线程按平台使用原生事件源，分层方式与 BongoCat 的 platform input 一致：独立工作线程采集，归一化成 `KeyEvent { key, edge }` 后经 channel 交给界面线程，界面只在收到事件时重绘。
- 只上报按下 / 抬起边沿：自动重复的重复按下会被过滤，没有配对按下的抬起会被丢弃，避免按键在界面上卡住。
- 界面只保留立绘和一个对话气泡：没有统计面板、没有常驻文字；气泡只显示模型返回的台词（以及启动异常提示），没有回复时不出现，回复约 6 秒后淡出。
- 整体可以缩放：`Ctrl` + `=` / `-`（含小键盘加减）把窗口与立绘按 0.6–2.0 倍缩放，每档 0.1，`Ctrl` + `0` 复位；启动时可用 `ROXY_SCALE` 指定初始比例。缩放时窗口右下角保持原地，气泡也跟着缩放并略微下移。
- 窗口是透明、无边框、始终置顶的独立立绘视口（`with_transparent` + `with_decorations(false)` + `with_always_on_top`），首帧摆到主屏右下角：拖立绘可以移动窗口，右键或 Esc 退出。Windows 上首帧还会显式调用 `DwmEnableBlurBehindWindow`，让 DWM 按窗口 alpha 逐像素合成（eframe/glutin 建窗时这一步可能被丢掉，见 emilk/egui#4451）；该调用失败时退回不透明深色底，`ROXY_OPAQUE=1` 可强制不透明。
- 立绘用 `docs/roxy/roxy.png`，编译期内嵌进二进制；按 BongoCat 的 `HandSide` 思路，按键时朝对应一侧轻微倾斜并挤压回弹，静止后回正。动画只用纯 `Mesh` 变换，不需要 Live2D 或 GPU 模型资源。
- 采集失败（例如 Linux 不是 X11 会话、macOS 未授权辅助功能）必须把原因显示出来，不静默降级：当前用气泡展示错误文案。
- 中文显示依赖系统字体：egui 自带字体没有 CJK 字形，启动时按平台顺序探测可用中文字体（微软雅黑 / PingFang / Noto Sans CJK 等）挂成回退字体；可用 `ROXY_CJK_FONT` 与 `ROXY_CJK_FONT_INDEX` 覆盖，找不到时在终端给出提示。

平台实现：

| 平台 | 事件源 | 说明 |
|---|---|---|
| Windows 10+ | Raw Input（`RIDEV_INPUTSINK`）+ 隐藏消息窗口 | 与 BongoCat 相同的采集方式，窗口不在前台也能收键 |
| macOS 12+ | CGEventTap（`ListenOnly`，HID 层头部） | 需要辅助功能授权；只监听不拦截 |
| Linux | X11 XRecord（`libXtst`，运行时 dlopen） | 纯 Wayland 会话看不见原生 Wayland 客户端，需要 XWayland |

当前实现采用 **Rust + eframe/egui** 单窗口应用。输入法没有链接 librime 的 C++ 库，而是复用 librime 的词典数据，在 Rust 里实现了引擎的完整流程；librime FFI 仍可作为将来的替换后端。

#### 拼音输入法引擎

两层，互相独立：

| 模块 | 职责 |
|---|---|
| `src/ime.rs` | 输入法状态机：组合缓冲、候选分页、选词提交、用户词频学习 |
| `src/rime/` | 词典后端：解析 Rime 数据，按拼音返回 n-best 候选 |

按键映射（只在组合态生效）：

| 按键 | 行为 |
|---|---|
| `a`–`z` | 追加到组合；未组合时开始组合 |
| `1`–`9` | 选择当前页对应序号的候选 |
| 空格 / 回车 | 提交当前页第一条 |
| `-` / `=` | 上一页 / 下一页（每页 5 条，最多 4 页） |
| 退格 | 删除一个字母，删空即取消 |
| Esc | 取消组合 |
| 其他可打印字符 | 先提交当前候选，再追加该字符 |

只提交候选里的汉字；没有候选时这次组合被丢弃，不会把原始字母写进提交内容。

候选打分：

1. 用 `luna_pinyin.dict.yaml` 得到「汉字 → 读音」，用 `essay.txt` 的词频做 unigram 打分 `ln(词频) - ln(总词频)`。
2. 在「拼音序列 → 词」的词图上做 beam search（每个位置保留 24 条切分假设），得到整句的前 N 种切分，而不是唯一结果。
3. 每个读音下保留最多 8 个同音词，这样「ni」能列出 你 / 泥 / 拟……
4. 输入没切完时（如 `nih`）返回「最长可切分前缀 + 剩余字母」，`nih` → `你h`。
5. 词典里 `0%` 的冷僻读音会被丢弃；繁体词条经 OpenCC 转换表（`hanconv` crate）统一成简体，并在转换后去重。
6. 用户每选过一次某个词，同一组合下该候选加 `2 + ln(1+次数)` 分，下次自动提前；学习结果只存在内存里。

词典默认编译期内嵌（`assets/rime`），因此 exe 复制到任何目录都能直接出候选。运行时仍按 `ROXY_RIME_DATA` → 可执行文件附近 → 工作目录的顺序查找外部数据（`data/rime` 或 `docs/reference/librime-master/data/minimal`），找到就优先使用，便于替换词典；都没有时退回内置数据。

### 2. 文本转移与请求编排

作为 UI 与 LLM 之间唯一的数据通道，负责明确何时、以什么内容发起请求。

当前实现放在 `src/app.rs` 的 `maybe_ask_llm`：只有用户用空格 / 回车 / 数字**主动提交**过文字，且停顿超过 1.2 秒、内容与上次请求不同，才会把 `Ime::committed()` 里这段文字交给模型；按键序列和未提交的组合态永远不会离开进程。

Rust 接口边界：

```rust
struct UserMessage {
    request_id: String,
    text: String,
}

enum AssistantEvent {
    Started { request_id: String },
    Delta { request_id: String, text: String },
    Completed { request_id: String },
    Failed { request_id: String, message: String },
}
```

未来接口只传递用户明确提交的内容，不传递按键、窗口标题、焦点应用或其他进程输入。错误必须显示给用户，不要静默地伪装成成功回复。

> 当前 `src/llm.rs` 用的是等价的 `Event { Started, Delta, Done, Failed }`，没有 `request_id`：同一时刻只允许一个请求，新的输入在请求进行中被丢弃。

### 3. 本地 LLM 接入

`src/llm.rs` 负责构造提示词、调用本机 Ollama 并流式读回回复。

- 接口：`POST /api/chat`，`stream: true`，逐行读 NDJSON，把 `message.content` 增量经 channel 交给界面；界面线程只做 `try_recv`，不阻塞。
- 默认模型 `qwen3:0.6b`，默认地址 `http://127.0.0.1:11434`；用 `ROXY_MODEL`、`ROXY_OLLAMA_URL` 覆盖，`ROXY_LLM=0` 完全关闭。
- 请求参数带 `think: false`（qwen3 默认会先输出思考过程），`num_predict: 48`，`temperature: 0.8`。
- 人设提示词与 [persona-roxy.md](./persona-roxy.md) 第 7 节一致：中文、一句、不超过 30 字、不提 AI/模型。
- 触发时机：输入停顿 1.2 秒且提交文字与上次不同；同一段文字不重复请求，请求进行中丢弃新输入。
- 只发送用户已提交的文字，不发送按键序列、窗口标题或剪贴板；服务默认限定在本机回环地址。
- 失败（连不上、超时、状态码异常）会把原因显示在气泡里，不静默伪装成正常回复。

## 数据流

```text
全局键盘（任意窗口、任意焦点，边沿去重）
  ▼
平台适配层（Windows Raw Input / macOS CGEventTap / Linux XRecord）
  ▼ KeyEvent { key, edge }
channel ──▶ 界面线程 ──▶ 立绘按压反馈 + 停顿计时
                          ├─▶ 输入法引擎 ──▶ 组合 / 候选 / 提交（只读按键，不拦截）
                          └─▶ 提交文字 ──▶ Ollama（本机回环）──▶ 气泡台词
```

## 建议的项目目录

MVP 使用一个 Rust 应用 crate，按职责拆模块；当模块有独立测试或复用需求时再拆成 workspace crate。

```text
roxytype/
├── Cargo.toml
├── src/
│   ├── main.rs                 # 应用入口
│   ├── app.rs                  # 应用状态与界面装配
│   ├── fonts.rs                # 中文回退字体装载
│   ├── app/
│   │   ├── activity.rs         # 最后一次按键时间，用来判断是否停下
│   │   ├── avatar.rs           # 立绘解码、按压 / 倾斜动画、拖拽与退出
│   │   └── pet.rs              # 立绘 + 对话气泡装配
│   ├── ime.rs                  # 输入法引擎：组合、候选分页、提交、学习
│   ├── llm.rs                  # 本机 Ollama 接入：提示词、流式回复
│   ├── rime/
│   │   ├── mod.rs              # 候选入口、Rime 数据查找
│   │   └── lexicon.rs          # 词典 / 词频解析与 beam search 候选
│   └── keys/
│       ├── mod.rs              # Listener / Emitter / 状态
│       ├── key.rs              # 与平台无关的 Key / Edge / KeyEvent
│       ├── windows.rs          # Raw Input 适配层
│       ├── linux.rs            # X11 XRecord 适配层
│       └── macos.rs            # CGEventTap 适配层
├── assets/                     # 后续加入桌宠图片、动画等资源
└── docs/
    └── roxy/
        ├── architecture.md
        └── persona-roxy.md
```

后续再加设置界面、历史记录与记忆时，再新增 `router/` 和 `config.rs`，避免当前版本携带尚未使用的抽象。

## MVP 实施顺序

1. 完成全局键盘监听与按键即时反馈。
2. 复用 librime 的 `luna_pinyin` / `essay.txt` 实现拼音输入法引擎：组合、n-best 候选、翻页选词、提交与用户词频学习。
3. 接入本机 Ollama（`qwen3:0.6b`），按提交的文字流式生成一句陪伴台词。
4. 加入设置与人设开关；最后再考虑历史记录、记忆等额外功能。

## 跨平台 debug 构建

`.github/workflows/build.yml` 在 Linux、Windows 和 macOS runner 上分别执行原生 debug 构建，并上传对应可执行文件。Windows runner 使用 MSVC 工具链；macOS 使用 runner 自带架构，因此不依赖 Linux 上的 MinGW 或 Apple SDK。

本机原生构建命令：

```sh
cargo build --locked
```

CI 构建产物：

| 平台 | 产物 |
|---|---|
| Linux x64 | `roxy-desktop` |
| Windows x64 | `roxy-desktop.exe` |
| macOS runner 原生架构 | `roxy-desktop` |

该工作流验证各平台可编译，不代替在 Windows 10、Linux 桌面环境和 macOS 上的实际运行测试。

## 验收标准

- 桌宠窗口不在前台时，在其他应用里按键，立绘仍实时做出按压反馈。
- 按住不放不会产生连续的重复按下；松开后按键从「按住的键」里消失。
- 不采集窗口标题或剪贴板，也不回显原始按键；已提交的汉字只在进程内用于请求模型。
- 拼音词典随二进制分发，输入 `nihao` 再用空格提交得到 `你好`；`woxianzaiyaopinyinzhuanwenzi` 的首选是 `我现在要拼音转文字`；没有候选的字母组合不会提交。
- 界面不出现候选条；数字键仍可在引擎内部盲选同音词，选过的词下次排到前面，Esc 取消不产生提交。
- `Ctrl` + `=` / `-` 让立绘与窗口整体缩放，`Ctrl` + `0` 恢复 1.0 倍；气泡文字随比例变化。
- 气泡只显示模型台词：停顿 1.2 秒后出现在气泡里；`ROXY_LLM=0` 时不发任何请求，气泡不出现。
- 模型连不上或超时，气泡显示可读原因，而不是伪装成正常回复。
- 采集失败时界面给出可读原因（权限或环境限制），而不是一片空白。
- 不写文件、不落盘；只向本机回环地址发起请求；引擎不拦截按键，也不会把汉字注入到其他应用。
