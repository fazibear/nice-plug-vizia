//! [VIZIA](https://github.com/vizia/vizia) editor support for NIH plug.

// See the comment in the main `nice_plug` crate
#![allow(clippy::type_complexity)]

use crossbeam::atomic::AtomicCell;
use nice_plug_core::context::gui::GuiContext;
use nice_plug_core::editor::ResizeHint;
use nice_plug_core::params::{Params, persist::PersistentField};
use serde::{Deserialize, Serialize};
use std::fmt::Debug;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use vizia::prelude::*;

// Re-export for convenience
pub use vizia;

mod editor;
pub use editor::{ViziaEditor, ViziaEditorHandle};

pub mod widgets;

use widgets::param_registry::ParamRegistry;

/// Create an [`Editor`][nice_plug_core::editor::Editor] instance using a [`vizia`] GUI. The [`ViziaState`] passed to this
/// function contains the GUI's initial size and user scale factor, and both are kept in sync
/// whenever the host resizes the GUI or the GUI emits [`WindowEvent::SetSize`] or
/// [`WindowEvent::SetUserScale`]. You can also use this to know if the GUI is open, so you can
/// avoid performing potentially expensive calculations while the GUI is not open. If you want the
/// size and scale to be persisted when restoring a plugin instance, then you can store the state
/// in a `#[persist = "key"]` field on your parameters struct.
///
/// The [`GuiContext`] is also passed to the app function. This is only meant for saving and
/// restoring state as part of your plugin's preset handling. You should not interact with this
/// directly to set parameters. Use the [`ParamEvent`][widgets::ParamEvent]s to change parameter
/// values, and [`GuiContextEvent`][widgets::GuiContextEvent] to trigger window resizes.
///
/// `params` is retained by the editor and its widgets. Parameter access is checked
/// against this owner's parameter map before any pointer is read.
///
/// The `theming` argument selects built-in, custom, or no styles. To bundle a custom
/// font, call `cx.load_font_mem(include_bytes!("path/to/font.ttf"))` in the app builder,
/// then select its family in your stylesheet or with `.font_family(...)`.
///
/// See [VIZIA](https://github.com/vizia/vizia)'s repository for examples on how to use this.
pub fn create_vizia_editor<F>(
    vizia_state: Arc<ViziaState>,
    theming: ViziaTheming,
    params: Arc<dyn Params>,
    app: F,
) -> Option<ViziaEditor>
where
    F: Fn(&mut Context, GuiContext) + 'static + Send + Sync,
{
    Some(ViziaEditor {
        vizia_state,
        app: Arc::new(app),
        theming,

        scaling_ctx: editor::SystemScalingContext::new(),

        emit_parameters_changed_event: Arc::new(AtomicBool::new(false)),
        param_registry: ParamRegistry::with_params(params),
        key_inject: editor::KeyInjectState::new(),
    })
}

/// Controls what level of theming to apply to the editor.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Default)]
pub enum ViziaTheming {
    /// Disable both `nice_plug_vizia`'s and vizia's built-in theming.
    None,
    /// Use only Vizia's built-in theme.
    Builtin,
    /// Apply Vizia's built-in theme plus this crate's root and widget styles.
    #[default]
    Custom,
}

/// State for an `nice_plug_vizia` editor. The user scale factor can be changed at runtime by emitting
/// [`WindowEvent::SetUserScale`] from the GUI.
#[derive(Serialize, Deserialize)]
pub struct ViziaState {
    /// Initial logical dimensions, used until a size has been stored.
    #[serde(skip)]
    #[serde(default = "empty_size_fn")]
    size_fn: Box<dyn Fn() -> (u32, u32) + Send + Sync>,
    /// The window's size in logical pixels before the user scale factor.
    #[serde(
        default,
        with = "nice_plug_core::params::persist::serialize_atomic_cell"
    )]
    size: AtomicCell<Option<(u32, u32)>>,
    /// A scale factor that should be applied to `size` separate from from any system HiDPI scaling.
    /// This can be used to allow GUIs to be scaled uniformly.
    #[serde(
        serialize_with = "nice_plug_core::params::persist::serialize_atomic_cell::serialize",
        deserialize_with = "deserialize_scale_factor"
    )]
    scale_factor: AtomicCell<f64>,
    /// Resize configuration.
    #[serde(skip)]
    resize_hint: AtomicCell<ResizeHint>,
    /// Whether the editor's window is currently open.
    #[serde(skip)]
    open: AtomicBool,
}

/// Initial logical GUI size, either fixed dimensions or a size callback.
/// Callbacks provide the size until an explicit or restored size is stored.
pub trait ViziaSize {
    fn into_size_fn(self) -> Box<dyn Fn() -> (u32, u32) + Send + Sync>;
}

impl ViziaSize for (u32, u32) {
    fn into_size_fn(self) -> Box<dyn Fn() -> (u32, u32) + Send + Sync> {
        Box::new(move || self)
    }
}

impl<F: Fn() -> (u32, u32) + Send + Sync + 'static> ViziaSize for F {
    fn into_size_fn(self) -> Box<dyn Fn() -> (u32, u32) + Send + Sync> {
        Box::new(self)
    }
}

pub(crate) fn valid_scale_factor(factor: f64) -> bool {
    factor.is_finite() && factor > 0.0
}

fn deserialize_scale_factor<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<AtomicCell<f64>, D::Error> {
    let factor = f64::deserialize(deserializer)?;
    if !valid_scale_factor(factor) {
        return Err(serde::de::Error::custom("zoom must be finite and positive"));
    }
    Ok(AtomicCell::new(factor))
}

fn empty_size_fn() -> Box<dyn Fn() -> (u32, u32) + Send + Sync> {
    Box::new(|| (0, 0))
}

impl Debug for ViziaState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViziaState")
            .field("default_size", &(self.size_fn)())
            .field("size", &self.size.load())
            .field("scale_factor", &self.scale_factor)
            .field("resize_hint", &self.resize_hint.load())
            .field("open", &self.open)
            .finish()
    }
}

impl<'a> PersistentField<'a, ViziaState> for Arc<ViziaState> {
    fn set(&self, new_value: ViziaState) {
        self.size.store(new_value.size.load());
        self.set_user_scale_factor(new_value.scale_factor.load());
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&ViziaState) -> R,
    {
        f(self)
    }
}

impl ViziaState {
    /// Initialize the GUI's state with dimensions or a size callback.
    /// A callback supplies the size until a host resize, explicit size event, or
    /// restored preset stores dimensions. Pass this to [`create_vizia_editor()`].
    pub fn new(size: impl ViziaSize) -> Arc<ViziaState> {
        Arc::new(ViziaState {
            size_fn: size.into_size_fn(),
            size: AtomicCell::new(None),
            scale_factor: AtomicCell::new(1.0),
            resize_hint: AtomicCell::new(ResizeHint::default()),
            open: AtomicBool::new(false),
        })
    }

    /// Initialize state with fixed dimensions or a callback and an initial zoom.
    pub fn new_with_default_scale_factor(size: impl ViziaSize, factor: f64) -> Arc<Self> {
        Self::new(size).with_user_scale_factor(factor)
    }

    /// Configures the initial user scale factor.
    pub fn with_user_scale_factor(self: Arc<Self>, factor: f64) -> Arc<Self> {
        self.set_user_scale_factor(factor);
        self
    }

    /// Configures how the host may resize the editor.
    pub fn with_resize_hint(self: Arc<Self>, resize_hint: ResizeHint) -> Arc<Self> {
        self.set_resize_hint(resize_hint);
        self
    }

    pub fn resize_hint(&self) -> ResizeHint {
        self.resize_hint.load()
    }

    /// Change how the host may resize the editor.
    pub fn set_resize_hint(&self, resize_hint: ResizeHint) {
        self.resize_hint.store(resize_hint);
    }

    /// Returns a `(width, height)` pair for the current size of the GUI in logical pixels, after
    /// applying the user scale factor.
    pub fn scaled_logical_size(&self) -> (u32, u32) {
        let (logical_width, logical_height) = self.inner_logical_size();
        let scale_factor = self.scale_factor.load();

        (
            (logical_width as f64 * scale_factor).round() as u32,
            (logical_height as f64 * scale_factor).round() as u32,
        )
    }

    /// Returns a `(width, height)` pair for the current size of the GUI in logical pixels before
    /// applying the user scale factor.
    pub fn inner_logical_size(&self) -> (u32, u32) {
        self.size.load().unwrap_or_else(|| (self.size_fn)())
    }

    /// Store the GUI's size in logical pixels before applying the user scale factor.
    pub fn set_inner_logical_size(&self, size: (u32, u32)) {
        self.size.store(Some(size));
    }

    /// Get the non-DPI related uniform scaling factor the GUI's size will be multiplied with. This
    /// changes when the GUI emits [`WindowEvent::SetUserScale`].
    pub fn user_scale_factor(&self) -> f64 {
        self.scale_factor.load()
    }

    /// Store the GUI's user scale factor. Nonfinite and nonpositive values are ignored.
    pub fn set_user_scale_factor(&self, factor: f64) {
        if valid_scale_factor(factor) {
            self.scale_factor.store(factor);
        }
    }

    /// Whether the GUI is currently visible.
    // Called `is_open()` instead of `open()` to avoid the ambiguity.
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod state_tests {
    use super::*;

    #[test]
    fn invalid_zoom_is_rejected_at_setter_and_preset_boundaries() {
        let state = ViziaState::new((200, 100));
        for factor in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            state.set_user_scale_factor(factor);
            assert_eq!(state.user_scale_factor(), 1.0);
        }
        for json in [
            r#"{"scale_factor":0}"#,
            r#"{"scale_factor":-1}"#,
            r#"{"scale_factor":1e999}"#,
        ] {
            assert!(serde_json::from_str::<ViziaState>(json).is_err());
        }
    }

    #[test]
    fn restoring_old_presets_keeps_the_configured_initial_size() {
        let state = ViziaState::new((225, 150)).with_resize_hint(ResizeHint::non_resizable());
        let restored: ViziaState = serde_json::from_str(r#"{"scale_factor":1.5}"#).unwrap();
        PersistentField::set(&state, restored);
        assert_eq!(state.inner_logical_size(), (225, 150));
        assert_eq!(state.scaled_logical_size(), (338, 225));
        assert_eq!(state.resize_hint(), ResizeHint::non_resizable());
    }

    #[test]
    fn dimensions_and_zoom_round_trip_without_overwriting_runtime_configuration() {
        let original = ViziaState::new((225, 150)).with_user_scale_factor(1.5);
        original.set_inner_logical_size((480, 320));
        let json = serde_json::to_string(&*original).unwrap();
        let restored = serde_json::from_str::<ViziaState>(&json).unwrap();
        let state = ViziaState::new((200, 100));
        PersistentField::set(&state, restored);
        assert_eq!(state.inner_logical_size(), (480, 320));
        assert_eq!(state.scaled_logical_size(), (720, 480));
        assert!(!state.is_open());
    }

    #[test]
    fn legacy_size_callbacks_work_until_a_size_is_stored() {
        let dimensions = Arc::new(AtomicCell::new((200, 150)));
        let source = dimensions.clone();
        let state = ViziaState::new_with_default_scale_factor(move || source.load(), 2.0);
        dimensions.store((300, 180));
        assert_eq!(state.scaled_logical_size(), (600, 360));
        state.set_inner_logical_size((400, 250));
        dimensions.store((500, 300));
        assert_eq!(state.inner_logical_size(), (400, 250));
    }
}
