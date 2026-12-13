//! A base widget for creating other widgets that integrate with NIH-plug's [`Param`] types.

use nice_plug_core::params::internals::ParamPtr;
use nice_plug_core::params::{Param, ParamFlags};
use vizia::prelude::*;

use super::RawParamEvent;
use super::param_registry::{ParamAxis, ParamRegistry};

/// A helper for creating parameter widgets. The general idea is that a parameter widget struct
/// stores a [`ParamWidgetBase`] field, calls [`ParamWidgetBase::view`] in its build function,
/// and uses the base's action methods ([`begin_set_parameter`](Self::begin_set_parameter),
/// [`set_normalized_value`](Self::set_normalized_value),
/// [`end_set_parameter`](Self::end_set_parameter)) in its event handlers.
///
/// Signals for a parameter's live values are owned by the editor's [`ParamRegistry`] model and
/// shared across every widget that targets the same parameter, so binding a label and a knob to
/// the same parameter costs a single `SyncSignal<f32>`.
///
/// Cloning a base retains the parameter owner, so it remains valid after the editor closes.
#[derive(Clone)]
pub struct ParamWidgetBase {
    /// Validated pointer into the parameter owner retained by `registry`.
    param_ptr: ParamPtr,
    registry: ParamRegistry,
}

/// Data and signal accessors passed to the build closure in
/// [`ParamWidgetBase::view`] / [`ParamWidgetBase::build_view`]. Carries a borrow of the parameter
/// for typed access to static metadata (name, step count, formatters) plus lazy accessors for
/// the registry-owned signals that track live values.
///
/// The `'a` lifetime matches the borrow passed into `view` / `build_view`. In the normal
/// vizia-plug setup the plugin's `Params` struct is pinned for the plugin's lifetime via
/// `Arc<Params>`, so a borrow of a specific parameter inside it easily outlives any widget that
/// refers to it.
pub struct ParamWidgetData<'a, P: Param + 'static> {
    param: &'a P,
    param_ptr: ParamPtr,
}

impl<P: Param + 'static> Clone for ParamWidgetData<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Param + 'static> Copy for ParamWidgetData<'_, P> {}

impl<'a, P: Param + 'static> ParamWidgetData<'a, P> {
    /// The parameter itself. Use for static information (name, unit, step count, formatters). For
    /// reading the live value, use [`modulated_signal`](Self::modulated_signal) instead so the
    /// reactive graph can track the dependency.
    pub fn param(&self) -> &'a P {
        self.param
    }

    /// The underlying [`ParamPtr`]. Widgets don't usually need this directly; prefer the signal
    /// accessors or the action methods on [`ParamWidgetBase`].
    pub fn param_ptr(&self) -> ParamPtr {
        self.param_ptr
    }

    /// Signal tracking the parameter's modulated normalised value. This is what the user sees
    /// driving the audio; most widgets should bind to this.
    pub fn modulated_signal(&self, cx: &Context) -> SyncSignal<f32> {
        registry(cx).modulated(self.param_ptr)
    }

    /// Signal tracking the parameter's unmodulated (user/host-set) normalised value. Useful when
    /// a widget needs to distinguish the user-set value from host modulation.
    pub fn unmodulated_signal(&self, cx: &Context) -> SyncSignal<f32> {
        registry(cx).unmodulated(self.param_ptr)
    }
}

/// Generate a [`ParamWidgetBase`] method that forwards the call to the underlying [`ParamPtr`].
macro_rules! param_ptr_forward(
    (pub fn $method:ident(&self $(, $arg_name:ident: $arg_ty:ty)*) -> $ret:ty) => {
        /// Calls the corresponding method on the underlying [`ParamPtr`].
        pub fn $method(&self $(, $arg_name: $arg_ty)*) -> $ret {
            unsafe { self.param_ptr.$method($($arg_name),*) }
        }
    };
);

impl ParamWidgetBase {
    /// Creates a [`ParamWidgetBase`] for a parameter belonging to the editor's retained owner.
    /// Panics if the parameter is not in that owner's parameter map. The widget retains the
    /// owner instead of borrowing the parameter. Callers typically pass a field of their `Params` struct, e.g.
    /// `ParamSlider::new(cx, &params.gain)`.
    ///
    /// Parameter changes are handled by emitting [`ParamEvent`](super::ParamEvent)s, which are
    /// automatically processed by the vizia-plug wrapper.
    ///
    /// # Wrapping `ParamWidgetBase` in a custom widget
    ///
    /// A consumer widget that wraps `ParamWidgetBase` in its own generic constructor needs to
    /// spell out the `'p: 'c` bound (the parameter borrow must outlive the context borrow):
    ///
    /// ```ignore
    /// pub fn new<'c, 'p, P>(cx: &'c mut Context, param: &'p P) -> Handle<'c, Self>
    /// where
    ///     'p: 'c,
    ///     P: Param + 'static,
    /// {
    ///     let param_base = ParamWidgetBase::new(cx, param);
    ///     // ... build the view tree, pass `param` through to any nested
    ///     // `ParamWidgetBase::view` / `build_view` calls ...
    /// }
    /// ```
    pub fn new<P: Param>(cx: &Context, param: &P) -> Self {
        let registry = registry(cx).clone();
        Self {
            param_ptr: registry.checked_ptr(param.as_ptr()),
            registry,
        }
    }

    /// Create a view using the parameter's data. The `content` closure receives a
    /// [`ParamWidgetData`] that gives typed access to the parameter (for static metadata) and
    /// signals for binding live values.
    ///
    /// The builder borrows typed metadata; signal access validates the pointer against
    /// the editor's retained parameter owner.
    pub fn view<'a, P, F, R>(cx: &mut Context, param: &'a P, content: F) -> R
    where
        P: Param + 'static,
        F: FnOnce(&mut Context, ParamWidgetData<'a, P>) -> R,
    {
        let param_data = ParamWidgetData {
            param,
            param_ptr: param.as_ptr(),
        };
        content(cx, param_data)
    }

    /// Shorthand for [`view`](Self::view) that returns a builder closure suitable for
    /// [`View::build`].
    pub fn build_view<'a, P, F, R>(param: &'a P, content: F) -> impl FnOnce(&mut Context) -> R + 'a
    where
        P: Param + 'static,
        F: FnOnce(&mut Context, ParamWidgetData<'a, P>) -> R + 'a,
    {
        move |cx| Self::view(cx, param, content)
    }

    /// Returns the signal tracking this widget's parameter on the given axis. Widgets can bind
    /// view properties to this signal directly, or wrap it in a [`Memo`] for derived views.
    pub fn signal(&self, _cx: &Context, axis: ParamAxis) -> SyncSignal<f32> {
        self.registry.signal(self.param_ptr, axis)
    }

    /// Shorthand for `signal(cx, ParamAxis::Modulated)` — the value most widgets want to display.
    pub fn modulated_signal(&self, _cx: &Context) -> SyncSignal<f32> {
        self.registry.modulated(self.param_ptr)
    }

    /// Shorthand for `signal(cx, ParamAxis::Unmodulated)`.
    pub fn unmodulated_signal(&self, _cx: &Context) -> SyncSignal<f32> {
        self.registry.unmodulated(self.param_ptr)
    }

    /// The [`ParamPtr`] backing this widget. Usually not needed directly.
    pub fn param_ptr(&self) -> ParamPtr {
        self.param_ptr
    }

    /// Start an automation gesture. **Must** be called before
    /// [`set_normalized_value`](Self::set_normalized_value); typically fired on mouse-down.
    pub fn begin_set_parameter(&self, cx: &mut EventContext) {
        cx.emit(RawParamEvent::BeginSetParameter(self.param_ptr));
    }

    /// Set the normalised value for a parameter. Must be wrapped in matching
    /// [`begin_set_parameter`](Self::begin_set_parameter) /
    /// [`end_set_parameter`](Self::end_set_parameter) calls.
    pub fn set_normalized_value(&self, cx: &mut EventContext, normalized_value: f32) {
        // Snap to the nearest plain value for stepped params.
        let plain_value = unsafe { self.param_ptr.preview_plain(normalized_value) };
        let normalized_plain_value = unsafe { self.param_ptr.preview_normalized(plain_value) };
        cx.emit(RawParamEvent::SetParameterNormalized(
            self.param_ptr,
            normalized_plain_value,
        ));
    }

    /// End an automation gesture. Typically fired on mouse-up.
    pub fn end_set_parameter(&self, cx: &mut EventContext) {
        cx.emit(RawParamEvent::EndSetParameter(self.param_ptr));
    }

    param_ptr_forward!(pub fn name(&self) -> &str);
    param_ptr_forward!(pub fn unit(&self) -> &'static str);
    param_ptr_forward!(pub fn poly_modulation_id(&self) -> Option<u32>);
    param_ptr_forward!(pub fn modulated_plain_value(&self) -> f32);
    param_ptr_forward!(pub fn unmodulated_plain_value(&self) -> f32);
    param_ptr_forward!(pub fn modulated_normalized_value(&self) -> f32);
    param_ptr_forward!(pub fn unmodulated_normalized_value(&self) -> f32);
    param_ptr_forward!(pub fn default_plain_value(&self) -> f32);
    param_ptr_forward!(pub fn default_normalized_value(&self) -> f32);
    param_ptr_forward!(pub fn step_count(&self) -> Option<usize>);
    param_ptr_forward!(pub fn previous_normalized_step(&self, from: f32, finer: bool) -> f32);
    param_ptr_forward!(pub fn next_normalized_step(&self, from: f32, finer: bool) -> f32);
    param_ptr_forward!(pub fn normalized_value_to_string(&self, normalized: f32, include_unit: bool) -> String);
    param_ptr_forward!(pub fn string_to_normalized_value(&self, string: &str) -> Option<f32>);
    param_ptr_forward!(pub fn preview_normalized(&self, plain: f32) -> f32);
    param_ptr_forward!(pub fn preview_plain(&self, normalized: f32) -> f32);
    param_ptr_forward!(pub fn flags(&self) -> ParamFlags);
}

/// Look up the [`ParamRegistry`] installed on the editor root. Panics (via
/// [`Context::data`]'s own assertion) if no registry is found, which indicates the editor was
/// not created via [`create_vizia_editor`](crate::create_vizia_editor).
fn registry(cx: &Context) -> &ParamRegistry {
    cx.data::<ParamRegistry>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_and_its_clones_retain_the_owner_after_context_drops() {
        let owner = crate::widgets::test_params::owner();
        let weak = std::sync::Arc::downgrade(&owner);
        let mut cx = Context::new();
        ParamRegistry::with_params(owner.clone()).build(&mut cx);
        let base = ParamWidgetBase::new(&cx, &owner.gain);
        let cloned = base.clone();
        drop(owner);
        drop(cx);
        drop(base);
        assert!(weak.upgrade().is_some());
        assert_eq!(cloned.name(), "Test");
        assert_eq!(cloned.unmodulated_normalized_value(), 0.5);
        drop(cloned);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    #[should_panic(expected = "parameter does not belong")]
    fn base_rejects_an_unrelated_parameter() {
        let owner = crate::widgets::test_params::owner();
        let other = crate::widgets::test_params::owner();
        let mut cx = Context::new();
        ParamRegistry::with_params(owner).build(&mut cx);
        ParamWidgetBase::new(&cx, &other.gain);
    }
}
