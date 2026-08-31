mod strip;
pub(crate) use self::strip::{Flow, Strip, StripTarget, Wired};

mod rotary;
pub(crate) use self::rotary::{Readout, Rotary};

mod control;
// `ControlAddress` and `StripControl` are `api`'s, re-exported here because
// every caller of them is a component and this is where components look. The
// naming of a control is shared with the server; only the *drawing* of one,
// which is `ControlAddressExt`, is the browser's.
pub(crate) use self::control::{Control, ControlAddressExt, Widget, channel_name, named};
pub(crate) use api::{ControlAddress, StripControl};

pub(crate) mod midi_mappings;
pub(crate) use self::midi_mappings::MidiMappings;

mod range_strip;
pub(crate) use self::range_strip::RangeStrip;

pub(crate) mod midi_mapping_config;
pub(crate) use self::midi_mapping_config::MidiMappingConfig;

/// What a named Mackie Control control is called, shared by the mapping window
/// and the traffic window; see the module's own note.
pub(crate) mod mcu;

/// What MIDI devices this desk knows about, shared by the three windows that
/// each ask it in their own shape; see the module's own note.
pub(crate) mod controllers;
pub(crate) use self::controllers::Controllers;
pub(crate) mod midi_devices;

mod midi_monitor;
pub(crate) use self::midi_monitor::MidiMonitor;

mod block;
pub(crate) use self::block::{Block, row};

mod slider;
pub(crate) use self::slider::{Scale, Slider};

mod surface_view;
pub(crate) use self::surface_view::{
    Cell, MAX_SPAN, SurfaceConfig, SurfaceConfigs, SurfaceId, SurfaceView,
};

mod surface;
pub(crate) use self::surface::Surface;

mod control_menu;
pub(crate) use self::control_menu::ControlMenu;

mod mix;
pub(crate) use self::mix::Mix;

mod mix_view;
pub(crate) use self::mix_view::{
    Drag, FIRST_VIEW, Feeding, Group, Landing, MixConfig, MixConfigs, MixView, MixViewId, StripKey,
};

mod routing;
pub(crate) use self::routing::Routing;

/// What this desk says about the devices out in the graph; see the module's own
/// note.
pub(crate) mod nodes;

/// What both matrices read the graph through; see the module's own note.
pub(crate) mod graph;

mod toggle;
pub(crate) use self::toggle::Toggle;

mod channel;
pub(crate) use self::channel::{Channel, name_length};

mod ballistics;
pub(crate) use self::ballistics::{Attack, Release};

mod meter;
pub(crate) use self::meter::{
    Headroom, LineMeter, Meter, MeterConfig, PeakReadout, PluginOutsWatch, SampleSource,
    meter_stops,
};

mod waveform;
pub(crate) use self::waveform::Waveform;

mod clear_solo;
pub(crate) use self::clear_solo::ClearSolo;

// No re-export: the analyzer is the only thing dividing a box by hand so far,
// and it reaches this the way `plugin_curve` is reached — by its own path.
mod seam;

mod rta;
pub(crate) use self::rta::{
    AnalyzerConfig, AnalyzerRange, AnalyzerScheme, MAX_RANGE, MIN_RANGE, RANGE_CHOICES, Rta,
    RtaView, range_label,
};

mod plugin_curve;

mod plugin_picker;
pub(crate) use self::plugin_picker::{PluginPicker, plugin_icon};

mod eq;
pub(crate) use self::eq::Section;

mod plugins;
pub(crate) use self::plugins::{Plugins, PluginsMode};

mod dcas;
pub(crate) use self::dcas::{DcaRides, Dcas};

mod rules;
pub(crate) use self::rules::Rules;

mod inspector;
pub(crate) use self::inspector::Inspector;

mod config;
pub(crate) use self::config::{
    Config, ConfigTarget, insertion_choices, insertion_toggle, tap_glyph,
};

mod clock;
pub(crate) use self::clock::ClockStatus;

mod settings;
pub(crate) use self::settings::{Settings, SettingsTab};

mod raw;
pub(crate) use self::raw::Raw;

mod dsp;
pub(crate) use self::dsp::{Band, Dsp, Load, View as DspView};

mod logs;
pub(crate) use self::logs::Logs;

mod expander;
pub(crate) use self::expander::Expander;

// No re-export of the row helpers themselves: they are reached by their module,
// so a call site reads `form::chooser` and says which vocabulary it is speaking.
pub(crate) mod form;

mod analyzer_settings;
pub(crate) use self::analyzer_settings::AnalyzerSettings;

mod kind_select;
pub(crate) use self::kind_select::KindSelect;

mod midi_select;
pub(crate) use self::midi_select::MidiSelect;

/// Typing a *control* address. Not `address_menu`, which is about network
/// addresses; the two share a word and nothing else.
mod address_field;
pub(crate) use self::address_field::AddressField;

/// Which controller was meant, where a learn heard two at once.
mod midi_learn_picker;
pub(crate) use self::midi_learn_picker::MidiLearnPicker;

mod channel_select;
pub(crate) use self::channel_select::ChannelSelect;

mod color_input;
pub(crate) use self::color_input::ColorInput;

mod text_input;
pub(crate) use self::text_input::TextInput;

mod grid_menu;
pub(crate) use self::grid_menu::GridMenu;

mod swatch;
pub(crate) use self::swatch::Swatch;

mod switch;
pub(crate) use self::switch::Switch;

mod select;
pub(crate) use self::select::{Choice, Face, Select, choices, include_current};

mod number_field;
pub(crate) use self::number_field::NumberField;

mod number_select;
pub(crate) use self::number_select::NumberSelect;

mod tap_select;
pub(crate) use self::tap_select::TapSelect;

mod format;
pub(crate) use self::format::Format;

mod confirm;
pub(crate) use self::confirm::Confirm;

mod address_menu;
pub(crate) use self::address_menu::AddressMenu;

mod note;
pub(crate) use self::note::Note;

mod help;
pub(crate) use self::help::Help;

mod demo;
pub(crate) use self::demo::demo;

mod session_config;
pub(crate) use self::session_config::SessionConfig;

mod tracks;
pub(crate) use self::tracks::Tracks;

mod transport;
pub(crate) use self::transport::{TransportBar, timecode};
