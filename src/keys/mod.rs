//! 全局键盘监听。
//!
//! 结构参考 `docs/reference/BongoCat` 的 platform input 分层：平台适配层在独立线程里
//! 用原生事件源采集按键（Windows Raw Input、Linux X11 XRecord、macOS CGEventTap），
//! 只把「某个键按下 / 抬起」的边沿归一化成 [`KeyEvent`]，通过 channel 交给界面线程。
//!
//! 边界：
//! - 不重建用户的文本，也不读窗口标题、剪贴板或其他进程内容；
//! - 不写日志、不落盘、不联网；
//! - 采集失败时返回稳定的错误描述，由界面展示，不静默假装成功。

use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

mod key;

pub use key::{Edge, HandSide, Key, KeyEvent, NamedKey};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as platform;

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
mod unsupported;
#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
use unsupported as platform;

/// 监听线程的状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Starting,
    Running,
    Stopped,
    Failed(&'static str),
}

/// 全局键盘监听句柄。持有事件接收端和监听状态。
pub struct Listener {
    events: Receiver<KeyEvent>,
    status: Arc<Mutex<Status>>,
}

impl Listener {
    /// 启动监听线程。`wake` 会在每次上报按键时被调用，用来唤醒界面重绘。
    pub fn start(wake: impl Fn() + Send + 'static) -> Self {
        let (sender, events) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::Starting));
        let worker_status = Arc::clone(&status);

        let spawned = thread::Builder::new()
            .name("roxy-global-keys".to_owned())
            .spawn(move || {
                let outcome = platform::run(sender, Arc::clone(&worker_status), Box::new(wake));
                let final_status = match outcome {
                    Ok(()) => Status::Stopped,
                    Err(reason) => Status::Failed(reason),
                };
                *lock(&worker_status) = final_status;
            });

        if spawned.is_err() {
            *lock(&status) = Status::Failed("无法启动监听线程");
        }

        Self { events, status }
    }

    /// 取出当前所有待处理事件。
    pub fn poll(&self) -> Vec<KeyEvent> {
        self.events.try_iter().collect()
    }

    /// 当前监听状态。
    pub fn status(&self) -> Status {
        *lock(&self.status)
    }
}

/// 平台适配层共用的出站通道：过滤自动重复，保证边沿成对。
pub(super) struct Emitter {
    sender: Sender<KeyEvent>,
    wake: Box<dyn Fn() + Send>,
    pressed: HashSet<Key>,
}

impl Emitter {
    pub(super) fn new(sender: Sender<KeyEvent>, wake: Box<dyn Fn() + Send>) -> Self {
        Self {
            sender,
            wake,
            pressed: HashSet::new(),
        }
    }

    /// 只上报真实边沿。
    ///
    /// 按住不放时系统会持续重复「按下」，若原样上报，界面会误以为一直在敲；
    /// 没有对应按下的「抬起」也会被丢弃，避免按键在界面上永久卡住。
    pub(super) fn emit(&mut self, key: Key, edge: Edge) {
        let changed = match edge {
            Edge::Down => self.pressed.insert(key),
            Edge::Up => self.pressed.remove(&key),
        };
        if !changed {
            return;
        }
        if self.sender.send(KeyEvent { key, edge }).is_ok() {
            (self.wake)();
        }
    }
}

fn lock(status: &Mutex<Status>) -> std::sync::MutexGuard<'_, Status> {
    status
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 平台适配层入口。成功完成初始化后必须把状态置为 [`Status::Running`]。
pub(super) type RunFn =
    fn(Sender<KeyEvent>, Arc<Mutex<Status>>, Box<dyn Fn() + Send>) -> Result<(), &'static str>;

/// 编译期固定各平台入口签名，避免适配层之间悄悄漂移。
const _: RunFn = platform::run;
