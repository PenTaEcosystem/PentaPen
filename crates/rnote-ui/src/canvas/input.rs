// Imports
use super::RnCanvas;
use gtk4::{Native, gdk, glib, graphene, prelude::*};
use p2d::math::Vector2;
use rnote_compose::penevent::{KeyboardKey, ModifierKey, PenEvent, PenState, ShortcutKey};
use rnote_compose::penpath::Element;
use rnote_engine::WidgetFlags;
use rnote_engine::ext::EventPropagationExt;
use rnote_engine::ext::GraphenePointExt;
use rnote_engine::pens::penholder::BacklogPolicy;
use rnote_engine::pens::{PenMode, PenStyle};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use tracing::trace;

/// Handles a pointer controller event.
///
/// Returns:
/// - the propagation of the event, which is `glib::Propagation::Stop` when the event
///   should be inhibited from propagating
/// - the new pen state
/// - whether a stylus input session is active
pub(crate) fn handle_pointer_controller_event(
    canvas: &RnCanvas,
    event: &gdk::Event,
    mut pen_state: PenState,
    mut stylus_active: bool,
) -> (glib::Propagation, PenState, bool) {
    let now = Instant::now();
    let mut widget_flags = WidgetFlags::default();
    let touch_drawing = canvas.touch_drawing();
    let gdk_event_type = event.event_type();
    let gdk_modifiers = event.modifier_state();
    let _gdk_device = event.device().unwrap();
    let backlog_policy = canvas.engine_ref().penholder.backlog_policy();
    let is_stylus = event_is_stylus(event);

    //std::thread::sleep(std::time::Duration::from_millis(100));
    //super::input::debug_gdk_event(event);

    if reject_pointer_input(event, touch_drawing) {
        return (glib::Propagation::Proceed, pen_state, stylus_active);
    }

    // GTK can deliver mouse motion events while a stylus is hovering or drawing.
    // They must not reuse the stylus state, otherwise the pen position jumps to
    // the last mouse position and generates an unwanted pen event.
    if is_stylus {
        stylus_active = gdk_event_type != gdk::EventType::ProximityOut;
    } else if stylus_active {
        // A deliberate mouse click hands control back to the mouse.
        match gdk_event_type {
            gdk::EventType::ButtonPress | gdk::EventType::ButtonRelease => {
                stylus_active = false;
            }
            _ => return (glib::Propagation::Proceed, pen_state, stylus_active),
        }
    }

    let mut handle_pen_event = false;
    let mut propagation = glib::Propagation::Proceed;

    match gdk_event_type {
        gdk::EventType::MotionNotify => {
            trace!(
                "canvas event MotionNotify - gdk_modifiers: {gdk_modifiers:?}, is_stylus: {is_stylus}"
            );
            handle_pen_event = true;

            if is_stylus {
                // like in gtk4 'gesturestylus.c:120' stylus proximity is detected this way,
                // in case ProximityIn & ProximityOut is not reported.
                if gdk_modifiers.contains(gdk::ModifierType::BUTTON1_MASK) {
                    pen_state = PenState::Down;
                } else {
                    pen_state = PenState::Proximity;
                }
            }
        }
        gdk::EventType::ButtonPress => {
            let button_event = event.downcast_ref::<gdk::ButtonEvent>().unwrap();
            let gdk_button = button_event.button();
            let mut handle_shortcut_key = false;

            trace!("canvas event ButtonPress - gdk_button: {gdk_button}, is_stylus: {is_stylus}");

            if is_stylus {
                if gdk_button == gdk::BUTTON_PRIMARY
                    || gdk_button == gdk::BUTTON_SECONDARY
                    || gdk_button == gdk::BUTTON_MIDDLE
                {
                    handle_pen_event = true;
                    handle_shortcut_key = true;
                }
            } else {
                #[allow(clippy::collapsible_else_if)]
                if gdk_button == gdk::BUTTON_PRIMARY || gdk_button == gdk::BUTTON_SECONDARY {
                    handle_pen_event = true;
                    handle_shortcut_key = true;
                    pen_state = PenState::Down;
                }
            }

            if handle_shortcut_key {
                let shortcut_key = retrieve_button_shortcut_key(gdk_button, is_stylus);

                if let Some(shortcut_key) = shortcut_key {
                    let (ep, wf) = canvas
                        .engine_mut()
                        .handle_pressed_shortcut_key(shortcut_key, now);
                    widget_flags |= wf;
                    propagation = ep.into_glib();
                }
            }
        }
        gdk::EventType::ButtonRelease => {
            let button_event = event.downcast_ref::<gdk::ButtonEvent>().unwrap();
            let gdk_button = button_event.button();

            trace!("canvas event ButtonRelease - gdk_button: {gdk_button}, is_stylus: {is_stylus}");

            if is_stylus {
                if gdk_button == gdk::BUTTON_PRIMARY
                    || gdk_button == gdk::BUTTON_SECONDARY
                    || gdk_button == gdk::BUTTON_MIDDLE
                {
                    handle_pen_event = true;
                }

                // again, this is the method to detect proximity on stylus.
                if gdk_button == gdk::BUTTON_PRIMARY {
                    pen_state = PenState::Up;
                } else {
                    // Workaround for https://github.com/flxzt/rnote/issues/785
                    // On window only one button release event is sent when the
                    // pen leaves the screen, and if the button is pressed this
                    // is not a gdk::BUTTON_PRIMARY
                    #[allow(clippy::collapsible_else_if)]
                    if cfg!(target_os = "windows") {
                        pen_state = PenState::Up;
                    } else {
                        pen_state = PenState::Proximity;
                    }
                }
            } else {
                #[allow(clippy::collapsible_else_if)]
                if gdk_button == gdk::BUTTON_PRIMARY || gdk_button == gdk::BUTTON_SECONDARY {
                    pen_state = PenState::Up;
                    handle_pen_event = true;
                }
            };
        }
        gdk::EventType::ProximityIn => {
            pen_state = PenState::Proximity;
            handle_pen_event = true;
        }
        gdk::EventType::ProximityOut => {
            pen_state = PenState::Up;
            handle_pen_event = true;
        }
        // We early-returned when detecting touch input and touch-drawing is not enabled,
        // so it is fine to always handle it here.
        gdk::EventType::TouchBegin => {
            pen_state = PenState::Down;
            handle_pen_event = true;
        }
        gdk::EventType::TouchUpdate => {
            pen_state = PenState::Down;
            handle_pen_event = true;
        }
        gdk::EventType::TouchEnd => {
            pen_state = PenState::Up;
            handle_pen_event = true;
        }
        gdk::EventType::TouchCancel => {
            pen_state = PenState::Up;
            handle_pen_event = true;
        }
        _ => {}
    };

    if handle_pen_event {
        let Some(elements) = retrieve_pointer_elements(canvas, now, event, backlog_policy) else {
            return (glib::Propagation::Proceed, pen_state, stylus_active);
        };
        let modifier_keys = retrieve_modifier_keys(event.modifier_state());
        let pen_mode = retrieve_pen_mode(event);

        for (element, event_time) in elements {
            trace!(?element, ?pen_state, ?modifier_keys, ?pen_mode, event_time_delta=?now.duration_since(event_time), msg="handle pen event element");

            // Workaround for https://github.com/flxzt/rnote/issues/785
            // only one event is sent when the pen approaches the screen
            // on Windows whereas rnote expects 2 (switch to proximity
            // then down). This forces the pen to be down when on the
            // screen
            #[cfg(target_os = "windows")]
            {
                if element.pressure > 0.0 && is_stylus {
                    pen_state = PenState::Down;
                }
            }

            match pen_state {
                PenState::Up => {
                    canvas.enable_drawing_cursor(false);

                    // While picking, only the release of a press on the board picks: moving the
                    // mouse over it (or a pen leaving it) without pressing first does nothing
                    if (canvas.is_picking_ai_point() || canvas.is_picking_center())
                        && !canvas.pick_pressed()
                    {
                        return (glib::Propagation::Stop, pen_state, stylus_active);
                    }

                    if canvas.is_picking_ai_point() {
                        canvas.set_picking_ai_point(false);
                        if let Some(appwindow) = canvas
                            .root()
                            .and_then(|r| r.downcast::<crate::RnAppWindow>().ok())
                        {
                            appwindow.overlays().aimenu().point_picked(element.pos);
                        }
                        return (glib::Propagation::Stop, pen_state, stylus_active);
                    }

                    if canvas.is_picking_center() {
                        canvas.set_picking_center(false);
                        let pos = element.pos;
                        let label = "O".to_string();
                        let mut fig = rnote_compose::geometry::MathFigure::new();
                        fig.add_point(pos, Some(label.clone()));
                        canvas
                            .engine_mut()
                            .set_last_center_point(pos, Some(label.clone()));
                        let flags = canvas
                            .engine_mut()
                            .insert_shape(rnote_compose::Shape::MathFigure(fig));
                        if let Some(appwindow) = canvas
                            .root()
                            .and_then(|r| r.downcast::<crate::RnAppWindow>().ok())
                        {
                            appwindow.handle_widget_flags(flags, &canvas);
                            appwindow.overlays().dispatch_toast_text(
                                &format!("Đã chấm tâm O tại ({:.0}, {:.0}).", pos.x, pos.y),
                                None,
                            );
                            let aimenu = appwindow.overlays().aimenu();
                            aimenu.update_center_status();
                            aimenu.append_ai_message(&format!(
                                "<b>Đã chấm tâm O</b> tại toạ độ ({:.0}, {:.0}).",
                                pos.x, pos.y
                            ));
                            aimenu.open_menu();
                        }
                        return (glib::Propagation::Stop, pen_state, stylus_active);
                    }

                    if let Some(appwindow) = canvas
                        .root()
                        .and_then(|r| r.downcast::<crate::RnAppWindow>().ok())
                    {
                        if appwindow
                            .engine_config()
                            .read()
                            .pens_config
                            .shaper_config
                            .builder_type
                            == rnote_compose::builders::ShapeBuilderType::MathPoint
                        {
                            let lbl = appwindow
                                .engine_config()
                                .read()
                                .pens_config
                                .shaper_config
                                .math_center_label
                                .clone();
                            canvas
                                .engine_mut()
                                .set_last_center_point(element.pos, Some(lbl));
                            appwindow.overlays().aimenu().update_center_status();
                        }
                    }

                    let (ep, wf) = canvas.engine_mut().handle_pen_event(
                        PenEvent::Up {
                            element,
                            modifier_keys: modifier_keys.clone(),
                        },
                        pen_mode,
                        event_time,
                    );
                    widget_flags |= wf;
                    propagation = ep.into_glib();

                    if let Some(appwindow) = canvas
                        .root()
                        .and_then(|r| r.downcast::<crate::RnAppWindow>().ok())
                    {
                        appwindow.overlays().aimenu().update_center_status();
                    }
                }
                PenState::Proximity => {
                    canvas.enable_drawing_cursor(false);

                    // Hovering while picking only shows the red cursor
                    if canvas.is_picking_center() || canvas.is_picking_ai_point() {
                        return (glib::Propagation::Stop, pen_state, stylus_active);
                    }

                    let (ep, wf) = canvas.engine_mut().handle_pen_event(
                        PenEvent::Proximity {
                            element,
                            modifier_keys: modifier_keys.clone(),
                        },
                        pen_mode,
                        event_time,
                    );
                    widget_flags |= wf;
                    propagation = ep.into_glib();
                }
                PenState::Down => {
                    canvas.grab_focus();
                    canvas.enable_drawing_cursor(true);

                    let appwindow = canvas
                        .root()
                        .and_then(|r| r.downcast::<crate::RnAppWindow>().ok());
                    if canvas.is_picking_ai_point() || canvas.is_picking_center() {
                        canvas.set_pick_pressed(true);
                    }
                    if canvas.is_picking_ai_point() {
                        // The ring follows the finger, the point is taken on release
                        if let Some(appwindow) = &appwindow {
                            appwindow.overlays().aimenu().move_pick_marker(element.pos);
                        }
                        return (glib::Propagation::Stop, pen_state, stylus_active);
                    }
                    if canvas.is_picking_center() {
                        return (glib::Propagation::Stop, pen_state, stylus_active);
                    }
                    // Whatever the press does, it works on the whole AI drawing, not a half drawn one
                    if let Some(appwindow) = &appwindow {
                        appwindow.overlays().aimenu().finish_drawing();
                    }

                    let (ep, wf) = canvas.engine_mut().handle_pen_event(
                        PenEvent::Down {
                            element,
                            modifier_keys: modifier_keys.clone(),
                        },
                        pen_mode,
                        event_time,
                    );
                    widget_flags |= wf;
                    propagation = ep.into_glib();

                    if let Some(appwindow) = canvas
                        .root()
                        .and_then(|r| r.downcast::<crate::RnAppWindow>().ok())
                    {
                        appwindow.overlays().aimenu().update_center_status();
                    }
                }
            }
        }
    }

    canvas.emit_handle_widget_flags(widget_flags);
    (propagation, pen_state, stylus_active)
}

pub(crate) fn handle_key_controller_key_pressed(
    canvas: &RnCanvas,
    gdk_key: gdk::Key,
    gdk_modifiers: gdk::ModifierType,
) -> glib::Propagation {
    trace!("canvas event key pressed - gdk_key: {gdk_key:?}, gdk_modifiers: {gdk_modifiers:?}");
    canvas.grab_focus();

    let now = Instant::now();
    let appwindow = canvas
        .root()
        .and_then(|r| r.downcast::<crate::RnAppWindow>().ok());
    if gdk_key == gdk::Key::Escape && canvas.is_picking_ai_point() {
        canvas.set_picking_ai_point(false);
        if let Some(appwindow) = &appwindow {
            appwindow.overlays().aimenu().hide_pick_marker();
        }
        return glib::Propagation::Stop;
    }
    // Shortcuts (copy, delete, save, ...) work on the whole AI drawing, not a half drawn one
    if let Some(appwindow) = &appwindow {
        appwindow.overlays().aimenu().finish_drawing();
    }
    if gdk_key == gdk::Key::Escape && canvas.is_picking_center() {
        canvas.set_picking_center(false);
        if let Some(appwindow) = canvas
            .root()
            .and_then(|r| r.downcast::<crate::RnAppWindow>().ok())
        {
            appwindow
                .overlays()
                .dispatch_toast_text("Đã huỷ chế độ chọn tâm.", None);
        }
        return glib::Propagation::Stop;
    }

    let pen_style = canvas.engine_ref().current_pen_style_w_override();
    let plain =
        !gdk_modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK);
    // Other pens switch to the geometry tools right away; the shaper sees the key first (it may be mid-shape).
    if plain
        && pen_style != PenStyle::Typewriter
        && pen_style != PenStyle::Shaper
        && activate_geometry_shortcut(canvas, gdk_key, true)
    {
        return glib::Propagation::Stop;
    }

    let keyboard_key = retrieve_keyboard_key(gdk_key);
    let mut modifier_keys = retrieve_modifier_keys(gdk_modifiers);
    if matches!(gdk_key, gdk::Key::Shift_L | gdk::Key::Shift_R) {
        modifier_keys.insert(ModifierKey::KeyboardShift);
    }
    if matches!(gdk_key, gdk::Key::Control_L | gdk::Key::Control_R) {
        modifier_keys.insert(ModifierKey::KeyboardCtrl);
    }
    let shortcut_key = retrieve_keyboard_shortcut_key(gdk_key, gdk_modifiers);

    let (propagation, widget_flags) = if let Some(shortcut_key) = shortcut_key {
        canvas
            .engine_mut()
            .handle_pressed_shortcut_key(shortcut_key, now)
    } else {
        canvas.engine_mut().handle_pen_event(
            PenEvent::KeyPressed {
                keyboard_key,
                modifier_keys,
            },
            None,
            now,
        )
    };

    canvas.emit_handle_widget_flags(widget_flags);
    if plain
        && pen_style == PenStyle::Shaper
        && propagation.into_glib() == glib::Propagation::Proceed
        && activate_geometry_shortcut(canvas, gdk_key, false)
    {
        return glib::Propagation::Stop;
    }
    propagation.into_glib()
}

/// Single-key geometry shortcuts (also listed in the shortcuts window).
/// `with_tools`: include the tool keys, which the shaper itself handles while it is active.
fn activate_geometry_shortcut(canvas: &RnCanvas, gdk_key: gdk::Key, with_tools: bool) -> bool {
    let tool = |name: &str| Some(("win.math-tool", Some(name.to_variant())));
    let action = match gdk_key.to_lower() {
        gdk::Key::p if with_tools => tool("point"),
        gdk::Key::l if with_tools => tool("line"),
        gdk::Key::c | gdk::Key::r if with_tools => tool("circle"),
        gdk::Key::t if with_tools => tool("triangle"),
        gdk::Key::s if with_tools => tool("rectangle"),
        gdk::Key::o => Some(("win.pick-center", None)),
        gdk::Key::a => Some(("win.ai-assistant", None)),
        _ => None,
    };
    let (Some((name, target)), Some(appwindow)) = (
        action,
        canvas
            .root()
            .and_then(|r| r.downcast::<crate::RnAppWindow>().ok()),
    ) else {
        return false;
    };
    gtk4::gio::prelude::ActionGroupExt::activate_action(&appwindow, name, target.as_ref());
    true
}

/// Double-click on a geometry point (shaper only): small popover to rename it or set exact coordinates.
pub(crate) fn open_point_editor(canvas: &RnCanvas, x: f64, y: f64) {
    if canvas.engine_ref().current_pen_style_w_override() != PenStyle::Shaper {
        return;
    }
    let (doc_pos, tolerance) = {
        let engine = canvas.engine_ref();
        (
            engine
                .camera
                .transform()
                .inverse()
                .transform_point2(Vector2::new(x, y)),
            12.0 / engine.camera.total_zoom(),
        )
    };
    let Some((key, id, label, pos)) = canvas.engine_ref().figure_point_at(doc_pos, tolerance)
    else {
        // Not on a point: on a segment, offer to split it into equal parts
        let segment = canvas.engine_ref().figure_segment_at(doc_pos, tolerance);
        if let Some((key, line)) = segment {
            open_segment_splitter(canvas, x, y, key, line);
        }
        return;
    };

    let name = gtk4::Entry::builder()
        .text(label.unwrap_or_default())
        .placeholder_text("A")
        .width_chars(8)
        .build();
    let coord = |v: f64| {
        let spin = gtk4::SpinButton::with_range(-1e6, 1e6, 1.0);
        spin.set_digits(1);
        spin.set_value(v);
        spin
    };
    let (xs, ys) = (coord(pos.x), coord(pos.y));
    let apply = gtk4::Button::with_label("Áp dụng");
    apply.add_css_class("suggested-action");

    let grid = gtk4::Grid::builder()
        .row_spacing(6)
        .column_spacing(8)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    for (row, (text, widget)) in [
        ("Tên điểm", name.upcast_ref::<gtk4::Widget>()),
        ("X", xs.upcast_ref()),
        ("Y", ys.upcast_ref()),
    ]
    .into_iter()
    .enumerate()
    {
        let label = gtk4::Label::builder().label(text).xalign(0.0).build();
        grid.attach(&label, 0, row as i32, 1, 1);
        grid.attach(widget, 1, row as i32, 1, 1);
    }
    grid.attach(&apply, 0, 3, 2, 1);

    let popover = gtk4::Popover::builder()
        .child(&grid)
        .pointing_to(&gdk::Rectangle::new(x as i32, y as i32, 1, 1))
        .build();
    popover.set_parent(canvas);
    popover.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });

    let commit = glib::clone!(
        #[weak]
        canvas,
        #[weak]
        popover,
        #[weak]
        name,
        #[weak]
        xs,
        #[weak]
        ys,
        move || {
            let label = name.text().trim().to_string();
            let flags = canvas.engine_mut().update_figure_point(
                key,
                id,
                (!label.is_empty()).then_some(label),
                Vector2::new(xs.value(), ys.value()),
            );
            canvas.emit_handle_widget_flags(flags);
            popover.popdown();
        }
    );
    let c = commit.clone();
    apply.connect_clicked(move |_| c());
    let c = commit.clone();
    name.connect_activate(move |_| c());
    for spin in [&xs, &ys] {
        let c = commit.clone();
        spin.connect_activate(move |_| c());
    }

    popover.popup();
    name.grab_focus();
    name.select_region(0, -1);
}

/// Double-click on a segment: split it into equal parts with unnamed points (off until ticked).
fn open_segment_splitter(
    canvas: &RnCanvas,
    x: f64,
    y: f64,
    key: rnote_engine::store::StrokeKey,
    line: rnote_compose::geometry::LineId,
) {
    let split = gtk4::CheckButton::with_label("Chia đoạn thẳng thành các phần bằng nhau");
    let count = gtk4::SpinButton::with_range(1.0, 20.0, 1.0);
    count.set_value(1.0);
    let count_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    count_row.append(&gtk4::Label::new(Some("Số điểm chia")));
    count_row.append(&count);
    count_row.set_visible(false);
    let hint = gtk4::Label::builder()
        .label("1 điểm: trung điểm; 4 điểm: chia thành 5 phần. Các điểm không tự đặt tên.")
        .wrap(true)
        .max_width_chars(34)
        .xalign(0.0)
        .css_classes(["dim-label", "caption"])
        .visible(false)
        .build();
    let apply = gtk4::Button::with_label("Áp dụng");
    apply.add_css_class("suggested-action");
    apply.set_sensitive(false);
    split.connect_toggled(glib::clone!(
        #[weak]
        count_row,
        #[weak]
        hint,
        #[weak]
        apply,
        move |c| {
            count_row.set_visible(c.is_active());
            hint.set_visible(c.is_active());
            apply.set_sensitive(c.is_active());
        }
    ));

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    content.set_margin_top(6);
    content.set_margin_bottom(6);
    content.set_margin_start(6);
    content.set_margin_end(6);
    content.append(&split);
    content.append(&count_row);
    content.append(&hint);
    content.append(&apply);

    let popover = gtk4::Popover::builder()
        .child(&content)
        .pointing_to(&gdk::Rectangle::new(x as i32, y as i32, 1, 1))
        .build();
    popover.set_parent(canvas);
    popover.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    let commit = glib::clone!(
        #[weak]
        canvas,
        #[weak]
        popover,
        #[weak]
        count,
        #[weak]
        split,
        move || {
            if split.is_active() {
                let flags = canvas
                    .engine_mut()
                    .split_segment(key, line, count.value() as usize);
                canvas.emit_handle_widget_flags(flags);
            }
            popover.popdown();
        }
    );
    let c = commit.clone();
    apply.connect_clicked(move |_| c());
    count.connect_activate(move |_| commit());
    popover.popup();
}

pub(crate) fn handle_key_controller_key_released(
    _canvas: &RnCanvas,
    gdk_key: gdk::Key,
    gdk_modifiers: gdk::ModifierType,
) {
    trace!("canvas event key released - gdk_key: {gdk_key:?}, gdk_modifiers: {gdk_modifiers:?}");
}

pub(crate) fn handle_imcontext_text_commit(canvas: &RnCanvas, text: &str) {
    let now = Instant::now();

    let (_ep, widget_flags) = canvas.engine_mut().handle_pen_event(
        PenEvent::Text {
            text: text.to_string(),
        },
        None,
        now,
    );
    canvas.emit_handle_widget_flags(widget_flags);
}

#[allow(unused)]
fn trace_gdk_event(event: &gdk::Event) {
    let pos = event
        .position()
        .map(|(x, y)| format!("x: {x:.1}, y: {y:.1}"));
    trace!(
        msg="Gdk event",
        pos=?pos,
        device=?event.device(),
        modifier=?event.modifier_state(),
        event_type=?event.event_type(),
        tool_type=?event.device_tool().map(|t| t.tool_type()),
        input_source=?event.device().map(|d| d.source())
    );
}

/// Returns true if input should be rejected
pub(crate) fn reject_pointer_input(event: &gdk::Event, touch_drawing: bool) -> bool {
    if touch_drawing {
        if event.device().unwrap().num_touches() > 1 {
            return true;
        }
    } else {
        let event_type = event.event_type();
        if event.is_pointer_emulated()
            || event_type == gdk::EventType::TouchBegin
            || event_type == gdk::EventType::TouchUpdate
            || event_type == gdk::EventType::TouchEnd
            || event_type == gdk::EventType::TouchCancel
        {
            return true;
        }
    }
    false
}

fn event_is_stylus(event: &gdk::Event) -> bool {
    // As in gtk4 'gtkgesturestylus.c:106' we detect if the pointer is a stylus when it has a device tool
    event.device_tool().is_some()
}

fn retrieve_pointer_elements(
    canvas: &RnCanvas,
    now: Instant,
    event: &gdk::Event,
    backlog_policy: BacklogPolicy,
) -> Option<Vec<(Element, Instant)>> {
    // Retrieve the transform directly from the event, just like in `gtkgesturestylus.c`'s `get_backlog()`
    let event_native = Native::for_surface(&event.surface()?)?;
    let (surface_trans_x, surface_trans_y) = event_native.surface_transform();
    // retrieving the pressure only works when the event has a device tool (== is a stylus),
    // else we get SIGSEGV when trying to access (TODO: report this to gtk-rs)
    let is_stylus = event_is_stylus(event);
    let event_time = event.time();

    let mut elements = Vec::with_capacity(1);

    // Transforms the pos given in surface coordinate space to the canvas document coordinate space
    let transform_pos = |pos: Vector2| -> Vector2 {
        event_native
            .compute_point(
                canvas,
                &graphene::Point::from_p2d_vec(
                    pos - Vector2::new(surface_trans_x, surface_trans_y),
                ),
            )
            .map(|p| {
                canvas
                    .engine_ref()
                    .camera
                    .transform()
                    .inverse()
                    .transform_point2(p.to_p2d_vec())
            })
            .unwrap()
    };

    if event.event_type() == gdk::EventType::MotionNotify
        && backlog_policy != BacklogPolicy::Disable
    {
        let mut prev_delta = Duration::ZERO;

        let mut entries = vec![];
        for entry in event.history().into_iter().rev() {
            let available_axes = entry.flags();
            if !(available_axes.contains(gdk::AxisFlags::X)
                && available_axes.contains(gdk::AxisFlags::Y))
            {
                continue;
            }

            let entry_delta = Duration::from_millis(event_time.saturating_sub(entry.time()) as u64);
            let Some(entry_time) = now.checked_sub(entry_delta) else {
                continue;
            };

            if let BacklogPolicy::Limit(delta_limit) = backlog_policy {
                // We go back in time, so `entry_delta` will increase
                //
                // If the backlog input rate is higher than the limit, filter it out
                if entry_delta.saturating_sub(prev_delta) < delta_limit {
                    continue;
                }
            }
            prev_delta = entry_delta;

            let axes = entry.axes();
            let pos = transform_pos(Vector2::new(
                axes[crate::utils::axis_use_idx(gdk::AxisUse::X)],
                axes[crate::utils::axis_use_idx(gdk::AxisUse::Y)],
            ));
            let pressure = if is_stylus {
                axes[crate::utils::axis_use_idx(gdk::AxisUse::Pressure)]
            } else {
                Element::PRESSURE_DEFAULT
            };

            entries.push((Element::new(pos, pressure), entry_time));
        }

        elements.extend(entries.into_iter().rev());
    }

    let pos = event
        .position()
        .map(|(x, y)| transform_pos(Vector2::new(x, y)))?;

    let pressure = if is_stylus {
        event.axis(gdk::AxisUse::Pressure).unwrap()
    } else {
        Element::PRESSURE_DEFAULT
    };

    elements.push((Element::new(pos, pressure), now));

    Some(elements)
}

pub(crate) fn retrieve_button_shortcut_key(
    gdk_button: u32,
    is_stylus: bool,
) -> Option<ShortcutKey> {
    match (is_stylus, gdk_button) {
        (_, gdk::BUTTON_PRIMARY) => None,
        (false, gdk::BUTTON_SECONDARY) => Some(ShortcutKey::MouseSecondaryButton),
        (true, gdk::BUTTON_SECONDARY) => Some(ShortcutKey::StylusPrimaryButton),
        (true, gdk::BUTTON_MIDDLE) => Some(ShortcutKey::StylusSecondaryButton),
        (_, _) => None,
    }
}

pub(crate) fn retrieve_modifier_keys(modifier: gdk::ModifierType) -> HashSet<ModifierKey> {
    let mut keys = HashSet::new();

    if modifier.contains(gdk::ModifierType::SHIFT_MASK) {
        keys.insert(ModifierKey::KeyboardShift);
    }
    if modifier.contains(gdk::ModifierType::CONTROL_MASK) {
        keys.insert(ModifierKey::KeyboardCtrl);
    }
    if modifier.contains(gdk::ModifierType::ALT_MASK) {
        keys.insert(ModifierKey::KeyboardAlt);
    }

    keys
}

fn retrieve_pen_mode(event: &gdk::Event) -> Option<PenMode> {
    let device_tool = event.device_tool()?;
    match device_tool.tool_type() {
        gdk::DeviceToolType::Pen => Some(PenMode::Pen),
        gdk::DeviceToolType::Eraser => Some(PenMode::Eraser),
        _ => None,
    }
}

pub(crate) fn retrieve_keyboard_shortcut_key(
    gdk_key: gdk::Key,
    modifier: gdk::ModifierType,
) -> Option<ShortcutKey> {
    match gdk_key {
        gdk::Key::space if modifier.contains(gdk::ModifierType::CONTROL_MASK) => {
            Some(ShortcutKey::KeyboardCtrlSpace)
        }
        _ => None,
    }
}

pub(crate) fn retrieve_keyboard_key(gdk_key: gdk::Key) -> KeyboardKey {
    if let Some(keychar) = gdk_key.to_unicode() {
        KeyboardKey::Unicode(keychar).filter_convert_unicode_control_chars()
    } else {
        // Mapping based on https://developer.mozilla.org/en-US/docs/Web/API/UI_Events/Keyboard_event_key_values
        match gdk_key {
            gdk::Key::BackSpace => KeyboardKey::BackSpace,
            gdk::Key::Tab => KeyboardKey::HorizontalTab,
            gdk::Key::KP_Tab => KeyboardKey::HorizontalTab,
            gdk::Key::ISO_Left_Tab => KeyboardKey::HorizontalTab,
            gdk::Key::Linefeed => KeyboardKey::Linefeed,
            gdk::Key::Return => KeyboardKey::CarriageReturn,
            gdk::Key::KP_Enter => KeyboardKey::CarriageReturn,
            gdk::Key::ISO_Enter => KeyboardKey::CarriageReturn,
            gdk::Key::_3270_Enter => KeyboardKey::CarriageReturn,
            gdk::Key::Escape => KeyboardKey::Escape,
            gdk::Key::Delete => KeyboardKey::Delete,
            gdk::Key::KP_Delete => KeyboardKey::Delete,
            gdk::Key::Down => KeyboardKey::NavDown,
            gdk::Key::KP_Down => KeyboardKey::NavDown,
            gdk::Key::Up => KeyboardKey::NavUp,
            gdk::Key::KP_Up => KeyboardKey::NavUp,
            gdk::Key::Left => KeyboardKey::NavLeft,
            gdk::Key::KP_Left => KeyboardKey::NavLeft,
            gdk::Key::Right => KeyboardKey::NavRight,
            gdk::Key::KP_Right => KeyboardKey::NavRight,
            gdk::Key::Shift_L => KeyboardKey::ShiftLeft,
            gdk::Key::Shift_R => KeyboardKey::ShiftRight,
            gdk::Key::Control_L => KeyboardKey::CtrlLeft,
            gdk::Key::Control_R => KeyboardKey::CtrlRight,
            gdk::Key::Home => KeyboardKey::Home,
            gdk::Key::KP_Home => KeyboardKey::Home,
            gdk::Key::End => KeyboardKey::End,
            gdk::Key::KP_End => KeyboardKey::End,
            _ => KeyboardKey::Unsupported,
        }
    }
}
