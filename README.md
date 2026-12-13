# nice-plug-vizia

A replacement for the old `nih-plug-vizia` which updates it to the latest version of `vizia`.

This crate allows for the use of the Vizia GUI library with the [nice-plug](https://codeberg.org/BillyDM/nice-plug.git) (formerly NIH-plug) plugin framework.

## Backend

This crate uses crates.io Vizia 0.5 and its upstream `vizia_baseview` backend
with published baseview 0.4.2 or newer. Rendering, input events, reactive scopes,
and window lifecycle are managed upstream.

The adapter provides nice-plug 0.4 host callbacks, attached/deferred/detached
window creation, parameter synchronization, host keyboard forwarding, and widgets.
`EditorHandle::Window` remains a real `baseview::Window` for host window controls.
Continuous frames keep host parameter and keyboard polling active.

If an existing lockfile resolves bindgen 0.73.2 with incompatible `syn` and
`prettyplease` versions, run `cargo update -p bindgen -p prettyplease` together.
This repository leaves `Cargo.lock` untracked because it is a library.

## Resizing and DPI

The resize and DPI integration is ported from
[vizia-plug PR #42](https://github.com/vizia/vizia-plug/pull/42).
Host fallback DPI and actual window DPI are tracked separately, and advertised
sizes use the platform's native units. A mismatched initial host size receives
one correction, avoiding a resize loop if the host refuses it.

```rust,ignore
use nice_plug_core::editor::ResizeHint;
use nice_plug_vizia::{ViziaState, widgets::GlobalScaleResizeHandle};

let state = ViziaState::new((225, 150))
    .with_user_scale_factor(1.0)
    .with_resize_hint(ResizeHint::non_resizable());
// Inside the GUI builder:
GlobalScaleResizeHandle::new(cx);
```

Persist `Arc<ViziaState>` in your parameters to save both dimensions and zoom.
Old presets containing only zoom still load. The callback constructors and
`new_with_default_scale_factor` remain supported; a callback supplies dimensions
until a host resize, explicit size event, or restored preset stores a size.

Emit `WindowEvent::SetSize` to change layout dimensions, or
`WindowEvent::SetUserScale` to zoom. Both update the saved state. Alternatively,
call `set_inner_logical_size` and emit `GuiContextEvent::Resize`.
The gain example includes zoom buttons and the bottom-right scale handle.

The Windows standalone example enables nice-plug's `unsafe_standalone_dpi_fix`
feature and implements its DPI-awareness hook. It runs only in standalone mode;
embedded plugins leave process DPI awareness to their host. Use that feature
only with a single windowing setup and without hosting other plugins.
Live DPI changes in parented Windows windows may still require reopening, and
standalone window resize hints remain limited by baseview, as noted in the PR.

## Slider layout compatibility

The newer Vizia revision sets `ZStack` to `size: auto` by default. `ParamSlider` explicitly applies `.size(Stretch(1.0))` to its inner `ZStack` so the value label and fill bar occupy the slider's bounds. Without this, the inner content can collapse to zero size while the outer slider still responds to hover. This accommodates a Vizia theme change, rather than a baseview backend change.

## Parameter knobs

`widgets::ParamKnob` binds a rotary control directly to a nice-plug parameter:

```rust,ignore
use nice_plug_vizia::widgets::{ParamKnob, ParamKnobExt};

ParamKnob::new(cx, &params.gain).class("gain-dial");
// Optional for controls in scrollable containers:
ParamKnob::new(cx, &params.mix).disable_scroll_wheel();
```

Vertical dragging adjusts the unmodulated value; Shift provides fine adjustment.
The indicator follows host automation and modulation. Wheel and arrow keys use
parameter-aware steps. Double-click, right-click, or command/control-click resets
to default. Alt-click opens value entry using the parameter's own formatter and
parser; Enter accepts, Escape cancels, and invalid input stays editable.
Every edit emits matching host begin/change/end events. Value entry can be
turned off with `.disable_text_entry()`.

Style `param-knob` for size (80×80 by default), and its Vizia `knob`, `.knob-head`,
`.knob-track`, and `.knob-tick` children for appearance. Hide the track and make
the head transparent to overlay an existing background image. `.value-entry`
styles the optional text field.

## Building Examples

```
cargo +stable xtask bundle gain_gui --release
```

The outputs will be placed in the `target\bundled` directory.

Pass the parameter owner once when creating the editor:

```rust,ignore
create_vizia_editor(state, theming, params.clone(), move |cx, _| {
    ParamSlider::new(cx, &params.gain);
});
```

Widget constructors and registry access are safe. They reject parameters outside the
retained owner's parameter map before reading them. `ParamWidgetBase` retains that
owner and implements `Clone` rather than `Copy`; custom widgets should clone it when
sharing it between closures. For a manually constructed context, install
`ParamRegistry::with_params(params.clone())` as its model.

`ViziaTheming::Custom` loads the adapter styles, `Builtin` loads only Vizia's theme,
and `None` disables both. To bundle a font, call
`cx.load_font_mem(include_bytes!("path/to/font.ttf"))` in the GUI builder and select
its family in CSS or with `.font_family(...)`.
