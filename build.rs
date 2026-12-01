//! 把 `assets/roxy.ico` 编进 Windows 可执行文件的资源段。
//!
//! 资源管理器、任务栏和 Alt+Tab 都会读这个图标;其他平台的构建脚本不处理资源。

fn main() {
    println!("cargo:rerun-if-changed=assets/roxy.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/roxy.ico");
    if let Err(error) = resource.compile() {
        panic!("编译 Windows 图标资源失败：{error}");
    }
}
