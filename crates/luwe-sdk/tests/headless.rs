//! Headless runtime evidence for TC-tech-76 / AC-76 / AC-132. These tests run
//! in their own process and verify the runtime works without any display or
//! GTK initialization.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use luwe_sdk::{
    AccessibilityPreferences, ActionId, Availability, BlurSupport, BusinessStatus, Button,
    Capability, CapabilityFallback, CapabilityOutcome, CapabilityRequest, CompositingState,
    ContainerModel, ContrastMode, ControlHandle, ControlId, ControlModel, CornerRadiusSupport,
    Direction, DisplayTokens, ExtendedControlModel, Field, FieldStatus, HeadlessRuntime, ItemId,
    LayoutSpec, MaterialContrast, MaterialSupport, NodeId, PasswordModel, PasswordState,
    PasswordSubmission, PresentationIntent, PresentationScope, PresentationValue,
    ResolvedPresentation, ResourceDescriptor, ResourceHandle, ResourceId, SecretValue,
    ShadowSupport, SliderModel, SurfaceSpec, ThemeVariant, UiError, UserEvent, UserEventKind,
    ViewLifecycle, ViewModel, ViewNode, WindowSpec,
};

fn button_model(label: &str) -> ViewModel {
    let root = NodeId::new("root");
    let button = NodeId::new("primary.apply");
    ViewModel {
        root: root.clone(),
        nodes: vec![
            ViewNode::Container(ContainerModel {
                id: root,
                layout: LayoutSpec::default(),
                children: vec![button.clone()],
            }),
            ViewNode::Control(ControlModel::Button(Button {
                control_id: ControlId::new("primary.apply"),
                action_id: ActionId::new("primary.apply"),
                label: label.to_string(),
                availability: Availability::Enabled,
                status: BusinessStatus::Idle,
                helper_text: None,
                direction: Direction::Ltr,
            })),
        ],
    }
}

fn all_available() -> ResolvedPresentation {
    ResolvedPresentation {
        theme_variant: PresentationValue::Available(ThemeVariant::Light),
        contrast_mode: PresentationValue::Available(ContrastMode::Standard),
        reduced_transparency: PresentationValue::Available(false),
        compositing_state: PresentationValue::Available(CompositingState::Composited),
        material_support: PresentationValue::Available(true),
        blur_support: PresentationValue::Available(true),
        shadow_support: PresentationValue::Available(true),
        corner_radius_support: PresentationValue::Available(true),
        material_contrast: PresentationValue::Available(false),
    }
}

fn click_event(view: luwe_sdk::ViewId, revision: i64) -> UserEvent {
    UserEvent {
        view_id: view,
        control_id: ControlId::new("primary.apply"),
        action_id: ActionId::new("primary.apply"),
        revision,
        kind: UserEventKind::Activated,
    }
}

#[test]
fn headless_runtime_is_deterministic_without_gtk() {
    assert!(!gtk4::is_initialized(), "tests must not initialize GTK");
    let runtime = HeadlessRuntime::new().expect("headless runtime starts");
    assert!(
        !gtk4::is_initialized(),
        "runtime startup must not touch GTK"
    );
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    let window = runtime
        .open_window(WindowSpec::new("Headless", surface.id()))
        .expect("window");
    let view = window
        .set_root(button_model("Apply"), 0)
        .expect("root view");
    let snapshot = runtime.snapshot(&window).expect("snapshot");
    assert_eq!(snapshot.lifecycle, luwe_sdk::WindowLifecycle::Open);
    assert_eq!(snapshot.surface_id, surface.id());
    assert_eq!(snapshot.view.expect("bound view").revision, 0);
    assert_eq!(snapshot.focus, Some(NodeId::new("root")));
    assert_eq!(snapshot.presentation.revision, 0);
    assert_eq!(snapshot.surface_presentation.revision, 0);
    assert_eq!(
        view.id().map(|id| id.runtime_id),
        Some(runtime.runtime_id())
    );
    assert!(!gtk4::is_initialized(), "operations must not touch GTK");

    let profile = runtime.capabilities();
    assert_eq!(profile.api_version(), 1);
    assert_eq!(profile.capabilities().len(), 9);
    let second = HeadlessRuntime::new().expect("second runtime");
    assert_eq!(profile.capabilities(), second.capabilities().capabilities());
    for capability in Capability::ALL {
        let resolved = profile.get(capability).expect("all groups reported");
        if capability == Capability::ProtectedInput {
            assert!(matches!(
                resolved.outcome,
                CapabilityOutcome::Available { .. }
            ));
        } else {
            assert!(matches!(
                resolved.outcome,
                CapabilityOutcome::Unavailable { .. }
            ));
        }
    }
    runtime.shutdown();
}

#[test]
fn capability_requirements_fail_required_and_report_optional_fallback() {
    let error = HeadlessRuntime::with_requirements(&[CapabilityRequest::required(
        Capability::WindowContainersLayout,
    )])
    .err()
    .expect("required graphical capability is unavailable");
    assert_eq!(error.code(), "CapabilityUnavailable");
    assert_eq!(error.operation(), "negotiate_capabilities");

    let runtime = HeadlessRuntime::with_requirements(&[
        CapabilityRequest::optional(Capability::CustomCanvas, CapabilityFallback::HideAffordance),
        CapabilityRequest::optional(Capability::Clipboard, CapabilityFallback::DisableAction),
    ])
    .expect("optional capabilities resolve with fallbacks");
    let resolved = runtime
        .capabilities()
        .get(Capability::CustomCanvas)
        .expect("entry");
    assert!(matches!(
        resolved.outcome,
        CapabilityOutcome::Unavailable {
            fallback: Some(CapabilityFallback::HideAffordance),
            ..
        }
    ));
    let clipboard = runtime
        .capabilities()
        .get(Capability::Clipboard)
        .expect("entry");
    assert!(matches!(
        clipboard.outcome,
        CapabilityOutcome::Unavailable {
            fallback: Some(CapabilityFallback::DisableAction),
            ..
        }
    ));
    runtime.shutdown();
}

#[test]
fn surface_and_window_lifecycle_errors_are_runtime_scoped() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let other = HeadlessRuntime::new().expect("other runtime");

    let unknown_surface = luwe_sdk::SurfaceId {
        runtime_id: runtime.runtime_id(),
        value: 999,
    };
    assert_eq!(
        runtime.get_surface(unknown_surface).unwrap_err().code(),
        "SurfaceNotFound"
    );
    let foreign_surface = other
        .create_surface(SurfaceSpec::new("foreign"))
        .expect("foreign surface");
    assert_eq!(
        runtime
            .get_surface(foreign_surface.id())
            .unwrap_err()
            .code(),
        "WrongRuntime"
    );
    assert_eq!(
        runtime
            .open_window(WindowSpec::new("Bad", foreign_surface.id()))
            .unwrap_err()
            .code(),
        "WrongRuntime"
    );
    assert_eq!(
        runtime
            .open_window(WindowSpec::new("Missing", unknown_surface))
            .unwrap_err()
            .code(),
        "SurfaceNotFound"
    );

    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    let same = runtime
        .get_surface(surface.id())
        .expect("get same-runtime surface");
    assert_eq!(same.id(), surface.id());
    let window = runtime
        .open_window(WindowSpec::new("Window", surface.id()))
        .expect("window");
    let view = window.set_root(button_model("Apply"), 0).expect("view");

    assert_eq!(surface.close().unwrap_err().code(), "SurfaceInUse");
    assert_eq!(
        runtime
            .presentation(PresentationScope::Surface(surface.id()))
            .unwrap()
            .revision,
        0
    );

    window.close().expect("close window");
    assert_eq!(window.close().unwrap_err().code(), "WindowClosed");
    assert_eq!(
        runtime.snapshot(&window).unwrap_err().code(),
        "WindowClosed"
    );
    // Closing the window invalidates handles owned by that window.
    assert_eq!(
        view.update(button_model("Later"), 1).unwrap_err().code(),
        "StaleHandle"
    );
    let window_presentation = runtime
        .presentation(PresentationScope::Window(window.id()))
        .unwrap_err();
    assert_eq!(window_presentation.code(), "WindowClosed");

    surface
        .close()
        .expect("surface closes once windows are closed");
    assert_eq!(surface.close().unwrap_err().code(), "SurfaceClosed");
    assert_eq!(
        runtime.get_surface(surface.id()).unwrap_err().code(),
        "SurfaceClosed"
    );
    assert_eq!(
        runtime
            .open_window(WindowSpec::new("Closed", surface.id()))
            .unwrap_err()
            .code(),
        "SurfaceClosed"
    );
    assert_eq!(
        runtime
            .presentation(PresentationScope::Surface(surface.id()))
            .unwrap_err()
            .code(),
        "SurfaceClosed"
    );
    assert_eq!(
        runtime
            .presentation_events(PresentationScope::Surface(surface.id()))
            .err()
            .expect("closed surface")
            .code(),
        "SurfaceClosed"
    );

    let unknown_window = luwe_sdk::WindowId {
        runtime_id: runtime.runtime_id(),
        value: 999,
    };
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(unknown_window))
            .unwrap_err()
            .code(),
        "WindowNotFound"
    );
    let foreign_window = other
        .open_window(WindowSpec::new(
            "Foreign",
            other.create_surface(SurfaceSpec::new("s")).unwrap().id(),
        ))
        .expect("foreign window");
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(foreign_window.id()))
            .unwrap_err()
            .code(),
        "WrongRuntime"
    );
    let foreign_snapshot = runtime.snapshot(&foreign_window).unwrap_err();
    assert_eq!(foreign_snapshot.code(), "WrongRuntime");

    runtime.shutdown();
    other.shutdown();
}

#[test]
fn revisions_are_strictly_increasing_and_rejections_are_atomic() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    let window = runtime
        .open_window(WindowSpec::new("Window", surface.id()))
        .expect("window");

    assert_eq!(
        window
            .set_root(button_model("Apply"), -1)
            .unwrap_err()
            .code(),
        "InvalidArgument"
    );
    let view = window
        .set_root(button_model("Apply"), 0)
        .expect("first root");
    let initial = runtime.snapshot(&window).expect("snapshot");
    assert_eq!(initial.view.as_ref().unwrap().revision, 0);
    assert_eq!(
        initial.view.as_ref().unwrap().lifecycle,
        ViewLifecycle::Bound
    );

    let event = click_event(view.id().unwrap(), 0);
    runtime.inject(event.clone()).expect("inject");
    assert_eq!(
        runtime.snapshot(&window).unwrap().pending_events,
        vec![event.clone()]
    );

    assert_eq!(
        view.update(button_model("Other"), 0).unwrap_err().code(),
        "InvalidArgument"
    );
    assert_eq!(
        view.update(button_model("Other"), -1).unwrap_err().code(),
        "InvalidArgument"
    );
    let after_reject = runtime.snapshot(&window).expect("snapshot");
    assert_eq!(after_reject.view.as_ref().unwrap().revision, 0);
    assert_eq!(
        after_reject.view.as_ref().unwrap().model,
        button_model("Apply")
    );
    assert_eq!(after_reject.pending_events, vec![event]);

    view.update(button_model("Later"), 5)
        .expect("strictly greater revision");
    let updated = runtime.snapshot(&window).expect("snapshot");
    assert_eq!(updated.view.as_ref().unwrap().revision, 5);
    assert_eq!(
        updated.view.as_ref().unwrap().lifecycle,
        ViewLifecycle::Updated
    );
    assert_eq!(updated.view.as_ref().unwrap().model, button_model("Later"));
    assert_eq!(
        view.update(button_model("Stale"), 5).unwrap_err().code(),
        "InvalidArgument"
    );

    // Replacing the root closes the previous view handle.
    let replacement = window
        .set_root(button_model("Replacement"), 1)
        .expect("new root");
    assert_eq!(
        view.update(button_model("Old"), 6).unwrap_err().code(),
        "StaleHandle"
    );
    assert_eq!(
        replacement.id().unwrap().value,
        view.id().unwrap().value + 1
    );

    runtime.shutdown();
}

#[test]
fn events_preserve_order_and_close_with_a_terminal_signal() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    let window = runtime
        .open_window(WindowSpec::new("Window", surface.id()))
        .expect("window");
    let view = window.set_root(button_model("Apply"), 0).expect("view");
    let view_id = view.id().unwrap();
    let stream = view.events();

    let first = click_event(view_id, 0);
    let second = UserEvent {
        kind: UserEventKind::FieldEditRequested {
            value: "typed".to_string(),
        },
        ..click_event(view_id, 0)
    };
    assert_eq!(
        runtime
            .inject(UserEvent {
                kind: UserEventKind::Activated,
                control_id: ControlId::new("missing.control"),
                ..click_event(view_id, 0)
            })
            .unwrap_err()
            .code(),
        "InvalidArgument"
    );
    assert_eq!(
        runtime.inject(click_event(view_id, 3)).unwrap_err().code(),
        "InvalidArgument"
    );
    runtime.inject(first.clone()).expect("first");
    runtime.inject(second.clone()).expect("second");
    assert_eq!(stream.try_next().unwrap(), Some(first.clone()));
    assert_eq!(stream.try_next().unwrap(), Some(second.clone()));
    assert_eq!(stream.try_next().unwrap(), None);

    let other = HeadlessRuntime::new().expect("other");
    assert_eq!(
        other.inject(click_event(view_id, 0)).unwrap_err().code(),
        "WrongRuntime"
    );

    let pending_stream = view.events();
    runtime.inject(first.clone()).expect("pending before close");
    window.close().expect("close window");
    // Closing a view cancels undelivered events with a terminal ViewClosed.
    assert_eq!(pending_stream.try_next().unwrap_err().code(), "ViewClosed");
    assert_eq!(pending_stream.try_next().unwrap_err().code(), "ViewClosed");
    assert_eq!(
        runtime.inject(click_event(view_id, 0)).unwrap_err().code(),
        "ViewClosed"
    );
    assert_eq!(
        view.update(button_model("After"), 1).unwrap_err().code(),
        "StaleHandle"
    );
    assert_eq!(view.events().try_next().unwrap_err().code(), "ViewClosed");
    runtime.shutdown();
}

#[test]
fn resources_validate_and_reject_stale_handles() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let handle = runtime
        .register_resource(ResourceDescriptor::new(
            ResourceId::new("icons.apply"),
            "image/svg+xml",
            b"<svg/>".to_vec(),
        ))
        .expect("resource");
    let resolved = runtime.resolve_resource(&handle).expect("resolve");
    assert_eq!(resolved.id, handle.resource_id);
    assert_eq!(resolved.media_type, "image/svg+xml");
    assert_eq!(resolved.data, b"<svg/>");

    assert_eq!(
        runtime
            .register_resource(ResourceDescriptor::new(
                ResourceId::new(""),
                "text/plain",
                vec![]
            ))
            .unwrap_err()
            .code(),
        "ResourceInvalid"
    );
    let stale = ResourceHandle {
        resource_id: handle.resource_id.clone(),
        generation: handle.generation + 1,
    };
    assert_eq!(
        runtime.resolve_resource(&stale).unwrap_err().code(),
        "StaleHandle"
    );
    let missing = ResourceHandle {
        resource_id: ResourceId::new("icons.missing"),
        generation: handle.generation,
    };
    assert_eq!(
        runtime.resolve_resource(&missing).unwrap_err().code(),
        "ResourceNotFound"
    );
    runtime.shutdown();
}

struct PresentationFixture {
    runtime: HeadlessRuntime,
    surface: luwe_sdk::SurfaceHandle,
    inheriting: luwe_sdk::WindowHandle,
    overriding: luwe_sdk::WindowHandle,
    unrelated: luwe_sdk::SurfaceHandle,
    unrelated_window: luwe_sdk::WindowHandle,
}

fn presentation_fixture() -> PresentationFixture {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    let overriding_intent = PresentationIntent {
        blur_support: Some(false),
        contrast_mode: Some(ContrastMode::High),
        ..PresentationIntent::default()
    };
    let inheriting = runtime
        .open_window(WindowSpec::new("Inheriting", surface.id()))
        .expect("inheriting window");
    let overriding = runtime
        .open_window(
            WindowSpec::new("Overriding", surface.id()).with_presentation(overriding_intent),
        )
        .expect("overriding window");
    let unrelated = runtime
        .create_surface(SurfaceSpec::new("other"))
        .expect("second surface");
    let unrelated_window = runtime
        .open_window(WindowSpec::new("Other", unrelated.id()))
        .expect("unrelated window");
    PresentationFixture {
        runtime,
        surface,
        inheriting,
        overriding,
        unrelated,
        unrelated_window,
    }
}

#[test]
fn presentation_fields_map_one_by_one_with_decorations() {
    let fixture = presentation_fixture();
    let runtime = &fixture.runtime;
    assert_eq!(
        runtime
            .presentation(PresentationScope::Surface(fixture.surface.id()))
            .unwrap()
            .revision,
        0
    );
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(fixture.inheriting.id()))
            .unwrap()
            .revision,
        0
    );
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(fixture.overriding.id()))
            .unwrap()
            .revision,
        0
    );

    runtime
        .inject_presentation(
            PresentationScope::Surface(fixture.surface.id()),
            all_available(),
        )
        .expect("surface presentation");
    let inherited = runtime
        .presentation(PresentationScope::Window(fixture.inheriting.id()))
        .unwrap();
    assert_eq!(inherited.revision, 1);
    assert_eq!(inherited.value, all_available());
    let overridden = runtime
        .presentation(PresentationScope::Window(fixture.overriding.id()))
        .unwrap();
    assert_eq!(overridden.revision, 1);
    assert_eq!(
        overridden.value.blur_support,
        PresentationValue::Available(false)
    );
    assert_eq!(
        overridden.value.contrast_mode,
        PresentationValue::Available(ContrastMode::High)
    );
    // Explicit false wins over an available base of true; every other field
    // inherits the surface value.
    assert_eq!(
        overridden.value.shadow_support,
        PresentationValue::Available(true)
    );
    assert_eq!(
        overridden.value.corner_radius_support,
        PresentationValue::Available(true)
    );
    assert_eq!(
        overridden.value.material_contrast,
        PresentationValue::Available(false)
    );

    // Available(false) is distinct from Unavailable and Unknown.
    let false_value = PresentationValue::Available::<BlurSupport>(false);
    assert_ne!(false_value, PresentationValue::Unavailable("x".to_string()));
    assert_ne!(false_value, PresentationValue::Unknown("x".to_string()));
    assert_ne!(
        PresentationValue::<ShadowSupport>::Unavailable("x".to_string()),
        PresentationValue::Unknown("x".to_string())
    );

    // A base Unavailable or Unknown keeps its state and reason even when the
    // window has an explicit request.
    runtime
        .inject_presentation(
            PresentationScope::Surface(fixture.surface.id()),
            ResolvedPresentation::uniform_unavailable("platform hides inputs"),
        )
        .expect("unavailable base");
    let unavailable = runtime
        .presentation(PresentationScope::Window(fixture.overriding.id()))
        .unwrap();
    assert_eq!(
        unavailable.value.blur_support,
        PresentationValue::Unavailable("platform hides inputs".to_string())
    );
    runtime
        .inject_presentation(
            PresentationScope::Surface(fixture.surface.id()),
            ResolvedPresentation::uniform_unknown("waiting for compositor"),
        )
        .expect("unknown base");
    let unknown = runtime
        .presentation(PresentationScope::Window(fixture.overriding.id()))
        .unwrap();
    assert_eq!(
        unknown.value.blur_support,
        PresentationValue::Unknown("waiting for compositor".to_string())
    );
    assert_eq!(
        unknown.value.corner_radius_support,
        PresentationValue::Unknown("waiting for compositor".to_string())
    );

    // Unrelated surface and window never receive the changes.
    assert_eq!(
        runtime
            .presentation(PresentationScope::Surface(fixture.unrelated.id()))
            .unwrap()
            .revision,
        0
    );
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(fixture.unrelated_window.id()))
            .unwrap()
            .revision,
        0
    );
    fixture.runtime.shutdown();
}

#[test]
fn presentation_propagates_changes_without_crossing_overrides() {
    let fixture = presentation_fixture();
    let runtime = &fixture.runtime;
    let surface_scope = PresentationScope::Surface(fixture.surface.id());
    let base_stream = runtime
        .presentation_events(surface_scope)
        .expect("surface stream");
    let inheriting_stream = runtime
        .presentation_events(PresentationScope::Window(fixture.inheriting.id()))
        .expect("inheriting stream");
    let overriding_stream = runtime
        .presentation_events(PresentationScope::Window(fixture.overriding.id()))
        .expect("overriding stream");
    let unrelated_stream = runtime
        .presentation_events(PresentationScope::Surface(fixture.unrelated.id()))
        .expect("unrelated stream");

    runtime
        .inject_presentation(surface_scope, all_available())
        .expect("first base");
    let base_event = base_stream.try_next().unwrap().expect("surface event");
    assert_eq!(base_event.presentation_revision, 1);
    assert_eq!(base_event.scope, surface_scope);
    let inherited_event = inheriting_stream
        .try_next()
        .unwrap()
        .expect("inheriting event");
    assert_eq!(inherited_event.presentation_revision, 1);
    let override_event = overriding_stream
        .try_next()
        .unwrap()
        .expect("overriding event");
    assert_eq!(override_event.presentation_revision, 1);

    // Identical injection changes nothing.
    runtime
        .inject_presentation(surface_scope, all_available())
        .expect("duplicate base");
    assert_eq!(base_stream.try_next().unwrap(), None);
    assert_eq!(inheriting_stream.try_next().unwrap(), None);
    assert_eq!(overriding_stream.try_next().unwrap(), None);
    assert_eq!(runtime.presentation(surface_scope).unwrap().revision, 1);

    // Changing only blur_support changes the surface and the inheriting
    // window, but the overriding window pins blur_support to false so its
    // complete effective result is unchanged.
    let mut blur_changed = all_available();
    blur_changed.blur_support = PresentationValue::Available(false);
    runtime
        .inject_presentation(surface_scope, blur_changed)
        .expect("blur change");
    assert_eq!(
        base_stream
            .try_next()
            .unwrap()
            .expect("surface event")
            .presentation_revision,
        2
    );
    assert_eq!(
        inheriting_stream
            .try_next()
            .unwrap()
            .expect("inheriting event")
            .presentation_revision,
        2
    );
    assert_eq!(overriding_stream.try_next().unwrap(), None);
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(fixture.overriding.id()))
            .unwrap()
            .revision,
        1
    );

    // A transition to Unavailable changes the overriding window too: its
    // pinned field cannot conjure a value the base no longer provides.
    runtime
        .inject_presentation(
            surface_scope,
            ResolvedPresentation::uniform_unavailable("compositor off"),
        )
        .expect("unavailable");
    assert_eq!(
        base_stream
            .try_next()
            .unwrap()
            .unwrap()
            .presentation_revision,
        3
    );
    let inherited_unavailable = inheriting_stream.try_next().unwrap().unwrap();
    assert_eq!(inherited_unavailable.presentation_revision, 3);
    let overridden_unavailable = overriding_stream.try_next().unwrap().unwrap();
    assert_eq!(overridden_unavailable.presentation_revision, 2);
    assert_eq!(
        overridden_unavailable.value.blur_support,
        PresentationValue::Unavailable("compositor off".to_string())
    );

    // Reason change emits again.
    runtime
        .inject_presentation(
            surface_scope,
            ResolvedPresentation::uniform_unavailable("session locked"),
        )
        .expect("reason change");
    assert_eq!(
        overriding_stream
            .try_next()
            .unwrap()
            .unwrap()
            .presentation_revision,
        3
    );
    assert_eq!(
        base_stream
            .try_next()
            .unwrap()
            .unwrap()
            .presentation_revision,
        4
    );
    assert_eq!(
        inheriting_stream
            .try_next()
            .unwrap()
            .unwrap()
            .presentation_revision,
        4
    );

    // Recovery to a different effective state emits.
    runtime
        .inject_presentation(surface_scope, all_available())
        .expect("recovery");
    let recovered = overriding_stream.try_next().unwrap().unwrap();
    assert_eq!(recovered.presentation_revision, 4);
    assert_eq!(
        base_stream
            .try_next()
            .unwrap()
            .unwrap()
            .presentation_revision,
        5
    );
    assert_eq!(
        inheriting_stream
            .try_next()
            .unwrap()
            .unwrap()
            .presentation_revision,
        5
    );
    assert_eq!(
        recovered.value.blur_support,
        PresentationValue::Available(false)
    );
    assert_eq!(unrelated_stream.try_next().unwrap(), None);
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(fixture.unrelated_window.id()))
            .unwrap()
            .revision,
        0
    );

    // Window injection installs a complete test-only result isolated from
    // surface updates and any other window.
    let injected = ResolvedPresentation {
        theme_variant: PresentationValue::Available(ThemeVariant::Dark),
        ..all_available()
    };
    runtime
        .inject_presentation(
            PresentationScope::Window(fixture.overriding.id()),
            injected.clone(),
        )
        .expect("window injection");
    let injected_event = overriding_stream.try_next().unwrap().unwrap();
    assert_eq!(injected_event.value, injected);
    let mut dark_surface = all_available();
    dark_surface.theme_variant = PresentationValue::Available(ThemeVariant::Dark);
    runtime
        .inject_presentation(surface_scope, dark_surface)
        .expect("surface after window injection");
    assert_eq!(
        base_stream
            .try_next()
            .unwrap()
            .unwrap()
            .presentation_revision,
        6
    );
    assert_eq!(
        inheriting_stream
            .try_next()
            .unwrap()
            .unwrap()
            .presentation_revision,
        6
    );
    assert_eq!(overriding_stream.try_next().unwrap(), None);
    assert_eq!(
        runtime
            .presentation(PresentationScope::Window(fixture.inheriting.id()))
            .unwrap()
            .value
            .theme_variant,
        PresentationValue::Available(ThemeVariant::Dark)
    );

    // Invalid scopes return synchronous errors instead of subscriptions.
    let foreign = HeadlessRuntime::new().expect("foreign runtime");
    let foreign_surface = foreign
        .create_surface(SurfaceSpec::new("f"))
        .expect("surface");
    assert_eq!(
        runtime
            .presentation_events(PresentationScope::Surface(foreign_surface.id()))
            .err()
            .unwrap()
            .code(),
        "WrongRuntime"
    );

    fixture.runtime.shutdown();
    assert_eq!(base_stream.try_next().unwrap_err().code(), "Cancelled");
    assert_eq!(
        inheriting_stream.try_next().unwrap_err().code(),
        "Cancelled"
    );
    assert_eq!(
        overriding_stream.try_next().unwrap_err().code(),
        "Cancelled"
    );
    foreign.shutdown();
}

#[test]
fn presentation_stream_terminates_when_scope_closes() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    let window = runtime
        .open_window(WindowSpec::new("Window", surface.id()))
        .expect("window");
    let window_stream = runtime
        .presentation_events(PresentationScope::Window(window.id()))
        .expect("window stream");
    let surface_stream = runtime
        .presentation_events(PresentationScope::Surface(surface.id()))
        .expect("surface stream");
    window.close().expect("close window");
    assert_eq!(window_stream.try_next().unwrap_err().code(), "WindowClosed");
    assert_eq!(surface_stream.try_next().unwrap(), None);
    surface.close().expect("close surface");
    assert_eq!(
        surface_stream.try_next().unwrap_err().code(),
        "SurfaceClosed"
    );
    assert_eq!(surface_stream.next().unwrap_err().code(), "SurfaceClosed");
    runtime.shutdown();
}

#[test]
fn protected_input_lease_revocation_discards_active_secret() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let submissions: Arc<Mutex<Vec<(String, String, i64)>>> = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&submissions);
    let mut binding = runtime
        .bind_password(
            PasswordModel {
                field_id: ControlId::new("password.secret"),
                submit_action_id: ActionId::new("password.submit"),
                name: "Password".to_string(),
                help: None,
                state: PasswordState::Editable,
            },
            0,
            move |submission: PasswordSubmission| {
                let mut guard = captured.lock().unwrap();
                guard.push((
                    submission.field_id.as_str().to_string(),
                    String::from_utf8(submission.secret.as_bytes().to_vec()).unwrap(),
                    submission.model_revision,
                ));
            },
        )
        .expect("password binding");
    let handle: ControlHandle = binding.handle();
    assert_eq!(handle.node_id, NodeId::new("password.secret"));
    assert_eq!(binding.model_revision(), 0);

    runtime
        .inject_secure_text(
            &binding,
            "line
break",
        )
        .expect_err("control characters are rejected");
    runtime
        .inject_secure_text(&binding, "s3cret")
        .expect("secure text");
    runtime.submit_password(&binding).expect("submit");
    assert_eq!(
        submissions.lock().unwrap().as_slice(),
        &[("password.secret".to_string(), "s3cret".to_string(), 0)]
    );

    binding
        .update(
            PasswordModel {
                field_id: ControlId::new("password.secret"),
                submit_action_id: ActionId::new("password.submit"),
                name: "Password".to_string(),
                help: None,
                state: PasswordState::Editable,
            },
            DisplayTokens::default(),
            AccessibilityPreferences::default(),
            1,
        )
        .expect("host readback keeps the field editable");

    // Lease revocation discards the active candidate, emits no secret event
    // and keeps the binding unavailable.
    runtime
        .inject_secure_text(&binding, "pending")
        .expect("candidate");
    runtime.revoke_protected_input_lease();
    assert_eq!(
        runtime.submit_password(&binding).unwrap_err().code,
        luwe_sdk::PasswordErrorCode::SecureInputUnavailable
    );
    assert_eq!(
        runtime
            .inject_secure_text(&binding, "again")
            .unwrap_err()
            .code,
        luwe_sdk::PasswordErrorCode::SecureInputUnavailable
    );
    assert_eq!(submissions.lock().unwrap().len(), 1);

    runtime.restore_protected_input_lease();
    // The old binding stays unavailable; a new valid binding is required.
    assert_eq!(
        binding
            .update(
                PasswordModel {
                    field_id: ControlId::new("password.secret"),
                    submit_action_id: ActionId::new("password.submit"),
                    name: "Password".to_string(),
                    help: None,
                    state: PasswordState::Editable,
                },
                DisplayTokens::default(),
                AccessibilityPreferences::default(),
                2,
            )
            .unwrap_err()
            .code,
        luwe_sdk::PasswordErrorCode::SecureInputUnavailable
    );
    let replacement = runtime
        .bind_password(
            PasswordModel {
                field_id: ControlId::new("password.secret"),
                submit_action_id: ActionId::new("password.submit"),
                name: "Password".to_string(),
                help: None,
                state: PasswordState::Editable,
            },
            0,
            |_| {},
        )
        .expect("new binding after restore");
    runtime
        .inject_secure_text(&replacement, "ready")
        .expect("fresh binding accepts input");
    assert_ne!(replacement.handle().generation, 0);
    let secret = SecretValue::from_bytes(b"x".to_vec());
    assert_eq!(format!("{secret:?}"), "SecretValue([REDACTED])");
    runtime.shutdown();
}

#[test]
fn snapshot_reports_model_focus_presentation_and_pending_events() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    let window = runtime
        .open_window(WindowSpec::new("Window", surface.id()))
        .expect("window");
    let model = ViewModel {
        root: NodeId::new("root"),
        nodes: vec![
            ViewNode::Container(ContainerModel {
                id: NodeId::new("root"),
                layout: LayoutSpec::default(),
                children: vec![NodeId::new("field.name"), NodeId::new("slider.scale")],
            }),
            ViewNode::Control(ControlModel::Field(Field {
                control_id: ControlId::new("field.name"),
                action_id: ActionId::new("field.commit"),
                name: "Name".to_string(),
                unit: None,
                scope: None,
                value: Some("initial".to_string()),
                availability: Availability::Enabled,
                helper_text: None,
                direction: Direction::Ltr,
            })),
            ViewNode::Extended(ExtendedControlModel::Slider(SliderModel {
                control_id: ControlId::new("slider.scale"),
                action_id: ActionId::new("scale.change"),
                name: "Scale".to_string(),
                direction: Direction::Ltr,
                availability: Availability::Enabled,
                helper_text: None,
                status: FieldStatus::Idle,
                actual: 1,
                candidate: 1,
                minimum: 1,
                maximum: 3,
                step: 1,
                unit: "x".to_string(),
            })),
        ],
    };
    let view = window.set_root(model.clone(), 0).expect("view");
    let event = UserEvent {
        view_id: view.id().unwrap(),
        control_id: ControlId::new("field.name"),
        action_id: ActionId::new("field.commit"),
        revision: 0,
        kind: UserEventKind::FieldEditRequested {
            value: "edited".to_string(),
        },
    };
    runtime.inject(event.clone()).expect("inject");
    runtime
        .inject_presentation(PresentationScope::Window(window.id()), all_available())
        .expect("window presentation");
    let snapshot = runtime.snapshot(&window).expect("snapshot");
    assert_eq!(snapshot.view.as_ref().unwrap().model, model);
    assert_eq!(snapshot.view.as_ref().unwrap().revision, 0);
    assert_eq!(snapshot.focus, Some(NodeId::new("root")));
    assert_eq!(snapshot.presentation.revision, 1);
    assert_eq!(snapshot.presentation.value, all_available());
    assert_eq!(snapshot.pending_events, vec![event]);
    runtime.shutdown();
}

#[test]
fn headless_rejects_malformed_view_models() {
    let runtime = HeadlessRuntime::new().expect("runtime");
    let surface = runtime
        .create_surface(SurfaceSpec::new("main"))
        .expect("surface");
    let window = runtime
        .open_window(WindowSpec::new("Window", surface.id()))
        .expect("window");
    // Duplicate node ids are invalid and atomically rejected.
    let duplicated = ViewModel {
        root: NodeId::new("root"),
        nodes: vec![
            ViewNode::Container(ContainerModel {
                id: NodeId::new("root"),
                layout: LayoutSpec::default(),
                children: vec![NodeId::new("primary")],
            }),
            ViewNode::Container(ContainerModel {
                id: NodeId::new("root"),
                layout: LayoutSpec::default(),
                children: vec![],
            }),
        ],
    };
    assert_eq!(
        window.set_root(duplicated, 0).unwrap_err().code(),
        "InvalidArgument"
    );
    let model = button_model("Apply");
    let view = window.set_root(model.clone(), 0).expect("valid root");
    let mut broken = model.clone();
    broken
        .nodes
        .push(ViewNode::Control(ControlModel::Field(Field {
            control_id: ControlId::new("field.name"),
            action_id: ActionId::new("field.commit"),
            name: "Name".to_string(),
            unit: None,
            scope: None,
            value: None,
            availability: Availability::Enabled,
            helper_text: None,
            direction: Direction::Ltr,
        })));
    // Unreachable nodes are rejected without replacing the committed model.
    assert_eq!(
        view.update(broken, 1).unwrap_err().code(),
        "InvalidArgument"
    );
    let snapshot = runtime.snapshot(&window).unwrap();
    assert_eq!(snapshot.view.unwrap().model, model);
    // Decoration-only model types keep the projection compiling.
    let _ = (
        BlurSupport::default(),
        ShadowSupport::default(),
        CornerRadiusSupport::default(),
        MaterialContrast::default(),
        MaterialSupport::default(),
        ItemId::new("item"),
    );
    let _ = ErrorMarker;
    runtime.shutdown();
}

struct ErrorMarker;

impl ErrorMarker {
    fn _touch(_: UiError) {}
}

#[allow(dead_code)]
fn _assert_handles(_: &ControlHandle) {}

#[allow(dead_code)]
fn _assert_timeout(_: Duration) {}
