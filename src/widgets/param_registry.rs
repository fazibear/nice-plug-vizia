//! Bridge between nice-plug's pull-based [`Param`][nice_plug_core::params::Param] model and vizia's push-based
//! [`SyncSignal`] reactive graph.
//!
//! nice-plug exposes parameters through [`ParamPtr`] — stable opaque handles whose current
//! values are read on demand via unsafe accessors. vizia's new signal-based binding system
//! (vizia#619) requires observable values to be wrapped in [`SyncSignal`] so the reactive
//! graph can track dependencies and push updates to subscribers.
//!
//! [`ParamRegistry`] owns one [`SyncSignal<f32>`] per `(ParamPtr, axis)` pair (axes:
//! `Modulated`, `Unmodulated`). Widgets call
//! [`ParamRegistry::modulated`] / [`ParamRegistry::unmodulated`] on construction to obtain a
//! signal for the param value they care about; the registry lazily creates signals on first
//! access and reuses them on subsequent accesses.
//!
//! The editor side is responsible for flushing current values from [`ParamPtr`]s into the
//! registry's signals on the next idle tick after nice-plug reports parameter changes.
//! See [`ParamRegistry::flush_all`].
//!
//! The type is cheaply `Clone` (it's an `Arc` internally), so the editor can keep its own
//! handle for flushing while also installing a clone as a vizia [`Model`] for widget lookup.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use nice_plug_core::params::{Params, internals::ParamPtr};
use parking_lot::Mutex;
use vizia::prelude::*;

/// Which value of a parameter a signal tracks. nice-plug distinguishes between the raw
/// user/host-set value (*unmodulated*) and the value after any monophonic modulation has been
/// applied (*modulated*). Most widgets want modulated — it's what the user sees driving the
/// audio — but some (e.g. a slider that visualises both) want both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamAxis {
    /// `ParamPtr::modulated_normalized_value()`.
    Modulated,
    /// `ParamPtr::unmodulated_normalized_value()`.
    Unmodulated,
}

/// Shared, `Clone`-able handle to a set of param-tracking [`SyncSignal`]s. The same value
/// backs both the editor's flush path and the widget-facing lookup path — cloning a
/// `ParamRegistry` returns another handle to the same underlying signal map.
#[derive(Clone)]
pub struct ParamRegistry {
    inner: Arc<ParamRegistryInner>,
}

struct ParamRegistryInner {
    _params: Option<Arc<dyn Params>>,
    parameters: HashSet<ParamPtr>,
    /// Lazily populated map of `(ParamPtr, axis)` → signal.
    ///
    /// Locked briefly during widget construction and editor-handle parameter updates.
    signals: Mutex<HashMap<(ParamPtr, ParamAxis), SyncSignal<f32>>>,
}

impl ParamRegistry {
    /// Creates an empty registry. Use [`Self::with_params`] before accessing parameters.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(ParamRegistryInner {
                _params: None,
                parameters: HashSet::new(),
                signals: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Retain the parameter owner and allow access only to its registered parameters.
    pub fn with_params(params: Arc<dyn Params>) -> Self {
        let parameters = params
            .param_map()
            .into_iter()
            .map(|(_, pointer, _)| pointer)
            .collect();
        Self {
            inner: Arc::new(ParamRegistryInner {
                _params: Some(params),
                parameters,
                signals: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub(crate) fn checked_ptr(&self, pointer: ParamPtr) -> ParamPtr {
        *self
            .inner
            .parameters
            .get(&pointer)
            .expect("parameter does not belong to this editor's retained Params owner")
    }

    /// Drop all cached signals.
    ///
    /// Signals are tied to the editor's reactive runtime. When an editor instance closes, those
    /// runtime-owned signals become invalid and must not be reused after reopening.
    pub fn clear_signals(&self) {
        self.inner.signals.lock().clear();
    }

    /// Returns the signal tracking an owned parameter, creating it if needed.
    /// Panics if the pointer is not in the retained owner's parameter map.
    pub fn signal(&self, param_ptr: ParamPtr, axis: ParamAxis) -> SyncSignal<f32> {
        let param_ptr = self.checked_ptr(param_ptr);
        let mut signals = self.inner.signals.lock();

        *signals.entry((param_ptr, axis)).or_insert_with(|| {
            // SAFETY: checked against the parameter map whose owner this registry retains.
            let initial = unsafe {
                match axis {
                    ParamAxis::Modulated => param_ptr.modulated_normalized_value(),
                    ParamAxis::Unmodulated => param_ptr.unmodulated_normalized_value(),
                }
            };
            SyncSignal::new(initial)
        })
    }

    /// Shorthand for the common case: the modulated normalised value.
    pub fn modulated(&self, param_ptr: ParamPtr) -> SyncSignal<f32> {
        self.signal(param_ptr, ParamAxis::Modulated)
    }

    /// Shorthand for the unmodulated (user/host-set) value.
    pub fn unmodulated(&self, param_ptr: ParamPtr) -> SyncSignal<f32> {
        self.signal(param_ptr, ParamAxis::Unmodulated)
    }

    /// Re-read every registered parameter via unsafe `ParamPtr` and write the current value
    /// into its signal so every widget catches up in one sweep.
    pub fn flush_all(&self) {
        let signals = self.inner.signals.lock();

        for ((param_ptr, axis), signal) in signals.iter() {
            // SAFETY: see `signal()`.
            let current = unsafe {
                match axis {
                    ParamAxis::Modulated => param_ptr.modulated_normalized_value(),
                    ParamAxis::Unmodulated => param_ptr.unmodulated_normalized_value(),
                }
            };
            signal.set_if_changed(current);
        }
    }

    /// Re-read a single parameter via unsafe `ParamPtr` and write its current value into each
    /// of its registered axis signals (modulated + unmodulated).
    ///
    /// Axes with no signal registered for this parameter are silently skipped.
    /// Panics if the parameter does not belong to the retained owner.
    pub fn flush_one(&self, param_ptr: ParamPtr) {
        let param_ptr = self.checked_ptr(param_ptr);
        let signals = self.inner.signals.lock();

        for axis in [ParamAxis::Modulated, ParamAxis::Unmodulated] {
            if let Some(signal) = signals.get(&(param_ptr, axis)) {
                // SAFETY: see `signal()`.
                let current = unsafe {
                    match axis {
                        ParamAxis::Modulated => param_ptr.modulated_normalized_value(),
                        ParamAxis::Unmodulated => param_ptr.unmodulated_normalized_value(),
                    }
                };
                signal.set_if_changed(current);
            }
        }
    }
}

impl Default for ParamRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl Model for ParamRegistry {}

#[cfg(test)]
mod tests {
    use super::*;
    use nice_plug_core::params::Param;

    #[test]
    #[should_panic(expected = "parameter does not belong")]
    fn invalid_pointer_is_rejected_before_it_is_read() {
        let owner = crate::widgets::test_params::owner();
        let registry = ParamRegistry::with_params(owner);
        registry.modulated(ParamPtr::FloatParam(std::ptr::null_mut()));
    }

    #[test]
    fn host_changes_reach_registered_signals() {
        let owner = crate::widgets::test_params::owner();
        let parameter = &owner.gain;
        let _context = Context::new();
        let registry = ParamRegistry::with_params(owner.clone());
        let value = registry.unmodulated(parameter.as_ptr());
        // SAFETY: the parameter outlives the registry and its signal.
        unsafe {
            parameter.as_ptr()._internal_set_normalized_value(0.75);
        }
        registry.flush_all();
        assert_eq!(value.get(), 0.75);
    }
}
