# X 推文

> 主推文约 230 字符权重(X 会把 CJK 字符按 2 计权),发布前建议在 X 编辑器里再确认一次。

## 主推文(直接发)

```text
洛琪希桌宠:Rust + egui 单窗口。
· 类 BongoCat 的全局按键反馈(Windows/macOS/Linux 原生事件源)
· 不链 librime:用 Rime 的 luna_pinyin + essay 数据,Rust 自研 unigram + beam search 拼音引擎
· 提交中文,本机 Ollama 流式回一句台词
词典内嵌,exe 拖到哪都能用
github.com/Caiooooo/roxytype #Rust #开源
```

## 可选补充(接在自己的推文下)

**2/4**

```text
输入采集:Windows Raw Input(RIDEV_INPUTSINK)+ 隐藏消息窗口,macOS CGEventTap(ListenOnly),Linux X11 XRecord。只上报按下/抬起边沿并去重;透明窗口用 DWM 逐像素 alpha 合成。不拦截、不回写。
```

**3/4**

```text
拼音引擎:词频取 ln(freq) − ln(total),在音节词图上做 beam search(每个位置 24 条假设、每个读音 8 个同音词);候选先转简体再去重;用户选过的词加 2 + ln(1+count) 分。约 4MB 词典用 include_str! 编进二进制。
```

**4/4**

```text
隐私边界:只把已提交的汉字发给 127.0.0.1 的 Ollama;不读窗口标题/剪贴板,不写日志/文件。界面不显示候选条与原始按键,只显示模型台词。Wayland 需要 XWayland,macOS 需要辅助功能授权。
```

## 配图

主推文建议按顺序附上同目录的两张实拍:

1. `image.png` — 输入「你是谁」,气泡回「我就是洛琪希,水系魔术师。」
2. `image copy.png` — 输入「好累啊」,气泡回「我懂你这么累了,你帮我看看吧。」

建议把第一张作为首图,信息量最高;第二张放在后面补充「情绪回应」的场景。

Alt text:

```text
洛琪希桌宠贴在编辑器窗口旁,头顶气泡写着「我就是洛琪希,水系魔术师。」
```

```text
洛琪希桌宠在代码编辑器旁,气泡写着「我懂你这么累了,你帮我看看吧。」
```

## 发布小建议

- 正文已包含项目地址,X 会把链接计为 23 个字符,不会超长;
- 标签控制在 `#Rust #开源`,不要再堆技术标签;
- 如果录屏,8–12 秒足够:在其他应用里打字 → 桌宠倾斜回弹 → 气泡出现台词;
- 补充推文可配 `docs/roxy/architecture.md` 的数据流或 `src/rime/lexicon.rs` 的 beam search 代码截图。
