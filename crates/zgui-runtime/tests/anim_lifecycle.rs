//! What a lifecycle handler is told about the animation it is being told about.
//!
//! Everything that keeps content on the screen for its exit animation is written the same way, and
//! there is no other way to write it: change the state the sheet animates on, wait for the end
//! event, and *then* ask whether anything is still running — because a second animation may have
//! started while the first was going, and content unmounted on the first end would cut the rest of
//! it off.
//!
//! That question has to be answered about the moment the handler is standing in. A frame that
//! published the counts only at its end answers it with the number taken *before* the animation the
//! handler is being told about had finished, so the answer is always "still running", the content
//! waits for an end that has already happened, and it is never unmounted at all. Nothing about the
//! animation looks wrong — it runs and it ends — and the surface simply stays, invisible, over the
//! window, swallowing every press.
//!
//! Both tests here drive a real window over the headless platform: a real sheet, a real cascade, a
//! real transition and the real event that ends it.

mod support;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use zgui_geom::{CssPx, Point};
use zgui_platform::SurfaceEvent;
use zgui_reactive::RwSignal;
use zgui_reactive::prelude::{Get, GetUntracked, Set};
use zgui_view::{BuildCx, IntoView, NodeRef, View};
use zgui_vocab::{Modifiers, PointerAction, PointerEvent, Timestamp};

/// A little more than one frame at the surface's refresh rate.
const FRAME: Duration = Duration::from_millis(17);

/// A box whose background moves when the pointer arrives, so something genuinely runs and ends.
const HOVER_CSS: &str = "root { display: block; width: 400px; height: 300px }
                         .btn { display: block; width: 200px; height: 100px;
                                background-color: rgb(16, 16, 16);
                                transition: background-color 200ms linear }
                         .btn:hover { background-color: rgb(240, 240, 240) }";

/// Runs frames until nothing is animating, or for long enough that nothing ever will be.
fn settle_animations(harness: &mut zgui_platform_headless::Harness<zgui_runtime::Runtime>) {
    for _ in 0..60 {
        harness.advance(FRAME);
        harness.settle(8);
    }
}

#[test]
fn a_transition_end_handler_is_told_the_transition_that_ended_is_no_longer_running() {
    let held: Rc<Cell<Option<NodeRef>>> = Rc::default();
    let seen: Rc<Cell<Option<usize>>> = Rc::default();
    let recorded = Rc::clone(&held);
    let record_seen = Rc::clone(&seen);

    let mut harness = support::app(HOVER_CSS, move |cx: &mut BuildCx<'_>| {
        let handle = NodeRef::new();
        recorded.set(Some(handle));
        let record_seen = Rc::clone(&record_seen);
        let view = zgui_elements::r#box()
            .class("btn")
            .node_ref(handle)
            .on(
                zgui_view::events::TRANSITION_END,
                move |_ev: &mut zgui_view::EventCx<'_, zgui_view::events::TransitionEnd>| {
                    record_seen.set(Some(handle.running_animations()));
                },
            )
            .into_view();
        Box::new(view.build(cx)) as Box<dyn zgui_view::Anchor>
    });
    harness.settle(8);

    harness.deliver_to_first(SurfaceEvent::Pointer {
        event: PointerEvent::mouse(Point::new(CssPx(20.0), CssPx(20.0))),
        action: PointerAction::Moved,
        modifiers: Modifiers::NONE,
        timestamp: Timestamp::ORIGIN,
    });
    harness.settle(4);
    harness.advance(FRAME);
    harness.settle(4);

    // The control. Without a transition that really started there is no end event to be told about,
    // and the assertion below would pass by never running.
    assert_eq!(
        held.get().expect("the view was built").running_animations(),
        1,
        "no transition started, so nothing here is being tested"
    );

    settle_animations(&mut harness);

    assert_eq!(
        seen.get(),
        Some(0),
        "the handler for the end of the only transition on the element was told it is still \
         running, so anything waiting for that answer waits for ever"
    );
}

// ---- the whole behaviour the number exists for -------------------------------------------------

/// A surface that fades out, and a frame around it that does not move.
const EXIT_CSS: &str = "root { display: block; width: 400px; height: 300px }
                        .surface { display: block; width: 200px; height: 100px;
                                   background-color: rgb(30, 30, 30);
                                   opacity: 1;
                                   transition: opacity 200ms linear }
                        .surface[data-state=\"closed\"] { opacity: 0 }";

/// How many elements in the window carry `class`.
fn count(harness: &zgui_platform_headless::Harness<zgui_runtime::Runtime>, class: &str) -> usize {
    let window = harness
        .app()
        .windows()
        .first()
        .expect("the application opened a window");
    let document = window.document().borrow();
    let store = document.store();
    let wanted = zgui_interned::ClassName::new(class);
    (0..store.slot_count())
        .map(|slot| zgui_dom::NodeIndex::new(slot as u32))
        .filter(|index| store.try_core(*index).is_some())
        .filter(|index| {
            store
                .classes_of(*index)
                .iter()
                .any(|held| held.as_ref() == wanted.as_str())
        })
        .count()
}

#[test]
fn content_kept_mounted_for_its_exit_transition_is_unmounted_when_that_transition_ends() {
    // The pattern every floating surface in a component library is built out of, written the only
    // way it can be written: nothing here guesses a duration, and the unmount is decided by the end
    // event plus the answer to "is anything still running on me?".
    let mounted = RwSignal::new(true);
    let leaving = RwSignal::new(false);

    let mut harness = support::app(EXIT_CSS, move |cx: &mut BuildCx<'_>| {
        let view = zgui_view::Show::new(
            move || mounted.get(),
            move || {
                let handle = NodeRef::new();
                zgui_view::AnyView::new(
                    zgui_elements::r#box()
                        .class("surface")
                        .node_ref(handle)
                        .attribute(zgui_view::AttrName::new("data-state"), move || {
                            Some(if leaving.get() { "closed" } else { "open" }.to_owned())
                        })
                        .on(
                            zgui_view::events::TRANSITION_END,
                            move |_ev: &mut zgui_view::EventCx<
                                '_,
                                zgui_view::events::TransitionEnd,
                            >| {
                                if leaving.get_untracked() && handle.running_animations() == 0 {
                                    mounted.set(false);
                                }
                            },
                        ),
                )
            },
        )
        .fallback(|| zgui_view::AnyView::new(()))
        .into_view();
        Box::new(view.build(cx)) as Box<dyn zgui_view::Anchor>
    });
    harness.settle(8);
    assert_eq!(
        count(&harness, "surface"),
        1,
        "the surface is on the screen"
    );

    leaving.set(true);
    harness.settle(8);
    harness.advance(FRAME);
    harness.settle(8);
    assert_eq!(
        count(&harness, "surface"),
        1,
        "the surface left before a single frame of its exit was drawn"
    );

    settle_animations(&mut harness);
    assert_eq!(
        count(&harness, "surface"),
        0,
        "the exit transition ended and the surface was never taken away, so it is still over the \
         window with nothing visible on it"
    );
}

/// A surface whose exit animation takes no time, as a theme with its motion turned off has it.
const INSTANT_EXIT_CSS: &str = "root { display: block; width: 400px; height: 300px }
                                .surface { display: block; width: 200px; height: 100px;
                                           background-color: rgb(30, 30, 30) }
                                .surface[data-state=\"closed\"] { animation: leave 0s both }
                                @keyframes leave { to { opacity: 0 } }";

#[test]
fn content_kept_mounted_for_an_exit_animation_of_no_length_is_unmounted_when_it_ends() {
    let mounted = RwSignal::new(true);
    let leaving = RwSignal::new(false);

    let mut harness = support::app(INSTANT_EXIT_CSS, move |cx: &mut BuildCx<'_>| {
        let view = zgui_view::Show::new(
            move || mounted.get(),
            move || {
                let handle = NodeRef::new();
                zgui_view::AnyView::new(
                    zgui_elements::r#box()
                        .class("surface")
                        .node_ref(handle)
                        .attribute(zgui_view::AttrName::new("data-state"), move || {
                            Some(if leaving.get() { "closed" } else { "open" }.to_owned())
                        })
                        .on(
                            zgui_view::events::ANIMATION_END,
                            move |_ev: &mut zgui_view::EventCx<
                                '_,
                                zgui_view::events::AnimationEnd,
                            >| {
                                if leaving.get_untracked() && handle.running_animations() == 0 {
                                    mounted.set(false);
                                }
                            },
                        ),
                )
            },
        )
        .fallback(|| zgui_view::AnyView::new(()))
        .into_view();
        Box::new(view.build(cx)) as Box<dyn zgui_view::Anchor>
    });
    harness.settle(8);
    assert_eq!(
        count(&harness, "surface"),
        1,
        "the surface is on the screen"
    );

    leaving.set(true);
    harness.settle(8);
    for _ in 0..4 {
        harness.advance(FRAME);
        harness.settle(8);
    }
    assert_eq!(
        count(&harness, "surface"),
        0,
        "the exit of no length ended and the surface was never taken away"
    );
}

const HIDE_ON_CLICK_CSS: &str = "root { display: block; width: 400px; height: 300px }
                                 .header { display: block; width: 200px; height: 100px }
                                 .header.hidden { display: none }
                                 .wrap { display: block; width: 200px; height: 100px }
                                 .btn { display: block; width: 200px; height: 100px;
                                        background-color: rgb(16, 16, 16);
                                        transition: background-color 200ms linear }
                                 .btn:hover { background-color: rgb(240, 240, 240) }
                                 .btn:hover .icon { opacity: 0 }
                                 .icon { display: block; width: 16px; height: 16px; opacity: 1 }";

#[test]
fn clicking_a_hover_transitioning_button_that_hides_its_ancestor_does_not_panic() {
    let hidden = RwSignal::new(false);
    let btn_ref: Rc<Cell<Option<NodeRef>>> = Rc::default();
    let record_btn = Rc::clone(&btn_ref);

    let mut harness = support::app(HIDE_ON_CLICK_CSS, move |cx: &mut BuildCx<'_>| {
        let handle = NodeRef::new();
        record_btn.set(Some(handle));
        let view = zgui_elements::r#box()
            .class("header")
            .class_toggle(zgui_view::ClassName::new("hidden"), move || hidden.get())
            .child(
                zgui_elements::r#box().class("wrap").child(
                    zgui_elements::r#box()
                        .class("btn")
                        .node_ref(handle)
                        .on(
                            zgui_view::events::CLICK,
                            move |_ev: &mut zgui_view::EventCx<'_, zgui_view::events::Click>| {
                                hidden.set(true);
                            },
                        )
                        .child(zgui_elements::r#box().class("icon")),
                ),
            )
            .into_view();
        Box::new(view.build(cx)) as Box<dyn zgui_view::Anchor>
    });
    harness.settle(8);

    let at = Point::new(CssPx(20.0), CssPx(20.0));
    harness.deliver_to_first(SurfaceEvent::Pointer {
        event: PointerEvent::mouse(at),
        action: PointerAction::Moved,
        modifiers: Modifiers::NONE,
        timestamp: Timestamp::ORIGIN,
    });
    harness.pump();
    harness.advance(FRAME);
    harness.pump();

    assert_eq!(
        btn_ref
            .get()
            .expect("the button was built")
            .running_animations(),
        1,
        "hover transition must be active before clicking"
    );

    let t1 = Timestamp::from_origin(FRAME);
    harness.deliver_to_first(SurfaceEvent::Pointer {
        event: PointerEvent::mouse(at).with_button(zgui_vocab::PointerButton::Primary),
        action: PointerAction::Pressed,
        modifiers: Modifiers::NONE,
        timestamp: t1,
    });
    harness.pump();
    harness.advance(FRAME);
    harness.pump();

    let t2 = Timestamp::from_origin(FRAME * 2);
    harness.deliver_to_first(SurfaceEvent::Pointer {
        event: PointerEvent::mouse(at).with_button(zgui_vocab::PointerButton::Primary),
        action: PointerAction::Released,
        modifiers: Modifiers::NONE,
        timestamp: t2,
    });
    harness.pump();
    assert!(hidden.get_untracked(), "clicking the button hid its header");

    // Frame immediately after hiding: rehit recorded a hover-leave snapshot on the hidden button
    // and the animator retired its paint override.
    for _ in 0..8 {
        harness.advance(FRAME);
        harness.pump();
    }

    // Restoring the header styles the button again cleanly.
    hidden.set(false);
    harness.settle(8);
    assert!(
        btn_ref
            .get()
            .expect("the button was built")
            .window_bounds()
            .is_some(),
        "showing the header again lays out the button"
    );
    harness.shut_down();
}

const SCALE_ENTER_CSS: &str = "root { display: block; width: 400px; height: 300px }
                               .toast { display: block; width: 240px; height: 48px;
                                        font-size: 14px; color: rgb(20, 20, 20);
                                        transform: translateY(0px) scale(1);
                                        animation: toast-in 160ms ease-out both }
                               @keyframes toast-in {
                                   from { opacity: 0; transform: translateY(-8px) scale(0.985) }
                                   to { opacity: 1; transform: translateY(0px) scale(1) }
                               }
                               .resting { display: block; width: 240px; height: 48px;
                                          font-size: 14px; color: rgb(20, 20, 20);
                                          transform: scale(0.96) }";

#[test]
fn a_slight_scale_enter_animation_keeps_text_on_the_atlas_from_its_first_frame() {
    let show = RwSignal::new(false);
    let mut harness = support::app_with_text(SCALE_ENTER_CSS, move |cx: &mut BuildCx<'_>| {
        let view = zgui_view::Show::new(
            move || show.get(),
            || {
                zgui_view::AnyView::new(
                    zgui_elements::r#box()
                        .class("toast")
                        .child("Notification text"),
                )
            },
        )
        .fallback(|| zgui_view::AnyView::new(()))
        .into_view();
        Box::new(view.build(cx)) as Box<dyn zgui_view::Anchor>
    });
    harness.settle(8);

    // Mount the toast: its very first painted frame starts the 0.985 -> 1.0 keyframe animation
    // before any animation tick has learnt a travel band for its coordinate system.
    show.set(true);
    harness.pump();

    let first_frame_vectors = harness.app().windows()[0].scene().primitives.vectors.len();
    assert_eq!(
        first_frame_vectors, 0,
        "first frame of a slight upright scale enter animation must stay on the glyph atlas \
         rather than promoting text to vector outlines"
    );

    // Every frame through settlement must also stay off the vector path.
    for _ in 0..16 {
        harness.advance(FRAME);
        harness.pump();
        assert_eq!(
            harness.app().windows()[0].scene().primitives.vectors.len(),
            0,
            "mid-flight and settled frames of a slight scale animation must not emit vector text"
        );
    }
    harness.shut_down();

    // Control: the same slight upright scale held at rest (no animation) still draws crisp
    // vector outlines.
    let mut resting = support::app_with_text(SCALE_ENTER_CSS, |cx: &mut BuildCx<'_>| {
        let view = zgui_elements::r#box()
            .class("resting")
            .child("Resting scaled text")
            .into_view();
        Box::new(view.build(cx)) as Box<dyn zgui_view::Anchor>
    });
    resting.settle(8);
    assert!(
        !resting.app().windows()[0]
            .scene()
            .primitives
            .vectors
            .is_empty(),
        "a static upright scale at rest must still promote text to vector outlines"
    );
    resting.shut_down();
}
