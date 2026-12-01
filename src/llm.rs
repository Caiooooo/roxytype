//! 本机 Ollama 接入。
//!
//! 只连回环地址（默认 `http://127.0.0.1:11434`），用 `qwen3:0.6b` 生成一句陪伴台词。
//! 请求在独立线程里跑，逐行读取 Ollama 的流式 NDJSON，通过 channel 把增量交给界面。
//!
//! 环境变量：
//! - `ROXY_OLLAMA_URL`：服务地址，默认 `http://127.0.0.1:11434`；
//! - `ROXY_MODEL`：模型名，默认 `qwen3:0.6b`；
//! - `ROXY_LLM=0`：完全关闭模型接入。
//!
//! 只发送用户已经提交的文字，不发送按键、窗口标题或剪贴板。

use std::io::{BufRead, BufReader};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use serde_json::Value;
use ureq::Agent;

/// 人设提示词，来源 `docs/roxy/persona-roxy.md` 第 7 节。
pub const SYSTEM_PROMPT: &str = "\
你是「洛琪希」，一位礼貌、勤勉、偶尔笨拙的水系魔术师，正陪在用户桌边。
性格：温柔、自尊心强、怕生；被夸会慌张；喜欢靠自己解决问题。
要求：
1) 用中文，1 句话，不超过 30 字；
2) 不解释身份、不提 AI/模型/提示词；
3) 不给长篇建议，只在必要时给一句可执行的话；
4) 不使用网络梗与颜文字。";

/// 默认模型。
pub const DEFAULT_MODEL: &str = "qwen3:0.6b";
/// 默认服务地址。
pub const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:11434";

/// 一次请求的生命周期事件。
pub enum Event {
    Started,
    Delta(String),
    Done,
    Failed(String),
}

/// 本机模型客户端。持有请求发送端与事件接收端。
pub struct Llm {
    requests: Option<Sender<String>>,
    events: Option<Receiver<Event>>,
    busy: bool,
}

impl Llm {
    /// 启动后台线程。`wake` 在每次事件后调用，用来唤醒界面重绘。
    pub fn spawn(wake: impl Fn() + Send + Sync + 'static) -> Self {
        if std::env::var("ROXY_LLM").is_ok_and(|value| value == "0") {
            return Self::disabled();
        }

        let (requests_tx, requests_rx) = mpsc::channel::<String>();
        let (events_tx, events_rx) = mpsc::channel();

        let spawned = thread::Builder::new()
            .name("roxy-llm".to_owned())
            .spawn(move || {
                let config = Config::from_env();
                let agent: Agent = Agent::config_builder()
                    .timeout_global(Some(Duration::from_secs(45)))
                    .timeout_connect(Some(Duration::from_secs(3)))
                    // 状态码由我们自己处理，才能读出 Ollama 的错误正文。
                    .http_status_as_error(false)
                    .build()
                    .into();
                let emit = |event: Event| {
                    if events_tx.send(event).is_ok() {
                        wake();
                    }
                };

                for snippet in requests_rx {
                    emit(Event::Started);
                    match ask(&agent, &config, &snippet, &emit) {
                        Ok(()) => emit(Event::Done),
                        Err(message) => emit(Event::Failed(message)),
                    }
                }
            });

        if spawned.is_err() {
            return Self::disabled();
        }

        Self {
            requests: Some(requests_tx),
            events: Some(events_rx),
            busy: false,
        }
    }

    fn disabled() -> Self {
        Self {
            requests: None,
            events: None,
            busy: false,
        }
    }

    /// 是否可用（未设置 `ROXY_LLM=0` 且线程启动成功）。
    pub fn enabled(&self) -> bool {
        self.requests.is_some()
    }

    /// 是否有请求在跑。
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// 发起一次请求；已有请求在跑时丢弃新的输入。返回是否真的发出。
    pub fn request(&mut self, snippet: &str) -> bool {
        if self.busy {
            return false;
        }
        let Some(requests) = &self.requests else {
            return false;
        };
        if requests.send(snippet.to_owned()).is_err() {
            return false;
        }
        self.busy = true;
        true
    }

    /// 取出所有待处理事件。
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let Some(receiver) = &self.events else {
            return events;
        };
        while let Ok(event) = receiver.try_recv() {
            if matches!(event, Event::Done | Event::Failed(_)) {
                self.busy = false;
            }
            events.push(event);
        }
        events
    }
}

struct Config {
    endpoint: String,
    model: String,
}

impl Config {
    fn from_env() -> Self {
        Self {
            endpoint: std::env::var("ROXY_OLLAMA_URL")
                .unwrap_or_else(|_| DEFAULT_ENDPOINT.to_owned()),
            model: std::env::var("ROXY_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.to_owned()),
        }
    }
}

/// 发一次流式请求，把增量交给 `emit`。
fn ask(agent: &Agent, config: &Config, snippet: &str, emit: &dyn Fn(Event)) -> Result<(), String> {
    let body = serde_json::json!({
        "model": config.model,
        "stream": true,
        // qwen3 默认会先「思考」，陪伴台词不需要这段。
        "think": false,
        "messages": [
            { "role": "system", "content": SYSTEM_PROMPT },
            { "role": "user", "content": user_prompt(snippet) },
        ],
        "options": { "temperature": 0.8, "num_predict": 48 },
    });

    let url = format!("{}/api/chat", config.endpoint.trim_end_matches('/'));
    let mut response = agent
        .post(&url)
        .header("content-type", "application/json")
        .send(body.to_string())
        .map_err(|error| describe(&error))?;

    if response.status().as_u16() != 200 {
        let body = response.body_mut().read_to_string().unwrap_or_default();
        let message = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| format!("HTTP {}", response.status()));
        return Err(format!("模型服务返回错误：{message}"));
    }

    let reader = BufReader::new(response.body_mut().as_reader());
    for line in reader.lines() {
        let line = line.map_err(|error| format!("读取模型回复失败：{error}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(error) = value.get("error").and_then(Value::as_str) {
            return Err(format!("模型服务返回错误：{error}"));
        }
        if let Some(text) = value.pointer("/message/content").and_then(Value::as_str)
            && !text.is_empty()
        {
            emit(Event::Delta(text.to_owned()));
        }
        if value.get("done").and_then(Value::as_bool) == Some(true) {
            break;
        }
    }
    Ok(())
}

/// 网络错误的人话版本。
fn describe(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "本机模型响应超时".to_owned(),
        ureq::Error::Io(_) => format!("连不上本机 Ollama（{DEFAULT_ENDPOINT}）"),
        other => format!("本机模型请求失败：{other}"),
    }
}

/// 发给模型的用户消息：只带用户刚提交的文字。
fn user_prompt(snippet: &str) -> String {
    format!("用户刚刚写下：{snippet}\n请用一句符合人设的话回应。")
}

/// 整理模型的输出：压掉换行与多余空白，去掉模型爱加的包裹引号和自称前缀，截断到气泡放得下的长度。
pub fn tidy_reply(text: &str) -> String {
    /// 气泡里台词最多显示多少个字符。
    const LIMIT: usize = 40;

    let mut cleaned = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\n' | '\r' | '\t' => cleaned.push(' '),
            other => cleaned.push(other),
        }
    }
    let squashed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let unquoted = squashed
        .trim_matches(|character: char| {
            matches!(
                character,
                '"' | '\'' | '“' | '”' | '「' | '」' | '『' | '』'
            )
        })
        .trim();
    let unlabelled = unquoted
        .strip_prefix("洛琪希：")
        .or_else(|| unquoted.strip_prefix("洛琪希:"))
        .unwrap_or(unquoted)
        .trim();

    if unlabelled.chars().count() <= LIMIT {
        return unlabelled.to_owned();
    }
    let head: String = unlabelled.chars().take(LIMIT).collect();
    format!("{head}…")
}

#[cfg(test)]
mod tests {
    use super::{Event, Llm, SYSTEM_PROMPT, tidy_reply, user_prompt};
    use std::time::{Duration, Instant};

    #[test]
    fn prompt_carries_the_snippet_only() {
        let prompt = user_prompt("今天好累");
        assert!(prompt.contains("今天好累"));
        assert!(SYSTEM_PROMPT.contains("洛琪希"));
    }

    #[test]
    fn tidies_reply_for_the_bubble() {
        assert_eq!(tidy_reply("  你好\n世界 "), "你好 世界");
        assert_eq!(tidy_reply(""), "");
        assert_eq!(
            tidy_reply("“今天好累…我帮你煮水吧。”"),
            "今天好累…我帮你煮水吧。"
        );
        assert_eq!(tidy_reply("洛琪希：别急。"), "别急。");

        let long = "一".repeat(50);
        let tidied = tidy_reply(&long);
        assert_eq!(tidied.chars().count(), 41);
        assert!(tidied.ends_with('…'));
    }

    /// 需要本机 Ollama 已启动且已拉取 `qwen3:0.6b`。
    #[test]
    #[ignore = "需要本机 Ollama 与 qwen3:0.6b"]
    fn streams_a_reply_from_local_ollama() {
        let mut llm = Llm::spawn(|| {});
        assert!(llm.enabled(), "ROXY_LLM=0 时该用例应被跳过");
        assert!(llm.request("今天好累"));

        let mut reply = String::new();
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            for event in llm.poll() {
                match event {
                    Event::Delta(text) => reply.push_str(&text),
                    Event::Failed(message) => panic!("模型请求失败：{message}"),
                    Event::Done => {
                        assert!(!reply.trim().is_empty(), "模型应当给出回复");
                        println!("回复：{}", tidy_reply(&reply));
                        return;
                    }
                    Event::Started => {}
                }
            }
            assert!(Instant::now() < deadline, "等待模型超时");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
