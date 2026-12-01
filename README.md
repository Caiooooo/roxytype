# RoxyType · 洛琪希键盘桌宠

[![Rust](<https://img.shields.io/badge/Rust-edition%202024-B7410E.svg?logo=rust&logoColor=white>)](#技术架构)
[![egui](<https://img.shields.io/badge/UI-eframe%20%2F%20egui%200.31-1F6FEB.svg>)](#技术架构)
[![Windows 10+](https://img.shields.io/badge/Windows-10%2B-0078D6.svg)](#平台说明)
[![macOS 12+](https://img.shields.io/badge/macOS-12%2B-111111.svg)](#平台说明)
[![Linux](<https://img.shields.io/badge/Linux-X11%20%2F%20XWayland-FCC624.svg>)](#平台说明)
[![LLM](<https://img.shields.io/badge/LLM-Local%20Ollama%20qwen3%3A0.6b-10B981.svg>)](#本地-llm可选)

一只住在桌面右下角的洛琪希（Roxy Migurdia）。它全局监听键盘,对每一次敲击做出类 BongoCat 的按压与倾斜反馈;内置一个用 Rust 实现的拼音引擎,把提交的中文交给本机 Ollama,再回一句只属于你的台词。

**不链接 librime 的 C++ 库,不显示候选条,不回显原始按键,不读窗口标题与剪贴板。** 拼音词典编译期内嵌,exe 复制到任何目录都能直接用。

<p align="center">
  <img src="./docs/roxy/roxy.png" width="360" alt="Roxy desktop pet illustration" />
</p>

## 实际效果

| 输入「你是谁」 | 输入「好累啊」 |
| :------------: | :------------: |
|                |                |

---

## 1. 这是什么

RoxyType 是一个 **Rust + eframe/egui** 的单窗口桌面宠物,原生支持 **Windows 10+ / macOS 12+ / Linux（X11 或 XWayland）**:

- **按键即时反馈**:窗口不在前台也能收到全局按键,立绘会朝按键所在的一侧倾斜并挤压回弹;
- **Rime 数据驱动的拼音引擎**:读取 `luna_pinyin.dict.yaml` 与 `essay.txt`,在 Rust 里完成音节切分、n-best 候选、简繁转换与用户词频学习;
- **本机 LLM 陪伴**:提交文字后停顿 1.2 秒,交给本机 Ollama 流式生成一句 30 字以内的台词;
- **隐私优先**:只把「已提交的汉字」发往本机回环地址,不写日志、不落盘、不访问外部网络;
- **可移动的二进制**:约 12 MB 的 exe 内含约 4 MB 词典数据,复制到桌面或 U 盘目录即可运行。

---

## 2. 设计取舍

| 取舍点                 | 常见做法                       | 本项目                                                                             |
| :--------------------- | :----------------------------- | :--------------------------------------------------------------------------------- |
| **输入法运行时** | 链接 librime 的 C++ 库或做 FFI | 只复用 Rime 的纯文本词典数据,在 Rust 内实现「音节图 + unigram 打分 + beam search」 |
| **词典分发**     | 运行时从安装目录或用户目录读取 | `include_str!` 编译期内嵌,运行时不依赖工作目录与安装位置                         |
| **界面表达**     | 候选条、preedit、按键回显      | 界面不显示候选与原始字母,只显示模型返回的台词;选词在引擎内部完成                   |
| **隐私边界**     | 云端 LLM、全量按键上报         | 只发送已提交文字到 `127.0.0.1`,不读标题/剪贴板,不写文件                          |
| **按键采集**     | 键盘钩子拦截并改写输入         | 原生事件源只监听边沿,不拦截、不回写、不向其他应用注入汉字                          |
| **动画方案**     | Live2D / 骨骼 / GPU 着色器     | 单张 PNG + 纯 `Mesh` 变换,零模型资源,低占用                                      |

---

## 3. 核心能力

- **全局键盘监听**
  - Windows:`Raw Input` + 隐藏消息窗口 + `RIDEV_INPUTSINK`;
  - macOS:`CGEventTap`(`ListenOnly`),需要辅助功能授权;
  - Linux:`X11 XRecord`(`libXtst` 运行时 dlopen),纯 Wayland 会话需要 XWayland。
- **类 BongoCat 的按键反馈**:平台层把原生输入归一化成 `KeyEvent { key, edge }`;`Emitter` 过滤自动重复、丢弃无配对按下的抬起;立绘按 `HandSide` 倾斜并做挤压回弹。
- **纯 Rust 拼音引擎**:解析词典得到「汉字 → 读音」,用 `essay.txt` 词频做 unigram 打分 `ln(词频) − ln(总词频)`,在词图上做 beam search,返回多候选而不是唯一解。
- **同音词与简繁处理**:每个读音保留多个同音词;`0%` 冷僻读音被丢弃;繁体候选经 OpenCC 转换表统一成简体后再去重。
- **用户词频学习**:选过的词在同一组合下加 `2 + ln(1 + 次数)` 分,下次自动提前;学习只存在内存里。
- **透明无边框置顶窗口**:Windows 上通过 DWM 逐像素 alpha 合成;失败时退回不透明深色底,绝不假装透明成功。
- **整体缩放**:`Ctrl` + `=` / `-` 在 0.6–2.0 倍之间缩放,`Ctrl` + `0` 复位;缩放时窗口右下角保持原地。
- **可执行文件图标与托盘**:Windows 资源段内嵌 `assets/roxy.ico`,资源管理器与系统托盘直接显示洛琪希;默认不占任务栏按钮。
- **托盘交互(Windows)**:启动后默认显示在屏幕右下角,同时在通知区域(任务栏右下角的「^」)挂一个图标。左键图标显示 / 收起立绘,右键菜单可显示、隐藏或退出;设置 `ROXY_START_HIDDEN=1` 可改为启动时只留托盘图标。
- **开机启动(Windows)**:首次运行会写入当前用户的启动项(HKCU 的 Run),无需管理员权限;托盘右键菜单里的「开机启动」可随时勾选 / 取消,关掉后不会自动加回。
- **失败可见**:字体、键盘监听、模型连接出错都会在气泡里给出可读原因,不静默降级。

---

## 4. 技术架构

```mermaid
flowchart LR
    K[全局键盘] --> P[平台适配层<br/>Raw Input / CGEventTap / XRecord]
    P -->|"KeyEvent { key, edge }"| UI[egui 界面线程]
    UI --> AV[立绘动画<br/>倾斜 / 挤压回弹]
    UI --> IME[拼音引擎<br/>组合 / 候选 / 提交]
    IME -->|提交的汉字| LLM[本机 Ollama<br/>qwen3:0.6b]
    LLM -->|流式台词| BUB[气泡]
```

```text
按键边沿 ──▶ 平台适配层去重 ──▶ channel ──▶ 界面线程
                                            ├─▶ 立绘按压 / 倾斜
                                            └─▶ 拼音组合 ──▶ 提交汉字 ──▶ 本机 Ollama ──▶ 气泡
```

- **`src/keys/`**:与平台无关的 `Key` / `Edge` / `KeyEvent`,以及 Windows / macOS / Linux 三套适配层。
- **`src/ime.rs`**:输入法状态机——组合缓冲、候选分页、选词提交、词频学习。
- **`src/rime/`**:词典后端——解析 Rime 数据,构建词图并返回 n-best 候选。
- **`src/llm.rs`**:本机 Ollama 客户端——构造提示词、流式读取 NDJSON、整理台词。
- **`src/app/`**:应用状态、立绘动画、气泡装配与缩放。

更完整的设计记录见 [docs/roxy/architecture.md](./docs/roxy/architecture.md) 与博客长文 [docs/blog/roxytype-rust-desktop-pet.md](./docs/blog/roxytype-rust-desktop-pet.md)。

---

## 5. 快速开始

### 环境要求

- **Rust stable**(项目使用 edition 2024,建议 Rust 1.85+);
- Linux 构建需要 GUI 相关开发包:

  ```bash
  sudo apt-get install -y \
    libgl1-mesa-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
    libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev pkg-config
  ```
- **可选**:本机安装 [Ollama](https://ollama.com/) 并拉取 `qwen3:0.6b`,用于生成陪伴台词。

### 构建与运行

```bash
git clone https://github.com/Caiooooo/roxytype.git
cd roxytype
cargo build --release
```

```bash
cargo run --release

# 或直接运行产物
./target/release/roxy-desktop          # macOS / Linux
.\target\release\roxy-desktop.exe      # Windows
```

Windows 上可以把 `roxy-desktop.exe` 单独复制到桌面或任意目录:拼音词典、立绘与字体探测逻辑都不依赖仓库路径。

### 本地 LLM(可选)

```bash
ollama pull qwen3:0.6b
ollama serve
```

应用默认请求 `http://127.0.0.1:11434/api/chat`,模型 `qwen3:0.6b`。没有启动 Ollama 时,拼音与立绘动画仍然工作,只是气泡不会出现台词;连接失败的原因会显示在气泡里。

### 平台说明

| 平台            | 运行要求                                                   |
| :-------------- | :--------------------------------------------------------- |
| Windows 10 / 11 | 无额外依赖;Raw Input 采集,透明窗口走 DWM 逐像素合成        |
| macOS 12+       | 首次运行需在「系统设置 → 隐私与安全性 → 辅助功能」中授权 |
| Linux           | X11 或 XWayland 会话;需要 `libXtst`(通常随桌面环境提供)  |

---

## 6. 使用说明

### 键盘

| 输入           | 行为                                 |
| :------------- | :----------------------------------- |
| `a`–`z`   | 开始或继续拼音组合                   |
| `1`–`9`   | 盲选当前页对应候选                   |
| 空格 / 回车    | 提交当前页第一条                     |
| `-` / `=`  | 上一页 / 下一页(每页 5 条,最多 4 页) |
| 退格           | 删除一个字母,删空即取消组合          |
| `Esc`        | 取消组合;窗口有焦点时同时退出        |
| 其他可打印字符 | 先提交当前候选,再追加该字符          |

只提交候选里的文本;完全组不出候选的字母组合会被丢弃。候选条不显示,选词只在引擎内部进行。

### 缩放与窗口

| 操作                     | 行为                               |
| :----------------------- | :--------------------------------- |
| `Ctrl` + `=` / `-` | 放大 / 缩小,每档 0.1,范围 0.6–2.0 |
| `Ctrl` + `0`         | 恢复 1.0 倍                        |
| 拖动立绘                 | 移动窗口                           |
| 左键托盘图标             | 显示 / 收起立绘                    |
| 右键托盘图标             | 菜单:显示、隐藏、开机启动(默认开启)、退出 |
| 右键 / `Esc`           | 退出                               |

> 托盘相关操作仅在 Windows 上可用。

### 环境变量

| 变量                    | 默认值                     | 作用                          |
| :---------------------- | :------------------------- | :---------------------------- |
| `ROXY_LLM=0`          | 未设置                     | 完全关闭模型接入              |
| `ROXY_MODEL`          | `qwen3:0.6b`             | Ollama 模型名                 |
| `ROXY_OLLAMA_URL`     | `http://127.0.0.1:11434` | 模型服务地址                  |
| `ROXY_RIME_DATA`      | 未设置                     | 指定外部词典目录,覆盖内置数据 |
| `ROXY_SCALE`          | `1.0`                    | 启动时的缩放比例(0.6–2.0)    |
| `ROXY_START_HIDDEN=1` | 未设置                   | 启动时收进托盘,不显示立绘    |
| `ROXY_OPAQUE=1`       | 未设置                     | 强制不透明窗口                |
| `ROXY_CJK_FONT`       | 自动探测                   | 指定中文字体文件              |
| `ROXY_CJK_FONT_INDEX` | `0`                      | 字体集合中的字面序号          |

---

## 7. 项目结构

```text
roxytype/
├── Cargo.toml                    # 依赖与包信息
├── build.rs                      # Windows 图标资源编译
├── assets/
│   ├── roxy.ico                  # Windows 可执行文件图标
│   └── rime/                     # 编译期内嵌的 Rime 数据(含上游 LICENSE)
│       ├── luna_pinyin.dict.yaml
│       └── essay.txt
├── docs/
│   ├── blog/                     # 设计长文
│   ├── roxy/                     # 架构文档、人设与立绘
│   └── input.md                  # 输入样例
├── src/
│   ├── main.rs                   # 入口与窗口选项
│   ├── app.rs                    # 状态装配、缩放、气泡内容选择
│   ├── app/
│   │   ├── activity.rs           # 最后按键时间
│   │   ├── avatar.rs             # 立绘解码与 Mesh 动画
│   │   └── pet.rs                # 立绘与气泡绘制
│   ├── fonts.rs                  # 中文字体探测
│   ├── ime.rs                    # 输入法状态机
│   ├── llm.rs                    # 本机 Ollama 流式客户端
│   ├── rime/
│   │   ├── mod.rs                # 数据查找与候选入口
│   │   └── lexicon.rs            # 词图解析与 beam search
│   ├── keys/                     # 跨平台键盘监听
│   └── window.rs                 # Windows DWM 透明合成
└── .github/workflows/build.yml   # 三平台 debug 构建
```

---

## 8. 测试与 CI

```bash
cargo test
```

当前测试覆盖按键归一化、词图打分、候选排序、同音词、`0%` 读音过滤、输入法分页与学习、气泡内容选择、缩放步进与钳制、立绘解码等。`cargo test` 显示 31 项通过,2 项被忽略(需要本机 Ollama 与 librime 外部数据)。

`.github/workflows/build.yml` 在 `ubuntu-latest`、`windows-latest`、`macos-latest` 上分别执行 `cargo build --locked`,并上传对应产物。它验证三平台可编译,不代替实机运行测试。

---

## 9. 已知限制

- **Wayland**:纯 Wayland 原生窗口里的按键不可见,需要 XWayland;这是 X11 XRecord 的边界。
- **macOS 权限**:没有辅助功能授权时无法采集全局按键,应用会在气泡里直接说明原因。
- **尚未持久化**:用户词频与缩放比例只存在内存中;缩放可用 `ROXY_SCALE` 指定启动值。
- **没有设置界面**:模型地址、字体、词典目录等通过环境变量配置。
- **未完成音节**:组合尚未切完时,候选会保留剩余字母(例如 `nih` → `你h`),便于半途提交;完全无候选时不会提交。
- **中文优先**:没有中英文切换;标点会先提交当前候选再追加。

---

## 10. 许可、致谢与同人声明

- **代码许可**:本仓库目前尚未附带独立的代码 `LICENSE`;在补充前,如需复制、修改或再分发代码,请先联系作者。
- **拼音数据**:`assets/rime/luna_pinyin.dict.yaml` 与 `essay.txt` 来自 librime 的最小数据集,版权归 RIME Developers 所有,按 BSD-3-Clause 许可分发,完整文本见 [`assets/rime/LICENSE`](./assets/rime/LICENSE)。
- **架构参考**:全局按键采集与「平台 input 分层」参考了 BongoCat 的设计;BongoCat 与 librime 均为其各自作者的作品。
- **同人声明**:角色「洛琪希·米格路迪亚(Roxy Migurdia)」及相关设定源自《无职转生～到了异世界就拿出真本事～》,知识产权归原作者及版权方所有。本项目仅用于个人学习、桌面美化与同人交流,禁止商业用途;如有侵权请联系删除相关素材。
