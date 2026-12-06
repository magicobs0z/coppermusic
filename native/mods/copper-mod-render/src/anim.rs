//! 动画系统：欠阻尼弹簧 + 线性补间，按 `AnimId` 持久化状态。
//!
//! 组件只允许用四类标准动效（appear / dismiss / press / value）与四个预设，
//! 不写死时长；颜色与进度条的线性过渡走 [`Animator::tween`]。

use std::collections::HashMap;

/// 动画标识。组件实例自行分配（常量 + 索引），重建组件不会丢状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AnimId(pub u64);

impl AnimId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 在同一个逻辑动画下再分出一个子槽（例如列表第 `index` 行）。
    pub const fn at(self, index: u64) -> Self {
        Self(self.0.wrapping_mul(1_000_003).wrapping_add(index))
    }
}

/// 弹簧预设：刚度与阻尼。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringPreset {
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringPreset {
    /// 默认：位置、尺寸、透明度。
    pub const SNAPPY: Self = Self {
        stiffness: 220.0,
        damping: 18.0,
    };
    /// 大面积淡入，无过冲。
    pub const GENTLE: Self = Self {
        stiffness: 120.0,
        damping: 20.0,
    };
    /// 出现 / 消失、开关滑块。
    pub const BOUNCY: Self = Self {
        stiffness: 260.0,
        damping: 12.0,
    };
    /// 按压回弹。
    pub const STIFF: Self = Self {
        stiffness: 400.0,
        damping: 30.0,
    };
}

/// 固定子步长：窗口卡顿后的宽 `dt` 不会让弹簧发散。
const SUBSTEP: f32 = 1.0 / 240.0;
const MAX_SUBSTEPS: f32 = 12.0;
const MAX_DT: f32 = 0.08;

/// 欠阻尼弹簧：`a = (target - value) * k - v * c`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    preset: SpringPreset,
}

impl Spring {
    pub fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            preset: SpringPreset::SNAPPY,
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn velocity(&self) -> f32 {
        self.velocity
    }

    pub fn set_target(&mut self, target: f32, preset: SpringPreset) {
        self.target = target;
        self.preset = preset;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn advance(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, MAX_DT);
        if dt <= 0.0 {
            return;
        }
        let steps = (dt / SUBSTEP).ceil().clamp(1.0, MAX_SUBSTEPS);
        let step = dt / steps;
        for _ in 0..steps as u32 {
            let acceleration =
                (self.target - self.value) * self.preset.stiffness - self.velocity * self.preset.damping;
            self.velocity += acceleration * step;
            self.value += self.velocity * step;
        }
    }

    pub fn is_settled(&self) -> bool {
        (self.target - self.value).abs() < 0.0005 && self.velocity.abs() < 0.0005
    }
}

/// 线性补间：颜色与进度条用。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tween {
    value: f32,
    from: f32,
    to: f32,
    elapsed: f32,
    duration: f32,
}

impl Tween {
    fn new(value: f32) -> Self {
        Self {
            value,
            from: value,
            to: value,
            elapsed: 0.0,
            duration: 0.0,
        }
    }

    fn retarget(&mut self, target: f32, duration: f32) {
        if (self.to - target).abs() < f32::EPSILON {
            return;
        }
        self.from = self.value;
        self.to = target;
        self.elapsed = 0.0;
        self.duration = duration.max(0.0);
        if self.duration <= 0.0 {
            self.value = target;
        }
    }

    fn advance(&mut self, dt: f32) {
        if self.duration <= 0.0 || self.elapsed >= self.duration {
            self.value = self.to;
            return;
        }
        // 线性补间不需要稳定性保护：按真实时间推进，低帧率下也按时结束。
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.duration);
        let t = self.elapsed / self.duration;
        self.value = self.from + (self.to - self.from) * t;
    }
}

/// 动画表：`AnimId` → 弹簧 / 补间。
#[derive(Debug, Default)]
pub struct Animator {
    springs: HashMap<AnimId, Spring>,
    tweens: HashMap<AnimId, Tween>,
}

impl Animator {
    pub fn new() -> Self {
        Self::default()
    }

    /// 推进全部动画；每帧调用一次。
    pub fn tick(&mut self, dt: f32) {
        for spring in self.springs.values_mut() {
            spring.advance(dt);
        }
        for tween in self.tweens.values_mut() {
            tween.advance(dt);
        }
    }

    /// 首次出现时以 `initial` 建轨并返回当前值，之后返回已推进的值。
    pub fn ensure(&mut self, id: AnimId, initial: f32) -> f32 {
        self.springs.entry(id).or_insert_with(|| Spring::new(initial)).value()
    }

    /// 设定弹簧目标。
    pub fn set(&mut self, id: AnimId, target: f32, preset: SpringPreset) {
        self.springs
            .entry(id)
            .or_insert_with(|| Spring::new(target))
            .set_target(target, preset);
    }

    /// 显式指定起点（出现动效用）。
    pub fn set_from(&mut self, id: AnimId, from: f32, target: f32, preset: SpringPreset) {
        let spring = self.springs.entry(id).or_insert_with(|| Spring::new(from));
        if spring.target() != target {
            spring.set_target(target, preset);
        }
    }

    pub fn value(&self, id: AnimId) -> Option<f32> {
        self.springs.get(&id).map(Spring::value)
    }

    pub fn value_or(&self, id: AnimId, default: f32) -> f32 {
        self.value(id).unwrap_or(default)
    }

    pub fn snap(&mut self, id: AnimId, value: f32) {
        self.springs.entry(id).or_insert_with(|| Spring::new(value)).snap(value);
    }

    pub fn contains(&self, id: AnimId) -> bool {
        self.springs.contains_key(&id)
    }

    /// 线性补间：首次出现时直接取 `initial`，之后按 `duration_ms` 过渡到 `target`。
    pub fn tween(&mut self, id: AnimId, initial: f32, target: f32, duration_ms: f32) -> f32 {
        let tween = self.tweens.entry(id).or_insert_with(|| Tween::new(initial));
        tween.retarget(target, duration_ms / 1000.0);
        tween.value
    }

    pub fn tween_value(&self, id: AnimId) -> Option<f32> {
        self.tweens.get(&id).map(|tween| tween.value)
    }

    pub fn spring_count(&self) -> usize {
        self.springs.len()
    }

    pub fn tween_count(&self) -> usize {
        self.tweens.len()
    }

    /// 出现 / 消失：首次建轨时从 `from` 出发，之后只改目标；返回当前值。
    pub fn appear(&mut self, id: AnimId, from: f32, target: f32, preset: SpringPreset) -> f32 {
        let spring = self.springs.entry(id).or_insert_with(|| {
            let mut spring = Spring::new(from);
            spring.set_target(target, preset);
            spring
        });
        spring.set_target(target, preset);
        spring.value()
    }

    /// 清掉所有已稳定且未被本帧引用的轨道，避免长时间运行后无界增长。
    ///
    /// `keep` 必须是本帧仍在使用的 id 列表：被丢掉的轨道下一帧会按首次建轨处理。
    pub fn retain(&mut self, keep: &[AnimId]) {
        self.springs.retain(|id, spring| !spring.is_settled() || keep.contains(id));
        self.tweens
            .retain(|id, tween| tween.elapsed < tween.duration || keep.contains(id));
    }
}

/// 四类标准动效的取值范围，组件直接引用，避免各写各的。
pub mod motion {
    /// 出现：scale `0.92 → 1`。
    pub const APPEAR_SCALE_FROM: f32 = 0.92;
    /// 出现：opacity `0 → 1`。
    pub const APPEAR_OPACITY_FROM: f32 = 0.0;
    /// 按压：scale `1 → 0.96 → 1`。
    pub const PRESS_SCALE: f32 = 0.96;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_overshoots_then_settles() {
        let mut spring = Spring::new(0.0);
        spring.set_target(1.0, SpringPreset::BOUNCY);
        let mut peak = 0.0f32;
        for _ in 0..600 {
            spring.advance(1.0 / 240.0);
            peak = peak.max(spring.value());
        }
        assert!(peak > 1.0, "弹簧应有过冲，实际峰值 {peak}");
        assert!((spring.value() - 1.0).abs() < 0.01, "弹簧应稳定到目标");
        assert!(spring.is_settled());
    }

    #[test]
    fn wide_dt_does_not_diverge() {
        let mut spring = Spring::new(0.0);
        spring.set_target(1.0, SpringPreset::STIFF);
        for _ in 0..40 {
            spring.advance(5.0);
        }
        assert!(spring.value().is_finite());
        assert!((spring.value() - 1.0).abs() < 0.05);
    }

    #[test]
    fn gentle_preset_has_no_overshoot() {
        let mut spring = Spring::new(0.0);
        spring.set_target(1.0, SpringPreset::GENTLE);
        let mut peak = 0.0f32;
        for _ in 0..600 {
            spring.advance(1.0 / 240.0);
            peak = peak.max(spring.value());
        }
        assert!(peak <= 1.001, "gentle 不应过冲，实际峰值 {peak}");
    }

    #[test]
    fn animator_keeps_state_across_frames() {
        let mut animator = Animator::new();
        let id = AnimId::new(7);
        assert_eq!(animator.ensure(id, 0.0), 0.0);
        animator.set(id, 1.0, SpringPreset::SNAPPY);
        animator.tick(1.0 / 60.0);
        let first = animator.value(id).unwrap();
        assert!(first > 0.0 && first < 1.0);
        animator.tick(1.0 / 60.0);
        assert!(animator.value(id).unwrap() > first);
        // 组件重建后同一 id 仍保留进度。
        assert_eq!(animator.ensure(id, 0.0), animator.value(id).unwrap());
    }

    #[test]
    fn appear_starts_from_and_holds_target() {
        let mut animator = Animator::new();
        let id = AnimId::new(11);
        assert_eq!(animator.appear(id, 0.0, 1.0, SpringPreset::BOUNCY), 0.0);
        animator.tick(1.0 / 60.0);
        let mid = animator.appear(id, 0.0, 1.0, SpringPreset::BOUNCY);
        assert!(mid > 0.0 && mid <= 1.2);
        for _ in 0..600 {
            animator.tick(1.0 / 60.0);
        }
        assert!((animator.appear(id, 0.0, 1.0, SpringPreset::BOUNCY) - 1.0).abs() < 0.01);
        // 目标不变时不会回到起点。
        assert!((animator.appear(id, 0.0, 1.0, SpringPreset::BOUNCY) - 1.0).abs() < 0.01);
    }

    #[test]
    fn tween_reaches_target_in_given_duration() {
        let mut animator = Animator::new();
        let id = AnimId::new(1);
        assert_eq!(animator.tween(id, 0.0, 1.0, 200.0), 0.0);
        animator.tick(0.1);
        let middle = animator.tween_value(id).unwrap();
        assert!(middle > 0.4 && middle < 0.6, "中途值 {middle}");
        animator.tick(0.2);
        assert_eq!(animator.tween_value(id).unwrap(), 1.0);
    }

    #[test]
    fn retain_drops_settled_tracks() {
        let mut animator = Animator::new();
        let keep = AnimId::new(1);
        let drop = AnimId::new(2);
        animator.ensure(keep, 1.0);
        animator.ensure(drop, 1.0);
        animator.tween(drop, 1.0, 1.0, 0.0);
        animator.retain(&[keep]);
        assert!(animator.contains(keep));
        assert!(!animator.contains(drop));
        assert_eq!(animator.tween_count(), 0);
    }

    #[test]
    fn anim_id_sub_slots_do_not_collide() {
        let base = AnimId::new(3);
        assert_ne!(base.at(0), base.at(1));
        assert_ne!(base.at(0), AnimId::new(4));
    }
}
