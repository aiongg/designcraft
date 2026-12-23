//! The angle control of a light that has a height: a dial with the light as a dot on it. The dot's direction from the
//! center is the light's angle, and its distance is the altitude: level with the page at the edge, straight above it in
//! the middle. A press or drag puts the dot under the pointer; the keys and the wheel turn it, as they turn the
//! framework's `AngleDial`. The altitude has a field of its own beside the dial, for the keyboard and exact values.

use craft_behavior::geometry::crop::snap_angle;
use craft_behavior::nav::{LARGE_STEPS, StepResult, ValueAxes, ValueSteps, step_value};
use craft_behavior::{HitShape, Metrics, MoveMods, NavMove, PartKey, PressPhase, Sense, wheel_step};
use craft_ui_widgets::contract::{
    Access, Bind, BindMut, Common, Component, Cx, Edit as _, EditResponse, Focus as _, Input, MeasureCx, Numeric, PaintUi, PartsCx, Pointer as _,
    Props as _, Role, Styled as _,
};
use craft_ui_widgets::primitives::{PaintShape, StrokeWidth};
use craft_ui_widgets::runtime::env::{Label, UnitKind};
use craft_ui_widgets::runtime::focus::{ActivateKeys, KeepKeys, KeyUse};
use craft_ui_widgets::style::{ComponentStyle, FocusLook, Stateful, States, StyleColor, StyleCx, SurfaceLook};
use craft_ui_widgets::value_drag::AngleOrientation;
use designcraft_doc::wrap_angle;
use egui::{CornerRadius, Pos2, Rect, Vec2};

/// A light: its angle and its altitude, in degrees.
pub(crate) type Light = [f64; 2];

/// The face: the circle the pointer puts the light in.
const FACE: PartKey = PartKey::new("face");
/// The grid Shift snaps the angle to, and the step the Page keys turn it by.
const OCTANT: f64 = 45.0;
/// The altitude of a light straight above the page.
const TOP: f64 = 90.0;

/// The look of the dial: the face of the framework's angle dial, with a dot for the light.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LightDialStyle {
    surface: SurfaceLook,
    focus: FocusLook,
    side: f32,
    /// The light and the line to it from the center.
    light: Stateful<StyleColor>,
    /// The dot at the center.
    hub: Stateful<StyleColor>,
    /// The radius of the light's dot; the center's is half of it.
    dot: f32,
}

impl ComponentStyle for LightDialStyle {
    fn surface(&self) -> Option<&SurfaceLook> {
        Some(&self.surface)
    }

    fn focus(&self) -> Option<&FocusLook> {
        Some(&self.focus)
    }

    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

/// Where a light shows on the dial: its center, and how far from it a light level with the page lies, whose dot just
/// stays inside the face.
#[derive(Clone, Copy)]
struct Face {
    center: Pos2,
    travel: f32,
    /// How near the center the pointer gives no direction: the center's dot.
    hub: f32,
}

impl Face {
    fn of(rect: Rect, dot: f32) -> Face {
        Face { center: rect.center(), travel: (rect.width().min(rect.height()) / 2.0 - 1.5 * dot).max(1.0), hub: dot / 2.0 }
    }

    fn place(self, [angle, altitude]: Light) -> Pos2 {
        let out = (1.0 - altitude / TOP).clamp(0.0, 1.0) as f32;
        self.center + AngleOrientation::CounterClockwise.direction(angle) * (self.travel * out)
    }

    /// The light under the pointer at `pos`, in whole degrees, its angle on the octants with `snap`. Past the edge it is
    /// level with the page. On the center's dot the angle stays that of `now`.
    fn light(self, pos: Pos2, now: Light, snap: bool) -> Light {
        let offset = pos - self.center;
        let share = f64::from((offset.length() / self.travel).min(1.0));
        let altitude = (TOP * (1.0 - share)).round();
        if offset.length() <= self.hub {
            return [now[0], altitude];
        }
        let angle = AngleOrientation::CounterClockwise.angle_of(offset);
        [wrap_angle(if snap { snap_angle(angle, OCTANT) } else { angle.round() }), altitude]
    }
}

/// The angle and altitude of a light, edited together by the pointer. Its label names the angle, which is its value for
/// assistive technology; the altitude is in its value text.
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
pub(crate) struct LightDial<'a> {
    #[common]
    common: Common,
    value: Bind<'a, Light>,
    /// What the altitude is called.
    altitude: String,
}

impl<'a> LightDial<'a> {
    /// A dial named `label` over `value`, whose altitude is called `altitude`.
    pub(crate) fn new(label: impl Into<Label>, altitude: String, value: Bind<'a, Light>) -> Self {
        // A direction on the page: it is not mirrored where the interface reads from right to left.
        LightDial { common: Common::new(), value, altitude }.label(label).ltr_axis()
    }
}

/// The angle `by` degrees on from `angle`, to a tenth of a degree.
fn turned(angle: f64, by: f64) -> f64 {
    wrap_angle(((angle + by) * 10.0).round() / 10.0)
}

/// The steps of one key or wheel notch from `angle`, without an end: [`turned`] comes round.
fn steps(angle: f64) -> ValueSteps {
    ValueSteps::new(angle, f64::NEG_INFINITY, f64::INFINITY, 1.0, LARGE_STEPS)
}

/// The angle after an arrow or Page key, or `None` for a key that does not turn it: Right and Up raise it.
fn after_key(angle: f64, mv: NavMove, mods: MoveMods) -> Option<f64> {
    let mv = match mv {
        NavMove::PageUp => return Some(turned(angle, OCTANT)),
        NavMove::PageDown => return Some(turned(angle, -OCTANT)),
        NavMove::Forward | NavMove::Up => NavMove::Up,
        NavMove::Back | NavMove::Down => NavMove::Down,
        _ => return None,
    };
    match step_value(&steps(angle), ValueAxes::Vertical, mv, mods) {
        StepResult::Set(next) => Some(turned(next, 0.0)),
        _ => None,
    }
}

impl Component for LightDial<'_> {
    const ROLE: Role = Role::SLIDER;
    const OVERLAYS: bool = false;
    const KEYS: KeyUse = KeyUse::of(Input::Pointer).with_keep(KeepKeys::BlockArrows).with_activate(ActivateKeys::Neither);
    type Style = LightDialStyle;
    type Output = EditResponse<Light>;

    fn style(cx: &StyleCx<'_>, _: LightDialStyleKey) -> LightDialStyle {
        let colors = &cx.tokens.color;
        let side = cx.tokens.size.control.md * 1.75;
        let states = |rest, hover, off| {
            let (rest, hover) = (cx.color(rest), cx.color(hover));
            Stateful::new(rest).off(States::new(rest, hover, hover, cx.color(off)))
        };
        LightDialStyle {
            surface: SurfaceLook::new(states(colors.surface.sunken, colors.surface.sunken, colors.state.disabled_fill))
                .radius(CornerRadius::same((side / 2.0).round() as u8))
                .border(states(colors.line.control_edge, colors.text.normal, colors.line.control_edge), cx.tokens.stroke.thin),
            focus: cx.focus_look(),
            side,
            light: cx.accent_indicator(),
            hub: states(colors.text.muted, colors.text.muted, colors.text.disabled),
            dot: cx.tokens.size.handle.sm / 2.0,
        }
    }

    fn measure(&mut self, cx: &MeasureCx<'_, Self>) -> Vec2 {
        Vec2::splat(cx.style.side)
    }

    fn sense(&self) -> Sense {
        Sense::FOCUS | Sense::WHEEL_X | Sense::WHEEL_Y
    }

    fn parts(&mut self, rect: Rect, cx: &mut PartsCx<'_, Self>) {
        cx.part(FACE, HitShape::circle(rect.center(), rect.width().min(rect.height()) / 2.0))
            .sense(Sense::CLICK | Sense::DRAG | Sense::TAKE_FOCUS)
            .value_part()
            .pointer_only("the arrow keys turn the angle, and the altitude has a field");
    }

    fn bind(&mut self) -> Option<BindMut<'_, Light>> {
        Some(self.value.reborrow())
    }

    /// A press and its drag are one gesture; the light follows the pointer to its release.
    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        let Some(light) = cx.value().copied() else { return };
        let face = Face::of(cx.rect, cx.style.dot);
        let press = cx.part(FACE).press;
        let at = |pos: Pos2| face.light(pos, light, press.mods.shift);
        match press.phase {
            PressPhase::DragStart { pos, .. } => {
                cx.begin();
                cx.propose(at(pos));
            }
            PressPhase::Drag { pos, .. } => cx.propose(at(pos)),
            PressPhase::Release { pos, click, .. } => {
                if cx.gesture().is_some() {
                    cx.propose(at(pos));
                    cx.commit();
                } else if click {
                    cx.set(at(pos));
                }
            }
            _ => {}
        }
        // While a drag runs, keys, the wheel and a screen reader's requests change nothing; they are still taken.
        let running = cx.gesture().is_some();
        let [mut angle, altitude] = cx.value().copied().unwrap_or(light);
        while let Some((mv, mods)) = cx.intents().take_move() {
            if let Some(next) = after_key(angle, mv, mods).filter(|_| !running) {
                angle = next;
                cx.set([angle, altitude]);
            }
        }
        if running {
            let _ = cx.take_wheel();
        } else if let Some(wheel) = cx.take_value_wheel()
            && let StepResult::Set(next) = wheel_step(&steps(angle), ValueAxes::Both, &wheel, false)
        {
            cx.set([turned(next, 0.0), altitude]);
        }
        if let Some(next) = cx.intents().take_set_value().filter(|next| next.is_finite() && !running) {
            cx.set([turned(next, 0.0), altitude]);
        }
    }

    fn value_text(&self, cx: &Cx<'_, Self>) -> Option<String> {
        let [angle, altitude] = *cx.value()?;
        let degrees = |v: f64| cx.env.units().text(UnitKind::Degrees, v, 0..=1);
        Some(format!("{}, {} {}", degrees(angle), self.altitude, degrees(altitude)))
    }

    fn access(&self, access: &mut Access, cx: &Cx<'_, Self>) {
        let range = -180.0..=180.0;
        let numeric = cx.value().map_or_else(|| Numeric::empty(range.clone()), |light| Numeric::new(light[0], range.clone()));
        access.numeric(numeric.step(1.0).wraps(true));
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let (draw, style) = (ui.draw(), cx.style);
        let face = Face::of(cx.rect, style.dot);
        draw.fill(&PaintShape::Circle(face.center, face.hub), cx.resolve(&style.hub));
        if let Some(light) = cx.value() {
            let (at, color) = (face.place(*light), cx.resolve(&style.light));
            draw.stroke(&PaintShape::Path(vec![face.center, at]), StrokeWidth::Thin, color);
            draw.fill(&PaintShape::Circle(at, style.dot), color);
        }
    }

    fn finish(self, cx: Cx<'_, Self>) -> EditResponse<Light> {
        cx.edit_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pointer's direction from the center is the angle and its distance the altitude, and the light's dot is drawn
    /// where the pointer put it. Past the edge the light is level with the page, and in the middle it keeps its angle.
    #[test]
    fn the_light_lies_under_the_pointer() {
        let face = Face::of(Rect::from_center_size(Pos2::new(50.0, 50.0), Vec2::splat(42.0)), 4.0);
        let now = [120.0, 30.0];
        for (direction, angle) in [(Vec2::RIGHT, 0.0), (Vec2::UP, 90.0), (Vec2::LEFT, 180.0), (Vec2::DOWN, -90.0)] {
            for (share, altitude) in [(1.0, 0.0), (3.0, 0.0), (0.5, 45.0)] {
                let light = face.light(face.center + direction * (face.travel * share), now, false);
                assert_eq!(light, [angle, altitude], "{share} of the way to {angle} degrees");
                let drawn = face.place(light) - face.center;
                assert!((drawn - direction * (face.travel * share.min(1.0))).length() < 0.5, "{light:?} at {drawn:?}");
            }
        }
        assert_eq!(face.light(face.center, now, false), [120.0, 90.0]);
        assert_eq!(face.place([120.0, 90.0]), face.center);
        let askew = face.center + Vec2::new(face.travel * 0.6, -face.travel * 0.4);
        assert_eq!(face.light(askew, now, true)[0], 45.0, "Shift");
    }
}
