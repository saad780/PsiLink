//! Local worker totals after supply and an idle-worker shortcut above the minimap.
use crate::kit::text::{self, BodyWeight};
use crate::kit::widgets::{ColumnGlyph, paint_column_glyph};
use crate::observer::{ProductionIcon, minimap_reserve};
use crate::tr_plural;
use egui::{Align2, Color32, Pos2, Rect, Response, Sense, StrokeKind, Ui, Vec2, vec2};

/// Width of one resource cell in SC:R's 480-high dialog coordinates. The native bar
/// moves left by this amount to leave the rightmost cell for the worker total.
pub const RESOURCE_PITCH: i16 = 68;

fn worker_icon_rect(screen: Rect) -> Rect {
    let unit = screen.height() / 480.0;
    Rect::from_min_size(
        screen.right_top() + vec2(-f32::from(RESOURCE_PITCH), 3.0) * unit,
        Vec2::splat(14.0 * unit),
    )
}

/// Only the idle button captures the pointer. The worker readout stays transparent to orders.
///
/// `above` anchors the button's left edge just above the split minimap. Keep that edge
/// fixed as the idle count changes and while the resource bar is being repositioned.
///
/// `key` names the key that does what a click on the button does, while one does.
pub fn render_worker_hud(
    ui: &Ui,
    icon: Option<ProductionIcon>,
    total: Option<u32>,
    idle: usize,
    above: Option<Pos2>,
    key: Option<&str>,
) -> Option<Response> {
    let screen = ui.ctx().viewport_rect();
    let unit = screen.height() / 480.0;
    let painter = ui.painter();
    let draw_icon = |cell: Rect| {
        if let Some(icon) = icon
            && let Some(texture) = icon.texture
        {
            icon.paint(painter, texture, cell, Color32::WHITE);
        } else {
            // Mixed armies and players without workers have no single race's icon.
            paint_column_glyph(painter, cell, ColumnGlyph::Workers, 1.0);
        }
    };

    if let Some(total) = total {
        let green = Color32::from_rgb(16, 255, 16);
        let value = text::body(9.8 * unit, BodyWeight::Regular)
            .tabular()
            .with_color(green)
            .galley(ui, &total.to_string());
        let cell = worker_icon_rect(screen);
        painter.rect(
            cell,
            1.0,
            Color32::from_rgb(2, 12, 34),
            (unit, Color32::from_rgb(7, 35, 86)),
            StrokeKind::Inside,
        );
        draw_icon(cell);
        let origin = cell.right_center()
            + vec2(
                2.0 * unit,
                -0.5 * unit - text::ink_bounds(&value).center().y,
            );
        painter.galley_with_override_text_color(
            origin + Vec2::splat(0.5 * unit),
            value.clone(),
            Color32::BLACK,
        );
        painter.galley(origin, value, green);
    }
    let text = tr_plural!(
        "observer.idleWorkers",
        idle,
        one = "{{count}} idle",
        other = "{{count}} idle"
    );
    let active = idle != 0;
    let accent = if active {
        Color32::from_rgb(255, 211, 109)
    } else {
        Color32::from_rgb(171, 172, 191)
    };
    let unit = unit.max(1.75);
    let count = text::body(9.0 * unit, BodyWeight::Medium)
        .tabular()
        .with_color(accent)
        .galley(ui, &text);
    let anchor = above.unwrap_or_else(|| {
        // Leave room for the sculpted console and the buttons along the minimap's top edge.
        minimap_reserve(screen).left_top() - vec2(0.0, 52.0 * screen.height() / 480.0)
    });
    let key_room = if key.is_some() { 17.0 } else { 0.0 };
    let size = vec2(count.size().x + (23.0 + key_room) * unit, 19.0 * unit);
    let margin = 3.0 * unit;
    let left = anchor.x.clamp(
        screen.left() + margin,
        (screen.right() - size.x - margin).max(screen.left() + margin),
    );
    let top = (anchor.y - size.y - margin).clamp(
        screen.top() + margin,
        (screen.bottom() - size.y - margin).max(screen.top() + margin),
    );
    let button = Rect::from_min_size(egui::pos2(left, top), size);
    // A disabled egui widget would still reserve the underlying map for hit testing.
    let response = active.then(|| ui.interact(button, ui.id().with("rally-idle"), Sense::click()));
    let fill = if response
        .as_ref()
        .is_some_and(Response::is_pointer_button_down_on)
    {
        Color32::from_rgb(105, 68, 23)
    } else if response.as_ref().is_some_and(Response::hovered) {
        Color32::from_rgb(65, 55, 36)
    } else if !active {
        Color32::from_black_alpha(175)
    } else {
        Color32::from_rgb(26, 21, 41)
    };
    painter.rect(button, 4.0, fill, (0.8 * unit, accent), StrokeKind::Inside);
    draw_icon(Rect::from_center_size(
        button.left_center() + vec2(9.5 * unit, 0.0),
        Vec2::splat(13.0 * unit),
    ));
    painter.galley(
        button.left_center() + vec2(18.0 * unit, -text::ink_bounds(&count).center().y),
        count,
        accent,
    );
    if let Some(key) = key {
        let cap = Rect::from_center_size(
            button.right_center() - vec2(10.0 * unit, 0.0),
            vec2(14.0, 12.0) * unit,
        );
        painter.rect_filled(cap, 2.0, Color32::from_white_alpha(26));
        painter.text(
            cap.center(),
            Align2::CENTER_CENTER,
            key,
            text::body(7.5 * unit, BodyWeight::Medium).font,
            if active { Color32::WHITE } else { accent },
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput};

    #[test]
    fn counters_clear_the_native_resources_and_minimap_at_each_scale() {
        for (width, height) in [
            (1280., 720.),
            (1280., 960.),
            (1920., 1080.),
            (2496., 702.),
            (2880., 1800.),
            (3840., 2160.),
            (5120., 1440.),
        ] {
            let ctx = Context::default();
            crate::install_fonts_and_style(&ctx, &crate::DynamicFonts::default());
            let density = crate::kit::pixels::pixels_per_point(width, height);
            ctx.set_pixels_per_point(density);
            ctx.run_ui(RawInput::default(), |_| {})
                .textures_delta
                .clear();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, height) / density);
            let unit = screen.height() / 480.0;
            let supply = screen.right() - 136.0 * unit;
            let icon = worker_icon_rect(screen);
            assert!((icon.left() - supply - 68.0 * unit).abs() < 0.001);
            assert!((icon.width() - 14.0 * unit).abs() < 0.001);
            assert!((icon.center().y - 10.0 * unit).abs() < 0.001);
            for total in [0, 6, 88, 120, 200, 600] {
                let input = RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    let button = render_worker_hud(ui, None, Some(total), 2, None, Some("F3"))
                        .unwrap()
                        .rect;
                    assert!(button.width() < 90.0 * unit);
                    assert_eq!(button.left(), minimap_reserve(screen).left());
                    assert!(button.height() >= 32.0);
                    assert!(button.top() > 265.0 * unit);
                    assert!(button.bottom() < 300.0 * unit);
                    assert!(!button.intersects(minimap_reserve(screen)));
                });
                output.textures_delta.clear();
                let mut found = false;
                for shape in output.shapes {
                    if let egui::Shape::Text(t) = shape.shape {
                        assert_ne!(t.galley.text(), "Workers");
                        if t.galley.text() == total.to_string() {
                            let bounds = t.visual_bounding_rect();
                            assert!(screen.contains_rect(bounds));
                            assert!(bounds.left() >= icon.right());
                            assert!(bounds.right() < screen.right());
                            assert!(bounds.top() > 0.0 && bounds.bottom() < 18.0 * unit);
                            found = true;
                        }
                    }
                }
                assert!(found);
            }
        }
    }

    #[test]
    fn split_shortcut_stays_near_the_left_edge_while_resources_move() {
        for (width, height) in [
            (1920., 1080.),
            (2304., 720.),
            (3440., 1440.),
            (5120., 1440.),
        ] {
            let ctx = Context::default();
            crate::install_fonts_and_style(&ctx, &crate::DynamicFonts::default());
            let density = crate::kit::pixels::pixels_per_point(width, height);
            ctx.set_pixels_per_point(density);
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, height) / density);
            for scale in [0.5, 0.7, 1.0] {
                let side = screen.height() / 3.0 * scale;
                let anchor = egui::pos2(screen.left() + 6.0, screen.bottom() - side);
                for (idle, key) in [0, 1, 42]
                    .into_iter()
                    .flat_map(|idle| [(idle, Some("F3")), (idle, None)])
                {
                    let input = RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    };
                    let mut output = ctx.run_ui(input, |ui| {
                        let button = render_worker_hud(ui, None, None, idle, Some(anchor), key);
                        if let Some(response) = button {
                            assert_ne!(idle, 0);
                            assert!(screen.contains_rect(response.rect));
                            assert!((6.0..=7.0).contains(&(response.rect.left() - screen.left())));
                            assert!(response.rect.bottom() < anchor.y);
                            assert!(response.rect.height() >= 32.0);
                        } else {
                            assert_eq!(idle, 0);
                        }
                    });
                    output.textures_delta.clear();
                    let shows = |label: &str| {
                        output.shapes.iter().any(|shape| {
                            matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == label
                                && screen.contains_rect(t.visual_bounding_rect())
                                && t.visual_bounding_rect().bottom() < anchor.y)
                        })
                    };
                    assert!(shows(&format!("{idle} idle")));
                    // The key is named only while it does what the button does.
                    assert_eq!(shows("F3"), key.is_some());
                }
            }
        }
    }

    #[test]
    fn button_only_takes_input_while_workers_are_idle() {
        let ctx = Context::default();
        crate::install_fonts_and_style(&ctx, &crate::DynamicFonts::default());
        let frame = |idle, events| {
            let mut result = None;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1920., 1080.))),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                result = render_worker_hud(ui, None, Some(14), idle, None, Some("F3"));
            })
            .textures_delta
            .clear();
            result
        };
        assert!(frame(0, vec![]).is_none());
        let button = frame(4, vec![]).unwrap().rect;
        let pos = button.center();
        let press = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        assert!(
            !frame(4, vec![Event::PointerMoved(pos), press(true)])
                .unwrap()
                .clicked()
        );
        assert!(frame(4, vec![press(false)]).unwrap().clicked());
        assert!(frame(0, vec![]).is_none());
    }
}
