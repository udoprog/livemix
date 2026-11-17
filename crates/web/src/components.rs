mod toolbar;
pub(crate) use self::toolbar::Toolbar;

mod strip;
pub(crate) use self::strip::{Flow, Strip, StripTarget, Wired, dca_carries};
mod strip_menu;
pub(crate) use self::strip_menu::{Place, Places, StripName, control_strip};

mod rotary;
pub(crate) use self::rotary::{Readout, Rotary};

mod control;
pub(crate) use self::control::{
    Control, ControlAddressExt, Widget, channel_name, channel_short_name, named,
};
pub(crate) use api::{ControlAddress, StripControl};

pub(crate) mod midi_mappings;
pub(crate) use self::midi_mappings::MidiMappings;

mod range_strip;
pub(crate) use self::range_strip::RangeStrip;

mod midi_range_field;
pub(crate) use self::midi_range_field::MidiRangeField;

pub(crate) mod midi_mapping_config;
pub(crate) use self::midi_mapping_config::MidiMappingConfig;

/// What a named Mackie Control control is called, shared by the mapping window
/// and the traffic window; see the module's own note.
pub(crate) mod mcu;

mod controller_menu;
/// What MIDI devices this desk knows about, shared by the three windows that
/// each ask it in their own shape; see the module's own note.
pub(crate) mod controllers;
pub(crate) use self::controller_menu::ControllerMenu;
pub(crate) use self::controllers::Controllers;
pub(crate) mod midi_devices;

mod midi_monitor;
pub(crate) use self::midi_monitor::MidiMonitor;

mod block;
pub(crate) use self::block::{Block, block_row, block_row_of, menu_row, menu_row_middle};

mod layout;
pub(crate) use self::layout::{col, col_with, row_with};

mod primitives;
pub(crate) use self::primitives::{
    ActionRow, Panel, SectionHead, SelectionBar, ToolBand, ToolBandPart, Well,
};

mod fader;
pub(crate) use self::fader::{Fader, Scale};

mod slider;
pub(crate) use self::slider::Slider;

mod strip_layout;
pub(crate) use self::strip_layout::{
    StripLayout, StripLayoutConfig, StripTemplate, StripTemplates, StripWidget, TemplateView,
};

mod layout_editor;
pub(crate) use self::layout_editor::LayoutEditor;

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

mod mix_settings;
pub(crate) use self::mix_settings::MixSettings;

mod config_strip;
pub(crate) use self::config_strip::ConfigStrip;

mod surface_settings;
pub(crate) use self::surface_settings::SurfaceSettings;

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

mod link_toggle;
pub(crate) use self::link_toggle::LinkToggle;

mod channel;
pub(crate) use self::channel::{Channel, channel_side};

mod ballistics;
pub(crate) use self::ballistics::{Attack, Release};

mod meter;
pub(crate) use self::meter::{
    Headroom, LineMeter, Meter, MeterConfig, MidiReadout, PeakReadout, PluginOutsWatch,
    SampleSource, meter_stops,
};

mod waveform;
pub(crate) use self::waveform::Waveform;

mod piano_roll;
pub(crate) use self::piano_roll::{
    Grab, MAX_PITCH, MAX_VELOCITY, MIN_LEN, NoteKey, Nudge, PianoRoll, Pitch, RollBand, is_black,
    pitch_name, row_of,
};

mod keyboard;
pub(crate) use self::keyboard::Keyboard;

mod clear_solo;
pub(crate) use self::clear_solo::ClearSolo;

mod levels;
pub(crate) use self::levels::Levels;

mod library;
pub(crate) use self::library::Library;

pub(crate) mod library_activity;
pub(crate) use self::library_activity::LibraryActivity;

mod library_names;
mod library_removal;
pub(crate) use self::library_names::synced_recording_name;

mod library_import;
mod library_removed;

pub(crate) mod folders;

mod projects;
pub(crate) use self::projects::Projects;

mod moment;
pub(crate) use self::moment::{when, when_short};

mod seam;

mod rta;
pub(crate) use self::rta::{
    AnalyzerConfig, AnalyzerRange, AnalyzerScheme, MAX_RANGE, MIN_RANGE, RANGE_CHOICES, Rta,
    RtaView, range_label,
};

mod plugin_curve;
mod plugin_plot;

mod dialog;
pub(crate) use self::dialog::Dialog;

mod folder_picker;
pub(crate) use self::folder_picker::FolderPicker;

mod desk_file;
pub(crate) use self::desk_file::{ExportDesk, ImportDesk};

mod plugin_picker;
pub(crate) use self::plugin_picker::{PluginPicker, plugin_icon};

mod eq;
pub(crate) use self::eq::Section;

mod plugins;
pub(crate) use self::plugins::Plugins;

mod dcas;
pub(crate) use self::dcas::{DcaConnect, Dcas};

mod rules;
pub(crate) use self::rules::Rules;

mod inspector;
pub(crate) use self::inspector::Inspector;

mod config;
pub(crate) use self::config::{Config, ConfigTarget, insertion_choices, tap_glyph};

mod clock;
pub(crate) use self::clock::ToolbarClock;

mod latency;
pub(crate) use self::latency::LatencyList;

mod systray_list;
pub(crate) use self::systray_list::SystrayList;

mod settings;
pub(crate) use self::settings::{Settings, SettingsTab};

mod raw;
pub(crate) use self::raw::Raw;

mod dsp;
pub(crate) use self::dsp::{Band, Dsp, Load, View as DspView};

mod logs;
pub(crate) use self::logs::Logs;

mod control_list;
pub(crate) use self::control_list::ControlList;

mod expander;
pub(crate) use self::expander::Expander;

pub(crate) mod form;

mod entity_table;
pub(crate) use self::entity_table::EntityTable;

mod analyzer_settings;
pub(crate) use self::analyzer_settings::{AnalyzerMenu, AnalyzerSettings};

mod kind_select;
pub(crate) use self::kind_select::KindSelect;

mod protocol_select;
pub(crate) use self::protocol_select::ProtocolSelect;

/// Typing a *control* address. Not `address_menu`, which is about network
/// addresses; the two share a word and nothing else.
mod address_field;
pub(crate) use self::address_field::AddressField;

/// Which controller was meant, where a learn heard two at once.
mod channel_select;
pub(crate) use self::channel_select::ChannelSelect;

mod color_select;
pub(crate) use self::color_select::ColorSelect;

mod text_input;
pub(crate) use self::text_input::TextInput;

mod name_colour;
pub(crate) use self::name_colour::NameColour;

mod reset_button;
pub(crate) use self::reset_button::reset_button;

mod readout;
pub(crate) use self::readout::{PressReadout, menu_key};

mod related_toolbar;
pub(crate) use self::related_toolbar::{BarHost, RelatedItem, RelatedToolbar};

mod grid_menu;
pub(crate) use self::grid_menu::{GridMenu, grid_label};

mod quantize_menu;
pub(crate) use self::quantize_menu::{QuantizeMenu, quantize_label};

mod swatch;
pub(crate) use self::swatch::Swatch;

mod switch;
pub(crate) use self::switch::Switch;

mod toggle;
pub(crate) use self::toggle::Toggle;

mod inline_toggle;
pub(crate) use self::inline_toggle::InlineToggle;

mod select;
pub(crate) use self::select::{Choice, Face, Select, choices, include_current};

mod page_menu;
pub(crate) use self::page_menu::PageMenu;

mod choice_bar;
pub(crate) use self::choice_bar::ChoiceBar;

mod number_field;
pub(crate) use self::number_field::{Number, NumberField};

mod value_field;
pub(crate) use self::value_field::ValueField;

pub(crate) mod name_editor;
mod name_field;
pub(crate) use self::name_field::NameField;

mod number_select;
pub(crate) use self::number_select::NumberSelect;

mod route_picker;
pub(crate) use self::route_picker::RoutePicker;

mod track_playback;
pub(crate) use self::track_playback::{TrackPlayback, point_button};

mod track_source;
pub(crate) use self::track_source::TrackSource;

mod tap_select;
pub(crate) use self::tap_select::TapSelect;

mod strip_select;
pub(crate) use self::strip_select::{feed_choices, player_choices, source_choices};

mod format;
pub(crate) use self::format::{Format, MidiFormat, field};

mod confirm;
pub(crate) use self::confirm::Confirm;

mod address_menu;
pub(crate) use self::address_menu::AddressMenu;

mod banner;
pub(crate) use self::banner::{Banner, PersistNotice};

mod filter_bar;
pub(crate) use self::filter_bar::{FilterBar, chip};

mod shortcuts;
pub(crate) use self::shortcuts::Shortcuts;

mod sort_order;
pub(crate) use self::sort_order::{Sort, SortHeader, SortLead, SortTrail};

mod note;
pub(crate) use self::note::Note;

mod help;
pub(crate) use self::help::Help;

mod demo;
pub(crate) use self::demo::demo;

mod figure;

mod session_config;
pub(crate) use self::session_config::SessionConfig;

mod tracks;
pub(crate) use self::tracks::{
    ASKING_TIMEOUT_MS, Ask, Boundary, MismatchPolicy, Point, Stretch, Tracks, boundary_widths,
    capture_offers, continuation_from, continues, follow_padding_fraction, follow_target,
    fraction_of, player_feed_past_tap, point_has_audio, resolved, strip_source_name, track_name,
};

mod transport;
pub(crate) use self::transport::{TransportBar, timecode};
