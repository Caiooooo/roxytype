//! 虚拟形象：把 `docs/roxy/roxy.png` 立绘贴在窗口里，对按键做出反应。
//!
//! BongoCat 的做法是给每个物理键绑 `HandSide`，按键时切换左右手图层；这里只有一张
//! 立绘，所以把同样的信息转成二维变换：按下时朝那一侧轻微倾斜 + 挤压回弹，
//! 松手后缓慢回到站姿。全部是纯 `Mesh` 绘制，不依赖任何模型或 GPU 侧状态。

use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, Mesh, Pos2, Shape, Vec2};

use crate::keys::{Edge, HandSide, KeyEvent};

/// 立绘随二进制发布，运行时不依赖工作目录。
const AVATAR_PNG: &[u8] = include_bytes!("../../docs/roxy/roxy.png");
/// 一次按压后冲击的衰减速度。
const BOUNCE_DECAY: f32 = 6.0;
/// 倾斜回正的缓动速度。
const LEAN_EASE: f32 = 9.0;
/// 最大倾斜角（弧度），约 3°。
const MAX_ROTATION: f32 = 0.055;
/// 静止多久之后开始回正。
const LEAN_RELEASE: Duration = Duration::from_millis(900);

pub struct Avatar {
    texture: Option<egui::TextureHandle>,
    /// 图片原始像素尺寸。
    size: Vec2,
    /// 0..1 的按压冲击。
    bounce: f32,
    /// -1..1 的当前倾斜，负数向左。
    lean: f32,
    lean_target: f32,
    last_tick: Option<Instant>,
}

impl Default for Avatar {
    fn default() -> Self {
        Self {
            texture: None,
            size: Vec2::ZERO,
            bounce: 0.0,
            lean: 0.0,
            lean_target: 0.0,
            last_tick: None,
        }
    }
}

impl Avatar {
    /// 收到按键时更新冲击和倾斜目标。
    pub fn react(&mut self, events: &[KeyEvent]) {
        for event in events {
            if event.edge != Edge::Down {
                continue;
            }
            self.bounce = 1.0;
            if let Some(hand) = event.key.hand() {
                self.lean_target = match hand {
                    HandSide::Left => -1.0,
                    HandSide::Right => 1.0,
                };
            }
        }
    }

    /// 按经过的真实时间推进动画。`idle` 是距离上次按键的时长。
    pub fn tick(&mut self, now: Instant, idle: Option<Duration>) {
        let delta = self
            .last_tick
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32())
            .min(0.1);
        self.last_tick = Some(now);
        if delta <= 0.0 {
            return;
        }

        if idle.is_some_and(|idle| idle >= LEAN_RELEASE) {
            self.lean_target = 0.0;
        }
        self.bounce *= (-BOUNCE_DECAY * delta).exp();
        self.lean += (self.lean_target - self.lean) * (1.0 - (-LEAN_EASE * delta).exp());
    }

    /// 是否还在动：界面据此决定重绘频率。
    pub fn is_animating(&self) -> bool {
        self.bounce > 0.02 || (self.lean_target - self.lean).abs() > 0.01
    }

    /// 在 `height` 高的区域里居中画出立绘，宽度吃满可用宽度。
    pub fn show(&mut self, ui: &mut egui::Ui, height: f32) {
        let Some(texture) = self.ensure_texture(ui.ctx()) else {
            ui.weak("立绘加载失败");
            return;
        };

        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        // 无边框窗口没有标题栏：拖立绘移动窗口，右键退出。
        if response.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if response.secondary_clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        response.on_hover_cursor(egui::CursorIcon::Grab);

        let painter = ui.painter_at(rect);
        let size = self.size;
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }

        // 等比缩放，留出一点边距。
        let scale = ((rect.width() * 0.86) / size.x).min((rect.height() * 0.94) / size.y);
        let full = size * scale;
        let center = rect.center();

        // 挤压拉伸：按得越重，横向越宽、纵向越扁。
        let stretch = 1.0 + 0.05 * self.bounce;
        let squash = 1.0 - 0.06 * self.bounce;
        let half = Vec2::new(full.x * 0.5 * stretch, full.y * 0.5 * squash);
        let lift = full.y * 0.02 * self.bounce;
        let rotation = self.lean * MAX_ROTATION;

        // 脚下的影子：起跳时变大变淡。
        painter.add(Shape::ellipse_filled(
            Pos2::new(center.x, center.y + half.y * 0.98),
            Vec2::new(
                half.x * (0.46 + 0.06 * self.bounce),
                full.y * (0.035 - 0.01 * self.bounce),
            ),
            Color32::from_black_alpha((60.0 - 28.0 * self.bounce) as u8),
        ));

        let (sin, cos) = rotation.sin_cos();
        let corners = [
            (-1.0, -1.0, 0.0, 0.0),
            (1.0, -1.0, 1.0, 0.0),
            (1.0, 1.0, 1.0, 1.0),
            (-1.0, 1.0, 0.0, 1.0),
        ];
        let mut mesh = Mesh::with_texture(texture.id());
        for (x, y, u, v) in corners {
            let local = Vec2::new(x * half.x, y * half.y);
            let rotated = Vec2::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: Pos2::new(center.x + rotated.x, center.y + rotated.y - lift),
                uv: Pos2::new(u, v),
                color: Color32::WHITE,
            });
        }
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        painter.add(Shape::mesh(mesh));
    }

    fn ensure_texture(&mut self, context: &egui::Context) -> Option<egui::TextureHandle> {
        if self.texture.is_none() {
            let (image, size) = decode_png(AVATAR_PNG)?;
            self.size = Vec2::new(size[0] as f32, size[1] as f32);
            self.texture =
                Some(context.load_texture("roxy-avatar", image, egui::TextureOptions::LINEAR));
        }
        self.texture.clone()
    }
}

fn decode_png(bytes: &[u8]) -> Option<(egui::ColorImage, [usize; 2])> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    // 统一成 8 位、带 alpha 的输出，免得分支处理位深和调色板。
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;

    let size = [info.width as usize, info.height as usize];
    let data = &buffer[..info.buffer_size()];
    let image = match info.color_type {
        png::ColorType::Rgba => egui::ColorImage::from_rgba_unmultiplied(size, data),
        png::ColorType::Rgb => {
            let mut rgba = Vec::with_capacity(size[0] * size[1] * 4);
            for pixel in data.chunks_exact(3) {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
            egui::ColorImage::from_rgba_unmultiplied(size, &rgba)
        }
        _ => return None,
    };
    Some((image, size))
}

#[cfg(test)]
mod tests {
    use super::{AVATAR_PNG, Avatar, decode_png};
    use crate::keys::{Edge, HandSide, Key, KeyEvent};
    use std::time::{Duration, Instant};

    #[test]
    fn decodes_the_bundled_illustration() {
        let (image, size) = decode_png(AVATAR_PNG).expect("立绘应能解码");
        assert!(size[0] > 0 && size[1] > 0);
        assert_eq!(image.size, size);
        // 立绘应当带透明背景，而不是整块不透明。
        assert!(image.pixels.iter().any(|pixel| pixel.a() == 0));
    }

    #[test]
    fn renders_one_textured_quad_inside_the_layout() {
        let context = eframe::egui::Context::default();
        let mut avatar = Avatar::default();
        let output = context.run(Default::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                avatar.show(ui, 240.0);
            });
        });

        let meshes = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                eframe::egui::Shape::Mesh(mesh) => Some(mesh.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(meshes.len(), 1, "立绘应当是一个带贴图的网格");
        let mesh = &meshes[0];
        assert_eq!(mesh.vertices.len(), 4);
        assert!(
            mesh.vertices
                .iter()
                .all(|vertex| vertex.pos.x.is_finite() && vertex.pos.y.is_finite())
        );
    }

    #[test]
    fn leans_toward_the_pressing_hand_and_settles() {
        let start = Instant::now();
        let mut avatar = Avatar::default();
        avatar.react(&[KeyEvent {
            key: Key::Char('a'),
            edge: Edge::Down,
        }]);
        assert_eq!(avatar.lean_target, -1.0);
        assert!(avatar.is_animating());

        avatar.tick(start, Some(Duration::ZERO));
        avatar.tick(
            start + Duration::from_millis(500),
            Some(Duration::from_millis(500)),
        );
        assert!(avatar.lean < 0.0);

        // 静止足够久之后回正。
        avatar.tick(start + Duration::from_secs(3), Some(Duration::from_secs(3)));
        assert_eq!(avatar.lean_target, 0.0);

        avatar.react(&[KeyEvent {
            key: Key::Char('l'),
            edge: Edge::Down,
        }]);
        assert_eq!(avatar.lean_target, 1.0);
        assert_eq!(Key::Char('l').hand(), Some(HandSide::Right));
    }
}
