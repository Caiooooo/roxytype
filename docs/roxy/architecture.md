# 桌宠输入与本地 LLM 架构

## 目标

构建一个本地桌宠：监听全局键盘输入，对按键活动实时做出反应（参考 `docs/reference/BongoCat` 的按压反馈）。当前阶段先不接入 Rime 或 LLM。

本文把“转移”定义为：将用户明确提交的内容，交给 LLM 模块处理。输入采集、文本转发、模型调用彼此分离，方便逐步实现和测试。

## 边界与约定

- 监听全局键盘：窗口不在前台、焦点在其他应用时也能收到按键，只上报「某个键按下 / 抬起」的边沿。
- 气泡里回显最近输入的一小段文字（最多 120 字符，气泡消失即清空），按 Shift / CapsLock 还原大小写、退格同步删除；不做 IME 组合、不读窗口标题、不读剪贴板、不还原输入法候选。
- 这些内容只存在进程内存里用于当场显示；不写日志、不落盘、不联网。
- LLM 默认连接本机模型服务；未经用户明确配置，不将内容发送到远程服务。
- 平台差异只放在 `src/keys/` 的适配层里，UI 只消费与平台无关的 `KeyEvent`。

## 三个模块

### 1. 全局键盘采集与桌宠显示

负责全局按键采集、桌宠窗口和可视反馈。

- 采集线程按平台使用原生事件源，分层方式与 BongoCat 的 platform input 一致：独立工作线程采集，归一化成 `KeyEvent { key, edge }` 后经 channel 交给界面线程，界面只在收到事件时重绘。
- 只上报按下 / 抬起边沿：自动重复的重复按下会被过滤，没有配对按下的抬起会被丢弃，避免按键在界面上卡住。
- 界面只保留立绘和一个对话气泡：没有统计面板、没有常驻文字；气泡只在读到键盘输入后出现，约 3 秒后自动淡出。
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

当前实现采用 **Rust + eframe/egui** 单窗口应用。Rime 输入法兼容性、以及「原样回显用户输入的文本」属于后续步骤，不在本阶段假设或实现。

### 2. 文本转移与请求编排

作为 UI 与 LLM 之间唯一的数据通道，负责明确何时、以什么内容发起请求。

处理顺序：

当前阶段未实现文本转移。后续模块完成后，才在用户明确提交时将文本交给 LLM。

建议的 Rust 接口边界：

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

### 3. 本地 LLM 接入

负责构造提示词、调用本地推理服务和输出流式回复。

- MVP 可通过 HTTP 调用本机运行的 Ollama 或 llama.cpp 服务；先选定一种服务实现，其他服务以后再按需适配。
- 使用异步请求，避免阻塞桌宠窗口线程。
- 支持流式回复；收到文本片段后逐步更新对话气泡。
- 将模型名称、服务地址和超时时间放在配置中；默认地址限定为本机回环地址。
- 人设提示词从 [persona-roxy.md](./persona-roxy.md) 维护，组装时限制上下文长度。
- 服务不可用、超时或返回错误时，展示可理解的错误状态，并允许重试或停止。

## 数据流

```text
全局键盘（任意窗口、任意焦点，边沿去重）
  ▼
平台适配层（Windows Raw Input / macOS CGEventTap / Linux XRecord）
  ▼ KeyEvent { key, edge }
channel ──▶ 界面线程 ──▶ 按键状态、输入速度与洛琪希反应
```

## 建议的项目目录

MVP 使用一个 Rust 应用 crate，按职责拆模块；当模块有独立测试或复用需求时再拆成 workspace crate。

```text
listenCharter/
├── Cargo.toml
├── src/
│   ├── main.rs                 # 应用入口
│   ├── app.rs                  # 应用状态与界面装配
│   ├── fonts.rs                # 中文回退字体装载
│   ├── app/
│   │   ├── activity.rs         # 按键活动状态、气泡时机与人设反应
│   │   ├── avatar.rs           # 立绘解码、按压 / 倾斜动画、拖拽与退出
│   │   └── pet.rs              # 立绘 + 对话气泡装配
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

后续接入转移与模型模块时，再新增 `router/`、`llm/` 和 `config.rs`，避免当前输入回显 MVP 携带尚未使用的抽象。

## MVP 实施顺序

1. 完成全局键盘监听与按键即时反馈。
2. 单独验证目标 Windows 环境下的 Rime 组合态、候选选择和提交行为。
3. 实现文本转移模块，以 mock 回复验证提交、错误和取消流程。
4. 接入本机模型服务，增加流式回复、超时和停止生成。
5. 加入人设提示词与设置；最后再考虑历史记录、记忆等额外功能。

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

- 桌宠窗口不在前台时，在其他应用里按键，界面仍实时显示按键与计数。
- 按住不放不会产生连续的重复按下；松开后按键从「按住的键」里消失。
- 不重建文本：界面不显示用户输入的完整字符串，也不采集窗口标题或剪贴板。
- 采集失败时界面给出可读原因（权限或环境限制），而不是一片空白。
- 当前阶段不调用模型、不写入文件或网络。
