//! The browser suite, and the one list saying what is in it.
//!
//! `crates/e2e` drives a real Firefox through geckodriver. Nothing in the
//! application announces anything to the driver — every test repeats an
//! observation until it agrees or the deadline passes — so what is waited for is
//! what is asserted. That rule is the suite's; this file is only about *running*
//! it.
//!
//! # One binary, one list
//!
//! Every test is a plain `pub async fn` and is named once, here. Cargo would
//! otherwise compile each `tests/*.rs` into a binary of its own and libtest
//! would run the functions in it on a thread per core — which decided, on the
//! suite's behalf, that sixteen browsers may be alive at once on a workstation.
//! Nothing here computes; a test drives a browser over a socket and waits. So
//! the run is one thread, and how many browsers are up is a number somebody
//! chose. See [`e2e::harness`].
//!
//! A test nobody declares is a `pub` function nobody calls, which the compiler
//! says out loud — where a `#[test]` nobody remembers is simply a test that
//! runs, and there is nothing to notice.
//!
//! A test needing something other than a bare livemix names it in parentheses —
//! each word a field of [`e2e::harness::Setup`] — so what is different about that
//! test is stated here rather than buried in it.
//!
//! Every run writes down what passed and what did not, and `--last-session`
//! re-runs what is left - which is the way to run this once a change is in. A
//! Ctrl-C closes the browsers, writes the session and exits, so what was still
//! queued is picked up rather than lost.
//!
//! ```text
//! cargo test -p e2e                       # everything
//! cargo test -p e2e -- --last-session     # only what the last run left
//! cargo test -p e2e -- --session <name>   # only what that run left
//! cargo test -p e2e -- mixer::            # whatever the filter matches
//! cargo test -p e2e -- --parallel 2       # two browsers at a time
//! cargo test -p e2e -- --headed sessions  # and watch it happen
//! cargo test -p e2e -- --list             # what is there
//! ```

mod buses;
mod chain;
mod defaults;
mod dsp;
mod dynamics;
mod eq;
mod faders;
mod format;
mod help;
mod keyboard;
mod keys;
mod language;
mod logs;
mod matrix;
mod meters;
mod midi;
mod mixer;
mod persistence;
mod pitch;
mod raw_settings;
mod routing;
mod rta;
mod rules;
mod sessions;
mod settings;
mod surface;
mod tracks;
mod voice;

e2e::harness! {
    buses::{
        rename_bus,
        delete_bus,
        a_strip_is_offered_to_the_desktop_and_taken_back,
        only_a_port_can_stand_as_its_own_device,
        a_bus_of_notes_keeps_the_controls_it_cannot_use,
    },
    defaults::{
        a_fresh_livemix_comes_up_as_a_desk(desk),
    },
    dynamics::{
        a_plugins_meters_stand_together_beside_its_curve,
        an_expanders_gate_is_a_press_beside_its_ratio,
        a_reset_parameter_lands_its_slider_back_where_it_started,
        a_press_on_the_track_takes_the_knob_to_the_pointer,
        a_typed_reading_is_the_value_the_slider_takes,
        a_reading_the_parameter_cannot_read_is_marked_and_refused,
        an_abandoned_edit_puts_the_reading_back,
        the_row_resets_from_its_slider_and_from_its_name,
        a_plugin_is_removed_from_the_strip_through_confirm,
    },
    dsp::{
        the_health_counters_are_a_chart_beside_the_cycle_times(timings),
        the_health_chart_opens_into_a_lane_per_counter(timings),
        every_section_starts_shut(timings),
        each_device_is_a_section_with_a_chart_of_its_own(timings),
        a_device_leads_to_the_page_that_configures_it(timings),
        a_narrow_panels_values_stay_inside_it,
        a_charts_corner_readings_stay_inside_it(timings),
        the_windows_menu_names_the_health_panel,
        a_toolbar_item_wears_no_box_of_its_own,
    },
    eq::{
        a_band_is_sharpened_by_scrolling_its_handle,
    },
    faders::{
        solo_does_not_move_the_fader,
        the_gain_reading_snaps_to_unity_under_the_finger,
        the_gain_readings_menu_is_not_the_strips,
        a_typed_gain_is_the_level_the_fader_takes,
        a_gain_the_fader_cannot_read_is_marked_and_refused,
        a_fader_is_drawn_to_the_room_it_is_given(desk),
        the_chain_takes_the_spare_height_and_not_the_fader(desk),
        a_strips_meters_stand_together_left_of_its_fader,
        a_mono_strip_meter_is_as_wide_as_a_stereo_pair,
    },
    format::{
        the_address_can_ask_for_json,
        an_unusable_format_leaves_the_default_standing,
    },
    mixer::{
        hiding_the_bar_falls_back_to_showing_it_only_while_unlocked,
        a_strip_is_dragged_into_place_without_unlocking(desk),
        receives_give_the_inputs_section_over_and_are_wired_up_in_place,
        every_channel_shows_what_it_sends_to_and_what_feeds_it,
        an_input_ports_sends_survive_the_lock,
        one_mixer_shows_whichever_routes_were_asked_for,
        a_route_says_where_it_is_taken_from,
        a_midi_channel_keeps_the_controls_it_cannot_use_and_greys_them,
        a_strips_settings_are_behind_its_menu,
        a_strip_is_built_out_of_the_rows_its_layout_says,
        a_layout_row_is_dragged_into_place,
        a_layout_row_dropped_on_itself_stays_put,
        a_part_left_off_the_strip_is_still_in_its_menu,
        a_strip_can_borrow_a_layout_made_once,
        a_layout_is_named_and_removed_from_its_page,
        a_strip_is_as_wide_as_its_units_say,
        a_strip_is_resized_by_its_edge_while_editing,
        a_long_name_is_fitted_to_the_strip,
        hiding_a_strip_shows_on_the_controller_that_asked,
        removing_a_strip_is_asked_about_from_its_menu,
        a_dcas_connect_view_pins_itself_and_reaches_outputs_and_buses,
        a_midi_channel_is_connected_to_a_dca_like_any_other,
        a_dca_nothing_rides_greys_and_draws_no_band,
        a_strip_rides_a_dca_and_is_taken_back_out_from_its_settings,
        a_strips_menu_opens_its_own_rules,
        a_tab_row_is_part_of_the_titlebar,
        a_fader_reads_out_its_position_and_its_peak,
        a_paged_group_names_its_pages_beside_the_strips,
        a_turned_page_is_remembered_across_a_reload,
        send_to_fader_is_remembered_across_a_reload,
        a_send_strip_is_the_same_height_as_the_strips_beside_it,
        a_send_strip_fills_the_height_it_is_given,
        a_channel_added_to_the_desk_is_stereo,
        a_send_strip_keeps_the_controls_an_input_strip_has,
        strips_fill_the_height_of_the_window_they_are_in,
        the_toolbar_opens_another_mixer,
        the_toolbar_opens_every_window_from_one_menu,
        a_closed_mixer_is_kept_and_reopened_from_the_windows_menu,
        a_menu_carrying_a_sentence_is_not_as_wide_as_the_sentence,
        a_mixer_is_named_and_coloured_and_the_menu_says_so,
        a_mixers_settings_are_behind_its_cog,
        the_last_mixer_can_be_closed,
        a_run_of_buttons_carries_one_edge_around_it,
        the_solo_lamp_stands_at_the_end_of_the_bar(desk),
        the_readout_closes_when_it_is_left_alone,
        the_readout_opens_holding_what_it_read,
        a_block_is_pressed_by_the_keyboard,
        a_tabs_close_button_is_inset_alike_on_every_side,
        the_edit_presses_stand_on_the_strip_while_unlocked,
        the_menus_common_presses_are_a_bar_of_glyphs,
        the_playhead_reads_the_same_in_both_places,
        a_maximized_window_covers_the_workspace,
        a_window_opened_over_a_maximized_one_joins_it,
        a_tab_dragged_along_its_row_is_replaced_by_its_ghost,
        a_titlebar_is_the_drop_region_and_the_body_is_not,
        a_titlebar_past_its_tabs_still_offers_a_tab,
        a_drop_region_stands_where_the_window_would_land,
        a_drop_where_the_window_already_is_offers_nothing,
        a_drop_below_a_docked_window_divides_the_dock,
        the_middle_button_closes_a_window_from_its_titlebar,
        a_titlebar_maximizes_on_a_second_click_and_a_drag_restores_it,
        a_divider_evens_up_on_a_second_press,
        a_side_dock_keeps_its_floor_at_layout_and_on_the_seam,
        a_tab_closes_from_the_tab,
        a_right_click_opens_the_windows_own_menu,
        a_scrolled_mixer_keeps_its_inset(desk),
        a_strips_controls_can_be_reached_by_keyboard,
        the_arrows_walk_a_menu_by_rows_not_by_buttons,
        a_box_dragged_by_its_titlebar_carries_every_tab_in_it,
    },
    persistence::{
        an_arrangement_reaches_the_database_while_livemix_is_running,
    },
    raw_settings::{
        the_raw_page_lists_the_stored_keys,
        a_stored_payload_can_be_edited_and_saved,
        enter_stores_the_payload_being_edited,
        a_stored_setting_can_be_forgotten,
        a_strips_stored_settings_are_reached_from_its_menu(desk),
    },
    matrix::{
        a_device_is_wired_to_this_desk_from_the_matrix(graph),
        a_device_is_watched_from_its_own_line(graph),
        the_crossings_the_machine_takes_no_part_in_say_why(graph),
        a_bridges_endpoints_fold_away_and_come_back(graph),
        each_filter_narrows_its_own_axis_and_stands_the_way_back(graph),
        each_kind_survives_the_others_being_on(graph),
        the_instrument_livemix_supplies_is_told_from_the_hardware(graph),
        every_combination_of_the_row_switches(graph),
    },
    routing::{
        a_direct_out_is_one_tick_between_two_ports,
        a_midi_direct_out_survives_without_audio_channels,
        a_stereo_thing_is_one_row_until_it_is_opened,
        what_the_matrix_has_opened_out_is_the_sessions,
        a_direct_out_is_routed_a_channel_at_a_time,
        a_pairing_with_no_route_is_drawn_and_greyed,
        the_filters_stand_over_the_matrix_and_the_words_stay_on_it,
        the_signal_switches_stay_on_the_bar,
        pressing_a_name_narrows_the_window_to_it,
        the_signal_filter_leaves_this_desks_own_lines_alone,
        each_side_of_the_matrix_is_filtered_on_its_own,
        a_bus_is_made_from_the_matrix,
        an_effect_is_shown_on_the_channel_it_runs_on(graph),
        an_effects_channel_is_not_drawn_where_it_does_not_stand,
        an_effects_slot_carries_the_rails_own_controls(graph),
        a_routing_window_narrows_to_one_effect,
        an_effects_own_window_and_settings_are_one_press_away,
        a_midi_source_crosses_a_bus_but_not_an_audio_port,
        a_control_port_is_on_the_matrix_and_carries_no_routes(controllers),
        a_midi_port_survives_a_reload,
        every_line_of_the_matrix_answers_the_right_button,
        a_narrowed_matrix_offers_the_way_back_in_its_filter_run,
        a_column_switch_says_when_the_rows_can_no_longer_reach_it,
        a_controller_is_made_empty_and_given_its_ports,
        a_controllers_told_port_comes_and_goes_with_its_motors,
        a_bus_head_narrows_only_the_axis_it_stands_on,
        each_axis_keeps_its_own_narrowing,
        a_narrowing_is_stored_and_comes_back_on_a_reload,
        a_device_head_narrows_only_its_own_axis(graph),
        the_control_and_feedback_presses_pin_the_controllers_port(graph),
        a_controllers_port_row_names_what_is_joined_to_it(graph),
        an_inputs_two_presses_ask_the_machine_then_the_desk(graph),
        an_outputs_two_presses_are_the_mirror_of_an_inputs(graph),
        a_buss_two_presses_stay_inside_the_desk(graph),
        a_wiring_press_asks_the_machine_for_what_this_end_carries(graph),
        the_edit_window_asks_the_same_two_questions(graph),
    },
    rules::{
        a_rule_can_be_asked_for_again,
        filtering_narrows_the_list_to_one_port(graph),
        a_device_narrows_the_window_and_stays_narrowed(graph),
    },
    rta::{
        the_analyzer_opens_when_a_strip_is_analyzed,
        the_analyzer_lists_its_sources_while_the_plot_waits,
        a_source_is_filtered_out_of_the_plot_without_being_turned_off,
        the_analyzer_remembers_which_reading_is_showing,
        the_analyzer_is_configured_from_the_analyzer,
    },
    sessions::{
        joining_a_session_puts_the_surface_back,
        a_new_session_can_be_named_by_whoever_made_it,
        a_name_is_given_up_by_the_button_beside_it,
        rejoining_the_session_already_joined_leaves_the_surface_alone,
        a_session_comes_back_to_the_arrangement_it_was_left_in,
        a_removed_session_leaves_the_picker_that_removed_it,
        a_mixer_is_named_by_the_session_showing_it,
        the_surface_a_join_puts_up_can_still_be_worked,
        a_session_is_left_and_come_back_to_in_both_directions,
        a_join_does_not_close_what_the_shipped_arrangement_cannot_name,
        a_mixer_is_copied_into_another_session,
        a_mixer_is_moved_out_of_the_session_it_was_made_in,
        a_session_wears_its_colour_down_to_its_glyphs,
        a_crowded_session_pickers_rows_keep_their_height,
    },
    settings::{
        every_settings_page_is_read_in_a_dock(graph),
        the_set_aside_takes_are_listed_and_say_so_when_there_are_none,
        a_set_aside_take_is_listed_with_the_way_to_remove_it(retired),
        a_set_aside_take_is_put_back_onto_a_lane(retired),
        a_satellite_is_stored_and_waits_for_a_restart,
        a_note_keeps_its_paragraph_behind_the_mark,
        a_binary_setting_is_one_button_that_says_its_state,
        every_page_draws_the_same_switch,
        a_buffer_size_that_is_not_offered_is_typed,
        an_analyzer_range_that_is_not_offered_is_typed,
        the_sample_rate_is_a_setting,
        the_backend_and_its_buffers_are_one_page,
        a_tap_point_is_one_button_with_the_points_behind_it,
        the_edit_window_draws_the_same_tap_button,
        the_levels_a_meter_is_read_against_are_settings,
        a_menu_answers_the_keyboard,
        the_desk_can_be_read_in_daylight(desk),
        neither_desk_is_one_flat_sheet(desk),
        the_toolbar_shows_what_the_layout_page_says,
        the_settings_pages_stand_open_when_there_is_room,
        an_opened_window_lands_in_the_centre_or_on_the_right,
        a_reset_forgets_where_a_window_was_put,
        every_gesture_is_listed_and_a_search_narrows_it,
        a_press_and_a_toggle_beside_it_are_the_same_size,
    },
    keys::{
        only_a_plugin_with_a_key_input_is_offered_one,
        a_plugin_is_not_offered_the_strip_it_runs_on,
        keying_a_compressor_off_another_port_says_so,
        a_link_carries_where_it_is_tapped,
        the_matrix_makes_and_breaks_a_link(graph),
        the_matrix_taps_a_plugin_output_into_ports,
        every_port_of_a_plugin_is_shown_and_switched,
        an_effect_is_taken_out_of_its_chain_from_its_own_window,
        the_routing_window_follows_an_effects_own_switch,
        an_effects_window_reads_its_outputs_and_links,
        a_link_is_stored_and_comes_back,
    },
    voice::{
        a_voice_is_chosen_and_renames_its_control,
        a_chosen_voice_is_stored_and_comes_back,
    },
    pitch::{
        a_mode_offers_the_controls_it_reads,
        a_chosen_mode_is_stored_and_comes_back,
    },
    chain::{
        a_named_effect_is_named_on_the_strip,
        a_width_of_its_own_opens_the_chain_out,
        the_chain_is_a_line_of_the_matrix,
        an_input_effect_taps_a_bus,
    },
    surface::{
        a_right_click_puts_a_control_on_a_surface,
        a_second_right_click_is_the_browsers,
        a_right_click_over_nothing_offers_nothing,
        a_cell_and_the_control_it_names_are_one_control,
        a_cell_is_drawn_as_the_control_allows,
        a_borrowed_control_draws_the_band_its_channel_was_told_to,
        a_dcas_band_on_a_surface_is_what_it_rides,
        a_widget_is_the_surfaces_own,
        a_cell_is_addressable_while_the_surface_is_unlocked,
        a_control_can_be_taken_back_off_a_surface,
        a_control_can_be_added_to_a_surface_that_already_exists,
        a_control_inside_the_strips_menu_can_still_be_taken,
        a_right_click_inside_a_menu_leaves_it_standing,
        a_closed_surface_is_kept_and_reopened_from_the_windows_menu,
        a_knob_is_drawn_to_the_box_it_is_given,
        a_range_can_be_drawn_as_a_slider,
        a_bipolar_control_draws_from_its_detent_and_not_from_the_end,
        a_knob_on_a_surface_says_what_it_is,
        the_menu_names_the_control_it_was_opened_over,
        a_surface_comes_back_with_what_was_put_on_it,
        a_surface_is_arranged_only_while_it_is_unlocked,
        a_surfaces_settings_are_behind_its_cog,
        a_surface_reads_in_the_rows_it_is_given,
        the_bin_takes_a_control_off_the_surface,
        a_plugin_parameter_carries_an_address,
        two_untitled_surfaces_are_told_apart_by_colour,
    },
    tracks::{
        a_takes_waveform_is_drawn_after_either_edge_is_pulled,
        both_halves_of_a_cut_take_draw_their_waveforms,
        a_grown_take_asks_for_what_it_grew_into,
        a_takes_reading_follows_what_it_reads,
        panning_the_timeline_moves_it_by_what_the_wheel_gave,
        a_grid_can_be_any_interval_in_seconds,
        the_readout_says_bars_and_opens_the_grid,
        a_lane_names_its_channel_in_the_channels_colour(desk),
        a_lane_is_dragged_into_place_by_its_head(desk),
        the_zoom_reading_offers_the_usual_spans,
        a_closed_window_leaves_no_callback_behind,
        a_named_button_takes_the_room_the_glyph_beside_it_does_not,
        a_wav_can_be_brought_onto_a_lane,
        a_take_names_the_file_it_plays_and_who_else_plays_it,
        a_take_sends_the_playhead_to_either_end_from_one_run,
        a_lane_says_what_it_records_the_way_a_take_says_what_it_holds,
        lane_points_follow_audio_on_their_tap_and_playback_targets,
        home_and_end_move_the_playhead_to_the_ends_of_the_tape,
        removing_a_lane_is_asked_about_before_it_happens,
        a_lane_and_a_take_are_silenced_on_their_own,
        the_picker_names_the_tool_in_hand,
        the_paint_tool_drags_out_a_take_to_play_notes_into,
        the_paint_tool_paints_over_a_take_rather_than_moving_it,
        the_razor_says_where_it_would_cut,
        a_stack_of_takes_is_joined_into_a_crossfade,
        the_cut_tool_splits_a_take_and_leaves_the_playhead_in_the_cut,
        a_midi_take_draws_its_notes,
        the_pitch_axis_is_zoomed_with_alt_and_fitted_from_the_menu,
        notes_are_picked_and_deleted_and_the_step_comes_back,
        a_note_is_dragged_in_pitch_and_the_step_comes_back,
        a_notes_tail_is_dragged_to_lengthen_it,
        velocity_is_carried_on_the_note_and_raised_from_the_menu,
        a_stem_in_the_velocity_lane_says_how_hard_a_note_is_struck,
        a_short_take_leaves_the_velocity_lane_out,
        alt_and_a_drag_on_a_note_is_its_velocity,
        an_alt_sweep_picks_the_notes_it_covers,
        alt_and_shift_pan_the_keyboard,
        a_selection_of_notes_moves_in_time_as_one,
        a_notes_head_is_dragged_without_moving_its_end,
        a_double_click_on_empty_roll_draws_a_note,
        note_edits_land_on_the_grid_when_snapping_is_on,
        the_lane_menu_says_what_can_be_done_with_the_notes,
        a_lane_offers_every_kind_and_disables_what_its_tap_cannot_give,
        a_lane_draws_a_take_of_each_kind,
        a_double_click_on_a_midi_track_opens_the_note_editor,
        removing_the_edited_track_closes_the_pane_and_leaves_other_lanes_usable,
        an_empty_track_opens_an_editor_that_can_draw_its_first_note,
        the_lane_menu_opens_the_note_editor_too,
        the_editors_roll_stands_under_the_timeline_to_the_pixel,
        a_note_is_dragged_in_the_editor_and_the_step_comes_back,
        the_seam_divides_the_window_between_the_list_and_the_editor,
        the_note_editor_keeps_its_split_across_reload,
        the_editor_fits_a_narrow_window_without_scrolling_sideways,
        the_roll_stands_in_the_same_column_as_the_timeline,
        quantize_puts_the_notes_on_the_grid_and_leaves_the_ones_on_it,
        a_razor_cut_note_has_one_editable_onset_and_quantizes_once,
        quantize_moves_the_picked_notes_and_leaves_the_rest,
        a_note_is_removed_from_the_editor_by_the_delete_key,
    },
    help::{
        the_introduction_is_shown_over_the_workspace(tutorial),
        closing_is_for_now_and_answering_is_for_good(tutorial),
        the_introduction_can_be_asked_for_again(tutorial),
        the_manual_is_a_rail_of_pages_that_link_to_each_other(tutorial),
        a_search_crosses_the_manual_and_marks_what_it_found(tutorial),
        a_demo_in_the_manual_is_the_real_control(tutorial),
        a_nodes_name_wraps_inside_the_cap_on_its_column(tutorial),
        the_presses_that_open_a_run_stand_in_a_column_of_their_own(tutorial),
        a_rule_can_be_written_in_the_manual(tutorial),
        the_inspector_is_narrowed_by_a_rule(tutorial),
        a_rule_tried_in_the_inspector_is_given_to_a_channel(tutorial),
        the_matrix_reaches_the_inspector_by_a_rule(tutorial),
        the_matrix_offers_to_adopt_a_link_somebody_else_made(tutorial),
        a_port_is_one_column_of_the_matrix_until_it_is_opened(tutorial),
        a_node_is_one_row_of_the_matrix_until_it_is_opened(tutorial),
        a_demo_has_something_going_through_it(tutorial),
        a_midi_channel_in_the_manual_is_metered_as_midi(tutorial),
        the_solo_lamp_arrives_on_a_press_and_leaves_on_one(tutorial),
    },
    keyboard::{
        an_existing_audio_channel_can_take_the_virtual_instrument,
        a_channel_can_gain_audio_channels_before_a_synthesizer_is_added,
        the_keyboard_is_two_octaves_of_keys,
        a_key_reads_held_for_as_long_as_it_is_held,
        raising_the_octave_moves_the_keys_and_drops_what_was_held,
        a_typed_letter_reaches_the_keys,
        the_instrument_is_named_on_a_channel_like_hardware,
        the_picker_separates_what_livemix_supplies_from_the_hardware(graph),
        enabling_the_instrument_adds_no_strip,
        the_keyboard_says_so_when_the_instrument_is_off,
    },
    language::{
        the_language_picker_lists_the_locales_livemix_ships,
    },
    logs::{
        a_line_logged_while_the_window_is_open_arrives_in_it,
        the_level_reaches_the_server_and_is_remembered,
        a_search_is_taken_back_by_the_button_beside_it,
        a_long_line_wraps_rather_than_running_off_the_side,
    },
    meters::{
        a_midi_channel_is_metered_as_midi_and_an_audio_one_is_not,
        a_midi_channel_is_metered_as_midi_in_the_matrix,
        a_meter_publishes_its_reading_to_the_page,
        a_channel_can_be_told_to_draw_a_midi_meter,
        a_channel_of_notes_reads_what_was_played_where_a_fader_reads_its_level,
        a_channel_of_notes_stands_its_rows_where_its_neighbours_do,
    },
    midi::{
        the_mapping_window_says_when_nothing_is_mapped,
        a_mapping_is_told_what_to_listen_for(graph, mapped),
        a_mapping_lights_up_while_its_control_moves(graph, mapped),
        a_row_says_what_it_moves_and_the_address_it_moves(graph, mapped),
        a_mapping_is_silenced_without_being_forgotten(graph, mapped),
        forgetting_a_mapping_is_asked_about_first(graph, mapped),
        a_transport_control_can_be_learned(controllers),
        a_ranged_control_carries_a_strip_and_an_unmapped_one_does_not(controllers),
        a_range_is_edited_only_when_it_is_asked_for(controllers),
        a_control_with_no_mapping_offers_only_to_learn,
        the_control_being_learned_is_the_one_that_is_marked,
        a_learned_control_ends_up_mapped(controllers),
        a_controls_mappings_are_cleared_from_its_own_menu(controllers),
        a_mapping_is_built_by_hand_from_the_ghost(controllers),
        a_knobs_range_is_edited_on_a_ring_around_it(controllers),
        a_mapping_that_can_never_fire_says_so(controllers),
        a_controller_carries_two_meters(midi),
        a_bridged_keyboard_is_offered_by_its_own_name(graph),
        midi_ports_are_their_own_rows_and_can_be_filtered_to(graph, desk),
        a_midi_node_folds_away_and_comes_back(graph, desk),
        udp_settings_are_disabled_rather_than_hidden,
        a_udp_address_that_cannot_be_opened_says_so,
        the_traffic_window_says_when_nothing_has_been_heard,
        the_traffic_window_lists_the_ports_it_listens_on(graph),
        a_midi_channel_is_watched_from_its_own_menu,
        a_bus_is_watched_from_its_strip_and_let_go_from_the_list,
        traffic_is_grouped_by_the_device_that_sent_it(midi),
        an_mcu_surface_is_read_in_its_own_vocabulary(mcu),
        the_log_narrows_to_one_source_and_back(midi),
        the_log_can_be_cleared_and_the_desk_forgets_it(midi),
        a_peer_is_joined_with_an_address_and_a_key,
        two_mixers_join_and_say_when_one_goes(peer),
        a_peers_ports_are_drawn_on_both_sides(peer),
    },
}
