//! 其他平台：不做任何采集，直接把限制告诉界面。

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use super::{KeyEvent, Status};

pub(super) fn run(
    _sender: Sender<KeyEvent>,
    _status: Arc<Mutex<Status>>,
    _wake: Box<dyn Fn() + Send>,
) -> Result<(), &'static str> {
    Err("当前平台暂不支持全局键盘监听")
}
