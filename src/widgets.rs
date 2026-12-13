//! Widgets and utilities for making widgets to integrate VIZIA with NIH-plug.
//!
//! # Note
//!
//! None of these widgets are finalized, and their sizes or looks can change at any point. Feel free
//! to copy the widgets and modify them to your personal taste.

use nice_plug_core::context::gui::GuiContext;
use nice_plug_core::debug::*;
use nice_plug_core::params::Param;
use nice_plug_core::params::internals::ParamPtr;
use std::sync::Arc;
use vizia::prelude::*;

use super::ViziaState;

mod generic_ui;
pub mod param_base;
mod param_button;
mod param_knob;
pub mod param_registry;
mod param_slider;
mod peak_meter;
mod resize_handle;
pub mod util;

pub use generic_ui::GenericUi;
pub use param_button::{ParamButton, ParamButtonExt};
pub use param_knob::{ParamKnob, ParamKnobExt};
pub use param_slider::{ParamSlider, ParamSliderExt, ParamSliderStyle};
pub use peak_meter::PeakMeter;
pub use resize_handle::GlobalScaleResizeHandle;

/// Register the default theme for the widgets exported by this module. This is automatically called
/// for you with the custom theme when using [`create_vizia_editor()`][super::create_vizia_editor()].
pub fn register_theme(cx: &mut Context) {
    if let Err(err) = cx.add_stylesheet(include_style!("src/assets/widgets.css")) {
        nice_error!("Failed to load stylesheet: {err:?}")
    }
}

/// An event that updates a parameter's value. Since NIH-plug manages the parameters, interacting
/// with parameter values with VIZIA works a little different from updating any other state. These
/// events are automatically handled by `nice_plug_vizia`.
///
/// Call the [`upcast()`][Self::upcast()] method to be able to emit this event through an
/// [`EventContext`].
#[derive(Debug, Clone, Copy)]
pub enum ParamEvent<'a, P: Param> {
    /// Begin an automation gesture for a parameter.
    BeginSetParameter(&'a P),
    /// Set a parameter to a new normalized value. This needs to be surrounded by a matching
    /// `BeginSetParameter` and `EndSetParameter`.
    SetParameter(&'a P, P::Plain),
    /// Set a parameter to a new normalized value. This needs to be surrounded by a matching
    /// `BeginSetParameter` and `EndSetParameter`.
    SetParameterNormalized(&'a P, f32),
    /// End an automation gesture for a parameter.
    EndSetParameter(&'a P),
}

/// The same as [`ParamEvent`], but type erased. Use `ParamEvent` as an easier way to construct
/// these if you are working with regular parameter objects.
#[derive(Debug, Clone, Copy)]
pub enum RawParamEvent {
    /// Begin an automation gesture for a parameter.
    BeginSetParameter(ParamPtr),
    /// Set a parameter to a new normalized value. This needs to be surrounded by a matching
    /// `BeginSetParameter` and `EndSetParameter`.
    SetParameterNormalized(ParamPtr, f32),
    /// End an automation gesture for a parameter.
    EndSetParameter(ParamPtr),
    /// Sent by the wrapper to indicate that one or more parameter values have changed. Useful when
    /// using properties based on a parameter's value that are computed inside of an event handler.
    ParametersChanged,
}

/// Events that directly interact with the [`GuiContext`]. Used to trigger resizes.
pub enum GuiContextEvent {
    /// Resize the window to the logical dimensions stored in [`ViziaState`].
    ///
    /// ```
    /// use nice_plug_vizia::{ViziaState, widgets::GuiContextEvent, vizia::prelude::*};
    ///
    /// fn resize(cx: &mut EventContext, state: &ViziaState) {
    ///     state.set_inner_logical_size((800, 400));
    ///     cx.emit(GuiContextEvent::Resize);
    /// }
    /// ```
    Resize,
}

/// Handles parameter updates for VIZIA GUIs. Registered in
/// [`ViziaEditor::spawn()`][super::ViziaEditor::spawn()].
pub(crate) struct ParamModel {
    pub context: GuiContext,
}

/// Handles interactions through `WindowEvent` for VIZIA GUIs by updating the `ViziaState`.
/// Registered in [`ViziaEditor::spawn()`][super::ViziaEditor::spawn()].
pub(crate) struct WindowModel {
    pub vizia_state: Arc<ViziaState>,
}

impl Model for ParamModel {
    fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
        // `ParamEvent` gets downcast into `NormalizedParamEvent` by the `Message`
        // implementation below
        event.map(|param_event, _| match *param_event {
            RawParamEvent::BeginSetParameter(p) => unsafe {
                self.context.raw_begin_set_parameter(p)
            },
            RawParamEvent::SetParameterNormalized(p, v) => unsafe {
                self.context.raw_set_parameter_normalized(p, v)
            },
            RawParamEvent::EndSetParameter(p) => unsafe { self.context.raw_end_set_parameter(p) },
            // This can be used by widgets to be notified when parameter values have changed
            RawParamEvent::ParametersChanged => (),
        });
    }
}

impl Model for WindowModel {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|gui_context_event, meta| match gui_context_event {
            GuiContextEvent::Resize => {
                let (width, height) = self.vizia_state.inner_logical_size();
                cx.emit(WindowEvent::SetSize(WindowSize::new(width, height)));

                meta.consume();
            }
        });

        event.map(|window_event, meta| match window_event {
            WindowEvent::SetSize(size) => {
                self.vizia_state
                    .set_inner_logical_size((size.width, size.height));
            }
            WindowEvent::SetUserScale(factor) => {
                if crate::valid_scale_factor(*factor) {
                    self.vizia_state.set_user_scale_factor(*factor);
                } else {
                    meta.consume();
                }
            }
            _ => {}
        });
    }
}

impl<P: Param> From<ParamEvent<'_, P>> for RawParamEvent {
    fn from(event: ParamEvent<'_, P>) -> Self {
        match event {
            ParamEvent::BeginSetParameter(p) => RawParamEvent::BeginSetParameter(p.as_ptr()),
            ParamEvent::SetParameter(p, v) => {
                RawParamEvent::SetParameterNormalized(p.as_ptr(), p.preview_normalized(v))
            }
            ParamEvent::SetParameterNormalized(p, v) => {
                RawParamEvent::SetParameterNormalized(p.as_ptr(), v)
            }
            ParamEvent::EndSetParameter(p) => RawParamEvent::EndSetParameter(p.as_ptr()),
        }
    }
}

impl<P: Param> ParamEvent<'_, P> {
    /// Convert this event into a type erased version of itself that can be emitted through
    /// [`EventContext::emit()`][EventContext::emit()].
    ///
    /// TODO: Think of a better, clearer term for this
    pub fn upcast(self) -> RawParamEvent {
        self.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_zoom_events_are_consumed_before_reaching_the_backend() {
        let state = ViziaState::new((200, 100));
        let mut context = Context::new();
        WindowModel {
            vizia_state: state.clone(),
        }
        .build(&mut context);
        for factor in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            EventContext::new(&mut context).emit(WindowEvent::SetUserScale(factor));
        }
        let mut forwarded = Vec::new();
        vizia::events::EventManager::new().flush_events(&mut context, |event| {
            if let WindowEvent::SetUserScale(factor) = event {
                forwarded.push(*factor);
            }
        });
        assert!(forwarded.is_empty());
        assert_eq!(state.user_scale_factor(), 1.0);
        EventContext::new(&mut context).emit(WindowEvent::SetUserScale(1.5));
        vizia::events::EventManager::new().flush_events(&mut context, |event| {
            if let WindowEvent::SetUserScale(factor) = event {
                forwarded.push(*factor);
            }
        });
        assert_eq!(forwarded, [1.5]);
        assert_eq!(state.user_scale_factor(), 1.5);
    }
}

#[cfg(test)]
pub(crate) mod test_params {
    use super::*;
    use nice_plug_core::params::{BoolParam, FloatParam, Params, range::FloatRange};

    #[derive(Default)]
    pub struct ParamEventLog(pub Vec<RawParamEvent>);

    impl Model for ParamEventLog {
        fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
            event.map(|value: &RawParamEvent, _| self.0.push(*value));
        }
    }

    pub struct TestParams {
        pub gain: FloatParam,
        pub toggle: BoolParam,
    }

    // SAFETY: both pointers refer to fields retained at stable addresses by Arc<TestParams>.
    unsafe impl Params for TestParams {
        fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
            vec![
                ("gain".into(), self.gain.as_ptr(), String::new()),
                ("toggle".into(), self.toggle.as_ptr(), String::new()),
            ]
        }
    }

    pub fn owner() -> Arc<TestParams> {
        Arc::new(TestParams {
            gain: FloatParam::new("Test", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
            toggle: BoolParam::new("Test", false),
        })
    }
}
