//! The tracks window, and the settings that decide what a take is placed
//! against.

use e2e::prelude::*;

mod deferred_sync;
mod live_recording_alignment;
mod peaks_verification;
mod take_player;
mod waveform_canvas;
use crate::settings::APPEARANCE_PAGE;
pub use deferred_sync::a_players_bus_arrives_after_the_window_has_already_mounted;
pub use live_recording_alignment::a_live_recording_lane_grows_and_stays_aligned_with_its_audio;
pub use peaks_verification::a_quiet_bucket_append_preserves_the_earlier_transient;
use take_player::close_player;
pub use take_player::{
    a_docked_players_destination_and_feed_pickers_still_work,
    a_failed_load_reads_the_same_empty_player_in_a_second_tab,
    a_lane_the_players_feed_is_past_greys_its_arm_and_says_why,
    a_library_opened_player_uses_its_takes_own_destination_and_its_pickers_still_work,
    a_library_pick_leaves_the_player_alone, a_library_recording_plays_in_the_take_player,
    a_live_take_player_follows_recording_and_stops_at_its_final_frame,
    a_menu_opened_inside_a_menu_is_closed_with_it,
    a_players_destination_and_feed_pickers_are_reached_by_keyboard,
    a_players_feed_defaults_to_pre_fader_and_moves_through_every_choice,
    a_players_state_survives_a_page_reload,
    a_removed_destination_closes_the_player_instead_of_leaving_it_stuck,
    a_take_player_can_play_into_an_output_port,
    a_take_player_feeds_a_bus_without_starting_transport,
    a_take_players_bus_is_switched_and_remembered_for_the_session,
    a_takes_menu_offers_no_play_with_no_bus_to_attach_to,
    a_takes_menu_play_follows_a_take_that_is_still_recording,
    a_takes_menu_player_draws_a_waveform_you_can_scrub,
    changing_the_players_feed_shows_busy_feedback_and_blocks_a_second_change,
    loading_onto_a_silent_destination_shows_busy_feedback_blocks_a_second_click_and_recovers,
    take_player_survives_playing_and_paused_reloads,
    the_space_bar_plays_and_pauses_the_focused_player,
    the_take_player_is_moved_resized_and_docked_like_any_window,
    the_take_player_skips_to_the_previous_and_next_playlist_row,
    the_take_players_playlist_is_added_to_loaded_from_and_removed_from,
    the_take_players_playlist_is_reordered_from_the_keyboard,
    the_take_players_playlist_plays_through_only_when_switched_on,
    the_take_players_scroll_survives_moving_its_window,
    the_take_players_waveform_zooms_scrolls_and_seeks_while_zoomed,
    two_tabs_agree_when_a_take_reaches_its_end,
    two_tabs_stay_in_sync_and_each_survives_its_own_reload,
};
pub use waveform_canvas::{
    a_growing_recordings_waveform_keeps_drawing_to_its_current_length,
    a_growing_take_redraws_nothing_it_already_drew,
    a_long_recordings_waveform_draws_past_its_former_incomplete_prefix,
    a_narrow_and_a_wide_waveform_both_draw_without_gaps,
    a_quiet_takes_waveform_line_stays_visible_at_every_zoom,
    a_waveform_canvas_covered_at_mount_still_matches_its_box,
    a_waveform_canvas_matches_its_box_and_device_pixel_ratio,
    zooming_and_panning_redraw_the_waveform_for_the_view_they_moved_to,
};

mod vertical_view;
pub use vertical_view::{lane_scroll_survives_reload, pitch_view_survives_reload};

mod track_settings;
pub use track_settings::{
    a_lanes_menu_routes_and_settings_agree, a_lanes_source_is_picked_alike_in_settings_and_menu,
    a_track_is_renamed_in_settings_and_reordered_by_dragging,
    compact_lane_controls_fit_across_height_boundaries,
    lane_menu_removal_confirms_and_keeps_library_recordings,
    lane_menu_removal_is_refused_if_recording_starts_after_confirmation,
    most_of_the_lane_menu_moved_to_its_settings_page,
    one_mismatch_policy_follows_takes_taps_and_feeds,
    tall_lane_controls_fit_across_height_boundaries,
    track_audio_layout_is_changeable_and_survives_reload,
};

/// The tracks row of the toolbar's windows menu, and the grid button in the
/// window it opens.
const TRACKS_ENTRY: &str = "toolbar-tracks";
const GRID_BUTTON: &str = "[data-test='grid']";

/// The menu that button opens, and the one button in it the spacings are behind:
/// it reads the spacing in force, and its own menu holds a row per stop plus the
/// field for anything else. The stops are read *inside a menu*: the tools beside
/// the grid button are answers too - a `ChoiceBar` standing on the row - and
/// they are on the page whether anything is open or not.
const GRID_SPACING: &str = "[data-test='grid-spacing']";
const GRID_STOP: &str = "menu [data-test='select-option']";
const GRID_STOP_ON: &str = "menu [data-test='select-option'].livemix-active";
const GRID_CUSTOM: &str = "[data-test='grid-spacing-custom']";

/// Making the first lane, which is a press on the *mixer*: a channel that is
/// armed records, so arming one is what makes a lane for it. The tracks window
/// has nothing to add a lane with until there is one, since a window with no
/// lanes is a window with no column of heads to put the next one at the foot of.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";
/// The strip's own menu, and the arm inside it. The arm is not on the strip
/// until its settings put it there, so this is how a channel is armed. The row
/// is a block rather than a menu item and leaves the menu standing, the way the
/// polarity switches beside it do, so this puts it away again.
const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

async fn arm(driver: &TestDriver, index: usize) -> Result<()> {
    driver.context_press_nth(STRIP_MENU, index).await?;
    driver
        .press_nth("menu block[data-test='strip-arm']", 0)
        .await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count("menu", 0).await
}
const LANE_HEAD: &str = "[data-test='lane-head']";
/// The lane's name, which is where a double-click on its head lands clear of
/// the presses the head also carries.
const LANE_NAME: &str = "[data-test='lane-name']";

/// The lane menu's picker for the strip it records from, the first half of
/// the route picker the menu holds for each direction.
const MENU_SOURCE: &str = "menu [data-test='lane-source']";

/// Pick the strip a lane records from by its place in the lane menu's source
/// picker, inputs first, then outputs, then buses. The lane menu is open.
async fn pick_lane_source(driver: &TestDriver, index: usize) -> Result<()> {
    driver.find_one_by(MENU_SOURCE).await?.click().await?;
    driver
        .press_nth("menu [data-test='select-option']", index)
        .await
}

/// A track's recording point and playback destination on its settings
/// page.
const CONFIG_TRACK_TAP: &str = "[data-test='config-track-tap']";
const CONFIG_TRACK_FEED: &str = "[data-test='config-track-feed']";
const CONFIG_TRACK_FEED_POINT: &str = "[data-test='config-track-feed-point']";

/// Wait for the settings page to show the lane recording at `point`.
async fn wait_tap(driver: &TestDriver, point: &str) -> Result<()> {
    driver
        .wait_count(&format!("{CONFIG_TRACK_TAP}[data-point='{point}']"), 1)
        .await
}

/// Replace what a field holds: End, enough backspaces to clear the longest
/// interval, then the text. The same gesture `raw_settings` uses, and for the
/// same reason — `clear()` sets the value behind the page's back, and the next
/// render puts back what the page still believes is there.
fn retype(text: &str) -> String {
    format!("\u{e010}{}{text}", "\u{e003}".repeat(12))
}

/// A grid is any interval in seconds, not only one of the stops the menu offers
/// — and the stops are behind one button showing the answer.
#[tracing::instrument(skip_all)]
pub async fn a_grid_can_be_any_interval_in_seconds(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;

    driver.find_one_by(GRID_BUTTON).await?.click().await?;
    driver.wait_count(GRID_SPACING, 1).await?;
    driver.wait_count(GRID_STOP, 0).await?;

    driver.press_nth(GRID_SPACING, 0).await?;
    driver.wait_count(GRID_CUSTOM, 1).await?;

    driver.snapshot("grid-menu").await?;

    driver.wait_count(GRID_STOP, 7).await?;

    driver
        .find_one_by(GRID_CUSTOM)
        .await?
        .send_keys(&retype("2\u{e007}"))
        .await?;

    driver.wait_count(GRID_CUSTOM, 0).await?;

    driver.press_nth(GRID_SPACING, 0).await?;
    driver.wait_texts(GRID_STOP_ON, ["2s"]).await?;

    driver
        .find_one_by(GRID_CUSTOM)
        .await?
        .send_keys(&retype("0.75\u{e007}"))
        .await?;

    driver.press_nth(GRID_SPACING, 0).await?;
    driver.wait_count(GRID_STOP_ON, 0).await?;
    driver.wait_count(GRID_STOP, 7).await?;

    Ok(())
}

/// **A time signature is stepped within its range.** The beats to the bar
/// stop at the widest bar the tempo takes, and the tempo's presses step it
/// from what it shows.
#[tracing::instrument(skip_all)]
pub async fn a_tempo_is_stepped_within_its_range(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TEMPO: &str = "[data-test='grid-tempo']";
    const BPM: &str = "[data-test='grid-bpm']";
    const BPM_INC: &str = "[data-test='grid-bpm-inc']";
    const BEATS: &str = "[data-test='grid-beats']";
    const BEATS_INC: &str = "[data-test='grid-beats-inc']";
    const BEATS_DEC: &str = "[data-test='grid-beats-dec']";

    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;

    driver.find_one_by(GRID_BUTTON).await?.click().await?;
    driver.press_nth(TEMPO, 0).await?;
    driver
        .wait_count(&format!("{TEMPO}.livemix-active"), 1)
        .await?;

    driver.press_nth(BPM_INC, 0).await?;
    driver
        .wait_until("the tempo to step up", async || {
            Ok(driver.find_one_by(BPM).await?.value().await? == "121")
        })
        .await?;

    driver
        .find_one_by(BEATS)
        .await?
        .send_keys(&retype("32\u{e007}"))
        .await?;
    driver
        .wait_count(&format!("{BEATS_INC}:disabled"), 1)
        .await?;
    driver
        .wait_count(&format!("{BEATS_DEC}:disabled"), 0)
        .await?;

    driver.snapshot("grid-tempo").await?;

    driver.press_nth(BEATS_DEC, 0).await?;
    driver
        .wait_count(&format!("{BEATS_INC}:disabled"), 0)
        .await?;
    ensure!(driver.find_one_by(BEATS).await?.value().await? == "31");

    Ok(())
}

/// The settings page's own way to bring in a file, and the take it lands. The
/// press stands in the window's File menu rather than in the body, so the menu
/// is opened before it is there to find: see `press_track_import`.
const CONFIG_FILE_MENU: &str = "[data-test='config-file']";
const CONFIG_TRACK_IMPORT: &str = "[data-test='config-track-import']";
const IMPORT_FILE: &str = "[data-test='import-file']";
const TAKE: &str = "[data-test='take']";

/// Reach the settings page's import, which now stands under File with the
/// removal rather than as a field two thirds of the way down the body.
async fn press_track_import(driver: &TestDriver) -> Result<()> {
    driver.find_one_by(CONFIG_FILE_MENU).await?.click().await?;
    driver.find_one_by(CONFIG_TRACK_IMPORT).await?.click().await
}

/// What a take's file holds, and what its lane records, each drawn with the same
/// read-only run of three readings - the lane's own pair now on the settings
/// page, beside the capture picker above them.
const TAKE_FORMAT: &str = "[data-test='take-format']";
const CONFIG_TRACK_FORMAT_AUDIO: &str = "[data-test='config-track-format-audio']";
const FORMAT_FIELD: &str = ".livemix-format-field";
const CONFIG_TRACK_FORMAT_MIDI: &str = "[data-test='config-track-format-midi']";

/// Opens the track's settings page when it is not already the one standing -
/// see `track_points`'s own note on why `[data-window='config']` alone is not
/// enough to tell.
async fn lane_formats(driver: &TestDriver, audio: bool, midi: bool) -> Result<()> {
    if driver.find_all(By::Css(CONFIG_TRACK_TAP)).await?.is_empty() {
        let head = driver.find_one_by(LANE_HEAD).await?;
        open_lane_settings(driver, &head).await?;
    }

    driver
        .wait_count(CONFIG_TRACK_FORMAT_AUDIO, usize::from(audio))
        .await?;
    driver
        .wait_count(CONFIG_TRACK_FORMAT_MIDI, usize::from(midi))
        .await?;
    if audio {
        driver
            .wait_texts(
                &format!(
                    ".livemix-form-field:has({CONFIG_TRACK_FORMAT_AUDIO}) .livemix-form-label"
                ),
                ["Audio"],
            )
            .await?;
        driver
            .wait_texts(
                &format!("{CONFIG_TRACK_FORMAT_AUDIO} .livemix-form-hint"),
                ["Rate", "Channels", "Samples"],
            )
            .await?;
        let values = driver
            .find_all_texts(&format!("{CONFIG_TRACK_FORMAT_AUDIO} .livemix-form-value"))
            .await?;
        ensure!(
            values[1..] == ["2", "32-bit float"],
            "audio metadata changed: {values:?}"
        );
    }
    if midi {
        driver
            .wait_texts(
                &format!(".livemix-form-field:has({CONFIG_TRACK_FORMAT_MIDI}) .livemix-form-label"),
                ["MIDI"],
            )
            .await?;
        driver
            .wait_texts(
                &format!("{CONFIG_TRACK_FORMAT_MIDI} .livemix-form-hint"),
                ["Timestamp rate", "Events"],
            )
            .await?;
        let values = driver
            .find_all_texts(&format!("{CONFIG_TRACK_FORMAT_MIDI} .livemix-form-value"))
            .await?;
        ensure!(
            values.len() == 2 && values[1] == "MIDI 1.0 events",
            "MIDI metadata: {values:?}"
        );
        if audio {
            let audio = driver
                .find_all_texts(&format!("{CONFIG_TRACK_FORMAT_AUDIO} .livemix-form-value"))
                .await?;
            ensure!(
                audio[0] == values[0],
                "capture timestamps must use the same graph clock"
            );
        }
    }
    Ok(())
}

/// Make a lane, and bring a second of 16-bit mono WAV onto it, at 44,100 Hz.
///
/// **That rate is not the engine's own.** `internal_audio` runs its graph at
/// 48,000 Hz, and `Playback::inject` (crates/livemix/src/tracks/player.rs)
/// silently declines to advance a take recorded at any other rate: the
/// playing bit still flips true, but the position never moves, which reads
/// exactly like "opening the player does not start it" until somebody checks
/// the actual rates involved. A test that needs this take to play under
/// `internal_audio` wants [`import_take_at`] with the engine's rate instead
/// -- and should call [`ensure_take_plays`] with the rate it chose before
/// waiting on a position, so a mismatch fails immediately naming both rates
/// rather than as a timeout.
async fn import_take(driver: &mut e2e::TestDriver, session: &e2e::Session) -> Result<()> {
    import_take_of(driver, session, 44_100).await
}

/// The same, for a test that needs the take to be worth aiming at: a second of
/// audio is a fiftieth of the closest the timeline zooms, which is not something
/// a press can be aimed inside of.
///
/// Still 44,100 Hz -- see [`import_take`]'s doc comment for why that take can
/// never be seen to play under `internal_audio`, and [`import_take_at`] for
/// the helper that lets you choose a rate that will.
async fn import_take_of(
    driver: &mut e2e::TestDriver,
    session: &e2e::Session,
    frames: u32,
) -> Result<()> {
    import_take_at(driver, session, 44_100, frames).await
}

/// The same, but at a chosen sample rate - for a test that plays the take back
/// through the real engine (`internal_audio`), which runs at its own fixed
/// rate and silently declines to advance a take recorded at any other one.
async fn import_take_at(
    driver: &mut e2e::TestDriver,
    session: &e2e::Session,
    rate: u32,
    frames: u32,
) -> Result<()> {
    one_lane(driver).await?;

    let wav = session.write_wav("import.wav", rate, frames)?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;

    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&wav.display().to_string())
        .await?;

    if frames > rate * 60 {
        driver
            .wait_until_within(
                std::time::Duration::from_secs(20),
                "the imported take to appear",
                async || Ok(driver.count(TAKE).await? == 1),
            )
            .await?;
    } else {
        driver.wait_count(TAKE, 1).await?;
    }
    Ok(())
}

/// **A desk with one armed input, and the tracks window open on the one lane
/// that follows from it.** Everything a take is brought onto starts here, and a
/// test about a lane with nothing on it yet starts here and stops.
pub(super) async fn one_lane(driver: &mut e2e::TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    arm(driver, 0).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    Ok(())
}

async fn export_import(driver: &TestDriver, path: &std::path::Path, count: usize) -> Result<()> {
    // Separate imports on the timeline so export numbering does not depend on
    // the order of randomly generated take IDs at the same position.
    let before = driver.find_all_texts(CLOCK).await?;
    driver.find_one_by("body").await?.send_keys(END).await?;
    driver
        .wait_until(
            "the playhead to reach the existing takes' end",
            async || Ok(driver.find_all_texts(CLOCK).await? != before),
        )
        .await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&path.display().to_string())
        .await?;
    driver.wait_count(TAKE, count).await
}

async fn export_name(driver: &TestDriver) -> Result<String> {
    let name = driver
        .find_one_by("[data-test='lane-name']")
        .await?
        .text()
        .await?;
    ensure!(!name.is_empty(), "the export fixture needs a named lane");
    Ok(name)
}

async fn export_select(driver: &TestDriver, count: usize) -> Result<()> {
    take_up(driver, "hand").await?;
    let mut takes = Vec::new();
    for take in driver.find_all(By::Css(TAKE)).await? {
        takes.push((take.attr("data-at").await?.parse::<u64>()?, take));
    }
    takes.sort_by_key(|(at, _)| *at);
    for (index, (_, take)) in takes.iter().take(count).enumerate() {
        let snippet = take.attr("data-snippet").await?;
        let rows = driver
            .find_all(By::Css(format!(
                "{TAKE}[data-snippet='{snippet}'] .livemix-piano-row"
            )))
            .await?;
        let grab = rows.first().unwrap_or(take);
        if index == 0 {
            grab.drag_by(0, 0).await?;
            driver.drop_held().await?;
        } else {
            grab.extend_click().await?;
        }
    }
    driver
        .wait_count(&format!("{TAKE}.livemix-selected"), count)
        .await
}

async fn export_file(driver: &TestDriver, name: &str) -> Result<Vec<u8>> {
    let path = driver.downloads().join(name);
    driver
        .wait_until(format!("completed download {name}"), async || {
            let files = std::fs::read_dir(driver.downloads())?
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<std::io::Result<Vec<_>>>()?;
            Ok(files.len() == 1 && path.is_file() && std::fs::metadata(&path)?.len() > 0)
        })
        .await?;
    // Attachments keep the mixer document open; a response without attachment
    // disposition would instead navigate to the resource.
    driver.wait_count(LANE_HEAD, 1).await?;
    Ok(std::fs::read(path)?)
}

/// The channels, sample rate and 32-bit float samples a WAV holds -- enough to
/// check an export, which is always this crate's own 32-bit float output, so
/// there is no need for a general-purpose reader here. Walks chunks generically
/// so it does not care whether `fmt ` is the plain 16-byte shape or the
/// 40-byte `WAVEFORMATEXTENSIBLE` one, or whether a reserved chunk sits ahead
/// of `data`.
fn read_wav_f32(bytes: &[u8]) -> Result<(u16, u32, Vec<f32>)> {
    ensure!(bytes.len() >= 12, "too short to be a WAV");
    ensure!(
        matches!(&bytes[0..4], b"RIFF" | b"RF64") && &bytes[8..12] == b"WAVE",
        "not a WAV"
    );

    let mut at = 12usize;
    let mut channels = None;
    let mut rate = None;

    loop {
        ensure!(bytes.len() - at >= 8, "WAV ended before its data chunk");
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into()?) as usize;
        at += 8;

        if id == b"fmt " {
            ensure!(bytes.len() - at >= size, "truncated fmt chunk");
            let fmt = &bytes[at..at + size];
            let tag = u16::from_le_bytes(fmt[0..2].try_into()?);
            let sub_tag = if tag == 0xFFFE {
                u16::from_le_bytes(fmt[24..26].try_into()?)
            } else {
                tag
            };
            ensure!(sub_tag == 3, "not a 32-bit float WAV: format tag {sub_tag}");
            channels = Some(u16::from_le_bytes(fmt[2..4].try_into()?));
            rate = Some(u32::from_le_bytes(fmt[4..8].try_into()?));
        } else if id == b"data" {
            let channels = channels.context("WAV data arrived before its fmt chunk")?;
            let rate = rate.context("WAV data arrived before its fmt chunk")?;
            let data = &bytes[at..(at + size).min(bytes.len())];
            let samples = data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|s| f32::from_le_bytes(*s))
                .collect();
            return Ok((channels, rate, samples));
        }

        at += size + (size & 1);
    }
}

fn exported_wav(bytes: &[u8], frames: u32) -> Result<()> {
    let (channels, rate, samples) = read_wav_f32(bytes)?;
    ensure!(
        channels == 1 && rate == 44_100,
        "export changed the imported audio format: {channels} channels at {rate} Hz"
    );
    ensure!(
        samples.len() as u32 == frames,
        "export has {} frames, expected {frames}",
        samples.len()
    );
    for (n, sample) in samples.into_iter().enumerate() {
        let expected = ((n % 2_000) as i32 * 16 - 16_000) as f32 / 32768.0;
        ensure!(
            (sample - expected).abs() < 0.00001,
            "exported sample {n}: {sample}, expected {expected}"
        );
    }
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn export_download_single_audio_take(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 441_000).await?;
    let name = export_name(driver).await?;
    export_select(driver, 1).await?;
    menu_command(driver, FILE_MENU, PROJECT_EXPORT_TAKES).await?;
    exported_wav(
        &export_file(driver, &format!("{name} 1.wav")).await?,
        441_000,
    )
}

#[tracing::instrument(skip_all)]
pub async fn export_download_selected_takes_as_zip(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 441_000).await?;
    let name = export_name(driver).await?;
    for (count, frames) in [(2, 882_000), (3, 1_323_000)] {
        let path = session.write_wav(&format!("take-{count}.wav"), 44_100, frames)?;
        export_import(driver, &path, count).await?;
    }
    export_select(driver, 2).await?;
    menu_command(driver, FILE_MENU, PROJECT_EXPORT_TAKES).await?;
    let bytes = export_file(driver, "tracks.zip").await?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    ensure!(
        zip.len() == 2,
        "only the two selected takes belong in the zip"
    );
    for (index, frames) in [(1, 441_000), (2, 882_000)] {
        use std::io::Read as _;
        let mut file = zip.by_name(&format!("{name} {index}.wav"))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        exported_wav(&bytes, frames)?;
    }
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn export_download_midi_refusal_names_the_take(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;
    let name = export_name(driver).await?;
    export_select(driver, 1).await?;
    menu_command(driver, FILE_MENU, PROJECT_EXPORT_TAKES).await?;
    // window.location displays the server's plain-text 400 response in Firefox.
    // Assert the actual document, without replacing navigation with a fetch.
    driver
        .wait_texts(
            "body",
            [&format!("{name} 1: MIDI takes cannot be exported as WAV")],
        )
        .await?;
    ensure!(
        std::fs::read_dir(driver.downloads())?.next().is_none(),
        "a refused MIDI take must not create a download"
    );
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn export_download_mixed_selection_keeps_audio(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 441_000).await?;
    let name = export_name(driver).await?;
    let midi = session.write_midi("notes.lmid", 2)?;
    export_import(driver, &midi, 2).await?;
    export_select(driver, 2).await?;
    menu_command(driver, FILE_MENU, PROJECT_EXPORT_TAKES).await?;
    exported_wav(
        &export_file(driver, &format!("{name} 1.wav")).await?,
        441_000,
    )
}

/// `disabled` is `[recording tap, playback point]`.
/// Opens the *track's* settings page (right-click the lane head, follow it to
/// Settings) when it is not already the one standing - `[data-window='config']`
/// is shared with every other target's settings, a strip's included, so
/// checking that alone would read a strip's config window as this one.
async fn track_points(driver: &TestDriver, disabled: [bool; 2]) -> Result<()> {
    if driver.find_all(By::Css(CONFIG_TRACK_TAP)).await?.is_empty() {
        let head = driver.find_one_by(LANE_HEAD).await?;
        open_lane_settings(driver, &head).await?;
    }

    for (point, disabled) in [CONFIG_TRACK_TAP, CONFIG_TRACK_FEED_POINT]
        .into_iter()
        .zip(disabled)
    {
        driver
            .wait_count(&format!("{point}:disabled"), usize::from(disabled))
            .await?;
    }
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn track_feed_point_persists_across_tabs_and_fits_narrow_settings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    track_points(driver, [false, false]).await?;
    driver.snapshot("track-settings-taps").await?;

    driver
        .wait_texts(CONFIG_TRACK_FEED, ["Recording source"])
        .await?;
    driver.choose("config-track-feed-point", "pre-fx").await?;
    driver
        .wait_count(
            &format!("{CONFIG_TRACK_FEED_POINT}[data-point='pre-fx']"),
            1,
        )
        .await?;
    wait_tap(driver, "pre").await?;
    driver.reload().await?;
    driver
        .wait_count(
            &format!("{CONFIG_TRACK_FEED_POINT}[data-point='pre-fx']"),
            1,
        )
        .await?;
    driver
        .wait_texts(CONFIG_TRACK_FEED, ["Recording source"])
        .await?;
    driver
        .in_new_tab("config", async || {
            driver.choose("config-track-feed", "input1").await?;
            driver.choose("config-track-feed-point", "pre").await?;
            driver
                .wait_count(&format!("{CONFIG_TRACK_FEED_POINT}[data-point='pre']"), 1)
                .await?;
            Ok(())
        })
        .await?;
    driver.wait_texts(CONFIG_TRACK_FEED, ["input1"]).await?;
    driver
        .wait_count(&format!("{CONFIG_TRACK_FEED_POINT}[data-point='pre']"), 1)
        .await?;
    driver.reload().await?;
    driver.wait_texts(CONFIG_TRACK_FEED, ["input1"]).await?;
    driver
        .wait_count(&format!("{CONFIG_TRACK_FEED_POINT}[data-point='pre']"), 1)
        .await?;
    driver.choose("config-track-feed", "tap").await?;
    driver
        .wait_count(
            &format!("{CONFIG_TRACK_FEED_POINT}[data-point='pre-fx']"),
            1,
        )
        .await?;
    wait_tap(driver, "pre").await?;
    driver.choose("config-track-feed", "input1").await?;
    let point = driver.find_one_by(CONFIG_TRACK_FEED_POINT).await?;
    let title = point.attr("title").await?;
    ensure!(
        title.contains("Pre-fader + FX") && point.attr("aria-label").await? == title,
        "the point glyph needs an accessible label and tooltip"
    );
    let panel = driver.find_one_by("[data-window='config']").await?;
    driver.set_style(&panel, "min-width", "0").await?;
    driver.set_style(&panel, "width", "320px").await?;
    driver
        .wait_count("[data-window='config'] .livemix-form.livemix-narrow", 1)
        .await?;
    let bounds = panel.rect().await?;
    for selector in [CONFIG_TRACK_FEED, CONFIG_TRACK_FEED_POINT] {
        let control = driver.find_one_by(selector).await?.rect().await?;
        ensure!(
            control.x >= bounds.x && control.x + control.width <= bounds.x + bounds.width,
            "playback control overflows narrow settings"
        );
    }
    driver.snapshot("track-settings-playback-narrow").await?;
    driver
        .press_nth("[data-window='config'] [data-test='window-float']", 0)
        .await?;
    driver
        .wait_count(".livemix-window-floating[data-window='config']", 1)
        .await?;
    let panel = driver.find_one_by("[data-window='config']").await?;
    driver.set_style(&panel, "left", "600px").await?;
    driver.set_style(&panel, "top", "100px").await?;
    driver.set_style(&panel, "width", "704px").await?;
    driver
        .wait_count("[data-window='config'] .livemix-form.livemix-narrow", 0)
        .await?;
    driver.snapshot("track-settings-playback-wide").await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn lane_points_follow_audio_on_their_tap_and_playback_targets(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.press_nth("[data-test='add-signal-midi']", 0).await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.strip_menu(STRIP_MENU, 0, "config").await?;
    driver
        .press_nth("[data-test='config-midi-enabled']", 0)
        .await?;
    driver.reload().await?;
    driver
        .wait_count("[data-test='config-midi-enabled'][aria-pressed='true']", 1)
        .await?;
    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    track_points(driver, [false, false]).await?;
    driver.choose("config-track-feed", "input1").await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    head.context_click().await?;
    pick_lane_source(driver, 1).await?;
    track_points(driver, [true, false]).await?;

    // The lane menu opened for the source pick above is still standing -
    // picking a strip in its own nested picker does not close it. Escape
    // first, or the settings page's own feed button sits under that menu's
    // catcher and the click below closes the lane menu instead of opening
    // the feed picker.
    driver.press_key(Key::Escape).await?;

    // The feed's own target is set from the settings page rather than the
    // lane menu - see CONFIG_TRACK_FEED. Picking by data-choice rather than
    // position: the Tracks toolbar's own edit-tool ChoiceBar (hand/cut/paint)
    // answers to the same [data-test='select-option'] the way every picker
    // does, and stands on the page ahead of this one, so an index into the
    // bare selector lands on the toolbar rather than the dropdown. This
    // fixture names its strips input1/input2/main rather than Ch N -
    // the source picker's index 1 above is input2, the second strip this test adds.
    driver.choose("config-track-feed", "input2").await?;
    track_points(driver, [true, true]).await?;

    head.context_click().await?;
    pick_lane_source(driver, 0).await?;
    track_points(driver, [false, true]).await?;

    driver.press_key(Key::Escape).await?;
    driver.choose("config-track-feed", "tap").await?;
    track_points(driver, [false, false]).await?;

    // without_audio publishes a nominal seed only at server load. Restart after
    // each width change rather than pretending a browser reload ran a backend.
    for (kind, disabled) in [("none", true), ("stereo", false)] {
        driver.press_key(Key::Escape).await?;
        driver.windows_run("toolbar-mixers", "mixers-open").await?;
        driver.strip_menu(STRIP_MENU, 0, "config").await?;
        driver.choose("kind", kind).await?;
        driver.reload().await?;
        driver
            .wait_texts(
                "[data-test='kind']",
                [if disabled { "None" } else { "Stereo" }],
            )
            .await?;
        session.stop_server().await?;
        session.start_server().await?;
        driver.reload().await?;
        driver.open_window(TRACKS_ENTRY).await?;
        driver.wait_count(LANE_HEAD, 1).await?;
        track_points(driver, [disabled, disabled]).await?;
    }
    Ok(())
}

/// Bring the armed channel's audio layout to `choice` from the mixers window,
/// and come back to the tracks window standing on its one lane.
async fn set_kind(driver: &TestDriver, choice: &str, shown: &str) -> Result<()> {
    driver.press_key(Key::Escape).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.strip_menu(STRIP_MENU, 0, "config").await?;
    driver.choose("kind", choice).await?;
    driver.reload().await?;
    driver.wait_texts("[data-test='kind']", [shown]).await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await
}

/// Where the reset lives. It is not a control of its own: `setting_with_mark`
/// hangs the gesture on the whole row, so the reset is a double-click anywhere
/// in the field that is not the picker. The label is that spot - a double-click
/// on the picker itself opens and closes its menu on the way.
const CONFIG_TRACK_TAP_RESET: &str =
    "[data-test='setting-track-recording-source'] .livemix-form-label";

/// **Resetting a lane's recording tap puts it where a fresh lane on that strip
/// would land, and asks the desk where that is rather than naming a point
/// itself.** The row sends `Insertion::Unknown`, which is a request and not a
/// value, and the desk answers it per strip: pre-fader on an input port,
/// post-fader + FX on an output port.
///
/// Two strips, because one cannot tell an answer from a hard-coded point. A row
/// that sent a literal pre-fader would pass on the input port and fail on the
/// output port; narrowing the sentinel before the desk resolves it - the defect
/// this test descends from - answers post-fader on both and fails both.
///
/// **Each half moves the tap off the strip's own default before pressing
/// reset**, because a reset that resolves to the point already stored is
/// answered with nothing at all: without that, the last reading would be one
/// the press could not have changed and the test would pass with the reset
/// deleted.
///
/// **The readings are taken from the picker in place, and that is also what
/// proves the desk took the off-default value.** Choosing a point draws it
/// optimistically, so the reading straight after a choice is the browser's
/// own. Only the desk can take it back off the screen: the sentinel is the
/// write the picker deliberately does not apply - see `state::shown_insertion`
/// - so the tap can only come to read the strip's default again if the desk
/// answered, and it only answers when what it resolved differs from what it
/// was holding.
#[tracing::instrument(skip_all)]
pub async fn resetting_a_lanes_tap_lands_on_the_strips_own_default(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ADD_OUTPUT: &str = "[data-test='add-output']";
    const TRACK_PICK: &str = "menu [data-test='select-option']";

    async fn press_reset(driver: &TestDriver) -> Result<()> {
        driver
            .find_one_by(CONFIG_TRACK_TAP_RESET)
            .await?
            .double_click()
            .await
    }

    one_lane(driver).await?;
    track_points(driver, [false, false]).await?;

    // A lane records pre-fader until it is told otherwise, so this is the
    // answer the reset has to come back to rather than a value set up here.
    wait_tap(driver, "pre").await?;

    driver.choose("config-track-tap", "post-fx").await?;
    wait_tap(driver, "post-fx").await?;

    press_reset(driver).await?;
    wait_tap(driver, "pre").await?;

    // The same press on a strip that defaults somewhere else. An output port
    // takes post-fader + FX, the one point no other strip here resolves to.
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_OUTPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    head.context_click().await?;
    driver.find_one_by(MENU_SOURCE).await?.click().await?;

    // Inputs, then outputs, then buses, the order the source picker builds its
    // sections in. Naming them is what says the second row is the output port
    // and not the bus standing under it.
    driver
        .wait_texts(TRACK_PICK, ["input1", "output1", "main"])
        .await?;
    driver.press_nth(TRACK_PICK, 1).await?;

    // Retapping carries the point the lane already held across unresolved, so
    // the lane arrives on the output port still tapped pre-fader - which is the
    // off-default value this half needs, without setting one. The settings page
    // has to be asked for again: the source pick was made from the lane head,
    // and opening the mixer and the tracks window left it behind.
    track_points(driver, [false, false]).await?;
    wait_tap(driver, "pre").await?;

    press_reset(driver).await?;
    wait_tap(driver, "post-fx").await?;

    Ok(())
}

/// **A lane's tap points grey on how its channel is set up, not on what is
/// reaching it.** One rule everywhere: the same reading the strip beside them
/// is drawn from. Nothing ever plays into a channel here - this test takes the
/// default fixture, which runs no audio thread - so a channel set up for audio
/// has to keep its points usable anyway, and one set up to carry nothing has to
/// grey them the moment it is set that way, with no restart to re-publish what
/// is arriving.
#[tracing::instrument(skip_all)]
pub async fn a_lanes_tap_points_grey_on_how_its_channel_is_set_up(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    track_points(driver, [false, false]).await?;

    // What the desk publishes is still the seed this channel was made with -
    // an audio input - because only the audio thread ever moves it and there is
    // none. So this greys on the setting alone.
    set_kind(driver, "none", "None").await?;
    track_points(driver, [true, true]).await?;

    // A restart re-seeds that answer from the channel as it now stands, so from
    // here what is arriving says no audio whatever the channel is set to.
    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    track_points(driver, [true, true]).await?;

    set_kind(driver, "stereo", "Stereo").await?;
    track_points(driver, [false, false]).await?;
    Ok(())
}

/// **A WAV livemix did not record can be brought onto a lane**, and what comes
/// back is what the header said rather than what livemix would have written.
#[tracing::instrument(skip_all)]
pub async fn a_wav_can_be_brought_onto_a_lane(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_FORMAT, 1).await?;

    let said = driver
        .find_all_texts(&format!("{TAKE_FORMAT} {FORMAT_FIELD}"))
        .await?
        .join(" ");

    ensure!(
        said.contains("44100") && said.contains("16-bit int"),
        "the take does not say what its header said: {said:?}"
    );

    driver
        .wait_count(&format!("{TAKE_FORMAT} input"), 0)
        .await?;

    driver
        .wait_texts("[data-test='take-format-label']", ["Audio"])
        .await?;
    driver
        .wait_count("[data-test='take-midi-format']", 0)
        .await?;
    driver.press_key(Key::Escape).await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver
        .wait_texts("[data-test='take-format-label']", ["Audio"])
        .await?;
    driver
        .wait_texts(
            &format!("{TAKE_FORMAT} .livemix-form-value"),
            ["44100 Hz", "1", "16-bit int"],
        )
        .await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_midi_take_names_its_recorded_format_not_its_lanes_audio(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    // Importing notes onto an audio strip does not change what the lane is
    // configured to capture, nor what this already-recorded file contains.
    lane_formats(driver, true, false).await?;
    driver.press_key(Key::Escape).await?;

    for reopen in 0..3 {
        if reopen == 2 {
            driver.reload().await?;
            driver.open_window(TRACKS_ENTRY).await?;
            driver.wait_count(TAKE, 1).await?;
        }
        driver.find_one_by(TAKE).await?.context_click().await?;
        driver
            .wait_texts("[data-test='take-format-label']", ["MIDI"])
            .await?;
        driver.wait_count(TAKE_FORMAT, 0).await?;
        driver
            .wait_texts(
                "[data-test='take-midi-format'] .livemix-form-hint",
                ["Timestamp rate", "Events"],
            )
            .await?;
        driver
            .wait_texts(
                "[data-test='take-midi-format'] .livemix-form-value",
                ["48000 Hz", "MIDI 1.0 events"],
            )
            .await?;
        driver.press_key(Key::Escape).await?;
    }
    Ok(())
}

/// What a take *is*, in its own menu: the file, how many takes play it, and the
/// way to get at the file from outside livemix.
const TAKE_RECORDING: &str = "[data-test='take-recording']";
const TAKE_USERS: &str = "[data-test='take-users']";
const TAKE_COPY_PATH: &str = "[data-test='take-copy-path']";
const TAKE_REVEAL: &str = "[data-test='take-reveal']";

/// **A take says which file it plays, and how many takes are playing it.**
#[tracing::instrument(skip_all)]
pub async fn a_take_names_the_file_it_plays_and_who_else_plays_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_RECORDING, 1).await?;

    let recording = driver.find_one_by(TAKE_RECORDING).await?;
    let file = recording.attr("value").await?;

    ensure!(
        file.ends_with(".wav"),
        "the take does not name a file: {file:?}"
    );

    driver.wait_texts(TAKE_USERS, ["1"]).await?;
    driver.snapshot("take-menu-identity").await?;

    let copy = driver.find_one_by(TAKE_COPY_PATH).await?;

    driver.capture_clipboard().await?;
    copy.click().await?;
    driver.wait_copied(&recording.attr("title").await?).await?;

    ensure!(
        copy.attr("title").await?.contains("Copy"),
        "the copy button does not say what it does"
    );

    ensure!(
        recording.attr("title").await?.ends_with(&file),
        "the path does not end in the file it names"
    );

    // Not clicked: it asks the server to run a real desktop file browser,
    // which a headless run has none of, and which a person's own run should
    // not pop up as a side effect of the suite passing.
    let reveal = driver.find_one_by(TAKE_REVEAL).await?;

    ensure!(
        reveal.attr("title").await?.contains("folder"),
        "the reveal button does not say what it does"
    );

    Ok(())
}

/// **A take's menu calls its recording what the Library does**: a take
/// the desk named reads as when it was started, not as its file's stamp,
/// and one renamed in the Library reads as its new name.
#[tracing::instrument(skip_all)]
pub async fn a_takes_menu_names_its_recording_as_the_library_does(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LIBRARY_ROW: &str = "[data-test='library-row']";
    const TITLE: &str = "[data-test='library-recording-title']";

    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_RECORDING, 1).await?;
    let file = driver
        .find_one_by(TAKE_RECORDING)
        .await?
        .attr("value")
        .await?;
    driver.close_menu().await?;

    driver.open_window("toolbar-library").await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    let library = driver.find_one_by(TITLE).await?.text().await?;
    ensure!(
        !file.starts_with(&library),
        "the Library reads the take as its file, which proves nothing: {library:?}"
    );

    driver.open_window(TRACKS_ENTRY).await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver
        .wait_texts(TAKE_RECORDING, [library.as_str()])
        .await?;
    driver.close_menu().await?;

    driver.open_window("toolbar-library").await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.library_rename(0, "Chorus").await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_texts(TAKE_RECORDING, ["Chorus"]).await?;

    Ok(())
}

/// The way from a take back to the recording behind it.
const TAKE_SHOW_IN_LIBRARY: &str = "[data-test='take-show-in-library']";
const LIBRARY_HISTORY: &str = "[data-test='library-history']";

/// **A take's menu opens the Library on that take's own recording, not merely
/// on the Library.** Two takes of two different files, so the assertion is
/// about which recording was reached rather than about the window coming up:
/// the take is asked what file it plays, and the one row the Library ends up
/// expanded and showing history on has to be that file's.
#[tracing::instrument(skip_all)]
pub async fn a_takes_menu_opens_the_library_on_that_takes_own_recording(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    let second = session.write_wav("second.wav", 44_100, 88_200)?;
    export_import(driver, &second, 2).await?;

    let mut files = Vec::new();

    for index in 0..2 {
        driver.find_nth(TAKE, index).await?.context_click().await?;
        driver.wait_count(TAKE_RECORDING, 1).await?;
        files.push(
            driver
                .find_one_by(TAKE_RECORDING)
                .await?
                .attr("value")
                .await?,
        );
        driver.close_menu().await?;
    }

    ensure!(
        files[0] != files[1],
        "both takes play the same file, so reaching the right one proves nothing: {files:?}"
    );

    driver.find_nth(TAKE, 1).await?.context_click().await?;
    driver.wait_count(TAKE_SHOW_IN_LIBRARY, 1).await?;
    driver.snapshot("take-menu-show-in-library").await?;
    driver
        .find_one_by(TAKE_SHOW_IN_LIBRARY)
        .await?
        .click()
        .await?;

    driver.wait_count("[data-window='library']", 1).await?;
    driver.wait_count(LIBRARY_HISTORY, 1).await?;
    driver
        .wait_count(
            &format!(
                "[data-test='library-row'][aria-selected='true'][data-file='{}']",
                files[1]
            ),
            1,
        )
        .await?;
    driver
        .wait_count("[data-test='library-row'][aria-selected='true']", 1)
        .await?;
    driver.snapshot("library-opened-on-take").await?;

    Ok(())
}

/// The take's own name, edited in place from its context menu (3f97091a).
const TAKE_RENAME: &str = "[data-test='take-rename']";

/// **A take is called something of its own, and the name survives a reload.**
/// Unnamed, it falls back to the recording it plays, as the menu names it.
#[tracing::instrument(skip_all)]
pub async fn a_take_is_renamed_from_its_menu(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_RENAME, 1).await?;

    let file = driver.find_one_by(TAKE_RECORDING).await?.text().await?;
    let name = driver.find_one_by(TAKE_RENAME).await?;

    ensure!(
        name.attr("placeholder").await? == file,
        "an unnamed take does not fall back to the file it plays"
    );
    ensure!(
        name.value().await?.is_empty(),
        "an unnamed take already carries a name"
    );

    name.send_keys("Kick take 1\u{e007}").await?;

    driver
        .wait_until("the rename to reach the desk", async || {
            Ok(driver.find_one_by(TAKE_RENAME).await?.value().await? == "Kick take 1")
        })
        .await?;

    driver.snapshot("take-menu-rename").await?;
    driver.press_key(Key::Escape).await?;

    driver.reload().await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(TAKE, 1).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_RENAME, 1).await?;

    ensure!(
        driver.find_one_by(TAKE_RENAME).await?.value().await? == "Kick take 1",
        "the take's name did not survive a reload"
    );

    Ok(())
}

/// The playhead's reading, wherever a transport bar is drawn.
const CLOCK: &str = "[data-test='transport-clock']";

/// Home and End, as global keys.
const HOME: &str = "\u{e011}";
const END: &str = "\u{e010}";

/// Wait until **every** transport reading says `expected`.
async fn clock_reads(driver: &e2e::TestDriver, expected: &str) -> Result<()> {
    driver
        .wait_until(format!("every clock to read {expected}"), async || {
            let texts = driver.find_all_texts(CLOCK).await?;
            Ok(!texts.is_empty() && texts.iter().all(|t| t == expected))
        })
        .await
}

/// **Home and End move the playhead to the two ends of the tape**, from
/// anywhere: they are about where the tape is, and the bar that says where the
/// tape is is always mounted.
#[tracing::instrument(skip_all)]
pub async fn home_and_end_move_the_playhead_to_the_ends_of_the_tape(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    let body = driver.find_one_by("body").await?;
    body.send_keys(END).await?;

    clock_reads(driver, "0:00:00.919").await?;

    let body = driver.find_one_by("body").await?;
    body.send_keys(HOME).await?;

    clock_reads(driver, "0:00:00.000").await?;

    Ok(())
}

/// The pair that sends the playhead to a take's two ends.
const TO_START: &str = "[data-test='playhead-to-start']";
const TO_END: &str = "[data-test='playhead-to-end']";

/// **The two ends of a take are one question with two answers**, so they are one
/// joined run of two buttons and not two rows of a list.
#[tracing::instrument(skip_all)]
pub async fn a_take_sends_the_playhead_to_either_end_from_one_run(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TO_START, 1).await?;

    let start = driver.find_one_by(TO_START).await?;
    let end = driver.find_one_by(TO_END).await?;

    let top = start.prop("offsetTop").await?.parse::<f64>()?;
    let other = end.prop("offsetTop").await?.parse::<f64>()?;

    ensure!(
        top == other,
        "the two ends are on different lines ({top} against {other}), so \
             they read as two unrelated acts"
    );

    let left = start.prop("offsetLeft").await?.parse::<f64>()?;
    let width = start.prop("offsetWidth").await?.parse::<f64>()?;
    let right = end.prop("offsetLeft").await?.parse::<f64>()?;

    // Joined, as DESIGN.md joins controls: a 2px gap and nothing wider.
    ensure!(
        right - (left + width) <= 2.0 + 0.5,
        "the two ends stand apart rather than joined: {left}+{width} against {right}"
    );

    driver.find_one_by(TO_END).await?.click().await?;
    clock_reads(driver, "0:00:00.919").await?;

    Ok(())
}

/// The empty window, and the button that makes the first lane.
const TRACKS_EMPTY: &str = "[data-test='tracks-empty']";
const ADD_TRACK: &str = "[data-test='add-track']";
const TRACK_PICK_NONE: &str = "[data-test='track-pick-none']";

/// **The first lane is made from the empty window.** A window with no tracks
/// draws only the add-track press - a window that could not begin would be a
/// mixer nobody could bring a lane onto without first arming a channel on the
/// mixer page.
#[tracing::instrument(skip_all)]
pub async fn the_first_track_is_added_from_an_empty_list(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;

    driver.wait_count(LANE_HEAD, 0).await?;
    driver.wait_count(TRACKS_EMPTY, 1).await?;
    driver.snapshot("tracks-empty").await?;
    driver.find_one_by(ADD_TRACK).await?.click().await?;
    driver.find_one_by(TRACK_PICK_NONE).await?.click().await?;

    driver.wait_count(LANE_HEAD, 1).await?;
    driver.wait_count(TRACKS_EMPTY, 0).await?;
    driver.wait_count(ADD_TRACK, 1).await?;
    driver.snapshot("tracks-populated-add").await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A lane says what it records at, drawn with the take's own component.**
#[tracing::instrument(skip_all)]
pub async fn a_lane_says_what_it_records_the_way_a_take_says_what_it_holds(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_count(CONFIG_TRACK_FORMAT_AUDIO, 1).await?;

    driver
        .wait_count(&format!("{CONFIG_TRACK_FORMAT_AUDIO} {FORMAT_FIELD}"), 3)
        .await?;

    let said = driver
        .find_all_texts(&format!("{CONFIG_TRACK_FORMAT_AUDIO} {FORMAT_FIELD}"))
        .await?
        .join(" ");

    ensure!(
        said.contains("32-bit float"),
        "a lane records float, whatever it is tapping: {said:?}"
    );

    ensure!(
        said.contains("Channels\n2"),
        "a lane records the width of the strip it taps: {said:?}"
    );

    driver
        .wait_count(&format!("{CONFIG_TRACK_FORMAT_AUDIO} input"), 0)
        .await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn lane_capture_metadata_separates_audio_from_midi(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    lane_formats(driver, true, false).await?;
    driver.press_key(Key::Escape).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.strip_menu(STRIP_MENU, 0, "config").await?;
    driver
        .press_nth("[data-test='config-midi-enabled']", 0)
        .await?;
    driver
        .wait_count("[data-test='config-midi-enabled'][aria-pressed='true']", 1)
        .await?;
    driver.open_window(TRACKS_ENTRY).await?;
    lane_formats(driver, true, true).await?;

    for (choice, audio, midi) in [(2, false, true), (1, true, false), (0, true, true)] {
        driver.press_nth(CAPTURE, choice).await?;
        lane_formats(driver, audio, midi).await?;
    }

    // A notes-only selection on an audio-only tap captures neither kind. No
    // backend is needed: these are configured offers, not activity meters.
    driver.press_nth(CAPTURE, 2).await?;
    driver.press_key(Key::Escape).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.strip_menu(STRIP_MENU, 0, "config").await?;
    driver
        .press_nth("[data-test='config-midi-enabled']", 0)
        .await?;
    driver
        .wait_count("[data-test='config-midi-enabled'][aria-pressed='false']", 1)
        .await?;
    driver.open_window(TRACKS_ENTRY).await?;
    lane_formats(driver, false, false).await?;
    driver.wait_count(CAPTURE_ON, 0).await?;
    Ok(())
}

/// The lane's own way into its settings page, and the File menu, the bin
/// inside it and the prompt that bin puts up.
const LANE_SETTINGS: &str = "[data-test='lane-menu-settings']";
const CONFIG_WINDOW: &str = "[data-window='config']";
const CONFIG_REMOVE: &str = "[data-test='config-remove']";
const CONFIG_REMOVE_CONFIRM: &str = "[data-test='config-remove-confirm']";

/// Right-click a lane's head and follow its menu to the settings page opened
/// on it.
async fn open_lane_settings(driver: &TestDriver, head: &e2e::TestElement) -> Result<()> {
    head.context_click().await?;
    driver.find_one_by(LANE_SETTINGS).await?.click().await?;
    driver.wait_count(CONFIG_WINDOW, 1).await
}

/// **A lane is not removed by the press that asks for it.**
#[tracing::instrument(skip_all)]
pub async fn removing_a_lane_is_asked_about_before_it_happens(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;

    driver.wait_count(CONFIG_REMOVE, 0).await?;
    driver.find_one_by(CONFIG_FILE_MENU).await?.click().await?;
    driver.snapshot("config-file-menu").await?;

    // A danger row's glyph waits for the hand before it turns red.
    let glyph = driver
        .find_one_by("[data-test='config-remove'] icon.livemix-menu-glyph.livemix-danger")
        .await?;
    let ink = driver.computed(&glyph, "", "--icon-color").await?;
    let hint = driver.computed(&glyph, "", "--hint-color").await?;

    ensure!(
        ink == hint,
        "the remove row's glyph is not hint-coloured before it is hovered: {ink} against {hint}"
    );

    driver.find_one_by(CONFIG_REMOVE).await?.hover().await?;

    driver
        .wait_until(
            "the remove row's glyph to turn danger under the hand",
            async || {
                let glyph = driver
                    .find_one_by(
                        "[data-test='config-remove'] icon.livemix-menu-glyph.livemix-danger",
                    )
                    .await?;
                let ink = driver.computed(&glyph, "", "--icon-color").await?;
                let danger = driver.computed(&glyph, "", "--danger-color").await?;
                Ok(ink == danger)
            },
        )
        .await?;

    driver.find_one_by(CONFIG_REMOVE).await?.click().await?;

    driver.wait_count(CONFIG_REMOVE_CONFIRM, 1).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    let cost = driver.find_one_by("[data-test='confirm-cost']").await?;

    ensure!(
        !cost.text().await?.is_empty(),
        "the prompt asks without saying what it takes with it"
    );

    // The row says danger in its text, its glyph and under the hand; the glyph
    // wears the class itself, so it stays danger-coloured whatever the row
    // around it sets.
    driver
        .wait_count("menu-header icon.livemix-menu-glyph.livemix-danger", 1)
        .await?;
    driver
        .wait_count("[data-test='config-remove-confirm'] icon.livemix-danger", 1)
        .await?;

    driver
        .find_one_by(CONFIG_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(LANE_HEAD, 0).await?;
    driver.wait_count(TAKE, 0).await?;
    driver.wait_count(CONFIG_WINDOW, 0).await?;

    Ok(())
}

/// The lane's own mute, the take's, and the strip's — three controls that are
/// deliberately not each other.
const LANE_MUTE: &str = "[data-test='lane-head'] [data-test='mute']";
const LANE_MUTED: &str = "[data-test='take'].livemix-silenced";
const TAKE_MUTE: &str = "[data-test='take-mute']";
const TAKE_MUTED: &str = "[data-test='take'].livemix-muted";
const PORT_MUTE: &str = "strip[data-target-type='port'] [data-test='mute']";

/// **A lane's mute is the lane's, and a take's is the take's.**
#[tracing::instrument(skip_all)]
pub async fn a_lane_and_a_take_are_silenced_on_their_own(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.wait_count(LANE_MUTED, 0).await?;
    driver.wait_count(TAKE_MUTED, 0).await?;

    driver.find_one_by(LANE_MUTE).await?.click().await?;

    driver.wait_count(LANE_MUTED, 1).await?;

    ensure!(
        driver.find_one_by(LANE_MUTE).await?.pressed().await?,
        "the lane's mute is not lit"
    );

    driver.raise_tab("Mixer").await?;

    ensure!(
        !driver.find_one_by(PORT_MUTE).await?.pressed().await?,
        "muting the lane muted the channel it plays into"
    );

    driver.raise_tab("Tracks").await?;

    driver.find_one_by(LANE_MUTE).await?.click().await?;
    driver.wait_count(LANE_MUTED, 0).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.snapshot("take-menu-mute").await?;
    driver.find_one_by(TAKE_MUTE).await?.click().await?;

    driver.wait_count(TAKE_MUTED, 1).await?;
    driver.wait_count(LANE_MUTED, 0).await?;

    Ok(())
}

/// The take menu's own rebuild-waveform control (7fb53bc7). The server side —
/// refusal while still recording, and that a rebuild actually replaces the
/// stored summary from the audio — is already unit tested in
/// `crates/livemix/src/web.rs`; what is untested is the frontend wiring this
/// exercises: the control reaching the endpoint and the waveform redrawing
/// once the reply lands.
const TAKE_REBUILD: &str = "[data-test='take-rebuild-peaks']";

/// **A finished take's waveform is rebuilt on demand, end to end.**
#[tracing::instrument(skip_all)]
pub async fn a_takes_waveform_is_rebuilt_from_its_audio_on_demand(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;
    fit(driver).await?;
    waves_drawn(driver, 1, "was brought onto the lane").await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.snapshot("take-menu-rebuild").await?;

    ensure!(
        driver
            .find_one_by(TAKE_REBUILD)
            .await?
            .attr("aria-disabled")
            .await?
            != "true",
        "the rebuild control is disabled for a take that is not recording"
    );

    driver.find_one_by(TAKE_REBUILD).await?.click().await?;

    waves_drawn(driver, 1, "was rebuilt").await?;
    ensure!(
        driver.error_seen().await?.is_none(),
        "the rebuild round trip surfaced an error"
    );

    Ok(())
}

/// **The same control refuses a take that is still being written**, matching
/// the mute item's own `.unavailable(snippet.recording)` convention —
/// `rebuild_peaks` is a finished-file path and a live take already draws its
/// waveform from the writer.
#[tracing::instrument(skip_all)]
pub async fn a_takes_rebuild_control_is_refused_while_recording(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;

    driver.find_one_by(TRANSPORT_RECORD).await?.click().await?;
    driver.find_one_by(TRANSPORT_PLAY).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.snapshot("take-menu-rebuild-recording").await?;

    ensure!(
        driver
            .find_one_by(TAKE_REBUILD)
            .await?
            .attr("aria-disabled")
            .await?
            == "true",
        "the rebuild control is not disabled while the take is still recording"
    );
    ensure!(
        driver
            .find_one_by(TAKE_REBUILD)
            .await?
            .attr("title")
            .await?
            .contains("recording"),
        "the rebuild control's title does not explain why it is disabled"
    );

    Ok(())
}

/// **A take whose file genuinely fails to read -- not merely empty, which
/// 93dd7ee4 covers in the player -- gets a lasting mark in the lane, and
/// retrying its rebuild does not add a second line to the log for the same
/// failure** (70741b5e).
///
/// The import picker refuses a file this broken before it ever becomes a
/// take (`tracks::import::describe_wav` bails on an unreadable header), so
/// this is the only way to reach the state: import a take that reads fine,
/// then corrupt its file where it already sits in the desk's own storage --
/// something no user action does, but a crash mid-write or a moved-out-from-
/// under-it file could.
const TAKE_PROBLEM: &str = "[data-test='take-problem']";
const TAKE_PROBLEM_LOG: &str = "[data-test='take-problem-log']";

#[tracing::instrument(skip_all)]
pub async fn a_broken_takes_rebuild_failure_marks_it_once_and_lets_you_see_why(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    let file = driver
        .find_one_by(TAKE_RECORDING)
        .await?
        .attr("value")
        .await?;
    driver.close_menu().await?;

    // A RIFF/WAVE header that never reaches a `fmt ` or `data` chunk -- the
    // same shape `crates/livemix/src/web.rs`'s own
    // `a_broken_takes_load_error_reads_the_same_on_every_attempt` uses, and
    // the one place this state is provably reachable: through the storage
    // the desk already has the take open against, not through anything a
    // browser action could do to a take already on a lane.
    let path = std::path::Path::new(livemix::testing::TRACKS).join(&file);
    session
        .storage()
        .write(&path, b"RIFF\x04\0\0\0WAVE")
        .context("corrupting the take's file")?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_REBUILD).await?.click().await?;
    // The rebuild control does not close its own menu, and a second
    // right-click on the take while that menu is still open lands on its
    // modal catcher instead of the take underneath -- which reads the click
    // as "outside the menu" and dismisses it rather than refreshing it. Put
    // it down explicitly before waiting on anything that needs a fresh one.
    driver.close_menu().await?;

    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 1)
        .await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PROBLEM, 1).await?;
    driver.snapshot("take-broken-marked").await?;

    let first = driver.find_one_by(TAKE_PROBLEM).await?.text().await?;
    ensure!(!first.is_empty(), "the take's menu names no reason");
    driver.close_menu().await?;

    // Retrying the identical failure must not add a second line to the log
    // this checks for below.
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_REBUILD).await?.click().await?;
    driver.close_menu().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 1)
        .await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PROBLEM, 1).await?;
    let second = driver.find_one_by(TAKE_PROBLEM).await?.text().await?;
    ensure!(
        second == first,
        "the same failure read differently on a retry: {first:?} then {second:?}"
    );

    driver.find_one_by(TAKE_PROBLEM_LOG).await?.click().await?;
    driver.wait_count("[data-window='library']", 1).await?;
    driver
        .wait_count("[data-test='library-history']", 1)
        .await?;
    // Completed recording operations prove both presses reached the desk.
    // Diagnostic messages are incidental to rebuilding and cannot prove it.
    driver
        .wait_until(
            "two completed failed rebuilds in this recording's history",
            async || {
                Ok(driver
                    .find_all(By::XPath(
                        "//*[@data-test='library-history-entry'][@aria-busy='false']\
                 [.//*[@data-test='library-history-action'][.='Waveform rebuilt']]\
                 [.//*[@data-test='library-history-outcome'][contains(@class, 'danger')]]",
                    ))
                    .await?
                    .len()
                    == 2)
            },
        )
        .await?;
    driver.hide_library_details().await?;
    driver.open_window("toolbar-logs").await?;
    driver.wait_count("[data-window='logs']", 1).await?;

    // Logging is itself the behavior under test here: repeated identical
    // failures should produce only one client-reported error.
    driver
        .find_one_by("[data-test='logs-search']")
        .await?
        .send_keys("Could not rebuild this take's waveform")
        .await?;

    // The Logs pane only learns of a fresh line on its own 1-second poll
    // (`crates/web/src/components/logs.rs`'s `POLL_MS`), not the moment this
    // page opens it, so the default wait budget leaves only a handful of
    // ticks of margin once round trips are subtracted -- too tight next to a
    // machine also busy compiling. Sized off that known cadence instead.
    driver
        .wait_until_within(
            std::time::Duration::from_secs(8),
            "the log to hold exactly one client-reported line about this \
             take's rebuild, not one per attempt",
            async || Ok(driver.find_all(By::Css(".livemix-log-line")).await?.len() == 1),
        )
        .await?;

    Ok(())
}

/// **A take whose recording's file has already vanished from disk is marked
/// broken the moment its lane is drawn -- nobody has to try to play,
/// rebuild, or check it first.** Reached the same way
/// `a_broken_takes_rebuild_failure_marks_it_once_and_lets_you_see_why`
/// reaches a broken file: through the storage the desk already has the take
/// open against, since nothing a browser action does removes a file outright.
///
/// Deleting the file changes nothing the running desk has been told about,
/// so the only way to see this without an action is to ask it fresh --
/// `driver.reload()` is "the only way to ask what the server holds"; a
/// missing file is checked (cheaply: existence only) as part of that answer,
/// same as `a_finished_takes_missing_file_is_reported_broken_without_trying_it`
/// checks server-side (`crates/livemix/src/web.rs`).
#[tracing::instrument(skip_all)]
pub async fn a_takes_recording_missing_from_disk_is_marked_broken_without_trying_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    let file = driver
        .find_one_by(TAKE_RECORDING)
        .await?
        .attr("value")
        .await?;
    driver.close_menu().await?;

    let path = std::path::Path::new(livemix::testing::TRACKS).join(&file);
    session
        .storage()
        .remove(&path)
        .context("removing the take's file")?;

    driver.reload().await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 1)
        .await?;

    let hover = driver.find_one_by(TAKE).await?.attr("title").await?;
    ensure!(
        !hover.is_empty(),
        "hovering the take names no reason it looks broken"
    );

    // A docked window is ~320px wide, and that is where a mark this small
    // would go unnoticed first. Close the config window import_take left
    // open (reload restores it too), or it -- not the tracks pane -- is
    // what gets the width; see `a_take_covered_by_the_one_in_front_is_shadowed`.
    driver.close_window("[data-window='config']").await?;
    driver.wait_count(CONFIG_WINDOW, 0).await?;

    driver.set_window_size(320, 700).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 1)
        .await?;
    driver.snapshot("take-missing-marked-narrow").await?;
    driver.set_window_size(1600, 1000).await?;
    driver.snapshot("take-missing-marked").await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PROBLEM, 1).await?;

    let text = driver.find_one_by(TAKE_PROBLEM).await?.text().await?;
    ensure!(!text.is_empty(), "the take's menu names no reason");

    ensure!(
        driver.error_seen().await?.is_none(),
        "a missing file being noticed should not itself surface an error toast"
    );

    Ok(())
}

/// **A take whose file goes while the desk runs is marked broken on its lane,
/// with no reload and no action tried against it, and the mark clears once
/// the file is back.** The desk looks for every recording's file on its own
/// (`crates/livemix/src/tracks/presence.rs`) and resyncs one whose file came
/// or went, so this is the same mark
/// `a_takes_recording_missing_from_disk_is_marked_broken_without_trying_it`
/// sees after a reload. The reason says the file is missing, in a take's
/// words -- not the retired-list wording a removed recording gets in
/// `removing_an_in_use_recording_warns_before_it_leaves_the_library` -- and
/// the Library row says the same in its own words, never the take's.
#[tracing::instrument(skip_all)]
pub async fn a_takes_file_going_while_the_desk_runs_marks_it_broken(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    const LIBRARY_ROW: &str = "[data-test='library-row']";
    const LIBRARY_PROBLEM: &str = "[data-test='library-problem']";

    import_take(driver, session).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 0)
        .await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    let file = driver
        .find_one_by(TAKE_RECORDING)
        .await?
        .attr("value")
        .await?;
    driver.close_menu().await?;

    let path = std::path::Path::new(livemix::testing::TRACKS).join(&file);
    let audio = session
        .storage()
        .read(&path)
        .context("reading the take's file")?;
    session
        .storage()
        .remove(&path)
        .context("removing the take's file")?;

    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 1)
        .await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PROBLEM, 1).await?;
    let reason = driver.find_one_by(TAKE_PROBLEM).await?.text().await?;
    ensure!(
        reason.contains("audio file") && reason.contains("recordings folder"),
        "the take's mark does not say its file is missing: {reason:?}"
    );
    ensure!(
        !reason.contains("Removed in the library"),
        "a file gone from the recordings folder reads as a removed recording: {reason:?}"
    );
    driver.close_menu().await?;

    driver.open_window("toolbar-library").await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.show_library_details().await?;
    driver.wait_count(LIBRARY_PROBLEM, 1).await?;
    let row = driver
        .find_one_by(LIBRARY_PROBLEM)
        .await?
        .attr("title")
        .await?;
    ensure!(
        row.contains("recording's audio file") && row.contains("recordings folder"),
        "the Library row does not say the recording's file is missing: {row:?}"
    );
    ensure!(
        !row.contains("take's"),
        "the Library row words the missing file as a take's: {row:?}"
    );

    session
        .storage()
        .write(&path, &audio)
        .context("putting the take's file back")?;

    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 0)
        .await?;
    driver.wait_count(LIBRARY_PROBLEM, 0).await?;

    ensure!(
        driver.error_seen().await?.is_none(),
        "a file going and coming back should not itself surface an error toast"
    );

    Ok(())
}

/// **A recording whose file is gone is relinked from the Library to a
/// shorter file by its path, after a warning, and the take that played it is
/// cut to the new end and plays again.** The shorter file is written into the
/// desk's own storage, since the path is one on the desk's machine; nothing
/// changes on the lane until the length is accepted.
#[tracing::instrument(skip_all)]
pub async fn a_missing_recording_relinked_to_a_shorter_file_shortens_its_take(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    const LIBRARY_ROW: &str = "[data-test='library-row']";
    const RELINK_PATH: &str = "/relink/shorter.wav";

    import_take_of(driver, session, 88_200).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 0)
        .await?;

    let take_len = async |driver: &TestDriver| -> Result<String> {
        driver.find_one_by(TAKE).await?.attr("data-len").await
    };
    ensure!(
        take_len(driver).await? == "88200",
        "the imported take is not two seconds long"
    );

    driver.find_one_by(TAKE).await?.context_click().await?;
    let file = driver
        .find_one_by(TAKE_RECORDING)
        .await?
        .attr("value")
        .await?;
    driver.close_menu().await?;

    let path = std::path::Path::new(livemix::testing::TRACKS).join(&file);
    session
        .storage()
        .remove(&path)
        .context("removing the take's file")?;
    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 1)
        .await?;

    let shorter = std::fs::read(session.write_wav("shorter.wav", 44_100, 44_100)?)
        .context("reading the shorter fixture")?;
    session
        .storage()
        .write(std::path::Path::new(RELINK_PATH), &shorter)
        .context("putting the shorter file on the desk")?;

    driver.open_window("toolbar-library").await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver
        .find_one_by("[data-test='library-row-heading']")
        .await?
        .context_click()
        .await?;
    driver
        .wait_count("[data-test='library-menu-relink']", 1)
        .await?;
    driver
        .find_one_by("[data-test='library-menu-relink']")
        .await?
        .click()
        .await?;

    driver
        .find_one_by("[data-test='library-relink-path']")
        .await?
        .send_keys(RELINK_PATH)
        .await?;
    driver
        .find_one_by("[data-test='library-relink-save']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='library-relink-warning']", 1)
        .await?;
    let length = driver
        .find_one_by("[data-test='library-relink-length']")
        .await?
        .text()
        .await?;
    ensure!(
        length.contains("new file"),
        "the warning does not say the new file's length differs: {length:?}"
    );
    let shortened = driver
        .find_one_by("[data-test='library-relink-shortened']")
        .await?
        .text()
        .await?;
    ensure!(
        shortened.contains("One take") && shortened.contains("cut short"),
        "the warning does not say the take will be cut short: {shortened:?}"
    );
    ensure!(
        !session.storage().exists(&path),
        "the file was copied in before the length was accepted"
    );
    ensure!(
        take_len(driver).await? == "88200",
        "the take changed before the length was accepted"
    );

    driver
        .find_one_by("[data-test='library-relink-accept']")
        .await?
        .click()
        .await?;
    driver.wait_count("[data-test='library-relink']", 0).await?;

    driver
        .wait_until("the take to be cut to the new end", async || {
            Ok(take_len(driver).await? == "44100")
        })
        .await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 0)
        .await?;
    driver
        .wait_count("[data-test='library-problem']", 0)
        .await?;

    ensure!(
        session.storage().read(&path)? == shorter,
        "the shorter file is not in the takes folder under the recording's name"
    );
    ensure!(
        driver.error_seen().await?.is_none(),
        "a relink should not itself surface an error toast"
    );

    Ok(())
}

/// The take menu's own Play, and the small player it opens.
const TAKE_PLAY: &str = "[data-test='take-play']";
const TAKE_PLAYER_PLAY: &str = "[data-test='take-player-play']";
const TAKE_PLAYER_STOP: &str = "[data-test='take-player-play'][aria-pressed='true']";
const TAKE_PLAYER_RESTART: &str = "[data-test='take-player-restart']";
const TAKE_PLAYER_POSITION: &str = "[data-test='take-player-position']";
/// The player's Output press in its toolbar, there while something is loaded,
/// and the destination picker its menu holds.
const TAKE_PLAYER_OUTPUT: &str = "[data-test='take-player-output']";
const TAKE_PLAYER_BUS: &str = "[data-test='take-player-bus']";

/// Open the player's Output menu, where its destination and feed are picked,
/// unless it is open already.
async fn open_player_output(driver: &TestDriver) -> Result<()> {
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;

    if driver.count(TAKE_PLAYER_BUS).await? == 0 {
        driver
            .find_one_by(TAKE_PLAYER_OUTPUT)
            .await?
            .click()
            .await?;
    }

    driver.wait_count(TAKE_PLAYER_BUS, 1).await
}

/// What the player's destination and feed pickers read, from its Output
/// menu, which is put down again so the rest of the page can be pressed. The
/// feed press shows a glyph, so its point is read from `data-point`.
async fn player_route(driver: &TestDriver) -> Result<(String, String)> {
    open_player_output(driver).await?;

    let bus = driver.find_one_by(TAKE_PLAYER_BUS).await?.text().await?;
    let feed = driver
        .find_one_by("[data-test='take-player-feed']")
        .await?
        .attr("data-point")
        .await?;

    driver.close_menu().await?;
    Ok((bus, feed))
}
const TAKE_PLAYER_ERROR: &str = "[data-test='take-player-error']";
const TAKE_PLAYER_WAVEFORM: &str = "[data-test='take-player-waveform']";
const TAKE_PLAYER_WAVE_DRAWN: &str =
    "[data-test='take-player-waveform'] canvas.livemix-tracks-wave[data-peak-count]";

/// `internal_audio`'s own backend ("null") runs its graph at this fixed rate
/// -- crates/livemix/src/audio/platform/null.rs's `RATE`. See [`import_take`]'s
/// doc comment for why a take recorded at any other rate can never be seen to
/// advance under it.
const INTERNAL_AUDIO_RATE: u32 = 48_000;

/// **Fail now, naming both rates, instead of timing out on a position that
/// was never going to move.**
///
/// The first design here read `crates/web/src/components/tracks/takes.rs`'s
/// own `take-rate-mismatch` note off the page instead of taking `rate` as an
/// argument, on the premise that the app already says this out loud. It
/// doesn't, reliably: that note only renders once the client has learned the
/// graph's sample rate, which arrives over a spectrum broadcast that
/// `crates/livemix/src/spectrum_sampler.rs` only ever sends while some port
/// or bus has its `analyze` flag on -- off by default, and on in no existing
/// test. Confirmed empirically: with a deliberately mismatched fixture, the
/// note never appeared in the DOM and the test still ran out its full
/// timeout. So this checks what the test itself already knows -- the rate it
/// chose for [`import_take_at`] -- against the engine's own fixed rate, which
/// needs no wait and no broadcast to have arrived. It is a copy of a constant
/// this crate cannot reach, so it does go stale if `null.rs` ever changes its
/// rate; it fails loudly and names both numbers when it does, which the page
/// read never would.
fn ensure_take_plays(rate: u32) -> Result<()> {
    ensure!(
        rate == INTERNAL_AUDIO_RATE,
        "take recorded at {rate} Hz will never advance under internal_audio, \
         whose graph runs at {INTERNAL_AUDIO_RATE} Hz"
    );
    Ok(())
}

/// **A take's own menu opens a player, and the player plays that take**,
/// independently of the transport - closing it leaves nothing behind.
#[tracing::instrument(skip_all)]
pub async fn a_takes_menu_play_opens_a_player_that_plays_the_take(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 5 * 44_100).await?;

    // Imported audio briefly reads as still being written; a finished take
    // is the one this test is about, not that transient.
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.snapshot("take-menu-play").await?;

    driver.find_one_by(TAKE_PLAY).await?.click().await?;

    driver.wait_count(TAKE_PLAYER_PLAY, 1).await?;
    driver.wait_count(TAKE_PLAYER_STOP, 1).await?;
    driver.wait_count(TAKE_PLAYER_RESTART, 1).await?;

    // Choosing Play from the take's menu is not a two-step "load, then play":
    // the player starts on its own once loading is confirmed.
    driver
        .wait_until("the opened player to start playing", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;

    driver.snapshot("take-player-open").await?;

    driver.find_one_by(TAKE_PLAYER_STOP).await?.click().await?;

    driver
        .wait_until("the player to pause", async || {
            Ok(!driver
                .find_one_by(TAKE_PLAYER_PLAY)
                .await?
                .pressed()
                .await?)
        })
        .await?;

    driver
        .find_one_by(TAKE_PLAYER_RESTART)
        .await?
        .click()
        .await?;

    driver
        .wait_until("restart to resume playing", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;

    close_player(driver).await?;
    driver.wait_count(TAKE_PLAYER_PLAY, 0).await?;

    Ok(())
}

/// **The reading says bars when the grid is musical, and it is where the grid is
/// set from.**
#[tracing::instrument(skip_all)]
pub async fn the_readout_says_bars_and_opens_the_grid(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CLOCK: &str = "toolbar .livemix-transport [data-test='transport-clock']";
    const BARS: &str = "toolbar .livemix-transport [data-test='transport-bars']";
    const TEMPO: &str = "[data-test='grid-tempo']";

    driver.wait_page("page-mix").await?;

    driver.wait_count(BARS, 0).await?;

    driver.wait_count("[data-window='tracks']", 0).await?;
    driver.find_one_by(CLOCK).await?.context_click().await?;
    driver.wait_count(TEMPO, 1).await?;

    driver.press_nth(TEMPO, 0).await?;
    driver.close_menu().await?;

    driver.wait_texts(BARS, ["1.1"]).await?;

    driver.snapshot("toolbar-bars").await?;

    driver.find_one_by(BARS).await?.context_click().await?;
    driver.wait_count(TEMPO, 1).await?;

    driver.press_nth(TEMPO, 0).await?;
    driver.close_menu().await?;
    driver.wait_count(BARS, 0).await?;

    Ok(())
}

/// **A lane names its channel in the channel's own colour, both ways
/// through.** The feed's own way through moved to the settings page
/// (345c0a66); its default, following the tap, is what most lanes never
/// change away from, so that default is checked explicitly rather than only
/// an explicit pick.
#[tracing::instrument(skip_all)]
pub async fn a_lane_names_its_channel_in_the_channels_colour(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SOURCE: &str = "menu [data-test='lane-source']";
    const SWATCH: &str = "[data-test='swatch']";

    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    head.context_click().await?;
    driver.wait_count(SOURCE, 1).await?;

    driver.snapshot("lane-menu-coloured").await?;

    let records = driver.find_one_by(SOURCE).await?.text().await?;

    ensure!(
        records.contains("Ch 1"),
        "the lane records {records:?}, not the channel a fresh strip is armed on"
    );

    let swatches = driver
        .find_all(By::Css(format!("{SOURCE} {SWATCH}")))
        .await?;

    ensure!(
        swatches.len() == 1,
        "the source row has {} swatches, so it is not naming its channel in \
         the channel's colour",
        swatches.len()
    );

    // The settings row is already showing in the menu just read from -
    // right-clicking the head again would hit that menu's own catcher and
    // close it rather than reopen it, so follow the row that is already
    // there instead of calling open_lane_settings, which assumes a fresh
    // click.
    driver
        .find_one_by("[data-test='lane-menu-settings']")
        .await?
        .click()
        .await?;
    driver.wait_count(CONFIG_WINDOW, 1).await?;

    // Following the tap by default, the feed field names what it follows
    // rather than a strip of its own, and carries no swatch of its own yet.
    let follows = driver.find_one_by(CONFIG_TRACK_FEED).await?.text().await?;

    ensure!(
        follows.contains("Recording source"),
        "a lane with no explicit feed reads {follows:?} on its settings page, \
         not that it is following the tap"
    );

    let swatches = driver
        .find_all(By::Css(format!("{CONFIG_TRACK_FEED} {SWATCH}")))
        .await?;

    ensure!(
        swatches.is_empty(),
        "an implicit feed already carries a swatch"
    );

    // Picking by data-choice rather than position - see the same note on
    // lane_points_follow_audio_on_their_tap_and_playback_targets.
    driver.choose("config-track-feed", "Ch 1").await?;

    let plays = driver.find_one_by(CONFIG_TRACK_FEED).await?.text().await?;

    ensure!(
        plays == records,
        "picking the feed explicitly should still name the same channel the \
         source does, {plays:?} vs {records:?}"
    );

    let swatches = driver
        .find_all(By::Css(format!("{CONFIG_TRACK_FEED} {SWATCH}")))
        .await?;

    ensure!(
        swatches.len() == 1,
        "an explicitly picked feed has {} swatches, so it is not naming its \
         channel in the channel's colour",
        swatches.len()
    );

    Ok(())
}

/// **A lane's own colour is chosen on its own settings page.** A track carries
/// a band and the colour its name is written in, and the settings page is
/// where both are given: the same editor every other colour is chosen with.
/// The reload is what says the answer went to the desk rather than only to the
/// page.
#[tracing::instrument(skip_all)]
pub async fn a_lanes_colour_is_chosen_in_its_settings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TITLE: &str = "[data-test='lane-head']";
    const TRIGGER: &str = "[data-window='config'] [data-test='colour-select']";
    const FIELD: &str = "menu .livemix-segmented input[type='color']";

    async fn band(driver: &TestDriver) -> Result<String> {
        driver
            .find_one_by(TITLE)
            .await?
            .css("background-color")
            .await
    }

    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    // What a lane with no colour of its own wears, which is what clearing has
    // to give back.
    let plain = band(driver).await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_count(TRIGGER, 1).await?;

    driver.press_nth(TRIGGER, 0).await?;

    // A track carries both colours, so the editor stands both of them up.
    driver.wait_count(FIELD, 2).await?;

    driver
        .press_nth("menu [data-test='colour-roll']", 0)
        .await?;

    driver
        .wait_until("the lane to leave the colour every lane has", async || {
            Ok(band(driver).await? != plain)
        })
        .await?;

    let chosen = band(driver).await?;

    driver.snapshot("lane-colour").await?;
    driver.close_menu().await?;

    driver.reload().await?;
    driver.wait_window("tracks").await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    let restored = band(driver).await?;

    ensure!(
        restored == chosen,
        "the lane came back in {restored:?} rather than the {chosen:?} it was \
         given, so the colour never reached the desk"
    );

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_count(TRIGGER, 1).await?;
    driver.press_nth(TRIGGER, 0).await?;
    driver.wait_count(FIELD, 2).await?;

    driver
        .press_nth("menu [data-test='colour-clear-all']", 0)
        .await?;

    driver
        .wait_until("the lane to go back to the colour it had", async || {
            Ok(band(driver).await? == plain)
        })
        .await?;

    driver.close_menu().await?;

    Ok(())
}

/// **A colour being picked holds while the native picker is open.** The picker
/// says `input` as it is dragged and `change` only when it closes; the redraws
/// in between must not put the stored colour back into the field, or the
/// colour snaps back the moment the picker closes.
#[tracing::instrument(skip_all)]
pub async fn a_colour_being_picked_survives_redraws_until_the_picker_closes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TRIGGER: &str = "[data-window='config'] [data-test='colour-select']";
    const FIELD: &str = "menu .livemix-segmented input[type='color']";

    async fn worn(driver: &TestDriver, property: &str) -> Result<String> {
        let head = driver.find_one_by(LANE_HEAD).await?;
        Ok(driver
            .computed(&head, "", property)
            .await?
            .trim()
            .to_owned())
    }

    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_count(TRIGGER, 1).await?;
    driver.press_nth(TRIGGER, 0).await?;
    driver.wait_count(FIELD, 2).await?;

    for (index, property, picked) in [
        (0, "--port-color", "#12ab34"),
        (1, "--port-text-color", "#c0ffee"),
    ] {
        let field = driver
            .find_all(By::Css(FIELD))
            .await?
            .into_iter()
            .nth(index)
            .context("the colour menu lost a field")?;

        driver.set_value(&field, picked, "input").await?;

        tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;

        let held = field.value().await?;

        ensure!(
            held == picked,
            "the {property} field went back to {held:?} while {picked:?} was \
             still being picked"
        );

        driver.set_value(&field, picked, "change").await?;

        driver
            .wait_until("the lane head to wear the picked colour", async || {
                Ok(worn(driver, property).await? == picked)
            })
            .await?;
    }

    driver.close_menu().await?;

    Ok(())
}

/// A lane is put in order by dragging its head.
#[tracing::instrument(skip_all)]
pub async fn a_lane_is_dragged_into_place_by_its_head(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NAME: &str = "[data-test='lane-name']";

    async fn names(driver: &TestDriver) -> Result<Vec<String>> {
        let mut names = Vec::new();

        for field in driver.find_all(By::Css(NAME)).await? {
            names.push(field.text().await?);
        }

        Ok(names)
    }
    const CARRIED: &str = "[data-test='lane-head'].livemix-dragging";
    const LANDING: &str = "[data-test='lane-head'].livemix-drop-target";

    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;
    arm(driver, 1).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 2).await?;
    ensure!(
        names(driver).await? == ["Ch 1", "Ch 2"],
        "the lanes did not come up in the order the channels were armed in"
    );

    let heads = driver.find_all(By::Css(LANE_HEAD)).await?;

    driver.drag_over(&heads[0], &heads[1]).await?;

    driver.wait_count(CARRIED, 1).await?;
    driver.wait_count(LANDING, 1).await?;

    ensure!(
        names(driver).await? == ["Ch 1", "Ch 2"],
        "the carry moved a lane before it was dropped"
    );

    driver.snapshot("lane-carry").await?;

    let heads = driver.find_all(By::Css(LANE_HEAD)).await?;
    driver.drag_onto(&heads[0], &heads[1]).await?;

    driver
        .wait_until("the lanes to have swapped", async || {
            Ok(names(driver).await? == ["Ch 2", "Ch 1"])
        })
        .await?;

    driver.wait_count(CARRIED, 0).await?;
    driver.wait_count(LANDING, 0).await?;

    Ok(())
}

/// **A lane head answers the pointer before it is pressed.** A click on it
/// aims the lane, so the head deepens under the pointer the way any press
/// does, coloured or not.
#[tracing::instrument(skip_all)]
pub async fn a_lane_head_deepens_under_the_pointer(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    let rest = driver.computed(&head, "", "background-color").await?;

    head.hover().await?;

    driver
        .wait_until("the hovered lane head to deepen its ground", async || {
            Ok(driver.computed(&head, "", "background-color").await? != rest)
        })
        .await?;

    Ok(())
}

/// **A lane head is reached by keyboard, not only by a click.** Focusing it
/// and pressing Enter aims the lane exactly as a click on it would; editing
/// stays behind a double-click or the lane's own menu.
#[tracing::instrument(skip_all)]
pub async fn a_lane_head_is_aimed_by_enter_the_way_a_click_aims_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const AIMED_LANE: &str = "[data-test='lane-head']";

    async fn aimed_index(driver: &TestDriver) -> Result<Option<usize>> {
        let classes = driver.find_all_attrs(AIMED_LANE, "class").await?;

        Ok(classes
            .iter()
            .position(|class| class.split_whitespace().any(|word| word == "livemix-aimed")))
    }

    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;
    arm(driver, 1).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    let heads = driver.find_all(By::Css(LANE_HEAD)).await?;

    ensure!(
        heads[0].attr("tabindex").await? == "0",
        "the lane head must be focusable"
    );

    driver.find_all(By::Css(LANE_NAME)).await?[0]
        .click()
        .await?;
    driver
        .wait_until("the first lane to become aimed by a click", async || {
            Ok(aimed_index(driver).await? == Some(0))
        })
        .await?;

    let heads = driver.find_all(By::Css(LANE_HEAD)).await?;
    heads[1].focus().await?;
    driver.press_key(Key::Enter).await?;

    driver
        .wait_until(
            "the second lane to become aimed by Enter, the way a click aims it",
            async || Ok(aimed_index(driver).await? == Some(1)),
        )
        .await?;

    Ok(())
}

/// **The grip at the head's right edge resizes the column of heads, and the
/// head itself carries the lane into place.** Both gestures begin with a press
/// inside the same head, so a grip press that lets the browser start the head's
/// own carry loses the pointer partway through the resize.
#[tracing::instrument(skip_all)]
pub async fn the_head_grip_resizes_where_the_head_itself_reorders(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CARRIED: &str = "[data-test='lane-head'].livemix-dragging";

    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;
    arm(driver, 1).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    let was = head_width(driver).await?;

    let grip = driver.find_first(HEAD_GRIP).await?;

    grip.drag_by(-60, 0).await?;

    ensure!(
        driver.find_all(By::Css(CARRIED)).await?.is_empty(),
        "the press on the resize grip started the lane's carry"
    );

    let held = head_width(driver).await?;

    ensure!(
        (held - (was - 60.0)).abs() <= 4.0,
        "the head did not follow the grip: {was} to {held}"
    );

    driver.drop_held().await?;

    driver
        .wait_until("the resized head to be kept", async || {
            Ok((head_width(driver).await? - held).abs() <= 1.0)
        })
        .await?;

    driver
        .find_first("[data-test='lane-name']")
        .await?
        .drag_by(0, 40)
        .await?;

    driver.wait_count(CARRIED, 1).await?;

    ensure!(
        (head_width(driver).await? - held).abs() <= 1.0,
        "carrying the lane by its head resized the column of heads"
    );

    driver.drop_held().await?;

    Ok(())
}

/// **A head resize that loses the pointer is abandoned rather than kept.** The
/// width the drag was passing through when the pointer went is not a width
/// anybody asked for, so the column goes back to the one that was settled.
#[tracing::instrument(skip_all)]
pub async fn a_cancelled_head_resize_leaves_the_column_where_it_was(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    let was = head_width(driver).await?;
    let grip = driver.find_first(HEAD_GRIP).await?;

    grip.drag_by(-60, 0).await?;

    ensure!(
        (head_width(driver).await? - was).abs() > 8.0,
        "the head never followed the grip, so there is nothing to cancel"
    );

    driver.cancel_pointer(&grip).await?;

    driver
        .wait_until("the head to go back to the width it was", async || {
            Ok((head_width(driver).await? - was).abs() <= 1.0)
        })
        .await?;

    driver.drop_held().await?;

    ensure!(
        (head_width(driver).await? - was).abs() <= 1.0,
        "letting go after a cancelled resize kept the width it was abandoned at"
    );

    Ok(())
}

/// The grip standing at the right edge of every lane head.
const HEAD_GRIP: &str = "[data-test='head-grip']";

/// How wide the column of heads is being drawn, which is one custom property
/// every head inherits rather than the box the grid clamps a head into.
async fn head_width(driver: &TestDriver) -> Result<f64> {
    let head = driver.find_first(LANE_HEAD).await?;
    let width = driver.computed(&head, "", "--head-width").await?;

    Ok(width.trim().trim_end_matches("px").trim().parse::<f64>()?)
}

/// **A lane resize that loses the pointer is abandoned rather than kept.** The
/// height the drag was passing through when the pointer went is not a height
/// anybody asked for, so the lane goes back to the one that was settled. The
/// lane draws the height it is being dragged to straight into the track it
/// shares with everything else, so abandoning it means putting that back.
#[tracing::instrument(skip_all)]
pub async fn a_cancelled_lane_resize_leaves_the_lane_where_it_was(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    let was = lane_height(driver).await?;
    let grip = driver.find_first(LANE_GRIP).await?;

    grip.drag_by(0, 60).await?;

    ensure!(
        (lane_height(driver).await? - was).abs() > 8.0,
        "the lane never followed the grip, so there is nothing to cancel"
    );

    driver.cancel_pointer(&grip).await?;

    driver
        .wait_until("the lane to go back to the height it was", async || {
            Ok((lane_height(driver).await? - was).abs() <= 1.0)
        })
        .await?;

    driver.drop_held().await?;

    ensure!(
        (lane_height(driver).await? - was).abs() <= 1.0,
        "letting go after a cancelled resize kept the height it was abandoned at"
    );

    Ok(())
}

/// **A lane's height is picked from its menu, dragged from under its head, and
/// shrunk by a double-click on either grip.** The menu marks the preset the
/// lane stands at, and only that one.
#[tracing::instrument(skip_all)]
pub async fn a_lanes_height_is_picked_from_its_menu_and_its_grips(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SMALL: &str = "[data-test='lane-menu-height-small']";
    const MEDIUM: &str = "[data-test='lane-menu-height-medium']";
    const LARGE: &str = "[data-test='lane-menu-height-large']";
    const HEAD_LANE_GRIP: &str = "[data-test='lane-head-grip']";

    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    driver.find_first(LANE_HEAD).await?.context_click().await?;
    driver
        .wait_count(&format!("{MEDIUM}.livemix-active"), 1)
        .await?;
    driver
        .wait_count("[data-test^='lane-menu-height'].livemix-active", 1)
        .await?;

    driver.find_one_by(LARGE).await?.click().await?;

    driver
        .wait_until("the lane to stand at the large height", async || {
            Ok((lane_height(driver).await? - 288.0).abs() <= 1.0)
        })
        .await?;

    let grip = driver.find_first(HEAD_LANE_GRIP).await?;
    grip.drag_by(0, -60).await?;
    driver.drop_held().await?;

    let dragged = lane_height(driver).await?;

    ensure!(
        dragged < 280.0 && dragged > 48.0,
        "dragging the grip under the head left the lane at {dragged}px"
    );

    driver.find_first(LANE_HEAD).await?.context_click().await?;
    driver
        .wait_count("[data-test^='lane-menu-height'].livemix-active", 0)
        .await?;
    driver.press_key(Key::Escape).await?;

    driver
        .find_first(HEAD_LANE_GRIP)
        .await?
        .double_click()
        .await?;

    driver
        .wait_until("the lane to shrink as far as it goes", async || {
            Ok((lane_height(driver).await? - 48.0).abs() <= 1.0)
        })
        .await?;

    driver.find_first(LANE_HEAD).await?.context_click().await?;
    driver
        .wait_count(&format!("{SMALL}.livemix-active"), 1)
        .await?;

    Ok(())
}

/// **A double-click inside a lane's menu stays in the menu.** The menu is drawn
/// inside the lane head, whose own double-click opens the notes editor, so a
/// double-click on a label in the menu must not open it too.
#[tracing::instrument(skip_all)]
pub async fn a_double_click_in_a_lanes_menu_does_not_open_the_editor(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    arm(driver, 0).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    driver.find_first(LANE_HEAD).await?.context_click().await?;
    driver.wait_count("menu", 1).await?;

    driver
        .find_first("menu menu-label")
        .await?
        .double_click()
        .await?;

    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

    ensure!(
        driver.count(EDITOR).await? == 0,
        "a double-click on a label in the lane's menu opened the notes editor"
    );
    driver.wait_count("menu", 1).await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count("menu", 0).await?;

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;

    Ok(())
}

/// The lane a track is drawn as, which is what sets the height its head and its
/// timeline are both measured against.
const LANE: &str = "[data-test='lane']";

/// The grip standing at the bottom edge of every lane.
const LANE_GRIP: &str = "[data-test='lane-grip']";

/// How tall a lane is being drawn, which is the custom property the lane sets
/// rather than the box its contents happen to fill.
async fn lane_height(driver: &TestDriver) -> Result<f64> {
    let lane = driver.find_first(LANE).await?;
    let height = driver.computed(&lane, "", "--lane-height").await?;

    Ok(height.trim().trim_end_matches("px").trim().parse::<f64>()?)
}

/// **The reading that says how much is on screen is also where the zoom is set
/// from.**
#[tracing::instrument(skip_all)]
pub async fn the_zoom_reading_offers_the_usual_spans(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SPAN: &str = "[data-test='tracks-span']";
    const STOP: &str = "[data-test='zoom-stop']";
    const FIT: &str = "[data-test='zoom-fit']";
    const FOCUS: &str = "[data-test='zoom-focus']";
    const FOCUS_ON: &str = "[data-test='zoom-focus'].livemix-active";

    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;

    driver.wait_texts(SPAN, ["1.0m"]).await?;

    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.wait_count(STOP, 9).await?;

    driver.snapshot("zoom-menu").await?;

    driver
        .wait_texts(&format!("{STOP}.livemix-active"), ["1.0m"])
        .await?;

    driver.wait_count(FIT, 1).await?;
    driver.wait_count(FOCUS, 2).await?;
    driver.wait_texts(FOCUS_ON, ["The playhead"]).await?;

    let stops = driver.find_all(By::Css(STOP)).await?;
    stops[0].click().await?;

    driver.wait_texts(SPAN, ["5.0s"]).await?;

    driver.wait_count(STOP, 0).await?;

    Ok(())
}

/// **A window closed takes its browser registrations with it.**
#[tracing::instrument(skip_all)]
pub async fn a_closed_window_leaves_no_callback_behind(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TRACKS: &str = "[data-window='tracks']";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(TRACKS, 1).await?;

    driver.close_window(TRACKS).await?;
    driver.wait_count(TRACKS, 0).await?;

    for (width, height) in [(1000, 700), (1280, 900), (900, 640)] {
        driver.set_window_size(width, height).await?;
    }

    driver.press_key(Key::Space).await?;
    driver.press_key(Key::Space).await?;

    driver
        .wait_until("the page to have had a chance to throw", async || {
            Ok(driver.error_seen().await?.is_some())
        })
        .await
        .ok();

    ensure!(
        driver.error_seen().await?.is_none(),
        "the page threw after a window was closed: {:?}",
        driver.error_seen().await?
    );

    Ok(())
}

/// **A window with no tab strip has only its titlebar to close it from.**
#[tracing::instrument(skip_all)]
pub async fn the_titlebars_close_can_be_reached_by_keyboard(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TRACKS: &str = "[data-window='tracks']";
    const CLOSE: &str = "[data-window='tracks'] [data-test='window-close']";

    driver.wait_page("page-mix").await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(TRACKS, 1).await?;

    let close = driver.find_one_by(CLOSE).await?;

    ensure!(
        close.attr("tabindex").await? == "0",
        "the titlebar's close press cannot be reached by keyboard"
    );

    close.focus().await?;
    driver.press_key(Key::Return).await?;

    driver.wait_count(TRACKS, 0).await?;

    Ok(())
}

/// The tool picker, which is every tool standing on the row with the one in
/// hand lit, and the lit one on its own. A tool wears a glyph and says its name
/// in its title rather than beside it, so which one is lit is read by its key.
const TOOLS: &str = "[data-test='tracks-tools']";
const TOOL_LIT: &str = "[data-test='tracks-tools'] [data-test='select-option'].livemix-active";

fn lit(tool: &str) -> String {
    format!("{TOOL_LIT}[data-choice='{tool}']")
}

/// Take up one tool: press that tool, which is already on the row.
async fn take_up(driver: &TestDriver, tool: &str) -> Result<()> {
    driver.choose("tracks-tools", tool).await
}

/// **Every tool stands on the row, and exactly one of them is lit.** A mode
/// nothing on screen names is a window that has stopped answering presses for
/// no reason the hand can see, so what is asserted is what the row says rather
/// than only the behaviour behind it.
#[tracing::instrument(skip_all)]
pub async fn the_picker_names_the_tool_in_hand(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;

    driver.wait_count(TOOL_LIT, 1).await?;
    driver.wait_count(&lit("hand"), 1).await?;

    take_up(driver, "cut").await?;
    driver.wait_count(&lit("cut"), 1).await?;
    driver.wait_count(TOOL_LIT, 1).await?;
    driver.snapshot("tracks-tools").await?;

    take_up(driver, "paint").await?;
    driver.wait_count(&lit("paint"), 1).await?;
    driver.wait_count(TOOL_LIT, 1).await?;

    take_up(driver, "hand").await?;
    driver.wait_count(&lit("hand"), 1).await?;
    driver.wait_count(TOOL_LIT, 1).await?;

    Ok(())
}

/// The stretch the paint tool is drawing out, before it is let go.
const PAINT_MARK: &str = "[data-test='paint-mark']";

/// Each drawn region is removed and restored by its own history step.
#[tracing::instrument(skip_all)]
pub async fn each_drawn_region_has_its_own_undo_step(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    take_up(driver, "paint").await?;
    let lane = driver.find_one_by(".livemix-tracks-timeline").await?;
    lane.drag_by(80, 0).await?;
    driver.drop_held().await?;
    driver.wait_count(TAKE, 1).await?;
    let first = driver.find_one_by(TAKE).await?.attr("data-snippet").await?;

    lane.drag_by(-80, 0).await?;
    driver.drop_held().await?;
    driver.wait_count(TAKE, 2).await?;
    let both = driver.find_all_attrs(TAKE, "data-snippet").await?;

    undo(driver).await?;
    driver.wait_count(TAKE, 1).await?;
    ensure!(driver.find_one_by(TAKE).await?.attr("data-snippet").await? == first);
    undo(driver).await?;
    driver.wait_count(TAKE, 0).await?;

    redo(driver).await?;
    driver.wait_count(TAKE, 1).await?;
    ensure!(driver.find_one_by(TAKE).await?.attr("data-snippet").await? == first);
    redo(driver).await?;
    driver.wait_count(TAKE, 2).await?;
    ensure!(driver.find_all_attrs(TAKE, "data-snippet").await? == both);
    Ok(())
}

/// Two drawn takes in one lane, each its own step of the history.
async fn two_drawn_takes(driver: &mut TestDriver) -> Result<()> {
    one_lane(driver).await?;
    take_up(driver, "paint").await?;
    let lane = driver.find_one_by(".livemix-tracks-timeline").await?;
    lane.drag_by(80, 0).await?;
    driver.drop_held().await?;
    driver.wait_count(TAKE, 1).await?;
    lane.drag_by(-80, 0).await?;
    driver.drop_held().await?;
    driver.wait_count(TAKE, 2).await?;
    Ok(())
}

/// **One Ctrl+Z in the window is one step back**, although the toolbar answers
/// the same key anywhere on the page. The redo after it is what settles it: a
/// doubled press would leave it a take short.
#[tracing::instrument(skip_all)]
pub async fn ctrl_z_in_the_window_steps_back_once(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    two_drawn_takes(driver).await?;

    driver
        .press_key_with_ctrl(".livemix-tracks-lanes", "z")
        .await?;
    driver.wait_count(TAKE, 1).await?;
    redo(driver).await?;
    driver.wait_count(TAKE, 2).await?;
    Ok(())
}

/// **One Ctrl+Y in the window is one step forward**, settled the same way by
/// the undo after it.
#[tracing::instrument(skip_all)]
pub async fn ctrl_y_in_the_window_steps_forward_once(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    two_drawn_takes(driver).await?;
    undo(driver).await?;
    driver.wait_count(TAKE, 1).await?;
    undo(driver).await?;
    driver.wait_count(TAKE, 0).await?;

    driver
        .press_key_with_ctrl(".livemix-tracks-lanes", "y")
        .await?;
    driver.wait_count(TAKE, 1).await?;
    undo(driver).await?;
    driver.wait_count(TAKE, 0).await?;
    Ok(())
}

/// A sub-grid drag keeps both drawn endpoints, including after a reload.
#[tracing::instrument(skip_all)]
pub async fn a_drawn_region_keeps_its_extent_below_one_grid_step(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    if driver.find_one_by(SNAP).await?.pressed().await? {
        snapping(driver, false).await?;
    }
    take_up(driver, "paint").await?;
    for distance in [5, -5] {
        driver
            .find_one_by(".livemix-tracks-timeline")
            .await?
            .drag_by(distance, 0)
            .await?;
        driver.wait_count(PAINT_MARK, 1).await?;
        let mark = driver.find_one_by(PAINT_MARK).await?.rect().await?;
        driver.drop_held().await?;
        driver.wait_count(TAKE, 1).await?;
        let take = driver.find_one_by(TAKE).await?;
        let drawn = take.rect().await?;
        ensure!((drawn.x - mark.x).abs() < 1.0);
        ensure!(
            (drawn.width - mark.width).abs() < 1.0,
            "a {distance}px draw became {}px instead of {}px",
            drawn.width,
            mark.width
        );
        let len = take.attr("data-len").await?;
        driver.reload().await?;
        driver.wait_count(TAKE, 1).await?;
        ensure!(driver.find_one_by(TAKE).await?.attr("data-len").await? == len);
        undo(driver).await?;
        driver.wait_count(TAKE, 0).await?;
        take_up(driver, "paint").await?;
    }
    driver
        .find_one_by(".livemix-tracks-timeline")
        .await?
        .click()
        .await?;
    driver.wait_count(TAKE, 1).await?;
    ensure!(driver.find_one_by(TAKE).await?.attr("data-len").await? == "1");
    Ok(())
}

/// The take brush creates a MIDI recording that the roll's Paint tool can edit.
#[tracing::instrument(skip_all)]
pub async fn the_paint_tool_drags_out_a_take_to_play_notes_into(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    driver.wait_count(TAKE, 0).await?;

    take_up(driver, "paint").await?;

    let lane = driver.find_one_by(".livemix-tracks-timeline").await?;
    lane.drag_by(120, 0).await?;

    driver.wait_count(PAINT_MARK, 1).await?;
    driver.snapshot("tracks-painting").await?;

    let mark = driver.find_one_by(PAINT_MARK).await?.rect().await?;

    driver.drop_held().await?;

    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(PAINT_MARK, 0).await?;
    driver.wait_count(ROLL, 1).await?;
    driver.wait_count(NOTE, 0).await?;

    let take = driver.find_one_by(TAKE).await?.rect().await?;

    ensure!(
        (take.width - mark.width).abs() < 8.0,
        "the take came out {} wide where the mark said {}",
        take.width,
        mark.width
    );

    take_up(driver, "hand").await?;

    paint_editor_note(driver, 0.0, -0.2).await?;

    driver.wait_count(NOTE, 1).await?;
    driver.snapshot("tracks-painted-take").await?;

    undo(driver).await?;
    driver.wait_count(NOTE, 0).await?;
    driver.wait_count(TAKE, 1).await?;

    undo(driver).await?;
    driver.wait_count(TAKE, 0).await?;

    redo(driver).await?;
    driver.wait_count(TAKE, 1).await?;

    Ok(())
}

/// **The paint tool paints where the hand would have grabbed.** A press that
/// lands on a take, on a note or on a stem is a stretch being dragged out over
/// them rather than the take being moved or the note being taken hold of, which
/// is what a modal tool means and is the half that is easy to leave wired to
/// the hand.
#[tracing::instrument(skip_all)]
pub async fn the_paint_tool_paints_over_a_take_rather_than_moving_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let was = starts(driver).await?;
    let boxes = take_boxes(driver).await?;

    take_up(driver, "paint").await?;

    first_note(driver).await?.drag_by(60, 0).await?;
    driver.wait_count(PAINT_MARK, 1).await?;
    driver.drop_held().await?;

    driver.wait_count(TAKE, 2).await?;

    ensure!(
        starts(driver).await? == was,
        "painting over a note moved it"
    );

    let now = take_boxes(driver).await?;

    ensure!(
        now.first() == boxes.first(),
        "painting over a take moved it: {now:?} against {boxes:?}"
    );

    Ok(())
}

/// The zoom reading, the fit behind it, and the ruler the playhead is placed on.
const SPAN: &str = "[data-test='tracks-span']";
const ZOOM_FIT: &str = "[data-test='zoom-fit']";

/// **The editor's own menus**, standing in the bar above the transport beside
/// the project. The commands that act on the whole timeline rather than on
/// what the pointer is over are behind these three, and the transport bar
/// keeps only the playhead, the tool palette and the switches.
const FILE_MENU: &str = "[data-test='tracks-project']";
const EDIT_MENU: &str = "[data-test='tracks-edit']";
const VIEW_MENU: &str = "[data-test='tracks-view']";

const PROJECT_EXPORT: &str = "[data-test='tracks-project-export']";
const PROJECT_EXPORT_TAKES: &str = "[data-test='tracks-project-export-takes']";
const EDIT_UNDO: &str = "[data-test='tracks-edit-undo']";
const EDIT_REDO: &str = "[data-test='tracks-edit-redo']";
const EDIT_CUT: &str = "[data-test='tracks-edit-cut']";
const EDIT_REMOVE: &str = "[data-test='tracks-edit-remove']";
const EDIT_COPY: &str = "[data-test='tracks-edit-copy']";
const EDIT_PASTE: &str = "[data-test='tracks-edit-paste']";
const EDIT_SELECT_NOTES: &str = "[data-test='tracks-edit-select-notes']";
const EDIT_CLEAR: &str = "[data-test='tracks-edit-clear']";
const VIEW_SNAP: &str = "[data-test='tracks-view-snap']";
const VIEW_GRID: &str = "[data-test='tracks-view-grid']";
const VIEW_FOLLOW: &str = "[data-test='tracks-view-follow']";
const VIEW_FIT: &str = "[data-test='tracks-view-fit']";

/// Press one row of one of those menus: open the menu, require the row to be
/// there, press it, and require the menu to have closed behind the press.
async fn menu_command(driver: &TestDriver, menu: &str, row: &str) -> Result<()> {
    driver.find_one_by(menu).await?.click().await?;
    driver.wait_count(row, 1).await?;
    driver.find_one_by(row).await?.click().await?;
    driver.wait_count(row, 0).await?;
    Ok(())
}

/// Undo, from the Edit menu it now lives in. Ctrl-Z still does the same thing
/// and is still covered where it always was -- see
/// `a_note_is_dragged_in_pitch_and_the_step_comes_back`, which presses it on
/// the lanes rather than opening anything.
async fn undo(driver: &TestDriver) -> Result<()> {
    menu_command(driver, EDIT_MENU, EDIT_UNDO).await
}

/// Redo, likewise.
async fn redo(driver: &TestDriver) -> Result<()> {
    menu_command(driver, EDIT_MENU, EDIT_REDO).await
}

const RULER: &str = "[data-test='tracks-ruler']";

/// Ten seconds of audio, which at 44.1 kHz against a graph running at 48 is
/// 9.1875 on the clock. Long enough that a fit puts it under the middle of the
/// window, which is where a press lands.
const TEN_SECONDS: u32 = 441_000;

/// Where each take sits and how wide it is, in pixels, in the order they stand.
async fn take_boxes(driver: &e2e::TestDriver) -> Result<Vec<(f64, f64)>> {
    let mut boxes = Vec::new();

    for take in driver.find_all(By::Css(TAKE)).await? {
        boxes.push((
            take.prop("offsetLeft").await?.parse::<f64>()?,
            take.prop("offsetWidth").await?.parse::<f64>()?,
        ));
    }

    boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(boxes)
}

/// **The cut tool splits whatever is under the press and leaves the playhead in
/// the cut.** Both halves stand in the box the one take stood in, because a cut
/// adds nothing and takes nothing away: it is one take's length becoming two.
#[tracing::instrument(skip_all)]
pub async fn the_cut_tool_splits_a_take_and_leaves_the_playhead_in_the_cut(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, TEN_SECONDS).await?;

    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.find_one_by(ZOOM_FIT).await?.click().await?;

    let was = take_boxes(driver).await?;

    let [(left, width)] = was[..] else {
        bail!("there is not exactly one take to cut: {was:?}");
    };

    take_up(driver, "cut").await?;

    driver.find_one_by(TAKE).await?.click().await?;
    driver.wait_count(TAKE, 2).await?;

    let boxes = take_boxes(driver).await?;

    let [(first, first_width), (second, second_width)] = boxes[..] else {
        bail!("the cut did not leave two takes: {boxes:?}");
    };

    ensure!(
        first_width > 1.0 && second_width > 1.0,
        "one half of the cut has no length: {boxes:?}"
    );

    ensure!(
        (first - left).abs() <= 1.0,
        "the first half does not start where the take did: {first} against {left}"
    );

    ensure!(
        (first + first_width - second).abs() <= 1.0,
        "there is a gap at the cut: {first}+{first_width} against {second}"
    );

    ensure!(
        (second + second_width - (left + width)).abs() <= 1.0,
        "the second half does not end where the take did: \
         {second}+{second_width} against {left}+{width}"
    );

    driver
        .wait_until("the playhead to be standing in the cut", async || {
            let readings = driver.find_all_texts(CLOCK).await?;

            Ok(!readings.is_empty()
                && readings.iter().all(|reading| {
                    reading.as_str() > "0:00:00.000" && reading.as_str() < "0:00:09.187"
                }))
        })
        .await?;

    driver.find_one_by(RULER).await?.click().await?;
    driver.wait_count(TAKE, 3).await?;

    take_up(driver, "hand").await?;
    driver.find_one_by(RULER).await?.click().await?;

    driver.press_nth(TAKE, 0).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-selected"), 1)
        .await?;
    driver.wait_count(TAKE, 3).await?;

    Ok(())
}

const PROJECTS: &str = "[data-test='projects']";
const PROJECTS_CLOSE: &str = "[data-test='projects-close']";
const PROJECT_CARD: &str = "[data-test='project']";
const PROJECT_NAME: &str = "[data-test='project-name']";
/// A project's lane count; its tooltip says everything it holds.
const PROJECT_LANES: &str = "[data-test='project-lanes']";
const PROJECT_MODIFIED: &str = "[data-test='project-modified']";
const PROJECT_NONE: &str = "[data-test='projects-none']";
const PROJECT_OPEN: &str = "[data-test='project-open']";
const PROJECT_OPEN_CONFIRM: &str = "[data-test='project-open-confirm']";
const PROJECT_MENU_RENAME: &str = "[data-test='project-menu-rename']";
const PROJECT_RENAME_FIELD: &str = "[data-test='project-rename-field']";
const PROJECT_RENAME_SAVE: &str = "[data-test='project-rename-save']";
const PROJECT_MENU_REMOVE: &str = "[data-test='project-menu-remove']";
const PROJECT_REMOVE_CONFIRM: &str = "[data-test='project-remove-confirm']";
const PROJECT_BAR_OPEN: &str = "[data-test='tracks-project-open']";

/// **Bring up the window listing the projects**, from the editor's Project
/// menu, which is the one place projects are opened from.
async fn open_projects(driver: &TestDriver) -> Result<()> {
    menu_command(driver, PROJECT_BAR, PROJECT_BAR_OPEN).await?;
    driver.wait_count(PROJECTS, 1).await?;
    Ok(())
}

/// Ask to delete the `index`th row matching `row`, from its context menu.
async fn arm_project_remove(driver: &TestDriver, row: &str, index: usize) -> Result<()> {
    driver.context_press_nth(row, index).await?;
    driver
        .find_one_by(PROJECT_MENU_REMOVE)
        .await?
        .click()
        .await?;
    Ok(())
}

/// **The Open project dialog lists projects in the order chosen on its
/// column headings**: newest save first until a heading is pressed, then by
/// that column, a second press turning it round. Each row shows when it was
/// saved and how many lanes it has, and the order chosen holds when the
/// dialog is opened again.
#[tracing::instrument(skip_all)]
pub async fn the_open_project_dialog_sorts_by_its_column_headings(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LANES: &str = "[data-test='project-lanes']";

    import_take(driver, session).await?;
    driver.wait_count(TAKE, 1).await?;

    let mut have = 1;

    for (name, lanes) in [("Beta", 1), ("alpha", 2), ("Gamma", 2)] {
        while have < lanes {
            driver.find_one_by(ADD_TRACK).await?.click().await?;
            driver.find_one_by(TRACK_PICK_NONE).await?.click().await?;
            have += 1;
            driver.wait_count(LANE_HEAD, have).await?;
        }

        save_project_as(driver, name).await?;
        wait_project_bar(driver, name).await?;
    }

    open_projects(driver).await?;
    driver
        .wait_texts(PROJECT_NAME, ["Gamma", "alpha", "Beta"])
        .await?;
    driver.wait_texts(LANES, ["2", "2", "1"]).await?;
    driver
        .wait_count(
            "[data-test='projects-sort-modified'].livemix-active[data-direction='descending']",
            1,
        )
        .await?;
    driver.snapshot("projects-sort-columns").await?;

    for (heading, direction, expected) in [
        ("name", "ascending", ["alpha", "Beta", "Gamma"]),
        ("name", "descending", ["Gamma", "Beta", "alpha"]),
        ("size", "descending", ["alpha", "Gamma", "Beta"]),
        ("modified", "descending", ["Gamma", "alpha", "Beta"]),
        ("modified", "ascending", ["Beta", "alpha", "Gamma"]),
    ] {
        let heading = format!("[data-test='projects-sort-{heading}']");
        driver.find_one_by(&heading).await?.click().await?;
        driver
            .wait_count(
                &format!("{heading}.livemix-active[data-direction='{direction}']"),
                1,
            )
            .await?;
        driver.wait_count(PROJECTS, 1).await?;
        driver.wait_texts(PROJECT_NAME, expected).await?;
    }

    close_projects(driver).await?;
    open_projects(driver).await?;
    driver
        .wait_texts(PROJECT_NAME, ["Beta", "alpha", "Gamma"])
        .await?;
    Ok(())
}

/// Put the projects window away again, so the editor under it can be reached.
async fn close_projects(driver: &TestDriver) -> Result<()> {
    driver.find_one_by(PROJECTS_CLOSE).await?.click().await?;
    driver.wait_count(PROJECTS, 0).await?;
    Ok(())
}

/// **A project is what was saved, not what is on the screen.**
///
/// The round trip that actually proves it: build a timeline, save it, take the
/// timeline apart, then open the project and require what comes back to be the
/// saved arrangement rather than the one that replaced it. The open is behind a
/// warning, and this checks the warning holds the timeline where it is until
/// somebody agrees to lose it.
#[tracing::instrument(skip_all)]
pub async fn a_saved_project_replaces_the_timeline_after_a_warning(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_REMOVE_CONFIRM: &str = "[data-test='take-remove-confirm']";
    const CONFIRM_COST: &str = "[data-test='confirm-cost']";

    import_take(driver, session).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_NONE, 1).await?;
    close_projects(driver).await?;

    save_project_as(driver, "First set").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    driver.wait_count(PROJECT_NONE, 0).await?;
    driver.snapshot("projects-saved").await?;
    let saved_name = driver.find_one_by(PROJECT_NAME).await?.text().await?;
    ensure!(
        saved_name == "First set",
        "the project row is named {saved_name:?}"
    );

    let summary = driver
        .find_one_by(PROJECT_LANES)
        .await?
        .attr("title")
        .await?;
    ensure!(
        summary.contains("1 lane") && summary.contains("1 take"),
        "the row does not say what the project holds: {summary:?}"
    );

    close_projects(driver).await?;

    // Take the timeline apart: the take goes, and a second lane arrives. Both
    // have to be undone by the open, and neither is what was saved.
    driver.find_one_by(TAKE).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-selected"), 1)
        .await?;
    menu_command(driver, EDIT_MENU, EDIT_REMOVE).await?;
    driver.wait_count(TAKE_REMOVE_CONFIRM, 1).await?;
    driver
        .find_one_by(TAKE_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(TAKE, 0).await?;
    driver.find_one_by(ADD_TRACK).await?.click().await?;
    driver.find_one_by(TRACK_PICK_NONE).await?.click().await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    open_projects(driver).await?;
    driver.find_one_by(PROJECT_OPEN).await?.click().await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;

    let cost = driver.find_one_by(CONFIRM_COST).await?.text().await?;
    ensure!(
        cost.contains("unsaved") || cost.contains("not saved"),
        "the warning does not say unsaved changes are lost: {cost:?}"
    );

    driver.snapshot("projects-open-confirm").await?;

    // The warning alone changes nothing, and backing out of it leaves the
    // window standing rather than taking it down with the warning.
    driver.wait_count(LANE_HEAD, 2).await?;
    driver.wait_count(TAKE, 0).await?;

    driver.close_menu().await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 0).await?;
    driver.wait_count(PROJECTS, 1).await?;
    driver.wait_count(LANE_HEAD, 2).await?;
    driver.wait_count(TAKE, 0).await?;

    driver.find_one_by(PROJECT_OPEN).await?.click().await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_OPEN_CONFIRM)
        .await?
        .click()
        .await?;

    // The window goes once the project is open: what it was for is done.
    driver.wait_count(PROJECTS, 0).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.snapshot("projects-opened").await?;

    // Renaming, from the row's right-click menu and in its place, reaches the
    // desk: the row comes back from the desk's own list rather than from what
    // was typed into it.
    open_projects(driver).await?;
    driver.wait_count("[data-test='project-rename']", 0).await?;
    driver
        .find_one_by(PROJECT_NAME)
        .await?
        .context_click()
        .await?;
    driver.wait_count(PROJECT_MENU_RENAME, 1).await?;
    driver.press_nth(PROJECT_MENU_RENAME, 0).await?;
    driver.wait_count(PROJECT_RENAME_FIELD, 1).await?;
    driver
        .wait_count(
            &format!("{PROJECT_CARD} [data-test='project-editor'] {PROJECT_RENAME_FIELD}"),
            1,
        )
        .await?;
    let field = driver.find_one_by(PROJECT_RENAME_FIELD).await?;
    field.clear().await?;
    field.send_keys("Second set").await?;
    driver
        .find_one_by(PROJECT_RENAME_SAVE)
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECT_RENAME_FIELD, 0).await?;
    driver
        .wait_until("the row to take the new name", async || {
            Ok(driver.find_one_by(PROJECT_NAME).await?.text().await? == "Second set")
        })
        .await?;
    driver.wait_count(PROJECT_CARD, 1).await?;

    // Removing the project leaves the timeline it put there alone.
    arm_project_remove(driver, PROJECT_CARD, 0).await?;
    driver.wait_count(PROJECT_REMOVE_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECT_CARD, 0).await?;
    driver.wait_count(PROJECT_NONE, 1).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

const PROJECT_BAR_EXPORT_FILE: &str = "[data-test='tracks-project-export-file']";
const PROJECT_BAR_IMPORT_FILE: &str = "[data-test='tracks-project-import-file']";
const PROJECTS_IMPORT: &str = "[data-test='projects-import']";
const PROJECTS_IMPORT_FILE: &str = "[data-test='projects-import-file']";
const PROJECTS_IMPORT_PROBLEM: &str = "[data-test='projects-import-problem']";

/// Export what is on the timeline from the Project menu and read the file the
/// browser saved, as JSON.
async fn export_project_file(driver: &TestDriver, name: &str) -> Result<serde_json::Value> {
    menu_command(driver, PROJECT_BAR, PROJECT_BAR_EXPORT_FILE).await?;
    let bytes = export_file(driver, name).await?;
    std::fs::remove_file(driver.downloads().join(name))?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Wait for the import's one-line refusal to say `said`.
async fn wait_import_problem(driver: &TestDriver, said: &str) -> Result<()> {
    driver
        .wait_until(
            format!("the import to be refused with {said:?}"),
            async || {
                let texts = driver.find_all_texts(PROJECTS_IMPORT_PROBLEM).await?;
                Ok(texts.iter().any(|text| text.contains(said)))
            },
        )
        .await
}

/// **A project goes out as a JSON file and comes back as a new project.**
///
/// Export from the Project menu downloads `<name>.json`, versioned and naming
/// the recording its take plays. Import from the same menu makes a second
/// project beside the first rather than writing over it, and that project,
/// opened and exported again, holds the same lanes and takes. A file that is
/// not a project file, and one from a newer version, are each refused with a
/// one-line card in the projects window, imported from its toolbar, and add
/// nothing.
#[tracing::instrument(skip_all)]
pub async fn a_project_round_trips_through_a_json_file(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    save_project_as(driver, "Live set").await?;
    wait_project_bar(driver, "Live set").await?;

    let exported = export_project_file(driver, "Live set.json").await?;
    ensure!(
        exported["format"] == "livemix-project" && exported["version"] == 1,
        "the file does not say what it is: {exported}"
    );
    ensure!(exported["name"] == "Live set", "{exported}");

    let lanes = exported["lanes"].as_array().context("lanes")?;
    ensure!(lanes.len() == 1, "{exported}");
    let takes = lanes[0]["takes"].as_array().context("takes")?;
    ensure!(takes.len() == 1, "{exported}");
    let part = &takes[0]["parts"][0];
    ensure!(
        part["recording"].is_string()
            && part["recording-name"]
                .as_str()
                .is_some_and(|name| !name.is_empty()),
        "the take does not name its recording: {part}"
    );

    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Live set.json");
    std::fs::write(&file, serde_json::to_vec(&exported)?)?;

    driver.find_one_by(PROJECT_BAR).await?.click().await?;
    driver.wait_count(PROJECT_BAR_IMPORT_FILE, 1).await?;
    driver
        .find_one_by(PROJECT_BAR_IMPORT_FILE)
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECTS, 1).await?;
    driver
        .find_one_by(PROJECTS_IMPORT_FILE)
        .await?
        .send_keys(&file.display().to_string())
        .await?;

    driver.wait_count(PROJECT_CARD, 2).await?;
    let names = driver.find_all_texts(PROJECT_NAME).await?;
    ensure!(
        names.iter().any(|n| n == "Live set") && names.iter().any(|n| n == "Live set (2)"),
        "the import did not stand beside the project it came from: {names:?}"
    );
    driver.wait_count(PROJECTS_IMPORT_PROBLEM, 0).await?;

    // The timeline and the open project are left alone.
    wait_project_bar(driver, "Live set").await?;

    let row = project_row(driver, "Live set (2)").await?;
    let summary = project_summary(driver, "Live set (2)").await?;
    ensure!(
        summary.contains("1 lane") && summary.contains("1 take"),
        "the imported project does not hold what was exported: {summary:?}"
    );

    // Refusals, from the window's own toolbar.
    let malformed = dir.path().join("notes.json");
    std::fs::write(&malformed, "these are not the lanes you are looking for")?;
    driver.find_one_by(PROJECTS_IMPORT).await?.click().await?;
    driver
        .find_one_by(PROJECTS_IMPORT_FILE)
        .await?
        .send_keys(&malformed.display().to_string())
        .await?;
    wait_import_problem(driver, "not a project file").await?;
    driver.snapshot("projects-import-refused").await?;

    let mut newer = exported.clone();
    newer["version"] = serde_json::json!(99);
    let newer_file = dir.path().join("From the future.json");
    std::fs::write(&newer_file, serde_json::to_vec(&newer)?)?;
    driver.find_one_by(PROJECTS_IMPORT).await?.click().await?;
    driver
        .find_one_by(PROJECTS_IMPORT_FILE)
        .await?
        .send_keys(&newer_file.display().to_string())
        .await?;
    wait_import_problem(driver, "newer livemix").await?;
    driver.wait_count(PROJECT_CARD, 2).await?;

    // Opened and exported again, the imported project is the same project.
    driver.press_nth(PROJECT_OPEN, row).await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_OPEN_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECTS, 0).await?;
    wait_project_bar(driver, "Live set (2)").await?;
    driver.wait_count(TAKE, 1).await?;

    let again = export_project_file(driver, "Live set (2).json").await?;
    // It plays its own copy of each recording, so only the recordings' names
    // differ.
    let without_recordings = |project: &serde_json::Value| {
        let mut lanes = project["lanes"].clone();
        for part in lanes
            .pointer_mut("/0/takes/0/parts")
            .and_then(|parts| parts.as_array_mut())
            .into_iter()
            .flatten()
        {
            if let Some(part) = part.as_object_mut() {
                part.remove("recording");
            }
        }
        lanes
    };
    ensure!(
        without_recordings(&again) == without_recordings(&exported),
        "the imported project exports differently:\n{again}\nagainst\n{exported}"
    );

    Ok(())
}

const PROJECT_PROBLEM: &str = "[data-test='project-problem']";

/// **Open is not offered while a lane is writing a take.**
///
/// The desk refuses the open outright then -- the timeline cannot be pulled
/// out from under a running recording -- so the row says so before the press
/// rather than after it. The greying has to carry the class the stylesheet
/// greys on and not only the native attribute, or the control sits there
/// looking pressable and quietly does nothing.
#[tracing::instrument(skip_all)]
pub async fn open_greys_out_while_a_lane_is_recording(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;

    save_project_as(driver, "Empty set").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;

    // Nothing is recording yet, so the press is live.
    driver
        .wait_count(&format!("{PROJECT_OPEN}.livemix-disabled"), 0)
        .await?;
    ensure!(driver.find_one_by(PROJECT_OPEN).await?.enabled().await?);
    driver.snapshot("projects-open-live").await?;

    close_projects(driver).await?;

    driver.find_one_by(TRANSPORT_RECORD).await?.click().await?;
    driver.find_one_by(TRANSPORT_PLAY).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;

    open_projects(driver).await?;

    driver
        .wait_count(&format!("{PROJECT_OPEN}.livemix-disabled"), 1)
        .await?;

    let open = driver.find_one_by(PROJECT_OPEN).await?;
    ensure!(
        !open.enabled().await?,
        "the open press is greyed but still takes a press"
    );

    let reason = open.attr("title").await?;
    ensure!(
        reason.contains("Stop recording"),
        "the greyed press does not say why it is unavailable: {reason:?}"
    );

    // The class alone is not the greying, and neither is a fade that has to
    // arrive: a row redrawn on every frame of the take being written restarts
    // an opacity transition from the top each time, which leaves a control
    // that is refused, marked and still drawn at full strength. A greyed
    // control therefore transitions no opacity at all, so no repaint can undo
    // the cue, and it is already at half strength on the first frame it is
    // refused rather than 80ms later.
    let motion = driver.computed(&open, "", "transition-property").await?;
    ensure!(
        !motion
            .split(',')
            .any(|property| property.trim() == "opacity"),
        "the greyed press still transitions its opacity, so a redraw can \
         restart the fade and leave it at full strength: {motion:?}"
    );

    let strength = driver.computed(&open, "", "opacity").await?;
    ensure!(
        strength
            .parse::<f64>()
            .is_ok_and(|strength| strength <= 0.5),
        "the greyed press is drawn at full strength: {strength:?}"
    );

    driver
        .wait_until("the greyed open press to finish fading", async || {
            let now = driver
                .computed(&driver.find_one_by(PROJECT_OPEN).await?, "", "opacity")
                .await?;

            Ok(now.parse::<f64>().is_ok_and(|now| now <= 0.5))
        })
        .await?;

    driver.snapshot("projects-open-recording").await?;

    // Stopping gives it back rather than leaving the row greyed for good. The
    // window stands over the transport, so the stop is the keyboard's.
    driver.find_one_by("body").await?.send_keys(" ").await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    driver
        .wait_count(&format!("{PROJECT_OPEN}.livemix-disabled"), 0)
        .await?;

    driver.find_one_by(PROJECT_OPEN).await?.click().await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;
    driver.close_menu().await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A project the desk will not open says so on the row that was pressed.**
///
/// A lane still writing a take refuses the whole open -- the timeline cannot
/// be pulled out from under a running recording. Before cfa7db16 the browser
/// read that refusal as an ordinary reply: the busy mark cleared, the list was
/// asked for again, and somebody who had just agreed to lose their unsaved
/// work watched nothing happen and had no way to find out why.
///
/// Open greys out while anything records, so the only way left to reach the
/// refusal is the race it stays here for: the warning is already open when a
/// lane starts writing, and the press that agrees to it arrives too late.
#[tracing::instrument(skip_all)]
pub async fn a_project_refused_mid_recording_says_so_on_its_row(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;

    save_project_as(driver, "Empty set").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    driver.wait_count(PROJECT_PROBLEM, 0).await?;

    // The warning is open before anything records, which is the only way the
    // agreeing press can still land after a lane has started writing.
    driver.find_one_by(PROJECT_OPEN).await?.click().await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;

    // The lane starts writing a take, which is what the desk refuses over. The
    // warning covers the page while it is up, so the transport is reached the
    // way a pair of hands would reach it -- arm, then roll, from the keyboard.
    let body = driver.find_one_by("body").await?;
    body.send_keys("r").await?;
    body.send_keys(" ").await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;

    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_OPEN_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(PROJECT_PROBLEM, 1).await?;
    driver.wait_count(PROJECTS, 1).await?;
    driver.snapshot("projects-open-refused").await?;

    let reason = driver
        .find_one_by(PROJECT_PROBLEM)
        .await?
        .attr("title")
        .await?;
    ensure!(
        reason.contains("Stop recording"),
        "the row does not say why the project did not open: {reason:?}"
    );

    // Nothing was taken away: the take is still being written onto the lane
    // that was recording it.
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    // And the row is not left marked busy forever: it is greyed because a lane
    // is recording, and stopping gives it back.
    driver
        .wait_count(&format!("{PROJECT_OPEN}.livemix-disabled"), 1)
        .await?;
    driver.find_one_by("body").await?.send_keys(" ").await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    driver
        .wait_count(&format!("{PROJECT_OPEN}.livemix-disabled"), 0)
        .await?;

    Ok(())
}

const PROJECT_BAR_NEW: &str = "[data-test='tracks-project-new']";
const PROJECT_NEW_CONFIRM: &str = "[data-test='tracks-project-new-confirm']";

/// **A new project clears the timeline, after a warning, and keeps the rest.**
///
/// The warning alone changes nothing. Once agreed to, the lanes go and the bar
/// says the desk is on no project, so the next Save asks for a name rather
/// than writing the empty timeline over the project that was open. That
/// project is still saved as it was, and the recording its take played stays
/// with it: the Library lists it again once that project is opened.
#[tracing::instrument(skip_all)]
pub async fn a_new_project_clears_the_timeline_after_a_warning(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const CONFIRM_COST: &str = "[data-test='confirm-cost']";
    const LIBRARY_ENTRY: &str = "toolbar-library";
    const LIBRARY_ROW: &str = "[data-test='library-row']";

    import_take(driver, session).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    save_project_as(driver, "First set").await?;
    wait_project_bar(driver, "First set").await?;

    menu_command(driver, PROJECT_BAR, PROJECT_BAR_NEW).await?;
    driver.wait_count(PROJECT_NEW_CONFIRM, 1).await?;

    let cost = driver.find_one_by(CONFIRM_COST).await?.text().await?;
    ensure!(
        cost.contains("not saved"),
        "the warning does not say unsaved changes are lost: {cost:?}"
    );

    driver.snapshot("tracks-project-new-confirm").await?;

    driver.close_menu().await?;
    driver.wait_count(PROJECT_NEW_CONFIRM, 0).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.wait_count(TAKE, 1).await?;
    wait_project_bar(driver, "First set").await?;

    menu_command(driver, PROJECT_BAR, PROJECT_BAR_NEW).await?;
    driver.wait_count(PROJECT_NEW_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_NEW_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(LANE_HEAD, 0).await?;
    driver.wait_count(TAKE, 0).await?;
    wait_project_bar(driver, "No project").await?;

    // Save has nothing to write over now, so it asks for a name.
    menu_command(driver, PROJECT_BAR, PROJECT_BAR_SAVE).await?;
    driver.wait_count(PROJECT_COPY_FIELD, 1).await?;
    driver.close_menu().await?;
    driver.wait_count(PROJECT_COPY_FIELD, 0).await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    let summary = project_summary(driver, "First set").await?;
    ensure!(
        summary.contains("1 lane") && summary.contains("1 take"),
        "the project that was open no longer holds what it was saved with: {summary:?}"
    );
    close_projects(driver).await?;

    // The recording belongs to the project that was open, so with none open
    // the Library does not list it; opening that project brings it back.
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;

    open_projects(driver).await?;
    driver.find_one_by(PROJECT_OPEN).await?.click().await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_OPEN_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECTS, 0).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A new project can keep the track layout.** The warning carries a
/// "Keep the track layout" box, off at first, and the desk remembers it, so it
/// is still ticked after a reload. Ticked, the new project keeps the lane and
/// drops its take, and the desk is on no project.
#[tracing::instrument(skip_all)]
pub async fn a_new_project_can_keep_the_track_layout(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const KEEP: &str = "[data-test='tracks-project-new-keep-layout']";
    const CONFIRM_COST: &str = "[data-test='confirm-cost']";

    import_take(driver, session).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    menu_command(driver, PROJECT_BAR, PROJECT_BAR_NEW).await?;
    driver.wait_count(PROJECT_NEW_CONFIRM, 1).await?;
    driver
        .wait_count(&format!("{KEEP}[aria-pressed='false']"), 1)
        .await?;
    driver.find_one_by(KEEP).await?.click().await?;
    driver
        .wait_count(&format!("{KEEP}[aria-pressed='true']"), 1)
        .await?;
    driver.wait_count(PROJECT_NEW_CONFIRM, 1).await?;
    let cost = driver.find_one_by(CONFIRM_COST).await?.text().await?;
    ensure!(
        cost.contains("keeps the tracks"),
        "the warning does not say the tracks are kept: {cost:?}"
    );
    driver.snapshot("tracks-project-new-keep-layout").await?;
    driver.close_menu().await?;
    driver.wait_count(PROJECT_NEW_CONFIRM, 0).await?;

    driver.reload().await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.wait_count(TAKE, 1).await?;

    menu_command(driver, PROJECT_BAR, PROJECT_BAR_NEW).await?;
    driver.wait_count(PROJECT_NEW_CONFIRM, 1).await?;
    driver
        .wait_count(&format!("{KEEP}[aria-pressed='true']"), 1)
        .await?;
    driver
        .find_one_by(PROJECT_NEW_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(TAKE, 0).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    wait_project_bar(driver, "No project").await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **Projects are filed in folders the way recordings are**, by carrying one
/// onto a folder, and the filing is the desk's rather than the window's: it is
/// still there when the window is opened again. Carrying one onto the top
/// folder, /, takes it back out. A folder made here holds nothing until
/// something is filed in it; renaming it moves what is filed along, and only
/// an empty one can be removed, after asking.
#[tracing::instrument(skip_all)]
pub async fn projects_are_filed_in_folders(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    const NEW_FOLDER: &str = "[data-test='projects-new-folder-action']";
    const NEW_FOLDER_FIELD: &str = "[data-test='projects-new-folder']";
    const CREATE_FOLDER: &str = "[data-test='projects-create-folder']";
    const FOLDER_ITEM: &str = "[data-test='projects-folder-item']";
    const FOLDER_MENU: &str = "[data-test='projects-select-folder']";
    const RENAME_FOLDER: &str = "[data-test='projects-rename-folder']";
    const FOLDER_NAME: &str = "[data-test='projects-folder-name']";
    const REMOVE_FOLDER: &str = "[data-test='projects-remove-folder']";

    one_lane(driver).await?;
    save_project_as(driver, "Early set").await?;
    save_project_as(driver, "Late set").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 2).await?;
    driver.wait_count(FOLDER_ITEM, 1).await?;
    driver.wait_count("[data-test='project-folder']", 0).await?;

    // New folder is a glyph that still says what it is to a screen reader.
    let new_folder = driver.find_one_by(NEW_FOLDER).await?;
    ensure!(
        new_folder.text().await?.trim().is_empty(),
        "New folder still carries words"
    );
    ensure!(
        new_folder.attr("aria-label").await? == "New folder",
        "New folder has no accessible name"
    );

    new_folder.click().await?;
    driver.wait_count(NEW_FOLDER_FIELD, 1).await?;
    driver
        .find_one_by(NEW_FOLDER_FIELD)
        .await?
        .send_keys("Gigs")
        .await?;
    driver.find_one_by(CREATE_FOLDER).await?.click().await?;
    driver.wait_count(FOLDER_ITEM, 2).await?;
    driver
        .wait_count(&format!("[data-folder='Gigs'] {PROJECT_CARD}"), 0)
        .await?;

    driver.wait_count("[data-test='projects-select-unfiled'][aria-expanded='true'] > icon[name='folder-open']", 1).await?;
    driver
        .wait_count(
            "[data-test='projects-select-folder'][aria-expanded='false'] > icon[name='folder']",
            1,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='projects-folder-item'] .livemix-folder-toggle > icon[name^='chevron-']",
            0,
        )
        .await?;
    ensure!(
        !driver
            .find_one_by("[data-folder=''] > .livemix-folder-heading")
            .await?
            .visible()
            .await?,
        "the list draws a row for the folder on screen rather than starting with what is in it"
    );
    ensure!(
        driver
            .find_one_by("[data-folder='Gigs'] > .livemix-folder-heading")
            .await?
            .visible()
            .await?,
        "a folder inside the one on screen has no row"
    );
    let root = driver
        .find_one_by(&format!("{PROJECTS}.livemix-projects-panel"))
        .await?;
    for width in [704, 320] {
        driver
            .set_style(&root, "max-width", &format!("{width}px"))
            .await?;
        driver
            .snapshot(&format!("projects-folder-glyphs-{width}"))
            .await?;
    }
    driver.set_style(&root, "max-width", "none").await?;
    for (remaining, name) in [(1, "Early set"), (0, "Late set")] {
        let row = project_row(driver, name).await?;
        let project = driver.find_nth(PROJECT_NAME, row).await?;
        let gigs = driver.find_one_by("[data-folder='Gigs']").await?;
        driver.drag_onto(&project, &gigs).await?;
        driver
            .wait_count(&format!("[data-folder=''] {PROJECT_CARD}"), remaining)
            .await?;
    }

    driver
        .press_key_on(
            "[data-folder='Gigs'] [data-test='projects-select-folder']",
            "ArrowRight",
        )
        .await?;
    driver
        .wait_count(
            "[data-test='projects-select-folder'][aria-expanded='true'] > icon[name='folder-open']",
            1,
        )
        .await?;
    driver.wait_count(PROJECT_CARD, 2).await?;
    let row = project_row(driver, "Late set").await?;
    let project = driver.find_nth(PROJECT_NAME, row).await?;
    project.context_click().await?;
    driver
        .find_one_by("[data-test='project-move-to'][data-choice='']")
        .await?
        .click()
        .await?;

    driver.wait_texts(PROJECT_NAME, ["Early set"]).await?;
    driver.press_nth("[data-test='projects-parent']", 0).await?;
    driver.wait_texts(PROJECT_NAME, ["Late set"]).await?;

    // Escape puts the window away, and opening it again asks the desk, which
    // is what says the filing was kept. It reaches the window although the
    // folder field that last held the hand is gone: the hand went back to
    // the window with it.
    close_projects(driver).await?;
    open_projects(driver).await?;
    driver.wait_texts(PROJECT_NAME, ["Late set"]).await?;

    driver
        .context_press_nth(
            "[data-folder='Gigs'] [data-test='projects-select-folder']",
            0,
        )
        .await?;
    driver.press_nth(RENAME_FOLDER, 0).await?;
    driver
        .wait_count(&format!("[data-folder='Gigs'] {FOLDER_NAME}"), 1)
        .await?;
    let field = driver.find_one_by(FOLDER_NAME).await?;
    field.clear().await?;
    field.send_keys("Tours").await?;
    driver.press_key(Key::Enter).await?;
    driver.wait_texts(PROJECT_NAME, ["Late set"]).await?;
    driver.wait_count("[data-folder='Gigs']", 0).await?;

    driver
        .context_press_nth(
            "[data-folder='Tours'] [data-test='projects-select-folder']",
            0,
        )
        .await?;
    driver
        .wait_count(&format!("{REMOVE_FOLDER}[aria-disabled='true']"), 1)
        .await?;
    driver.close_menu().await?;
    driver.wait_count(PROJECTS, 1).await?;

    driver.find_one_by(NEW_FOLDER).await?.click().await?;
    driver
        .find_one_by(NEW_FOLDER_FIELD)
        .await?
        .send_keys("Spare")
        .await?;
    driver.find_one_by(CREATE_FOLDER).await?.click().await?;
    driver.wait_count(FOLDER_ITEM, 3).await?;
    driver
        .context_press_nth(&format!("[data-folder='Spare'] {FOLDER_MENU}"), 0)
        .await?;
    driver.press_nth(REMOVE_FOLDER, 0).await?;
    driver.wait_count(FOLDER_ITEM, 3).await?;
    driver
        .press_nth("[data-test='projects-remove-folder-confirm']", 0)
        .await?;
    driver.wait_count(FOLDER_ITEM, 2).await?;
    driver.wait_count("[data-folder='Spare']", 0).await?;

    close_projects(driver).await?;
    open_projects(driver).await?;
    driver.wait_count(FOLDER_ITEM, 2).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A project's name has first claim on its row**, and its columns keep
/// their own room after it. At the width a window docks at, a name of
/// ordinary length shows whole beside when it was saved and its lanes, and a
/// name too long for the row is cut short itself but still takes more of the
/// row than either column. See `E2E_SHOTS`.
#[tracing::instrument(skip_all)]
pub async fn project_names_come_before_their_columns_when_narrow(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SHORT: &str = "Early set";
    const LONG: &str = "Saturday evening at the harbour stage with the full horn section";

    one_lane(driver).await?;
    save_project_as(driver, SHORT).await?;
    save_project_as(driver, LONG).await?;
    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 2).await?;

    let panel = driver
        .find_one_by(&format!("{PROJECTS}.livemix-projects-panel"))
        .await?;

    for (width, narrow) in [(704, false), (320, true)] {
        driver
            .set_style(&panel, "width", &format!("{width}px"))
            .await?;
        driver.snapshot(&format!("project-names-{width}")).await?;

        let row = project_row(driver, SHORT).await?;
        let name = TextSpan::measure(&driver.find_nth(PROJECT_NAME, row).await?).await?;
        ensure!(
            name.shown >= name.whole,
            "at {width}px {SHORT:?} shows {}px of its {}px",
            name.shown,
            name.whole
        );

        for column in [PROJECT_MODIFIED, PROJECT_LANES] {
            let cell = TextSpan::measure(&driver.find_nth(column, row).await?).await?;
            ensure!(
                cell.left >= name.right,
                "at {width}px {column} starts at {} inside the name ending at {}",
                cell.left,
                name.right
            );
            ensure!(
                cell.shown >= cell.whole,
                "at {width}px {column} of {SHORT:?} shows {}px of its {}px",
                cell.shown,
                cell.whole
            );
        }

        let row = project_row(driver, LONG).await?;
        let name = TextSpan::measure(&driver.find_nth(PROJECT_NAME, row).await?).await?;
        let modified = TextSpan::measure(&driver.find_nth(PROJECT_MODIFIED, row).await?).await?;
        ensure!(
            name.shown > modified.shown,
            "at {width}px the long name has {}px beside a date of {}px",
            name.shown,
            modified.shown
        );
        ensure!(
            !narrow || name.shown < name.whole,
            "at {width}px the long name shows its whole {}px rather than being cut short",
            name.whole
        );
    }

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **The path above the projects keeps its crumbs when narrow**, and the
/// search beside it gives way first. At the width a window docks at, the top
/// folder, /, shows whole, and a folder name too long for what is left is cut
/// short rather than squeezed out of sight. See `E2E_SHOTS`.
#[tracing::instrument(skip_all)]
pub async fn the_project_path_keeps_its_crumbs_when_narrow(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const FOLDER: &str = "Saturday evening at the harbour stage";
    const PATH: &str = "[data-test='projects-path']";
    const PATH_PART: &str = "[data-test='projects-path-part']";

    one_lane(driver).await?;
    save_project_as(driver, "Early set").await?;
    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;

    driver
        .find_one_by("[data-test='projects-new-folder-action']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='projects-new-folder']")
        .await?
        .send_keys(FOLDER)
        .await?;
    driver
        .find_one_by("[data-test='projects-create-folder']")
        .await?
        .click()
        .await?;

    let folder = format!("[data-folder='{FOLDER}']");
    driver.wait_count(&folder, 1).await?;
    let project = driver.find_nth(PROJECT_NAME, 0).await?;
    let target = driver.find_one_by(&folder).await?;
    driver.drag_onto(&project, &target).await?;
    driver
        .wait_count(&format!("[data-folder=''] {PROJECT_CARD}"), 0)
        .await?;
    driver
        .press_key_on(
            &format!("{folder} [data-test='projects-select-folder']"),
            "ArrowRight",
        )
        .await?;
    driver.wait_count(PATH_PART, 2).await?;

    let panel = driver
        .find_one_by(&format!("{PROJECTS}.livemix-projects-panel"))
        .await?;

    driver.set_style(&panel, "width", "704px").await?;
    driver.snapshot("project-path-704").await?;
    driver.set_style(&panel, "width", "320px").await?;
    driver.snapshot("project-path-320").await?;

    let path = driver.find_one_by(PATH).await?.rect().await?;
    let parts = driver.find_all(By::Css(PATH_PART)).await?;

    let root = TextSpan::measure(&parts[0]).await?;
    ensure!(
        root.left >= path.x && root.right <= path.x + path.width + 0.5,
        "at 320px the root crumb stands at {}..{} in a path showing {}..{}",
        root.left,
        root.right,
        path.x,
        path.x + path.width
    );

    let leaf = TextSpan::measure(&parts[1]).await?;
    ensure!(
        leaf.shown < leaf.whole && leaf.shown >= 24.0 && leaf.right <= path.x + path.width + 0.5,
        "at 320px the folder crumb shows {}px of its {}px, ending at {} in a path ending at {}",
        leaf.shown,
        leaf.whole,
        leaf.right,
        path.x + path.width
    );

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// Where a line of text sits and how much of it shows.
struct TextSpan {
    left: f64,
    right: f64,
    shown: f64,
    whole: f64,
}

impl TextSpan {
    async fn measure(element: &e2e::TestElement) -> Result<Self> {
        let rect = element.rect().await?;

        Ok(Self {
            left: rect.x,
            right: rect.x + rect.width,
            shown: element.prop("clientWidth").await?.parse()?,
            whole: element.prop("scrollWidth").await?.parse()?,
        })
    }
}

/// **Projects explorer navigation, folder finding, and current-folder
/// selection belong to the session.** A peer sees the folder and finder that
/// were committed here, selection alone redraws it, and a fresh session does
/// not inherit any of those answers.
#[tracing::instrument(skip_all)]
pub async fn projects_explorer_state_reaches_other_clients(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const FOLDER_SEARCH: &str = "[data-test='projects-folder-search']";
    const FOLDER_MATCH: &str = "[data-test='projects-folder-match']";
    const CONTENT_MATCH: &str = "[data-test='projects-content-match']";
    const PATH_PART: &str = "[data-test='projects-path-part']";
    const SELECTED: &str = "[data-test='project'][aria-selected='true']";

    one_lane(driver).await?;
    save_project_as(driver, "Session one").await?;
    save_project_as(driver, "Session two").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 2).await?;
    driver
        .find_one_by("[data-test='projects-new-folder-action']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='projects-new-folder']")
        .await?
        .send_keys("Session")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver.wait_count("[data-folder='Session']", 1).await?;
    driver.press_key_with_ctrl(PROJECT_CARD, "a").await?;
    driver.wait_count(SELECTED, 2).await?;
    let project = driver.find_first(PROJECT_NAME).await?;
    let folder = driver.find_one_by("[data-folder='Session']").await?;
    driver.drag_onto(&project, &folder).await?;
    driver.wait_count(PROJECT_CARD, 0).await?;
    driver
        .press_nth(
            "[data-folder='Session'] [data-test='projects-select-folder']",
            0,
        )
        .await?;
    driver.wait_count(PROJECT_CARD, 2).await?;
    driver.wait_count(SELECTED, 0).await?;
    driver.press_nth("[data-test='projects-parent']", 0).await?;
    driver.wait_texts(PATH_PART, ["/"]).await?;
    driver
        .find_one_by(FOLDER_SEARCH)
        .await?
        .send_keys("Session")
        .await?;
    driver.wait_count(FOLDER_MATCH, 1).await?;
    driver.wait_count(CONTENT_MATCH, 2).await?;
    driver.find_first(CONTENT_MATCH).await?.click().await?;
    driver.wait_texts(PATH_PART, ["/", "Session"]).await?;
    driver.wait_count(SELECTED, 1).await?;
    driver.press_key_on(PROJECT_CARD, "Escape").await?;
    driver.wait_count(SELECTED, 0).await?;
    driver.reload().await?;
    driver.wait_window("tracks").await?;
    open_projects(driver).await?;
    driver
        .wait_until("the projects finder after reload", async || {
            Ok(driver.find_all(By::Css(FOLDER_SEARCH)).await?.len() == 1)
        })
        .await?;
    driver
        .wait_until("the persisted projects folder finder", async || {
            Ok(driver
                .find_one_by(FOLDER_SEARCH)
                .await?
                .prop("value")
                .await?
                == "Session")
        })
        .await?;

    driver
        .in_new_tab("tracks", async || {
            open_projects(driver).await?;
            driver.wait_texts(PATH_PART, ["/", "Session"]).await?;
            driver
                .wait_until("the session projects folder finder", async || {
                    Ok(driver
                        .find_one_by(FOLDER_SEARCH)
                        .await?
                        .prop("value")
                        .await?
                        == "Session")
                })
                .await?;
            driver.wait_count(PROJECT_CARD, 2).await?;
            driver.wait_count(SELECTED, 0).await?;
            driver.press_key_with_ctrl(PROJECT_CARD, "a").await?;
            driver.wait_count(SELECTED, 2).await?;
            Ok(())
        })
        .await?;
    driver.wait_count(SELECTED, 2).await?;
    close_projects(driver).await?;
    driver
        .find_one_by("[data-test='session-select']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='session-add']")
        .await?
        .click()
        .await?;
    driver.wait_count("[data-window='session']", 1).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_window("tracks").await?;
    open_projects(driver).await?;
    driver.wait_texts(PATH_PART, ["/"]).await?;
    assert_eq!(
        driver
            .find_one_by(FOLDER_SEARCH)
            .await?
            .prop("value")
            .await?,
        ""
    );
    driver.wait_count(SELECTED, 0).await?;
    Ok(())
}

/// **A project folder with nothing in it is the desk's, not the window's.**
///
/// The folder is made in one window and looked for in a second one, then
/// after the window is put away and opened again -- the two ways a folder
/// that lived only in the window that made it used to disappear. Filing the
/// one project in and straight back out leaves the folder where it is:
/// somebody who empties a folder has not asked for it to go. Removing it is
/// the only thing that does, and that is kept too.
#[tracing::instrument(skip_all)]
pub async fn an_empty_project_folder_is_kept_by_the_desk(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NEW_FOLDER: &str = "[data-test='projects-new-folder-action']";
    const NEW_FOLDER_FIELD: &str = "[data-test='projects-new-folder']";
    const CREATE_FOLDER: &str = "[data-test='projects-create-folder']";
    const FOLDER_ITEM: &str = "[data-test='projects-folder-item']";
    const FOLDER_MENU: &str = "[data-test='projects-select-folder']";
    const REMOVE_FOLDER: &str = "[data-test='projects-remove-folder']";
    const SPARE: &str = "[data-folder='Spare']";

    one_lane(driver).await?;
    save_project_as(driver, "Early set").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    driver.wait_count(FOLDER_ITEM, 1).await?;

    driver.find_one_by(NEW_FOLDER).await?.click().await?;
    driver
        .find_one_by(NEW_FOLDER_FIELD)
        .await?
        .send_keys("Spare")
        .await?;
    driver.find_one_by(CREATE_FOLDER).await?.click().await?;
    driver.wait_count(SPARE, 1).await?;

    driver
        .in_new_tab("tracks", async || {
            open_projects(driver).await?;
            driver.wait_count(SPARE, 1).await?;
            close_projects(driver).await?;
            Ok(())
        })
        .await?;

    close_projects(driver).await?;
    open_projects(driver).await?;
    driver.wait_count(SPARE, 1).await?;

    // In and straight back out: the folder is empty again and still there.
    let row = project_row(driver, "Early set").await?;
    let project = driver.find_nth(PROJECT_NAME, row).await?;
    let spare = driver.find_one_by(SPARE).await?;
    driver.drag_onto(&project, &spare).await?;
    driver.wait_count(PROJECT_CARD, 0).await?;

    // Open the destination to see what was filed there.  Moving back to the
    // root happens through the file menu because the root is a parent
    // location, not a simultaneously expanded drop target.
    driver
        .press_nth(
            "[data-folder='Spare'] [data-test='projects-select-folder']",
            0,
        )
        .await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    let row = project_row(driver, "Early set").await?;
    let project = driver.find_nth(PROJECT_NAME, row).await?;
    project.context_click().await?;
    driver
        .find_one_by("[data-test='project-move-to'][data-choice='']")
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECT_CARD, 0).await?;
    driver.press_nth("[data-test='projects-parent']", 0).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    driver.wait_count(SPARE, 1).await?;

    close_projects(driver).await?;
    open_projects(driver).await?;
    driver.wait_count(SPARE, 1).await?;

    driver
        .context_press_nth(&format!("{SPARE} {FOLDER_MENU}"), 0)
        .await?;
    driver.press_nth(REMOVE_FOLDER, 0).await?;
    driver
        .press_nth("[data-test='projects-remove-folder-confirm']", 0)
        .await?;
    driver.wait_count(SPARE, 0).await?;

    close_projects(driver).await?;
    open_projects(driver).await?;
    driver.wait_count(FOLDER_ITEM, 1).await?;
    driver.wait_count(SPARE, 0).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **The first Projects folder is made from an otherwise empty list.** The
/// header action must reveal its editor even though there is no existing
/// folder row to carry it.
#[tracing::instrument(skip_all)]
pub async fn an_empty_projects_list_creates_its_first_folder(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NEW_FOLDER: &str = "[data-test='projects-new-folder-action']";
    const NEW_FOLDER_FIELD: &str = "[data-test='projects-new-folder']";
    const CREATE_FOLDER: &str = "[data-test='projects-create-folder']";
    const FIRST_FOLDER: &str = "[data-folder='First folder']";

    one_lane(driver).await?;
    open_projects(driver).await?;
    driver.wait_count(PROJECT_NONE, 1).await?;
    driver.find_one_by(NEW_FOLDER).await?.click().await?;
    driver
        .find_one_by(NEW_FOLDER_FIELD)
        .await?
        .send_keys("First folder")
        .await?;
    driver.find_one_by(CREATE_FOLDER).await?.click().await?;
    driver.wait_count(FIRST_FOLDER, 1).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A project folder is made inside the current project folder**, from that
/// folder's own heading.  The explorer then stays in the parent so its child
/// is visible there.
///
/// The stored name is still the whole path, `Gigs/Winter`, because that is
/// what a project is filed under and what the desk reads its nesting from.
/// Only the current folder's children are drawn, under the last part of the
/// stored path.
///
/// Renaming the inner one is where a name and a path come apart: the field
/// holds `Winter` alone, so what it saves has to go back under `Gigs` rather
/// than become a folder of its own at the top.
#[tracing::instrument(skip_all)]
pub async fn a_project_folder_is_made_inside_a_project_folder(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NEW_FOLDER: &str = "[data-test='projects-new-folder-action']";
    const NEW_FOLDER_FIELD: &str = "[data-test='projects-new-folder']";
    const CREATE_FOLDER: &str = "[data-test='projects-create-folder']";
    const FOLDER_ITEM: &str = "[data-test='projects-folder-item']";
    const FOLDER_MENU: &str = "[data-test='projects-select-folder']";
    const RENAME_FOLDER: &str = "[data-test='projects-rename-folder']";
    const FOLDER_NAME: &str = "[data-test='projects-folder-name']";
    const GIGS: &str = "[data-folder='Gigs']";
    const WINTER: &str = "[data-folder='Gigs/Winter']";
    const SPRING: &str = "[data-folder='Gigs/Spring']";

    let winter_label = format!("{WINTER} > .livemix-folder-heading .livemix-folder-label");

    one_lane(driver).await?;
    save_project_as(driver, "Early set").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    driver.wait_count(FOLDER_ITEM, 1).await?;

    driver.find_one_by(NEW_FOLDER).await?.click().await?;
    driver
        .find_one_by(NEW_FOLDER_FIELD)
        .await?
        .send_keys("Gigs")
        .await?;
    driver.find_one_by(CREATE_FOLDER).await?.click().await?;
    driver.wait_count(GIGS, 1).await?;

    // The window's new folder press makes one in the folder on screen, so
    // open Gigs first.
    driver
        .press_nth(
            "[data-folder='Gigs'] [data-test='projects-select-folder']",
            0,
        )
        .await?;
    driver.wait_count(GIGS, 1).await?;
    driver.find_one_by(NEW_FOLDER).await?.click().await?;
    driver.wait_count(NEW_FOLDER_FIELD, 1).await?;
    driver
        .find_one_by(NEW_FOLDER_FIELD)
        .await?
        .send_keys("Winter")
        .await?;
    driver.find_one_by(CREATE_FOLDER).await?.click().await?;

    // One name was typed and the whole path was stored: nothing called
    // Winter stands at the top.
    driver.wait_count(WINTER, 1).await?;
    driver.wait_count("[data-folder='Winter']", 0).await?;

    // The explorer remains in Gigs and presents its child by leaf name.
    driver.wait_texts(&winter_label, ["Winter"]).await?;

    // The desk's, like any other folder: still there in Gigs when the window
    // is opened again.
    close_projects(driver).await?;
    open_projects(driver).await?;
    driver.wait_count(WINTER, 1).await?;

    driver
        .context_press_nth(&format!("{WINTER} {FOLDER_MENU}"), 0)
        .await?;
    driver.press_nth(RENAME_FOLDER, 0).await?;
    driver
        .wait_count(&format!("{WINTER} {FOLDER_NAME}"), 1)
        .await?;

    let field = driver.find_one_by(FOLDER_NAME).await?;
    ensure!(
        field.value().await? == "Winter",
        "the rename field holds the path rather than the folder's own name"
    );

    field.clear().await?;
    field.send_keys("Spring").await?;
    driver.press_key(Key::Enter).await?;
    driver.wait_count(SPRING, 1).await?;
    driver.wait_count("[data-folder='Spring']", 0).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **The projects window answers the keyboard the way a file manager
/// does.** The arrow keys walk projects, Right enters a folder, and Left goes
/// to its parent without changing the root's contents. F2 renames in place
/// and leaves the hand on the project, the menu key's Move to files it,
/// Delete asks before deleting and Enter asks before opening.
#[tracing::instrument(skip_all)]
pub async fn projects_answer_the_keyboard_like_a_file_manager(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const FOLDER: &str = "projects-select-folder";

    one_lane(driver).await?;
    save_project_as(driver, "Early set").await?;
    save_project_as(driver, "Late set").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 2).await?;
    driver
        .find_one_by("[data-test='projects-new-folder-action']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='projects-new-folder']")
        .await?
        .send_keys("Gigs")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_count("[data-test='projects-folder-item']", 2)
        .await?;

    let ids = driver
        .find_all_attrs(PROJECT_CARD, "data-project-id")
        .await?;
    ensure!(ids.len() == 2, "two projects to walk: {ids:?}");
    let row = |id: &str| format!("[data-project-id='{id}']");

    let focused = async |attr: &str, expected: &str| -> Result<()> {
        driver
            .wait_until(
                format_args!("{attr} {expected} to have the keyboard"),
                async || Ok(driver.focused_attr(attr).await?.as_deref() == Some(expected)),
            )
            .await
    };

    driver.find_one_by(&row(&ids[0])).await?.focus().await?;
    driver.press_key(Key::Down).await?;
    focused("data-project-id", &ids[1]).await?;

    // Root is a location, never a collapsible tree node.  Right enters Gigs,
    // which is empty, so the hand lands on the up press; Left comes back to
    // root onto Gigs and keeps both root projects visible.
    let gigs_toggle = "[data-folder='Gigs'] [data-test='projects-select-folder']";
    driver.find_one_by(gigs_toggle).await?.focus().await?;
    focused("data-test", FOLDER).await?;
    driver.press_key(Key::Right).await?;
    driver.wait_count(PROJECT_CARD, 0).await?;
    focused("data-test", "projects-parent").await?;
    driver
        .find_one_by(&format!("{PROJECTS} .livemix-dialog-content"))
        .await?
        .focus()
        .await?;
    driver.press_key(Key::Left).await?;
    driver.wait_count(PROJECT_CARD, 2).await?;
    focused("data-test", FOLDER).await?;

    // F2 renames where the name is, and the hand comes back to the project.
    driver.find_one_by(&row(&ids[0])).await?.focus().await?;
    driver.press_key(Key::F2).await?;
    driver.wait_count(PROJECT_RENAME_FIELD, 1).await?;
    let field = driver.find_one_by(PROJECT_RENAME_FIELD).await?;
    field.clear().await?;
    field.send_keys("Opener").await?;
    driver.press_key(Key::Enter).await?;
    driver.wait_count(PROJECT_RENAME_FIELD, 0).await?;
    driver
        .wait_texts(&format!("{} {PROJECT_NAME}", row(&ids[0])), ["Opener"])
        .await?;
    focused("data-project-id", &ids[0]).await?;

    // The menu key's Move to files it without a pointer.
    driver.press_key_on(&row(&ids[0]), "ContextMenu").await?;
    let gigs = "[data-test='project-move-to'][data-choice='Gigs']";
    driver.wait_count(gigs, 1).await?;
    driver
        .wait_count("[data-test='project-move-to'][data-choice='']", 0)
        .await?;
    driver.find_one_by(gigs).await?.focus().await?;
    driver.press_key(Key::Enter).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    driver
        .wait_texts("[data-folder='Gigs'] .livemix-folder-count", ["1"])
        .await?;
    driver.find_one_by(gigs_toggle).await?.click().await?;
    driver.wait_texts(PROJECT_NAME, ["Opener"]).await?;
    focused("data-project-id", &ids[0]).await?;

    // Left from a row goes up onto the folder it was in, and Right goes back
    // in onto the first row.
    driver.press_key(Key::Left).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    driver.wait_count(&row(&ids[1]), 1).await?;
    focused("data-test", FOLDER).await?;
    driver.press_key(Key::Right).await?;
    driver.wait_texts(PROJECT_NAME, ["Opener"]).await?;
    focused("data-project-id", &ids[0]).await?;

    // Delete and Enter ask the same questions the row's own buttons do.
    driver.find_one_by(&row(&ids[0])).await?.focus().await?;
    driver.press_key(Key::Delete).await?;
    driver.wait_count(PROJECT_REMOVE_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_REMOVE_CONFIRM)
        .await?
        .focus()
        .await?;
    focused("data-test", "project-remove-confirm").await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(PROJECT_REMOVE_CONFIRM, 0).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    focused("data-project-id", &ids[0]).await?;

    driver.press_key(Key::Enter).await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_OPEN_CONFIRM)
        .await?
        .focus()
        .await?;
    focused("data-test", "project-open-confirm").await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 0).await?;
    driver.wait_count(PROJECTS, 1).await?;
    focused("data-project-id", &ids[0]).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **Several projects are picked and acted on at once**, the way a file
/// manager does it: a click picks one, Shift with a click or an arrow picks a
/// run, Ctrl with a click adds or takes one away, Ctrl+A picks all and Escape
/// lets go without closing the window. Carrying, Move to and Delete then act
/// on the whole selection, and Delete asks once, naming how many.
#[tracing::instrument(skip_all)]
pub async fn several_projects_are_selected_and_acted_on_together(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SELECTED: &str = "[data-test='project'][aria-selected='true']";

    one_lane(driver).await?;

    for name in ["First", "Second", "Third"] {
        save_project_as(driver, name).await?;
    }

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 3).await?;
    driver
        .wait_count("[data-test='projects-selection']", 0)
        .await?;
    driver
        .find_one_by("[data-test='projects-new-folder-action']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='projects-new-folder']")
        .await?
        .send_keys("Gigs")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_count("[data-test='projects-folder-item']", 2)
        .await?;

    let ids = driver
        .find_all_attrs(PROJECT_CARD, "data-project-id")
        .await?;
    let row = |n: usize| format!("[data-project-id='{}']", ids[n]);
    let summary = |n: usize| format!("{} {PROJECT_LANES}", row(n));

    driver.find_one_by(&summary(0)).await?.click().await?;
    driver.wait_count(SELECTED, 1).await?;
    driver
        .wait_count("[data-test='project'] .livemix-selection-mark", 0)
        .await?;
    driver.find_one_by(&summary(2)).await?.shift_click().await?;
    driver.wait_count(SELECTED, 3).await?;
    driver
        .wait_count(
            "[data-test='project'] .livemix-selection-mark.livemix-checked",
            3,
        )
        .await?;
    driver
        .find_one_by(&summary(1))
        .await?
        .extend_click()
        .await?;
    driver.wait_count(SELECTED, 2).await?;
    driver
        .wait_count(
            "[data-test='project'] .livemix-selection-mark:not(.livemix-checked)",
            1,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='project'] .livemix-selection-mark.livemix-checked",
            2,
        )
        .await?;
    driver
        .wait_count(&format!("{}[aria-selected='false']", row(1)), 1)
        .await?;

    driver
        .wait_texts("[data-test='projects-selection-count']", ["2 selected"])
        .await?;
    driver
        .wait_texts(
            "[data-test='projects-delete-selected']",
            ["Delete selected"],
        )
        .await?;
    let panel = driver.find_one_by(".livemix-projects-panel").await?;
    for (width, shot) in [
        ("704px", "projects-batch-actions-wide"),
        ("320px", "projects-batch-actions-narrow"),
    ] {
        driver.set_style(&panel, "width", width).await?;
        let button = driver
            .find_one_by("[data-test='projects-delete-selected']")
            .await?
            .rect()
            .await?;
        let label = driver
            .find_one_by("[data-test='projects-delete-selected'] .sockel-button-label")
            .await?
            .rect()
            .await?;
        let bar = driver
            .find_one_by("[data-test='projects-selection']")
            .await?
            .rect()
            .await?;
        ensure!(
            label.x >= button.x && label.x + label.width <= button.x + button.width,
            "delete label is clipped"
        );
        ensure!(
            button.x >= bar.x && button.x + button.width <= bar.x + bar.width,
            "delete action escapes selection bar"
        );
        driver.snapshot(shot).await?;
    }
    driver.set_style(&panel, "width", "").await?;

    driver
        .press_nth(&format!("{} {PROJECT_OPEN}", row(0)), 0)
        .await?;
    driver
        .wait_texts(".livemix-menu-prompt", ["Open Third?"])
        .await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 0).await?;
    driver.wait_count(SELECTED, 2).await?;

    arm_project_remove(driver, &row(1), 0).await?;
    driver
        .wait_texts(".livemix-menu-prompt", ["Delete Second?"])
        .await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(PROJECT_REMOVE_CONFIRM, 0).await?;
    driver.wait_count(SELECTED, 2).await?;
    driver.wait_count(PROJECT_CARD, 3).await?;

    // Escape lets go of the selection, and only a second one closes.
    driver.press_key(Key::Escape).await?;
    driver.wait_count(SELECTED, 0).await?;
    driver
        .wait_count("[data-test='project'] .livemix-selection-mark", 0)
        .await?;
    driver.wait_count(PROJECTS, 1).await?;

    driver.press_key_with_ctrl(&row(0), "a").await?;
    driver.wait_count(SELECTED, 3).await?;
    driver
        .wait_count(
            "[data-test='project'] .livemix-selection-mark.livemix-checked",
            3,
        )
        .await?;

    // Carrying one of them carries all three.
    let project = driver
        .find_one_by(&format!("{} {PROJECT_NAME}", row(0)))
        .await?;
    let gigs = driver.find_one_by("[data-folder='Gigs']").await?;
    driver.drag_onto(&project, &gigs).await?;
    driver.wait_count(PROJECT_CARD, 0).await?;
    driver
        .press_nth(
            "[data-folder='Gigs'] [data-test='projects-select-folder']",
            0,
        )
        .await?;
    driver.wait_count(PROJECT_CARD, 3).await?;

    // Shift and an arrow pick a run; Move to moves the run.
    driver.find_one_by(&summary(0)).await?.click().await?;
    driver.wait_count(SELECTED, 1).await?;
    driver
        .wait_count("[data-test='project'] .livemix-selection-mark", 0)
        .await?;
    driver.press_key_with_shift(&row(0), "ArrowDown").await?;
    driver.wait_count(SELECTED, 2).await?;
    driver
        .wait_count(
            "[data-test='project'] .livemix-selection-mark.livemix-checked",
            2,
        )
        .await?;
    driver.press_key_on(&row(0), "ContextMenu").await?;
    driver
        .wait_texts(".livemix-menu-prompt", ["2 selected"])
        .await?;
    let top = "[data-test='project-move-to'][data-choice='']";
    driver.wait_count(top, 1).await?;
    driver.find_one_by(top).await?.click().await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    driver.press_nth("[data-test='projects-parent']", 0).await?;
    driver.wait_count(PROJECT_CARD, 2).await?;

    // The moved pair are now the root's current-folder selection.
    driver.find_one_by(&summary(0)).await?.click().await?;
    driver.wait_count(SELECTED, 1).await?;
    driver
        .wait_count("[data-test='project'] .livemix-selection-mark", 0)
        .await?;
    driver.press_key_with_shift(&row(0), "ArrowDown").await?;
    driver.wait_count(SELECTED, 2).await?;
    driver
        .wait_count(
            "[data-test='project'] .livemix-selection-mark.livemix-checked",
            2,
        )
        .await?;

    driver
        .find_one_by("[data-test='projects-delete-selected']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(PROJECT_REMOVE_CONFIRM, 1).await?;
    driver
        .wait_texts(".livemix-menu-prompt", ["Delete 2 projects?"])
        .await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(PROJECT_REMOVE_CONFIRM, 0).await?;
    driver.wait_count(SELECTED, 2).await?;
    ensure!(driver.focused_test().await?.as_deref() == Some("projects-delete-selected"));

    driver
        .find_one_by("[data-test='projects-delete-selected']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(PROJECT_REMOVE_CONFIRM, 1).await?;
    driver
        .wait_texts(".livemix-menu-prompt", ["Delete 2 projects?"])
        .await?;
    driver
        .find_one_by(PROJECT_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECT_CARD, 0).await?;
    driver
        .press_nth(
            "[data-folder='Gigs'] [data-test='projects-select-folder']",
            0,
        )
        .await?;
    driver.wait_count(PROJECT_CARD, 1).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **The Edit menu's one destructive row carries the app's danger cue.** It is
/// said in the colour rather than as a fill, this being a row of a list.
#[tracing::instrument(skip_all)]
pub async fn the_remove_take_press_carries_the_danger_class(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.click().await?;

    driver.find_one_by(EDIT_MENU).await?.click().await?;
    driver
        .wait_count(&format!("{EDIT_REMOVE}.sockel-danger"), 1)
        .await?;

    Ok(())
}

/// **A take's waveform canvas, and the bar drawn in its place while there is
/// none.** The shared `Waveform` component (`crate::components::waveform`)
/// always renders a `<canvas>`; `data-peak-count` is only present once real
/// peaks have arrived, which is what tells the two apart -- there is no
/// SVG `polygon`/`rect` split to read anymore.
const WAVE_DRAWN: &str = "[data-test='take'] canvas.livemix-tracks-wave[data-peak-count]";
const WAVE_WAITING: &str = "[data-test='take'] canvas.livemix-tracks-wave:not([data-peak-count])";

/// How many evenly spaced points a waveform canvas is sampled at when checking
/// it drew all the way across itself. Coarse enough to be cheap, fine enough
/// that a real gap of missing data cannot hide between two samples.
const WAVE_SAMPLE_COLUMNS: usize = 64;

/// The two edges of a take, pulled to play more or less of the recording.
const TAKE_START: &str = "[data-test='take-start']";
const TAKE_END: &str = "[data-test='take-end']";

/// **Wait for every take on screen to be drawing a summary across the whole of
/// itself**, rather than the bar that stands in for one. Reads the canvas's
/// own drawn pixels (see [`e2e::TestDriver::canvas_columns`]) rather than any
/// SVG geometry.
async fn waves_drawn(driver: &e2e::TestDriver, takes: usize, after: &str) -> Result<()> {
    if let Ok(()) = driver
        .wait_until(
            &format!("every one of {takes} takes to draw its whole waveform, once it {after}"),
            async || {
                let drawn = driver.find_all(By::Css(WAVE_DRAWN)).await?;
                let waiting = driver.find_all(By::Css(WAVE_WAITING)).await?.len();

                if drawn.len() < takes || waiting != 0 {
                    return Ok(false);
                }

                for canvas in &drawn {
                    let columns = driver.canvas_columns(canvas, WAVE_SAMPLE_COLUMNS).await?;

                    if columns.is_empty() || waveform_has_a_gap(&columns) {
                        return Ok(false);
                    }
                }

                Ok(true)
            },
        )
        .await
    {
        return Ok(());
    }

    let mut drawn_report = Vec::new();

    for canvas in driver.find_all(By::Css(WAVE_DRAWN)).await? {
        let columns = driver.canvas_columns(&canvas, WAVE_SAMPLE_COLUMNS).await?;
        drawn_report.push((
            columns.len(),
            silent_columns(&columns),
            waveform_reach(&columns),
        ));
    }

    let waiting = driver.find_all(By::Css(WAVE_WAITING)).await?.len();

    anyhow::bail!(
        "{takes} takes should draw audio in every column of the whole of themselves \
         once one {after}, and they drew (sampled columns, silent columns, first x, \
         last x) {drawn_report:?} against a box running 0.0 to 1.0, with {waiting} \
         takes drawing no summary at all"
    );
}

/// **Pulling either edge of a take leaves it drawing its waveform.**
#[tracing::instrument(skip_all)]
pub async fn a_takes_waveform_is_drawn_after_either_edge_is_pulled(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    fit(driver).await?;

    waves_drawn(driver, 1, "was brought onto the lane").await?;

    let whole = take_rect(driver).await?;

    pull(driver, TAKE_END, -80).await?;
    let shorter = take_rect(driver).await?;

    ensure!(
        shorter.1 < whole.1 - 1.0,
        "the take is {}px against {}px, so the far edge did not move and \
         nothing below is being tested",
        shorter.1,
        whole.1
    );

    waves_drawn(driver, 1, "was pulled in from the right").await?;

    pull(driver, TAKE_START, 60).await?;
    let trimmed = take_rect(driver).await?;

    ensure!(
        trimmed.0 > shorter.0 + 1.0,
        "the take starts at {}px against {}px, so the near edge did not move",
        trimmed.0,
        shorter.0
    );

    waves_drawn(driver, 1, "was pulled in from the left").await?;

    pull(driver, TAKE_START, -40).await?;
    let grown = take_rect(driver).await?;

    ensure!(
        grown.0 < trimmed.0 - 1.0,
        "the take starts at {}px against {}px, so it did not grow back",
        grown.0,
        trimmed.0
    );

    waves_drawn(driver, 1, "was pulled back out to the left").await?;

    pull(driver, TAKE_END, 50).await?;
    let longer = take_rect(driver).await?;

    ensure!(
        longer.1 > grown.1 + 1.0,
        "the take is {}px against {}px, so the far edge did not grow",
        longer.1,
        grown.1
    );

    waves_drawn(driver, 1, "was pulled back out to the right").await?;

    Ok(())
}

/// Waveform vertices now use recording frames to avoid growth-dependent rounding.
/// How much of a sampled canvas column's own height its drawn envelope must
/// span before it counts as carrying real amplitude rather than a silent,
/// pixel-thin line at its channel's neutral middle.
const SILENT_SPAN: f64 = 0.04;

/// How far across a waveform canvas a drawing reaches, as (first, last) x
/// fractions among the sampled columns that have anything drawn at all.
fn waveform_reach(columns: &[(f64, f64, f64)]) -> (f64, f64) {
    let xs = columns
        .iter()
        .filter(|&&(_, top, _)| top >= 0.0)
        .map(|&(x, ..)| x);

    let first = xs.clone().fold(f64::INFINITY, f64::min);
    let last = xs.fold(f64::NEG_INFINITY, f64::max);

    (first, last)
}

/// **Whether a waveform canvas has a gap**: a sampled column with nothing
/// painted in it at all, one painted too flat to be carrying real amplitude,
/// or a drawing that is bare at either end -- stopping before the canvas's
/// own box does, which is the fault a page-scale screenshot could not see.
fn waveform_has_a_gap(columns: &[(f64, f64, f64)]) -> bool {
    if columns.is_empty() {
        return true;
    }

    if columns
        .iter()
        .any(|&(_, top, bottom)| top < 0.0 || bottom - top < SILENT_SPAN)
    {
        return true;
    }

    let (first, last) = waveform_reach(columns);

    let width = match columns.len() > 1 {
        true => 1.0 / (columns.len() - 1) as f64,
        false => 1.0,
    };

    let slack = width * 1.05;

    first > slack || last < 1.0 - slack
}

/// Sampled columns too flat to be carrying real amplitude, once painted --
/// for the failure report only; [`waveform_has_a_gap`] is what a wait loop
/// actually acts on.
fn silent_columns(columns: &[(f64, f64, f64)]) -> Vec<usize> {
    columns
        .iter()
        .enumerate()
        .filter(|&(_, &(_, top, bottom))| top < 0.0 || bottom - top < SILENT_SPAN)
        .map(|(at, _)| at)
        .collect()
}

/// **The take furthest along the tape**, chosen by where it is drawn.
async fn rightmost(driver: &e2e::TestDriver) -> Result<e2e::TestElement> {
    let mut found = Vec::new();

    for take in driver.find_all(By::Css(TAKE)).await? {
        let left = take.prop("offsetLeft").await?.parse::<f64>()?;
        found.push((left, take));
    }

    found.sort_by(|a, b| a.0.total_cmp(&b.0));

    let (_, take) = found.pop().context("there is no take on the lane")?;
    Ok(take)
}

/// **The edge handle of whichever take is drawn first**, which is how an edge is
/// aimed at on a lane holding more than one: there is a handle per take, so
/// `find_one_by` has two to choose between and refuses.
async fn first_edge(driver: &e2e::TestDriver, edge: &str) -> Result<e2e::TestElement> {
    let mut found = Vec::new();

    for handle in driver.find_all(By::Css(edge)).await? {
        let left = handle.rect().await?.x;
        found.push((left, handle));
    }

    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.reverse();

    let (_, handle) = found.pop().context("there is no edge to take hold of")?;
    Ok(handle)
}

/// Where the first take is and how wide, which is what says a gesture landed.
async fn take_rect(driver: &e2e::TestDriver) -> Result<(f64, f64)> {
    let rect = driver.find_one_by(TAKE).await?.rect().await?;
    Ok((rect.x, rect.width))
}

/// **Fit the tape to the window before touching anything.**
async fn fit(driver: &e2e::TestDriver) -> Result<()> {
    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.wait_count(ZOOM_FIT, 1).await?;
    driver.find_one_by(ZOOM_FIT).await?.click().await?;
    driver.wait_count(ZOOM_FIT, 0).await?;

    driver
        .wait_until("the take to be wide enough to take hold of", async || {
            Ok(driver.find_one_by(TAKE).await?.rect().await?.width > 100.0)
        })
        .await
}

/// Pull one of a take's edges, **and let go of it**.
async fn pull(driver: &e2e::TestDriver, edge: &str, dx: i64) -> Result<()> {
    driver.find_one_by(edge).await?.drag_by(dx, 0).await?;
    driver.drop_held().await?;
    Ok(())
}

/// **A MIDI take's edges do what the drag says, past the notes it holds.** A
/// take of notes is a container and the empty stretch either side of them is
/// where more notes go; audio has no samples out there, and its own edges are
/// still held to the recording - which is what the audio tests above already
/// say, so this one is about the take that is not.
///
/// The head is the half that could not move at all: the take's start and the
/// material's start were one number, so once the take began at the recording's
/// first frame the left edge was stuck. What is asserted is that both edges
/// moved and the notes did not.
#[tracing::instrument(skip_all)]
pub async fn a_midi_take_resizes_past_the_notes_it_holds(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    // **The take is imported at the playhead**, and it has to stand away from
    // the start of the tape: a take never begins before the transport does, so
    // one at zero has no room in front of it for the head to be pulled into.
    one_lane(driver).await?;
    driver.find_one_by(RULER).await?.click().await?;
    import_midi_onto_lane(driver, session).await?;

    let (left, width) = take_rect(driver).await?;

    ensure!(
        left > 20.0,
        "the take stands at {left}px, with no room in front of it to grow into"
    );

    let played = starts(driver).await?;

    pull(driver, TAKE_END, 60).await?;

    driver
        .wait_until("the tail to go out past the notes", async || {
            Ok(take_rect(driver).await?.1 > width + 20.0)
        })
        .await?;

    let (_, grown) = take_rect(driver).await?;

    pull(driver, TAKE_START, -60).await?;

    driver
        .wait_until("the head to go out in front of them", async || {
            Ok(take_rect(driver).await?.0 < left - 20.0)
        })
        .await?;

    let (head, whole) = take_rect(driver).await?;

    ensure!(
        whole > grown + 20.0,
        "the head moved without the take growing: {whole} against {grown}"
    );

    driver.wait_count(NOTE, SEEDED_NOTES).await?;

    ensure!(
        starts(driver).await? == played,
        "the notes moved inside the take that grew around them"
    );

    driver
        .snapshot("tracks-midi-take-resized-past-its-notes")
        .await?;

    driver.reload().await?;
    driver.wait_count(TAKE, 1).await?;

    let (kept, kept_width) = take_rect(driver).await?;

    ensure!(
        (kept - head).abs() <= 1.0 && (kept_width - whole).abs() <= 1.0,
        "the desk came back with the take at {kept} by {kept_width}, \
         against {head} by {whole}"
    );

    Ok(())
}

/// **Both halves of a cut take draw their own waveform**, and go on drawing it
/// when one of them is moved and then grown back towards the other.
#[tracing::instrument(skip_all)]
pub async fn both_halves_of_a_cut_take_draw_their_waveforms(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;
    fit(driver).await?;
    waves_drawn(driver, 1, "was brought onto the lane").await?;

    driver.find_one_by(TAKE).await?.click().await?;

    let ruler = driver.find_one_by(RULER).await?;
    let take = driver.find_one_by(TAKE).await?;
    let (ruler_rect, take_rect) = (ruler.rect().await?, take.rect().await?);

    let middle_of_take = take_rect.x + take_rect.width / 2.0;
    let middle_of_ruler = ruler_rect.x + ruler_rect.width / 2.0;

    ruler
        .drag_by((middle_of_take - middle_of_ruler) as i64, 0)
        .await?;
    driver.drop_held().await?;

    driver
        .wait_until(
            "the playhead to settle somewhere inside the take",
            async || {
                let texts = driver.find_all_texts(CLOCK).await?;
                Ok(!texts.is_empty() && texts.iter().all(|t| t != "0:00:00.000"))
            },
        )
        .await?;

    menu_command(driver, EDIT_MENU, EDIT_CUT).await?;

    driver.wait_count(TAKE, 2).await?;
    waves_drawn(driver, 2, "was cut in two").await?;

    rightmost(driver).await?.drag_by(70, 0).await?;
    driver.drop_held().await?;

    waves_drawn(driver, 2, "was moved along").await?;

    driver.find_all(By::Css(TAKE_START)).await?[1]
        .drag_by(-40, 0)
        .await?;
    driver.drop_held().await?;

    waves_drawn(driver, 2, "was grown back to the left").await?;

    driver.find_all(By::Css(TAKE_END)).await?[1]
        .drag_by(30, 0)
        .await?;
    driver.drop_held().await?;

    waves_drawn(driver, 2, "was grown out to the right").await?;

    driver.find_all(By::Css(TAKE_START)).await?[0]
        .drag_by(20, 0)
        .await?;
    driver.drop_held().await?;

    waves_drawn(driver, 2, "had its first half trimmed too").await?;

    Ok(())
}

/// **A take trimmed at both ends and then grown is drawn to its new end.**
#[tracing::instrument(skip_all)]
pub async fn a_grown_take_asks_for_what_it_grew_into(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 44_100 * 10).await?;
    fit(driver).await?;

    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.press_nth("[data-test='zoom-stop']", 1).await?;

    driver
        .wait_until("the take to be on screen whole", async || {
            let rect = driver.find_one_by(TAKE).await?.rect().await?;
            Ok(rect.width > 100.0 && rect.x + rect.width < 1500.0)
        })
        .await?;

    waves_drawn(driver, 1, "was brought onto the lane").await?;

    pull(driver, TAKE_START, 300).await?;
    waves_drawn(driver, 1, "was pulled in from the left").await?;

    pull(driver, TAKE_END, -250).await?;
    let trimmed = take_rect(driver).await?;
    waves_drawn(driver, 1, "was pulled in from the right").await?;

    pull(driver, TAKE_END, 200).await?;
    let grown = take_rect(driver).await?;

    ensure!(
        grown.1 > trimmed.1 + 1.0,
        "the take is {}px against {}px, so the far edge did not grow and \
         nothing is being tested",
        grown.1,
        trimmed.1
    );

    waves_drawn(driver, 1, "was grown out to the right").await?;

    Ok(())
}

/// **A take's tooltip says where it is and how long it runs, and it follows the
/// take.** The reading is held rather than rebuilt on every meter frame, so a
/// tooltip that stops moving is what a cache nobody drops looks like from
/// outside.
#[tracing::instrument(skip_all)]
pub async fn a_takes_reading_follows_what_it_reads(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 44_100 * 10).await?;
    fit(driver).await?;

    let before = driver.find_one_by(TAKE).await?.attr("title").await?;

    ensure!(
        !before.is_empty(),
        "the take says nothing about where it is or how long it runs"
    );

    pull(driver, TAKE_END, -200).await?;

    driver
        .wait_until(
            "the take to read as the shorter one it now is",
            async || Ok(driver.find_one_by(TAKE).await?.attr("title").await? != before),
        )
        .await?;

    Ok(())
}

/// **A sideways turn of the wheel moves the timeline by what it was given.**
/// The gesture carries a fraction of the view and the view turns it into
/// seconds, so what says the two agree is that the take moves by the pixels the
/// wheel was turned - whatever the span happens to be.
#[tracing::instrument(skip_all)]
pub async fn panning_the_timeline_moves_it_by_what_the_wheel_gave(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 44_100 * 10).await?;
    fit(driver).await?;

    let before = take_rect(driver).await?;
    let lane = driver.find_one_by(".livemix-tracks-timeline").await?;

    driver.wheel_across(&lane, 100.0).await?;

    driver
        .wait_until("the take to have moved with the view", async || {
            Ok(take_rect(driver).await?.0 < before.0 - 1.0)
        })
        .await?;

    let after = take_rect(driver).await?;
    let moved = before.0 - after.0;

    ensure!(
        (moved - 100.0).abs() < 2.0,
        "the wheel was turned 100px across and the take moved {moved}px"
    );

    Ok(())
}

/// Stored transform plus rendered take positions, so unchanged storage alone
/// cannot pass a reload that failed to restore the view.
async fn view_reading(driver: &TestDriver) -> Result<(String, Vec<(f64, f64)>)> {
    let stored = driver
        .local_storage("tracks-view")
        .await?
        .context("no stored view")?;
    Ok((stored, take_boxes(driver).await?))
}

async fn reload_view(driver: &TestDriver) -> Result<()> {
    let before = view_reading(driver).await?;
    ensure!(
        driver.error_seen().await?.is_none(),
        "page error before reload"
    );
    driver.reload().await?;
    driver.wait_window("tracks").await?;
    driver
        .wait_until("the exact stored and rendered view to return", async || {
            Ok(view_reading(driver).await? == before)
        })
        .await?;
    ensure!(
        driver.error_seen().await?.is_none(),
        "page error after reload"
    );
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn the_tracks_view_survives_reload_and_is_shared_on_tab_open(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    ensure!(driver.local_storage("tracks-view").await?.is_none());
    open_editor(driver, session).await?;
    driver.wait_texts(SPAN, ["1.0m"]).await?;
    ensure!(
        take_boxes(driver).await?[0].0 == 0.0,
        "default pan is not zero"
    );
    ensure!(driver.error_seen().await?.is_none());
    tracing::info!("PASS empty-storage defaults: 60s span, zero pan, no page errors");

    let timeline = driver.find_one_by(".livemix-tracks-timeline").await?;
    driver.wheel_across(&timeline, 100.0).await?;
    let pan = view_reading(driver).await?;
    ensure!(pan.0.starts_with("60 ") && pan.1[0].0 < 0.0);
    reload_view(driver).await?;
    tracing::info!(view = ?pan, "PASS pan restore");

    fit(driver).await?;
    let zoom = view_reading(driver).await?;
    ensure!(zoom.0.ends_with(" 0") && !zoom.0.starts_with("60 "));
    reload_view(driver).await?;
    tracing::info!(view = ?zoom, "PASS zoom restore");

    let timeline = driver.find_one_by(".livemix-tracks-timeline").await?;
    driver.wheel_across(&timeline, 45.0).await?;
    let combined = view_reading(driver).await?;
    ensure!(combined != zoom);
    reload_view(driver).await?;
    tracing::info!(view = ?combined, "PASS combined pan and zoom restore");

    let timeline = driver.find_one_by(".livemix-tracks-timeline").await?;
    for _ in 0..6 {
        driver.wheel(&timeline, -12.0).await?;
        driver.wheel_across(&timeline, 17.0).await?;
    }
    let rapid = view_reading(driver).await?;
    ensure!(rapid != combined);
    reload_view(driver).await?;
    tracing::info!(view = ?rapid, "PASS rapid wheel changes and immediate reload");

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_RULER, 1).await?;
    let ticks = driver.find_all_texts(LIST_TICK).await?;
    ensure!(!ticks.is_empty() && driver.find_all_texts(EDITOR_TICK).await? == ticks);
    driver
        .in_new_tab("tracks", async || {
            driver.watch_for_errors().await?;
            driver
                .wait_until("the second tab to restore the same view", async || {
                    Ok(view_reading(driver).await? == rapid)
                })
                .await?;
            let timeline = driver.find_one_by(".livemix-tracks-timeline").await?;
            driver.wheel_across(&timeline, 30.0).await?;
            ensure!(view_reading(driver).await? != rapid);
            Ok(())
        })
        .await?;
    // Tabs share persistence, but an already open view keeps its own transform.
    ensure!(take_boxes(driver).await? == rapid.1);
    let latest = driver.local_storage("tracks-view").await?;
    ensure!(latest.as_deref() != Some(rapid.0.as_str()));
    driver.reload().await?;
    driver.wait_window("tracks").await?;
    driver
        .wait_until(
            "reload to adopt the other tab's last stored pan",
            async || Ok(take_boxes(driver).await? != rapid.1),
        )
        .await?;
    ensure!(driver.local_storage("tracks-view").await? == latest);
    ensure!(driver.error_seen().await?.is_none());
    tracing::info!("PASS shared rulers and last-writer persistence across tabs");
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn restored_tracks_view_keeps_editing_usable(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 44_100 * 10).await?;
    fit(driver).await?;
    let timeline = driver.find_one_by(".livemix-tracks-timeline").await?;
    driver.wheel_across(&timeline, 30.0).await?;
    reload_view(driver).await?;

    let before = view_reading(driver).await?;
    let timeline = driver.find_one_by(".livemix-tracks-timeline").await?;
    driver.wheel(&timeline, -40.0).await?;
    let zoomed = view_reading(driver).await?;
    ensure!(zoomed.0 != before.0 && zoomed.1[0].1 > before.1[0].1);
    driver.wheel(&timeline, 40.0).await?;
    ensure!(view_reading(driver).await?.1[0].1 < zoomed.1[0].1);
    driver.wheel_across(&timeline, 25.0).await?;
    reload_view(driver).await?;

    let panned = take_rect(driver).await?;
    let lanes = driver.find_one_by(".livemix-tracks-lanes").await?;
    driver.middle_drag_by(&lanes, -30).await?;
    ensure!(take_rect(driver).await?.0 < panned.0 - 1.0);
    reload_view(driver).await?;

    let before = take_rect(driver).await?;
    driver.find_one_by(TAKE).await?.drag_by(60, 0).await?;
    driver.drop_held().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-selected"), 1)
        .await?;
    ensure!(take_rect(driver).await?.0 > before.0 + 1.0);
    let moved = take_rect(driver).await?;
    pull(driver, TAKE_END, -50).await?;
    ensure!(take_rect(driver).await?.1 < moved.1 - 1.0);
    let shortened = take_rect(driver).await?;
    pull(driver, TAKE_START, 20).await?;
    ensure!(take_rect(driver).await?.0 > shortened.0 + 1.0);
    waves_drawn(driver, 1, "resized after restoring the view").await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TO_START, 1).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count("menu", 0).await?;
    driver.find_one_by("body").await?.send_keys(HOME).await?;
    clock_reads(driver, "0:00:00.000").await?;
    driver.find_one_by("body").await?.send_keys(END).await?;
    driver
        .wait_until("End to move the playhead away from zero", async || {
            let clocks = driver.find_all_texts(CLOCK).await?;
            Ok(!clocks.is_empty() && clocks.iter().all(|s| s != "0:00:00.000"))
        })
        .await?;

    for _ in 0..4 {
        let before = view_reading(driver).await?;
        close_tracks(driver).await?;
        driver.open_window(TRACKS_ENTRY).await?;
        driver.wait_window("tracks").await?;
        ensure!(view_reading(driver).await? == before);
    }
    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A take dragged with Ctrl held is copied to where it is dropped, on
/// another track, and the original stays where it was.** While the drag is
/// held the copy is shown landing beside the original rather than instead of
/// it, and Ctrl+click without a drag still only adds the take to the selection
/// or takes it back out.
#[tracing::instrument(skip_all)]
pub async fn a_take_dragged_with_ctrl_is_copied_to_another_track(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const CONTROL: char = '\u{e009}';
    let selected = format!("{TAKE}.livemix-selected");

    import_take_of(driver, session, 44_100 * 5).await?;
    driver.find_one_by(ADD_TRACK).await?.click().await?;
    driver.find_one_by(TRACK_PICK_NONE).await?.click().await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    let take = driver.find_one_by(TAKE).await?;
    take.extend_click().await?;
    driver.wait_count(&selected, 1).await?;
    take.extend_click().await?;
    driver.wait_count(&selected, 0).await?;

    let lanes = driver.find_all(LANE).await?;
    ensure!(lanes.len() == 2);
    let heads = driver.find_all(LANE_HEAD).await?;
    let down = heads[1].rect().await?.y - heads[0].rect().await?.y;
    let at = take.attr("data-at").await?;

    driver.hold_key(CONTROL).await?;
    take.drag_by(0, down as i64).await?;

    driver
        .wait_until("the held copy to show beside the original", async || {
            Ok(lanes[0].count(TAKE).await? == 1 && lanes[1].count(TAKE).await? == 1)
        })
        .await?;

    driver.drop_held().await?;
    driver.release_key(CONTROL).await?;

    driver
        .wait_until("the copy to land on the second track", async || {
            Ok(lanes[0].count(TAKE).await? == 1 && lanes[1].count(TAKE).await? == 1)
        })
        .await?;

    for lane in &lanes {
        let landed = lane.find_one_by(TAKE).await?.attr("data-at").await?;
        ensure!(
            landed == at,
            "a take moved in time: {landed} rather than {at}"
        );
    }

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

async fn close_tracks(driver: &TestDriver) -> Result<()> {
    driver.close_window("[data-window='tracks']").await?;
    driver.wait_count("[data-window='tracks']", 0).await
}

#[tracing::instrument(skip_all)]
pub async fn tracks_view_defaults_when_storage_is_obsolete_or_blocked(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 44_100 * 10).await?;
    let defaults = take_boxes(driver).await?;
    close_tracks(driver).await?;

    for value in [
        r#"{"version":0,"span":12,"start":2}"#,
        "NaN 2",
        "60 -1",
        "0 0",
    ] {
        driver.set_local_storage("tracks-view", value).await?;
        driver.open_window(TRACKS_ENTRY).await?;
        driver.wait_texts(SPAN, ["1.0m"]).await?;
        ensure!(
            take_boxes(driver).await? == defaults,
            "invalid stored view {value:?} changed geometry"
        );
        ensure!(driver.error_seen().await?.is_none());
        close_tracks(driver).await?;
    }

    driver.set_local_storage("tracks-view", "12 2").await?;
    driver.block_local_storage().await?;
    for _ in 0..3 {
        driver.open_window(TRACKS_ENTRY).await?;
        driver.wait_texts(SPAN, ["1.0m"]).await?;
        ensure!(take_boxes(driver).await? == defaults);
        let timeline = driver.find_one_by(".livemix-tracks-timeline").await?;
        driver.wheel_across(&timeline, 40.0).await?;
        ensure!(take_boxes(driver).await? != defaults);
        driver.wheel(&timeline, -40.0).await?;
        ensure!(driver.find_all_texts(SPAN).await? != ["1.0m"]);
        close_tracks(driver).await?;
        ensure!(driver.error_seen().await?.is_none());
    }
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn restored_tracks_view_keeps_lane_reordering(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.set_local_storage("tracks-view", "12 2").await?;
    a_lane_is_dragged_into_place_by_its_head(driver, session).await?;
    driver.wait_texts(SPAN, ["12.0s"]).await?;
    ensure!(driver.local_storage("tracks-view").await?.as_deref() == Some("12 2"));
    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

const FOLLOW: &str = "[data-test='follow']";

/// **Following pages the view instead of nudging it, only while switched on,
/// keeps working through a zoom, gives way to manual panning, and its own
/// on/off state is the one thing about it that is remembered.**
#[tracing::instrument(skip_all)]
pub async fn follow_pages_the_view_and_yields_to_manual_panning(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const STOP: &str = "[data-test='zoom-stop']";

    import_take_of(driver, session, 44_100 * 30).await?;

    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.wait_count(STOP, 9).await?;
    driver.find_all(By::Css(STOP)).await?[0].click().await?;
    driver.wait_texts(SPAN, ["5.0s"]).await?;

    ensure!(
        !driver.find_one_by(FOLLOW).await?.pressed().await?,
        "follow is on by default"
    );
    ensure!(
        driver
            .local_storage("tracks-follow-playhead")
            .await?
            .is_none(),
        "a follow preference is stored before the toggle is ever touched"
    );

    let before = view_reading(driver).await?;
    let clocks = driver.find_all_texts(CLOCK).await?;
    driver.find_one_by("body").await?.send_keys(END).await?;
    driver
        .wait_until("the playhead to reach the take's end", async || {
            Ok(driver.find_all_texts(CLOCK).await? != clocks)
        })
        .await?;
    ensure!(
        view_reading(driver).await? == before,
        "the view moved on a seek with follow off"
    );
    tracing::info!("PASS a seek past the padded edge does not move the view while follow is off");

    driver.find_one_by(FOLLOW).await?.click().await?;
    ensure!(
        driver.find_one_by(FOLLOW).await?.pressed().await?,
        "the toggle did not read as pressed once follow was switched on"
    );
    ensure!(
        driver
            .local_storage("tracks-follow-playhead")
            .await?
            .as_deref()
            == Some("1"),
        "switching follow on did not store the preference"
    );
    driver
        .wait_until(
            "switching follow on to page the offscreen playhead into view",
            async || Ok(view_reading(driver).await? != before),
        )
        .await?;
    tracing::info!("PASS enabling follow immediately pages an offscreen playhead into view");

    let followed = view_reading(driver).await?;
    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.wait_count(STOP, 9).await?;
    driver.find_all(By::Css(STOP)).await?[1].click().await?;
    driver.wait_texts(SPAN, ["15.0s"]).await?;
    ensure!(
        driver.find_one_by(FOLLOW).await?.pressed().await?,
        "zooming while following turned follow off"
    );
    tracing::info!("PASS zooming keeps follow switched on");

    let timeline = driver.find_one_by(".livemix-tracks-timeline").await?;
    driver.wheel_across(&timeline, 60.0).await?;
    driver
        .wait_until("a manual pan to switch follow off", async || {
            Ok(!driver.find_one_by(FOLLOW).await?.pressed().await?)
        })
        .await?;
    ensure!(
        driver
            .local_storage("tracks-follow-playhead")
            .await?
            .as_deref()
            == Some("0"),
        "a manual pan turning follow off did not store the preference"
    );
    ensure!(
        view_reading(driver).await? != followed,
        "the manual pan itself did not move the view"
    );
    tracing::info!("PASS explicit manual panning switches follow off, stored immediately");

    driver
        .set_local_storage("tracks-follow-playhead", "1")
        .await?;
    close_tracks(driver).await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_window("tracks").await?;
    ensure!(
        driver.find_one_by(FOLLOW).await?.pressed().await?,
        "a stored follow preference was not restored on reopening the window"
    );
    tracing::info!("PASS a stored follow preference is restored, local to this browser");

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// The mark that says where a cut would land, which is the playhead's own ghost.
const GHOST: &str = ".livemix-tracks-ghost";

/// **The razor says where it would cut, while it is being aimed.**
#[tracing::instrument(skip_all)]
pub async fn the_razor_says_where_it_would_cut(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;
    fit(driver).await?;

    driver.wait_count(GHOST, 0).await?;

    take_up(driver, "cut").await?;

    driver.find_one_by(TOOLS).await?.hover().await?;
    driver.wait_count(GHOST, 0).await?;

    driver.find_one_by(TAKE).await?.hover().await?;

    driver
        .wait_until("the razor to mark where it would cut", async || {
            Ok(!driver.find_all(By::Css(GHOST)).await?.is_empty())
        })
        .await?;

    take_up(driver, "hand").await?;
    driver.wait_count(GHOST, 0).await?;

    driver.find_one_by(TOOLS).await?.hover().await?;
    driver.find_one_by(TAKE).await?.hover().await?;
    driver.wait_count(GHOST, 0).await?;

    driver.snapshot("tracks-razor-mark").await?;

    Ok(())
}

/// The crossfade drawn between two parts of one take, and the menu it opens on
/// itself.
const CROSSING: &str = "[data-test='crossing']";
const CROSSING_SHAPE: &str = "[data-test='crossing-shape']";
/// The row in a take's own menu that takes a crossfade apart. Named apart from
/// the `take-part` spans that draw a take's parts, which it would otherwise
/// match as well.
const TAKE_SEPARATE: &str = "[data-test='take-separate']";
/// The row that joins what is selected into one crossfaded take.
const TAKE_JOIN: &str = "[data-test='take-join']";

/// **A crossfade is made by stacking takes and joining them, and comes apart by
/// Separate.** Both directions are a press somebody chose.
#[tracing::instrument(skip_all)]
pub async fn a_stack_of_takes_is_joined_into_a_crossfade(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 44_100 * 4).await?;
    fit(driver).await?;

    take_up(driver, "cut").await?;
    driver.find_one_by(TAKE).await?.click().await?;
    driver.wait_count(TAKE, 2).await?;
    take_up(driver, "hand").await?;

    driver.wait_count(CROSSING, 0).await?;

    first_edge(driver, TAKE_END).await?.drag_by(160, 0).await?;
    driver.drop_held().await?;

    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(CROSSING, 0).await?;

    let takes = driver.find_all(By::Css(TAKE)).await?;
    takes.first().context("no first take")?.click().await?;
    takes
        .last()
        .context("no second take")?
        .extend_click()
        .await?;

    driver
        .find_all(By::Css(TAKE))
        .await?
        .first()
        .context("no take to open a menu on")?
        .context_click()
        .await?;

    driver.wait_count(TAKE_JOIN, 1).await?;
    driver.find_one_by(TAKE_JOIN).await?.click().await?;

    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(CROSSING, 1).await?;

    driver.wait_count("[data-test='take-part']", 2).await?;
    waves_drawn(driver, 2, "was joined from a stack").await?;

    driver.find_one_by(CROSSING).await?.context_click().await?;
    driver.wait_count(CROSSING_SHAPE, 4).await?;

    driver
        .find_one_by("[data-test='crossing-shape'][data-shape='linear']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='crossing'][data-shape='linear']", 1)
        .await?;

    driver
        .find_all(By::Css("[data-test='take-part']"))
        .await?
        .first()
        .context("the take draws no parts")?
        .context_click()
        .await?;
    driver.wait_count(TAKE_SEPARATE, 1).await?;

    driver.find_one_by(TAKE_SEPARATE).await?.click().await?;

    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(CROSSING, 0).await?;

    rightmost(driver).await?.drag_by(-160, 0).await?;
    driver.drop_held().await?;

    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(CROSSING, 0).await?;

    let takes = driver.find_all(By::Css(TAKE)).await?;
    ensure!(takes.len() == 2, "the pair did not come apart");

    takes.first().context("no first take")?.click().await?;
    takes
        .last()
        .context("no second take")?
        .extend_click()
        .await?;

    driver
        .find_all(By::Css("[data-test='take-part']"))
        .await?
        .first()
        .context("the take draws no parts")?
        .context_click()
        .await?;

    driver.wait_count(TAKE_JOIN, 1).await?;
    driver.find_one_by(TAKE_JOIN).await?.click().await?;

    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(CROSSING, 1).await?;
    driver.wait_count("[data-test='take-part']", 2).await?;
    waves_drawn(driver, 2, "was joined from the menu").await?;

    driver.snapshot("tracks-crossfade").await?;

    Ok(())
}

/// A stacked take covered by one in front of it, before either is joined or
/// separated -- see `Tracks::shadowed` in
/// crates/web/src/components/tracks/takes.rs.
const TAKE_SHADOW: &str = "[data-test='take-shadow']";
/// The take of a stack that carries no [`TAKE_SHADOW`] of its own: the one in
/// front, since nothing in the stack outranks it.
const UNSHADOWED_TAKE: &str = "[data-test='take']:not(:has([data-test='take-shadow']))";
/// The take a [`TAKE_SHADOW`] falls on: the one behind, since something in
/// the stack outranks it.
const SHADOWED_TAKE: &str = "[data-test='take']:has([data-test='take-shadow'])";

/// **An unjoined overlap covers the take behind it, and muting the one in
/// front uncovers it.** `play()` in the audio store never mixes two
/// overlapping takes: whichever sorts later replaces the other outright
/// wherever their spans cross, and a muted take is not in that sort at all.
#[tracing::instrument(skip_all)]
pub async fn a_take_covered_by_the_one_in_front_is_shadowed(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 44_100 * 4).await?;
    fit(driver).await?;

    take_up(driver, "cut").await?;
    driver.find_one_by(TAKE).await?.click().await?;
    driver.wait_count(TAKE, 2).await?;
    take_up(driver, "hand").await?;

    driver.wait_count(TAKE_SHADOW, 0).await?;

    first_edge(driver, TAKE_END).await?.drag_by(160, 0).await?;
    driver.drop_held().await?;

    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(TAKE_SHADOW, 1).await?;

    let front_top = driver.find_one_by(UNSHADOWED_TAKE).await?.rect().await?.y;
    let behind_top = driver.find_one_by(SHADOWED_TAKE).await?.rect().await?.y;

    ensure!(
        front_top < behind_top,
        "the take in front should draw in the stack's top row: front at {front_top}, \
         behind at {behind_top}"
    );

    driver.snapshot("take-shadowed-by-overlap").await?;

    // A docked window is ~320px wide, and that is where a mark this small
    // would go unnoticed first. Close the config window import_take_of left
    // open, or it -- not the tracks pane -- is what gets the width.
    driver.close_window("[data-window='config']").await?;
    driver.wait_count(CONFIG_WINDOW, 0).await?;

    driver.set_window_size(320, 700).await?;
    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(TAKE_SHADOW, 1).await?;
    driver.snapshot("take-shadowed-by-overlap-narrow").await?;
    driver.set_window_size(1600, 1000).await?;
    driver.wait_count(TAKE, 2).await?;

    driver
        .find_one_by(UNSHADOWED_TAKE)
        .await?
        .context_click()
        .await?;
    driver.find_one_by(TAKE_MUTE).await?.click().await?;

    driver.wait_count(TAKE_SHADOW, 0).await?;

    Ok(())
}

/// A mono, 16-bit WAV of `frames` frames holding a full-swing square wave at
/// `level` -- unlike `Session::write_wav`'s fixed ramp, so two takes can be
/// told apart by loudness rather than only by where they sit.
fn constant_wav(rate: u32, frames: u32, level: i16) -> Vec<u8> {
    let bytes = 2 * frames;

    let mut wav = Vec::with_capacity(44 + bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());

    for frame in 0..frames {
        let sample = if frame % 2 == 0 { level } else { -level };
        wav.extend_from_slice(&sample.to_le_bytes());
    }

    wav
}

/// Whether the take that carries no [`TAKE_SHADOW`] is `loud_id`.
async fn front_is(driver: &TestDriver, loud_id: &str) -> Result<bool> {
    let front = driver
        .find_one_by(UNSHADOWED_TAKE)
        .await?
        .attr("data-snippet")
        .await?;

    Ok(front == loud_id)
}

const ARROW_UP: &str = "\u{e013}";

/// The loudest sample magnitude a track's own Export renders, read back
/// through the same WAV reader [`export_download_single_audio_take`] uses.
async fn exported_peak(driver: &TestDriver, name: &str) -> Result<f32> {
    let bytes = export_file(driver, name).await?;
    let (_, _, samples) = read_wav_f32(&bytes)?;
    Ok(samples.iter().fold(0.0f32, |peak, &s| peak.max(s.abs())))
}

/// **What plays over an overlap is the take in front, checked against a real
/// render rather than against the sort traced by eye.** Two takes at the same
/// position, one loud and one all but silent, exported once as they land and
/// again after an ArrowUp restack swaps who is in front -- so the shadow
/// overlay, the keyboard restack, and this track's own Export button all
/// answer the same question the same way. The render (`render_into` in
/// crates/livemix/src/tracks/export.rs) walks the same ascending
/// `(ord, at, id)` order `play()` does and overwrites rather than sums where
/// takes cross, which is the account `Tracks::shadowed`'s own doc comment
/// gives of `play()` -- the two are meant to answer alike.
#[tracing::instrument(skip_all)]
pub async fn the_take_in_front_of_a_stack_is_the_one_actually_heard(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const RATE: u32 = 44_100;
    const FRAMES: u32 = RATE / 4;
    const LOUD: i16 = 30_000;
    const QUIET: i16 = 8;

    one_lane(driver).await?;

    let loud_path = session.write_wav("loud.wav", RATE, 0)?;
    std::fs::write(&loud_path, constant_wav(RATE, FRAMES, LOUD))?;
    let quiet_path = session.write_wav("quiet.wav", RATE, 0)?;
    std::fs::write(&quiet_path, constant_wav(RATE, FRAMES, QUIET))?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&loud_path.display().to_string())
        .await?;
    driver.wait_count(TAKE, 1).await?;
    let loud_id = driver.find_one_by(TAKE).await?.attr("data-snippet").await?;

    // Both imports land at the playhead, which nothing here has moved, so the
    // second lands squarely on top of the first rather than after it.
    press_track_import(driver).await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&quiet_path.display().to_string())
        .await?;
    driver.wait_count(TAKE, 2).await?;

    let name = driver
        .find_one_by("[data-test='lane-name']")
        .await?
        .text()
        .await?;
    ensure!(!name.is_empty(), "the fixture needs a named lane to export");

    driver.close_window("[data-window='config']").await?;
    driver.wait_count(CONFIG_WINDOW, 0).await?;
    driver.wait_count(TAKE_SHADOW, 1).await?;

    let loud_first = front_is(driver, &loud_id).await?;

    menu_command(driver, FILE_MENU, PROJECT_EXPORT).await?;
    let first_peak = exported_peak(driver, &format!("{name}.wav")).await?;
    std::fs::remove_file(driver.downloads().join(format!("{name}.wav")))?;

    // Select whichever take is behind and push it in front, the way a person
    // would with the ArrowUp shortcut -- see `shortcuts-restack`.
    driver.find_one_by(SHADOWED_TAKE).await?.click().await?;
    driver
        .find_one_by("body")
        .await?
        .send_keys(ARROW_UP)
        .await?;

    let loud_second = front_is(driver, &loud_id).await?;
    ensure!(
        loud_second != loud_first,
        "ArrowUp on the take behind should have swapped who is in front"
    );

    menu_command(driver, FILE_MENU, PROJECT_EXPORT).await?;
    let second_peak = exported_peak(driver, &format!("{name}.wav")).await?;

    let (loud_peak, quiet_peak) = if loud_first {
        (first_peak, second_peak)
    } else {
        (second_peak, first_peak)
    };

    ensure!(
        loud_peak > 0.5 && quiet_peak < 0.01,
        "the take in front should be the one heard: the render peaked at {loud_peak} while \
         loud was in front, and at {quiet_peak} while quiet was in front"
    );

    Ok(())
}

/// The piano roll: the drawing a MIDI take makes in place of a waveform, one
/// element per note so that a test can name one and a pointer can aim at one.
const ROLL: &str = "[data-test='piano-roll']";
const NOTE: &str = "[data-test='note']";
const PICKED_NOTE: &str = "[data-test='note'].livemix-picked";

/// The presses a MIDI take's own menu carries, which are the routes to what the
/// pointer gestures also reach.
const STEM: &str = "[data-test='stem']";
const PICKED_STEM: &str = "[data-test='stem'].livemix-picked";
const VELOCITY_LANE: &str = "[data-test='velocity-lane']";

const NOTES_ALL: &str = "[data-test='notes-all']";
const NOTES_LOUDER: &str = "[data-test='notes-louder']";
const LANE_FIT_NOTES: &str = "[data-test='lane-menu-fit-notes']";

/// What the lane's menu used to say a pointer could do over the notes. The
/// editor's bar says it now, so nothing on the menu should carry a line.
const LANE_GESTURE: &str = "[data-test='lane-gesture']";

/// The toggle that says whether an edit lands on something or where it was
/// let go, which is the transport bar's and covers takes and notes alike.
const SNAP: &str = "[data-test='snap']";

/// How many notes the seeded take carries.
const SEEDED_NOTES: usize = 5;

/// Make a lane and bring a MIDI take of [`SEEDED_NOTES`] notes onto it. A test
/// on the default fixture records nothing, so importing is how it puts notes in
/// front of a roll; one registered `(internal_audio)` can play them in instead,
/// as `a_key_on_the_editors_keyboard_records_a_held_note` does below.
async fn import_midi(driver: &mut e2e::TestDriver, session: &e2e::Session) -> Result<()> {
    one_lane(driver).await?;
    import_midi_onto_lane(driver, session).await
}

/// The second half of it, for a test that has something to say about the lane
/// before anything is on it.
async fn import_midi_onto_lane(driver: &mut e2e::TestDriver, session: &e2e::Session) -> Result<()> {
    let take = session.write_midi("import.lmid", SEEDED_NOTES as u8)?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;

    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&take.display().to_string())
        .await?;

    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(ROLL, 1).await?;
    driver.wait_count(NOTE, SEEDED_NOTES).await?;

    driver.close_window("[data-window='config']").await?;
    driver.wait_count(CONFIG_WINDOW, 0).await?;

    Ok(())
}

/// The first note the roll draws, which is the lowest of the seeded take and
/// the earliest of them. Deliberately not `find_first`: several callers ask
/// this inside a wait and read no note as "not yet", which a helper that waits
/// on its own account would turn into the wait around it timing out.
async fn first_note(driver: &TestDriver) -> Result<e2e::TestElement> {
    driver
        .find_all(By::Css(NOTE))
        .await?
        .into_iter()
        .next()
        .context("the roll is drawing no notes")
}

/// Where each note the roll is drawing begins, in frames of its recording, in
/// the order the roll drew them.
async fn starts(driver: &TestDriver) -> Result<Vec<u64>> {
    Ok(driver
        .find_all_attrs(NOTE, "data-at")
        .await?
        .iter()
        .filter_map(|at| at.parse::<u64>().ok())
        .collect())
}

/// The pitches a roll is drawing, low to high.
async fn pitches(driver: &TestDriver) -> Result<Vec<u8>> {
    let mut said = driver
        .find_all_attrs(NOTE, "data-note")
        .await?
        .iter()
        .filter_map(|note| note.parse::<u8>().ok())
        .collect::<Vec<_>>();

    said.sort_unstable();
    Ok(said)
}

/// **A MIDI take draws its notes where a waveform would go**, at the pitch each
/// was played and with the velocity it was struck at on the element.
#[tracing::instrument(skip_all)]
pub async fn a_midi_take_draws_its_notes(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    driver
        .wait_count("[data-test='take-part'] canvas.livemix-tracks-wave", 0)
        .await?;

    let drawn = pitches(driver).await?;

    let wanted = (0..SEEDED_NOTES as u8)
        .map(|step| e2e::MIDI_LOW + step)
        .collect::<Vec<_>>();

    ensure!(drawn == wanted, "the roll drew {drawn:?}, not {wanted:?}");

    let notes = driver.find_all(By::Css(NOTE)).await?;
    let first = notes.first().context("no notes")?;
    let velocity = first.attr("data-velocity").await?;

    ensure!(
        !velocity.is_empty() && velocity != "0",
        "a note says nothing about how hard it was struck: {velocity:?}"
    );

    let one = first.rect().await?;

    ensure!(
        one.width > 0.0 && one.height > 0.0,
        "a note is drawn with no size at all: {one:?}"
    );

    driver.snapshot("tracks-piano-roll").await?;
    Ok(())
}

/// **The pitch axis is the lane's own, and the wheel with `alt` works it.**
/// Zooming in leaves each note taller; the lane's own menu gives the whole
/// range back.
#[tracing::instrument(skip_all)]
pub async fn the_pitch_axis_is_zoomed_with_alt_and_fitted_from_the_menu(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let was = first_note(driver).await?.rect().await?.height;

    for _ in 0..8 {
        let roll = driver.find_one_by(ROLL).await?;
        driver.wheel_alt(&roll, -120.0, false).await?;
    }

    driver.snapshot("tracks-piano-roll-zoomed").await?;

    driver
        .wait_until(
            "the notes to stand taller once the keyboard is zoomed",
            async || {
                let Ok(note) = first_note(driver).await else {
                    return Ok(false);
                };

                Ok(note.rect().await?.height > was * 1.5)
            },
        )
        .await?;

    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(LANE_FIT_NOTES, 1).await?;
    driver.find_one_by(LANE_FIT_NOTES).await?.click().await?;

    driver.wait_count(NOTE, SEEDED_NOTES).await?;

    driver
        .wait_until(
            "the notes to stand as they did before the zoom",
            async || {
                let Ok(note) = first_note(driver).await else {
                    return Ok(false);
                };

                Ok((note.rect().await?.height - was).abs() < 1.0)
            },
        )
        .await?;

    Ok(())
}

/// **A note is picked by pressing it, every note by the menu, and Delete takes
/// what is picked away** - after which one press of undo brings it back.
#[tracing::instrument(skip_all)]
pub async fn notes_are_picked_and_deleted_and_the_step_comes_back(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    first_note(driver).await?.click().await?;
    driver.drop_held().await?;
    driver.wait_count(PICKED_NOTE, 1).await?;

    driver
        .find_all(By::Css("[data-test='take-part']"))
        .await?
        .first()
        .context("the take draws no parts")?
        .context_click()
        .await?;

    driver.wait_count(NOTES_ALL, 1).await?;
    driver.find_one_by(NOTES_ALL).await?.click().await?;
    driver.wait_count(PICKED_NOTE, SEEDED_NOTES).await?;

    driver
        .find_one_by(".livemix-tracks-lanes")
        .await?
        .focus()
        .await?;
    driver.press_key(Key::Delete).await?;

    driver.wait_count(NOTE, 0).await?;
    driver.wait_count(TAKE, 1).await?;

    undo(driver).await?;
    driver.wait_count(NOTE, SEEDED_NOTES).await?;

    driver
        .press_key_with_ctrl(".livemix-tracks-lanes", "a")
        .await?;
    driver.wait_count(PICKED_NOTE, SEEDED_NOTES).await?;

    Ok(())
}

/// **A note dragged upwards lands at another pitch**, and one press of undo
/// puts it back where it was played.
#[tracing::instrument(skip_all)]
pub async fn a_note_is_dragged_in_pitch_and_the_step_comes_back(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let was = pitches(driver).await?;

    let note = first_note(driver).await?;
    let row = note.rect().await?.height;

    note.drag_by(0, -(row.round() as i64) * 3).await?;
    driver.drop_held().await?;

    driver
        .wait_until(
            "the note to be drawn at the pitch it was dragged to",
            async || {
                let now = pitches(driver).await?;
                Ok(now != was && now.len() == was.len())
            },
        )
        .await?;

    driver
        .press_key_with_ctrl(".livemix-tracks-lanes", "z")
        .await?;

    driver
        .wait_until(
            "undo to put the note back where it was played",
            async || Ok(pitches(driver).await? == was),
        )
        .await?;

    Ok(())
}

/// **A note's tail is dragged to make it longer**, which is a resize rather
/// than a move: the note keeps its pitch and no note is lost.
#[tracing::instrument(skip_all)]
pub async fn a_notes_tail_is_dragged_to_lengthen_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let was = first_note(driver).await?.rect().await?;

    driver
        .find_all(By::Css(format!("{NOTE} .livemix-piano-note-tail")))
        .await?
        .first()
        .context("a note draws no tail to take hold of")?
        .drag_by(40, 0)
        .await?;

    driver.drop_held().await?;

    driver
        .wait_until("the note to be drawn longer than it was", async || {
            let Ok(note) = first_note(driver).await else {
                return Ok(false);
            };

            Ok(note.rect().await?.width > was.width + 8.0)
        })
        .await?;

    ensure!(
        pitches(driver).await?.len() == SEEDED_NOTES,
        "a resize lost or made a note"
    );

    Ok(())
}

/// **Velocity is carried on the note and raised from the menu.** It is the
/// colour a note is drawn in rather than a lane under the roll, so this reads
/// the number the drawing is keyed on.
#[tracing::instrument(skip_all)]
pub async fn velocity_is_carried_on_the_note_and_raised_from_the_menu(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let note = first_note(driver).await?;
    let was = note.attr("data-velocity").await?.parse::<u32>()?;

    note.click().await?;
    driver.drop_held().await?;
    driver.wait_count(PICKED_NOTE, 1).await?;

    driver
        .find_all(By::Css("[data-test='take-part']"))
        .await?
        .first()
        .context("the take draws no parts")?
        .context_click()
        .await?;

    driver.wait_count(NOTES_LOUDER, 1).await?;
    driver.find_one_by(NOTES_LOUDER).await?.click().await?;

    driver
        .wait_until(
            "the note to say it is struck harder than it was",
            async || {
                let Ok(note) = first_note(driver).await else {
                    return Ok(false);
                };

                let now = note.attr("data-velocity").await?;
                Ok(now.parse::<u32>().unwrap_or(0) > was)
            },
        )
        .await?;

    Ok(())
}

/// **The velocity lane draws a stem per note and a drag on one sets how hard
/// the note is struck.** It is the one gesture over the roll a hand meets
/// without holding a modifier, so it is the one worth driving end to end:
/// picking, dragging the whole selection by the same amount, leaving the notes
/// nobody picked alone, and one step back.
#[tracing::instrument(skip_all)]
pub async fn a_stem_in_the_velocity_lane_says_how_hard_a_note_is_struck(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    driver.wait_count(VELOCITY_LANE, 1).await?;
    driver.wait_count(STEM, SEEDED_NOTES).await?;

    let velocities = async || -> Result<Vec<u32>> {
        Ok(driver
            .find_all_attrs(NOTE, "data-velocity")
            .await?
            .iter()
            .filter_map(|said| said.parse::<u32>().ok())
            .collect())
    };

    let was = velocities().await?;
    ensure!(was.len() == SEEDED_NOTES, "the roll drew {was:?}");

    let stems = driver.find_all(By::Css(STEM)).await?;

    ensure!(
        stems.first().context("no stems")?.rect().await?.height
            < stems.last().context("no stems")?.rect().await?.height,
        "a harder note does not stand taller than a softer one: {was:?}"
    );

    let notes = driver.find_all(By::Css(NOTE)).await?;
    notes.first().context("no notes")?.click().await?;
    driver.drop_held().await?;

    driver
        .find_all(By::Css(NOTE))
        .await?
        .get(1)
        .context("the roll drew only one note")?
        .extend_click()
        .await?;

    driver.drop_held().await?;
    driver.wait_count(PICKED_STEM, 2).await?;

    let pitched = pitches(driver).await?;

    driver
        .find_all(By::Css(STEM))
        .await?
        .first()
        .context("no stem to take hold of")?
        .drag_by(0, -8)
        .await?;

    driver.drop_held().await?;

    driver
        .wait_until("the two picked notes to be struck harder", async || {
            let now = velocities().await?;

            Ok(now.len() == was.len() && now.iter().zip(&was).take(2).all(|(now, was)| now > was))
        })
        .await?;

    let now = velocities().await?;

    ensure!(
        now.iter().zip(&was).skip(2).all(|(now, was)| now == was),
        "a stem drag moved the notes nobody picked: {now:?} against {was:?}"
    );

    ensure!(
        now[0] - was[0] == now[1] - was[1],
        "a stem drag did not move the selection by the same amount: {now:?} \
         against {was:?}"
    );

    ensure!(
        pitches(driver).await? == pitched,
        "a stem drag moved a note in pitch as well"
    );

    driver.snapshot("tracks-velocity-lane").await?;

    undo(driver).await?;

    driver
        .wait_until(
            "one step back to strike the notes as they were played",
            async || Ok(velocities().await? == was),
        )
        .await?;

    Ok(())
}

/// **A take with no room for a velocity lane does not draw one**, because the
/// strip takes its room from the roll and a short take has none to give. The
/// lane's grip is what makes it short.
#[tracing::instrument(skip_all)]
pub async fn a_short_take_leaves_the_velocity_lane_out(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    driver.wait_count(VELOCITY_LANE, 1).await?;

    // As short as the lane goes: the head's own controls set its floor.
    driver
        .find_one_by("[data-test='lane-grip']")
        .await?
        .drag_by(0, -100)
        .await?;

    driver.drop_held().await?;

    driver.wait_count(VELOCITY_LANE, 0).await?;
    driver.wait_count(ROLL, 1).await?;
    driver.wait_count(NOTE, SEEDED_NOTES).await?;

    Ok(())
}

/// **`alt` and a drag on a note is its velocity, not its pitch.** The two are
/// the same gesture on the same element and the modifier is what tells them
/// apart, so a test that only pressed the menu would not notice the drag being
/// wired to the wrong one.
#[tracing::instrument(skip_all)]
pub async fn alt_and_a_drag_on_a_note_is_its_velocity(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let was = pitches(driver).await?;

    let note = first_note(driver).await?;
    let velocity = note.attr("data-velocity").await?.parse::<u32>()?;
    let row = note.rect().await?.height;

    note.alt_drag_by(0, -(row.round() as i64) * 4).await?;
    driver.drop_held_alt().await?;

    driver
        .wait_until("the note to be struck harder than it was", async || {
            let Ok(note) = first_note(driver).await else {
                return Ok(false);
            };

            let now = note
                .attr("data-velocity")
                .await?
                .parse::<u32>()
                .unwrap_or(0);

            Ok(now > velocity)
        })
        .await?;

    ensure!(
        pitches(driver).await? == was,
        "an alt drag moved the note in pitch as well as in velocity"
    );

    Ok(())
}

/// **A sweep with `alt` picks the notes it covers and not the rest**, which is
/// the gesture that would otherwise be a drag of the take itself.
#[tracing::instrument(skip_all)]
pub async fn an_alt_sweep_picks_the_notes_it_covers(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let roll = driver.find_one_by(ROLL).await?;
    let over = roll.rect().await?;

    roll.alt_drag_by((over.width / 2.0) as i64, (over.height / 2.0) as i64)
        .await?;

    driver.drop_held_alt().await?;

    driver
        .wait_until(
            "a sweep to pick some of the notes and not all",
            async || {
                let picked = driver.find_all(By::Css(PICKED_NOTE)).await?.len();
                Ok(picked > 0 && picked < SEEDED_NOTES)
            },
        )
        .await?;

    let picked = driver.find_all_attrs(PICKED_NOTE, "data-note").await?;
    let all = pitches(driver).await?;

    ensure!(
        picked
            .iter()
            .filter_map(|note| note.parse::<u8>().ok())
            .all(|note| all.contains(&note)),
        "a sweep picked something the roll is not drawing"
    );

    ensure!(
        driver
            .find_all(By::Css(".livemix-tracks-take.livemix-selected"))
            .await?
            .is_empty(),
        "a sweep over the notes selected the take it was on as well"
    );

    Ok(())
}

/// **A selection moves as one**, and a step forward puts the move back after a
/// step back has taken it away.
///
/// Two notes are picked with the modifier the takes themselves use for the
/// same thing, dragged sideways together, and the pair that were not picked
/// have to be exactly where they were.
#[tracing::instrument(skip_all)]
pub async fn a_selection_of_notes_moves_in_time_as_one(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let was = starts(driver).await?;
    ensure!(was.len() == SEEDED_NOTES, "the roll drew {was:?}");

    let notes = driver.find_all(By::Css(NOTE)).await?;

    notes.first().context("no notes")?.click().await?;
    driver.drop_held().await?;

    driver
        .find_all(By::Css(NOTE))
        .await?
        .get(1)
        .context("the roll drew only one note")?
        .extend_click()
        .await?;

    driver.drop_held().await?;
    driver.wait_count(PICKED_NOTE, 2).await?;

    first_note(driver).await?.drag_by(60, 0).await?;
    driver.drop_held().await?;

    driver
        .wait_until("the two picked notes to have moved along", async || {
            let now = starts(driver).await?;

            Ok(now.len() == was.len() && now.iter().zip(&was).filter(|(a, b)| a != b).count() == 2)
        })
        .await?;

    let moved = starts(driver).await?;

    ensure!(
        moved.iter().zip(&was).skip(2).all(|(a, b)| a == b),
        "the notes that were not picked moved too: {moved:?} against {was:?}"
    );

    undo(driver).await?;

    driver
        .wait_until(
            "one step back to put the pair where they were",
            async || Ok(starts(driver).await? == was),
        )
        .await?;

    redo(driver).await?;

    driver
        .wait_until("one step forward to make the move again", async || {
            Ok(starts(driver).await? == moved)
        })
        .await?;

    Ok(())
}

/// **A note's head is dragged to move where it starts without moving where it
/// ends**, which is the other half of a resize.
///
/// The second note rather than the first: the take's own left edge grip stands
/// over the first six pixels of the lane and wins the press, so the head of a
/// note that begins where the take does is not reachable.
#[tracing::instrument(skip_all)]
pub async fn a_notes_head_is_dragged_without_moving_its_end(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let was = driver.find_all_attrs(NOTE, "data-at").await?;
    let held = driver.find_all_attrs(NOTE, "data-len").await?;

    let ends = |at: &[String], len: &[String]| {
        at.iter()
            .zip(len)
            .filter_map(|(at, len)| Some(at.parse::<u64>().ok()? + len.parse::<u64>().ok()?))
            .collect::<Vec<_>>()
    };

    let was_ends = ends(&was, &held);

    driver
        .find_all(By::Css(format!("{NOTE} .livemix-piano-note-head")))
        .await?
        .get(1)
        .context("a note draws no head to take hold of")?
        .drag_by(30, 0)
        .await?;

    driver.drop_held().await?;

    driver
        .wait_until("the note to start later than it did", async || {
            Ok(driver.find_all_attrs(NOTE, "data-at").await? != was)
        })
        .await?;

    let now = driver.find_all_attrs(NOTE, "data-at").await?;
    let now_len = driver.find_all_attrs(NOTE, "data-len").await?;

    ensure!(
        ends(&now, &now_len) == was_ends,
        "dragging the head moved where the note ends"
    );

    Ok(())
}

/// **`alt` and `shift` pan the keyboard**, which moves what is on screen
/// without changing how much of it there is.
#[tracing::instrument(skip_all)]
pub async fn alt_and_shift_pan_the_keyboard(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let was = first_note(driver).await?.rect().await?;

    for _ in 0..4 {
        let roll = driver.find_one_by(ROLL).await?;
        driver.wheel_alt(&roll, 120.0, true).await?;
    }

    driver
        .wait_until("the notes to have moved down the drawing", async || {
            let Ok(note) = first_note(driver).await else {
                return Ok(false);
            };

            let now = note.rect().await?;
            Ok((now.y - was.y).abs() > 4.0 && (now.height - was.height).abs() < 1.0)
        })
        .await?;

    Ok(())
}

/// **The lane's menu no longer carries the wall of gesture text.** It said six
/// lines because none of those gestures were visible; the editor's own bar
/// shows them now, so the lines have nothing left to explain.
///
/// A lane with nothing recorded on it never had any, and that is where the
/// check starts, so that finding none afterwards means the take did not bring
/// them back.
#[tracing::instrument(skip_all)]
pub async fn the_lane_menu_drops_the_wall_of_gesture_text(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;

    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(LANE_SETTINGS, 1).await?;
    driver.wait_count(LANE_GESTURE, 0).await?;
    driver.close_menu().await?;

    import_midi_onto_lane(driver, session).await?;

    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(LANE_EDIT_NOTES, 1).await?;
    driver.wait_count(LANE_GESTURE, 0).await?;

    driver.snapshot("lane-menu-without-gestures").await?;

    Ok(())
}

/// **The pane carries a bar of its own, and it answers for the notes.** The
/// bar above the list is about takes - it drags, cuts and paints them - and a
/// person has to be able to tell the two rows apart, so the roll's own tools
/// stand on the roll's own bar with everything else the roll can be asked for.
#[tracing::instrument(skip_all)]
pub async fn the_editors_bar_answers_for_the_notes(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    driver.wait_count(EDITOR_BAR, 1).await?;
    driver.wait_count(EDITOR_TOOL, 2).await?;
    driver.wait_count(EDITOR_TOOL_LIT, 1).await?;

    for (what, selector) in [
        ("the tools", EDITOR_TOOL),
        ("quantize", EDITOR_QUANTIZE),
        ("the keyboard's zoom", EDITOR_PITCH_OUT),
        ("the fit", EDITOR_PITCH_FIT),
        ("the close", EDITOR_CLOSE),
    ] {
        ensure!(
            !driver
                .find_all(By::Css(format!("{EDITOR_BAR} {selector}")))
                .await?
                .is_empty(),
            "{what} is not on the pane's bar"
        );
    }

    ensure!(
        driver
            .find_all(By::Css(format!("{EDITOR_BAR} {TOOLS}")))
            .await?
            .is_empty(),
        "the list's own tool picker was drawn onto the pane's bar"
    );

    driver.snapshot("tracks-note-editor-bar").await?;

    driver.find_one_by(EDITOR_CLOSE).await?.click().await?;
    driver.wait_count(EDITOR, 0).await?;

    Ok(())
}

/// **The roll's drag tool picks with a plain drag**, with nothing held. Over a lane
/// the same drag is the take's own, which is why it wanted Alt there; the pane
/// has no take drag to protect, so the sweep is the plain gesture and the six
/// lines of menu text that said so are gone.
#[tracing::instrument(skip_all)]
pub async fn a_plain_drag_in_the_editor_picks_the_notes_it_covers(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let over = roll.rect().await?;

    roll.drag_by((over.width / 2.0) as i64, (over.height / 2.0) as i64)
        .await?;

    driver.drop_held().await?;

    driver
        .wait_until("a plain sweep to pick some of the notes", async || {
            let picked = driver.find_all(By::Css(EDITOR_PICKED_NOTE)).await?.len();
            Ok(picked > 0 && picked <= SEEDED_NOTES)
        })
        .await?;

    ensure!(
        driver
            .find_all(By::Css(".livemix-tracks-take.livemix-selected"))
            .await?
            .is_empty(),
        "a sweep over the notes selected the take it was on as well"
    );

    Ok(())
}

/// The rectangle a sweep draws while it is being made, named apart in each of
/// the two views: the pane and the lane draw the same take, so a bare selector
/// would count the mark twice while the pane is open.
const EDITOR_BAND: &str = "[data-test='note-editor'] [data-test='note-band']";
const LANE_BAND: &str = ".livemix-tracks-lanes [data-test='note-band']";

/// **One note as the browser laid it out**, with the pitch it names and whether
/// the sweep has picked it. A marquee is only worth drawing if it stands over
/// what it picks, and that is a claim about boxes rather than about arithmetic.
struct NoteBox {
    pitch: u8,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    picked: bool,
}

/// Every note the pane is drawing, measured.
async fn editor_note_boxes(driver: &TestDriver) -> Result<Vec<NoteBox>> {
    let mut boxes = Vec::new();

    for note in driver.find_all(By::Css(EDITOR_NOTE)).await? {
        let rect = note.rect().await?;
        let said = note.attr("data-note").await?;

        let pitch = said
            .parse::<u8>()
            .with_context(|| format!("a note names no pitch: {said:?}"))?;

        boxes.push(NoteBox {
            pitch,
            left: rect.x,
            top: rect.y,
            right: rect.x + rect.width,
            bottom: rect.y + rect.height,
            picked: note
                .attr("class")
                .await?
                .split_whitespace()
                .any(|name| name == "livemix-picked"),
        });
    }

    Ok(boxes)
}

/// **The marquee against what it picked**, once the browser has laid both out:
/// every note it stands over is picked and every note it is nowhere near is not.
///
/// A note it merely grazes is left out on purpose. A rectangle sharing an edge
/// with a note has neither covered it nor missed it, and a test that insisted
/// either way would be about rounding rather than about the mark.
async fn marquee_agrees_with_the_picks(driver: &TestDriver, at: &str) -> Result<()> {
    const GRAZE: f64 = 2.0;

    let band = driver.find_one_by(EDITOR_BAND).await?.rect().await?;

    let (left, top) = (band.x, band.y);
    let (right, bottom) = (band.x + band.width, band.y + band.height);

    let mut covered = 0usize;

    for note in editor_note_boxes(driver).await? {
        let across = note.right.min(right) - note.left.max(left);
        let down = note.bottom.min(bottom) - note.top.max(top);

        if across > GRAZE && down > GRAZE {
            covered += 1;

            ensure!(
                note.picked,
                "{at}: the marquee at {left},{top}..{right},{bottom} stands over \
                 pitch {} and did not pick it",
                note.pitch
            );
        }

        if across < -GRAZE || down < -GRAZE {
            ensure!(
                !note.picked,
                "{at}: pitch {} is picked and the marquee at \
                 {left},{top}..{right},{bottom} is nowhere near it",
                note.pitch
            );
        }
    }

    ensure!(
        covered > 0,
        "{at}: the marquee stands over no note at all, so it proves nothing"
    );

    Ok(())
}

/// A sweep across the middle of the pane's roll, **left in progress**: the
/// button stays down, which is the whole of the time a marquee is meant to be
/// on screen.
async fn sweep_the_pane(driver: &TestDriver) -> Result<()> {
    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let over = roll.rect().await?;

    roll.drag_by((over.width / 3.0) as i64, (over.height / 3.0) as i64)
        .await
}

/// **A sweep draws the rectangle it is picking by.** Reported as a selection
/// that showed no selection box: notes went blue when the button came up and
/// nothing on the way there said what the drag had covered.
///
/// The mark is the list's own selection band, so what is left to check is that
/// it and the pick agree once the browser has laid both out - which is a
/// question about two sets of boxes and is what no reading of the source
/// answers. It is asked at the opening zoom and again with the keyboard zoomed
/// out and panned under the drag, because the mark is placed from the window the
/// roll is showing and a mark that ignored either would stand a row off.
#[tracing::instrument(skip_all)]
pub async fn a_sweep_draws_the_marquee_it_is_picking_by(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    sweep_the_pane(driver).await?;
    driver.wait_count(EDITOR_BAND, 1).await?;
    driver.wait_count(LANE_BAND, 1).await?;

    marquee_agrees_with_the_picks(driver, "at the opening zoom").await?;
    driver.snapshot("piano-roll-marquee").await?;

    driver.drop_held().await?;
    driver.wait_count(EDITOR_BAND, 0).await?;
    driver.wait_count(LANE_BAND, 0).await?;

    ensure!(
        !driver
            .find_all(By::Css(EDITOR_PICKED_NOTE))
            .await?
            .is_empty(),
        "the sweep let go of its selection along with its marquee"
    );

    for _ in 0..3 {
        driver.find_one_by(EDITOR_PITCH_OUT).await?.click().await?;
    }

    let roll = driver.find_one_by(EDITOR_ROLL).await?;

    for _ in 0..2 {
        driver.wheel_alt(&roll, 120.0, true).await?;
    }

    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;

    sweep_the_pane(driver).await?;
    driver.wait_count(EDITOR_BAND, 1).await?;

    marquee_agrees_with_the_picks(driver, "zoomed out and panned").await?;

    driver.drop_held().await?;
    driver.wait_count(EDITOR_BAND, 0).await?;

    Ok(())
}

/// **A cancelled sweep takes its marquee with it.** The button is never let go:
/// the pointer is cancelled under it, which is what a browser does when the
/// gesture is taken away mid-drag, and the mouse-up that eventually arrives must
/// not put the mark back.
///
/// The pane then sweeps again and draws a band, which is the proof the mouse-up
/// did arrive: a button still held from the first sweep cannot be pressed a
/// second time, so the second sweep would never begin.
#[tracing::instrument(skip_all)]
pub async fn a_cancelled_sweep_takes_its_marquee_with_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    sweep_the_pane(driver).await?;
    driver.wait_count(EDITOR_BAND, 1).await?;

    driver
        .cancel_pointer(&driver.find_one_by(".livemix-tracks-lanes").await?)
        .await?;

    driver.wait_count(EDITOR_BAND, 0).await?;
    driver.wait_count(LANE_BAND, 0).await?;

    driver.drop_held().await?;
    driver.wait_count(EDITOR_BAND, 0).await?;

    sweep_the_pane(driver).await?;
    driver.wait_count(EDITOR_BAND, 1).await?;

    driver.drop_held().await?;
    driver.wait_count(EDITOR_BAND, 0).await?;

    Ok(())
}

/// **A sweep that stays inside one row picks the note in that row.**
///
/// A sweep is measured where the pointer is, and the reading a lane's top gives
/// is the pitch drawn there, so a row runs from its own pitch down to the
/// semitone beneath it and a press halfway down a row reads half a semitone
/// short of the pitch it is over. Asking for the whole semitones *between* two
/// such readings covers nothing until the drag has crossed an entire row, which
/// is a rectangle standing squarely over a note and not picking it. Nothing
/// about that is visible in a wide sweep, which crosses rows anyway, so this one
/// begins in a row and stays in it.
///
/// The drag is level, so the mark it draws is a line rather than a box, and what
/// is checked of it is that the line lies in the row it picked and reaches
/// across the note there. A mark snapped up to the whole row would say more than
/// the gesture did; the lane's own selection band is the raw sweep too, and
/// picks every take it touches the same way.
#[tracing::instrument(skip_all)]
pub async fn a_sweep_inside_one_row_picks_that_rows_note(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let over = roll.rect().await?;

    let notes = editor_note_boxes(driver).await?;

    let note = notes
        .last()
        .context("the pane is drawing no note to sweep over")?;

    let from_x = note.left - 8.0 - (over.x + over.width / 2.0);
    let from_y = (note.top + note.bottom) / 2.0 - (over.y + over.height / 2.0);
    let across = note.right - note.left + 16.0;

    roll.drag_from_by(from_x as i64, from_y as i64, across as i64, 0)
        .await?;

    driver.wait_count(EDITOR_BAND, 1).await?;

    let wanted = vec![note.pitch.to_string()];

    driver
        .wait_until(
            "the sweep to pick the note whose row it is in",
            async || {
                Ok(driver
                    .find_all_attrs(EDITOR_PICKED_NOTE, "data-note")
                    .await?
                    == wanted)
            },
        )
        .await?;

    let mark = driver.find_one_by(EDITOR_BAND).await?.rect().await?;

    ensure!(
        mark.y >= note.top - 1.0 && mark.y + mark.height <= note.bottom + 1.0,
        "the mark runs {}..{} where the row it picked is {}..{}",
        mark.y,
        mark.y + mark.height,
        note.top,
        note.bottom
    );

    ensure!(
        mark.x <= note.left + 1.0 && mark.x + mark.width >= note.right - 1.0,
        "the mark runs {}..{} and does not reach across the note at {}..{}",
        mark.x,
        mark.x + mark.width,
        note.left,
        note.right
    );

    driver.drop_held().await?;
    driver.wait_count(EDITOR_BAND, 0).await?;

    Ok(())
}

/// How much colour a painted pixel carries, which is what a saturation is once
/// the theme has decided how light the thing is.
fn chroma([red, green, blue]: [f64; 3]) -> f64 {
    red.max(green).max(blue) - red.min(green).min(blue)
}

/// How far apart two painted colours are, which is what says whether one is told
/// from the other at all.
fn apart(one: [f64; 3], other: [f64; 3]) -> f64 {
    one.iter()
        .zip(&other)
        .map(|(one, other)| (one - other).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// **A take's ground carries less colour than the notes on it.** Reported as a
/// MIDI take whose background was too intrusive, which the pane made worse: a
/// take there fills its lane, so the field the notes, the marquee and the
/// playhead are read against is the whole of the drawing rather than a strip.
///
/// The ground still has to say where the take is, so it is also measured against
/// the pane it stands on. Both are read off the browser rather than off the
/// stylesheet, because every colour here is a `color-mix()` the theme resolves
/// and neither claim can be made about the source text. Which theme is being
/// read is `E2E_THEME`'s to say; the two claims are meant to hold in either.
#[tracing::instrument(skip_all)]
pub async fn a_takes_ground_carries_less_colour_than_its_notes(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let take = driver.find_first(EDITOR_TAKE).await?;
    let note = driver.find_first(EDITOR_NOTE).await?;
    let pane = driver.find_first(".livemix-tracks-editor").await?;

    let ground = driver.painted(&take, "background-color").await?;
    let drawn = driver.painted(&note, "background-color").await?;
    let desk = driver.painted(&pane, "background-color").await?;

    ensure!(
        chroma(ground) < chroma(drawn),
        "the take's ground {ground:?} carries more colour than the notes \
         drawn on it at {drawn:?}"
    );

    ensure!(
        apart(ground, desk) > 10.0,
        "the take's ground {ground:?} is not told from the pane it stands \
         on at {desk:?}, so nothing says how far the take reaches"
    );

    driver.snapshot("piano-roll-take-ground").await?;

    Ok(())
}

/// Where each note the pane is drawing starts and how long it is, which is
/// what names one: a run is told from the notes that were already there by
/// which pairs are new.
async fn editor_notes(driver: &TestDriver) -> Result<Vec<(u64, u64)>> {
    let at = driver.find_all_attrs(EDITOR_NOTE, "data-at").await?;
    let len = driver.find_all_attrs(EDITOR_NOTE, "data-len").await?;

    Ok(at
        .iter()
        .zip(&len)
        .filter_map(|(at, len)| Some((at.parse().ok()?, len.parse().ok()?)))
        .collect())
}

/// **The brush draws one note, from the press to the release.** A press puts a
/// note down where it landed and the drag stretches that same note out to
/// wherever the button is let go; painting is not a way to lay a line of notes
/// at once.
///
/// The bounds are checked against the gesture in pixels rather than in frames,
/// because that is what the claim is about: the note the pane draws stands
/// between the two points the pointer named. Snapping rounds each end to the
/// nearest grid line, so a whole step is what either end is allowed to have
/// moved.
///
/// One press is also one step of the history, which is what the undo at the end
/// says: a gesture that had written a note per grid cell would need a press of
/// it per cell to take back.
#[tracing::instrument(skip_all)]
pub async fn the_brush_draws_one_note_from_the_press_to_the_release(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let (across, grid) = scale(driver).await?;
    ensure!(grid > 0, "a grid step of no frames");

    roll_tool(driver, "paint").await?;
    driver.wait_count(&roll_lit("paint"), 1).await?;
    driver.wait_count(EDITOR_TOOL_LIT, 1).await?;

    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let over = roll.rect().await?;

    let was = editor_notes(driver).await?;

    let from = -(over.width / 3.0) as i64;
    let by = (over.width / 3.0) as i64;

    let press = over.x + over.width / 2.0 + from as f64;
    let release = press + by as f64;

    roll.drag_from_by(from, -(over.height * 0.3) as i64, by, 0)
        .await?;

    driver.drop_held().await?;

    let laid = async || Ok::<_, anyhow::Error>(new_notes(editor_notes(driver).await?, &was));

    driver
        .wait_until("the brush to draw a note as long as the drag", async || {
            Ok(laid().await?.iter().any(|(_, len)| *len > grid))
        })
        .await?;

    let drawn = laid().await?;

    ensure!(
        drawn.len() == 1,
        "the brush laid {} note(s) where one press is one note: {drawn:?}",
        drawn.len()
    );

    driver.snapshot("tracks-note-painted-one").await?;

    let (_, len) = drawn[0];
    let (left, right) = new_note(driver, &was).await?;

    let slack = across / 2.0 + 4.0;

    ensure!(
        (left - press).abs() <= slack,
        "the note was drawn from {left} where the press landed at {press}"
    );

    ensure!(
        (right - release).abs() <= slack,
        "the note was drawn to {right} where the button was let go at {release}"
    );

    ensure!(
        len > grid,
        "a drag across {} grid steps drew a note of {len} frames",
        (by as f64 / across).round()
    );

    undo(driver).await?;

    driver
        .wait_until(
            "one step back to take the whole painted note away",
            async || Ok(editor_notes(driver).await? == was),
        )
        .await?;

    roll_tool(driver, "drag").await?;
    driver.wait_count(&roll_lit("drag"), 1).await?;
    driver.wait_count(EDITOR_TOOL_LIT, 1).await?;

    let held = editor_starts(driver).await?.len();

    roll.click_by((over.width / 4.0) as i64, (over.height * 0.3) as i64)
        .await?;

    driver.drop_held().await?;

    ensure!(
        editor_starts(driver).await?.len() == held,
        "a press under the drag tool painted a note anyway"
    );

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn pointercancel_abandons_a_painted_note(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    abandon_painted_note(driver, session, false).await
}

#[tracing::instrument(skip_all)]
pub async fn escape_abandons_a_painted_note(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    abandon_painted_note(driver, session, true).await
}

/// Cancellation must remove the preview before mouse-up, and leave nothing
/// to commit when that mouse-up eventually arrives. Reload checks server state.
async fn abandon_painted_note(
    driver: &mut TestDriver,
    session: &mut Session,
    escape: bool,
) -> Result<()> {
    open_editor(driver, session).await?;
    roll_tool(driver, "paint").await?;
    let was = editor_notes(driver).await?;
    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let over = roll.rect().await?;
    roll.drag_from_by(
        -(over.width / 3.0) as i64,
        -(over.height * 0.3) as i64,
        (over.width / 3.0) as i64,
        0,
    )
    .await?;
    driver.wait_count(EDITOR_NOTE, was.len() + 1).await?;

    if escape {
        driver
            .press_key_on(".livemix-tracks-lanes", "Escape")
            .await?;
    } else {
        // The editor captures its pointer on the timeline, which owns the
        // move, release and cancellation handlers for both views.
        driver
            .cancel_pointer(&driver.find_one_by(".livemix-tracks-lanes").await?)
            .await?;
    }
    driver
        .wait_until(
            "cancellation to discard the painted note preview",
            async || Ok(editor_notes(driver).await? == was),
        )
        .await?;
    driver.drop_held().await?;
    ensure!(
        editor_notes(driver).await? == was,
        "mouse-up wrote a cancelled note"
    );

    driver.reload().await?;
    driver.wait_count(TAKE, 1).await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_ROLL, 1).await?;
    driver.wait_count(EDITOR_NOTE, was.len()).await?;
    ensure!(
        editor_notes(driver).await? == was,
        "cancellation changed stored notes"
    );

    // A fresh gesture must still commit normally after the cancelled one.
    roll_tool(driver, "paint").await?;
    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let over = roll.rect().await?;
    roll.drag_from_by(
        -(over.width / 3.0) as i64,
        -(over.height * 0.3) as i64,
        (over.width / 3.0) as i64,
        0,
    )
    .await?;
    driver.drop_held().await?;
    driver.wait_count(EDITOR_NOTE, was.len() + 1).await?;
    undo(driver).await?;
    driver
        .wait_until("undo to remove the next committed note", async || {
            Ok(editor_notes(driver).await? == was)
        })
        .await?;
    Ok(())
}

/// Which of the notes the pane is drawing were not there before the gesture.
fn new_notes(notes: Vec<(u64, u64)>, was: &[(u64, u64)]) -> Vec<(u64, u64)> {
    notes
        .into_iter()
        .filter(|note| !was.contains(note))
        .collect()
}

/// **Which pixels the pane draws the one new note between**, left edge and
/// right, which is what says whether the gesture landed where it was aimed.
async fn new_note(driver: &TestDriver, was: &[(u64, u64)]) -> Result<(f64, f64)> {
    for note in driver.find_all(By::Css(EDITOR_NOTE)).await? {
        let at = note.attr("data-at").await?.parse();
        let len = note.attr("data-len").await?.parse();

        let (Ok(at), Ok(len)) = (at, len) else {
            continue;
        };

        if was.contains(&(at, len)) {
            continue;
        }

        let rect = note.rect().await?;
        return Ok((rect.x, rect.x + rect.width));
    }

    bail!("the pane is drawing no note the brush did not draw")
}

/// How tall one semitone is drawn in the pane, read off the first note the
/// roll draws: the fewer notes the keyboard shows, the taller a row.
async fn note_row(driver: &TestDriver) -> Result<f64> {
    Ok(driver
        .find_all(By::Css(EDITOR_NOTE))
        .await?
        .first()
        .context("the pane is drawing no notes")?
        .rect()
        .await?
        .height)
}

/// **The keyboard the roll shows is worked from the bar.** Zooming it out was
/// Alt and a scroll and nothing said so; the bar says it, and the fit beside it
/// gives the range back.
#[tracing::instrument(skip_all)]
pub async fn the_bar_shows_more_of_the_keyboard_and_fits_it_back(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let was = note_row(driver).await?;

    for _ in 0..3 {
        driver.find_one_by(EDITOR_PITCH_OUT).await?.click().await?;
    }

    driver
        .wait_until("more of the keyboard to be on screen", async || {
            Ok(note_row(driver).await? < was * 0.9)
        })
        .await?;

    driver.find_one_by(EDITOR_PITCH_FIT).await?.click().await?;

    driver
        .wait_until("the fit to give the range back", async || {
            Ok((note_row(driver).await? - was).abs() < 1.0)
        })
        .await?;

    Ok(())
}

/// **A take's own menu opens the pane on that take**, and leaves the rest of
/// the lane out of it. Edit notes means two things by design - the lane's row
/// opens the whole track - so the take is cut in two first and the count is
/// what says which of the two happened.
#[tracing::instrument(skip_all)]
pub async fn a_takes_menu_opens_the_editor_on_that_take_alone(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let (across, _) = scale(driver).await?;

    take_up(driver, "cut").await?;

    let take = driver.find_one_by(TAKE).await?;
    let rect = take.rect().await?;

    take.click_by(
        (across * 1.25 - rect.width / 2.0).round() as i64,
        -(rect.height / 2.0) as i64 + 2,
    )
    .await?;

    driver.wait_count(TAKE, 2).await?;
    take_up(driver, "hand").await?;

    driver
        .find_all(By::Css(TAKE))
        .await?
        .first()
        .context("the cut left no first take")?
        .context_click()
        .await?;

    driver.find_one_by(TAKE_EDIT_NOTES).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;

    driver.wait_count(EDITOR_TAKE, 1).await?;

    let alone = driver.find_all(By::Css(EDITOR_NOTE)).await?.len();

    ensure!(
        alone > 0,
        "the pane opened on a take drew none of its notes"
    );

    // **The head answers with the take, because the take is what was asked
    // about.** It names the recording, and the readouts beside it say where the
    // take sits and how much is in it - none of which the roll says.
    driver.wait_count(EDITOR_TAKE_HEAD, 1).await?;
    driver.wait_count(EDITOR_TRACK_MUTE, 0).await?;

    let file = driver.find_one_by(EDITOR_TAKE_FILE).await?.text().await?;
    ensure!(!file.is_empty(), "the head named no recording");

    let readouts = driver.find_all_texts(EDITOR_TAKE_READOUT).await?;

    ensure!(
        readouts.len() == 3,
        "the head read {readouts:?} rather than a start, a length and a count"
    );

    ensure!(
        readouts.get(2).map(String::as_str) == Some(alone.to_string().as_str()),
        "the head counted {:?} notes where the roll drew {alone}",
        readouts.get(2)
    );

    driver.snapshot("tracks-note-editor-one-take").await?;
    for (width, size) in [(1600, "wide"), (320, "narrow")] {
        driver.set_window_size(width, 900).await?;
        driver.snapshot(&format!("take-readout-{size}")).await?;
    }
    driver.set_window_size(1600, 900).await?;

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_TAKE, 2).await?;

    ensure!(
        driver.find_all(By::Css(EDITOR_NOTE)).await?.len() > alone,
        "the lane's own row drew no more notes than the one take did"
    );

    // **And the head follows the scope back.** A pane on the whole track is
    // somewhere to work on the track, so the head carries the track's own
    // controls and stops describing a take it is no longer alone on.
    driver.wait_count(EDITOR_TAKE_HEAD, 0).await?;
    driver.wait_count(EDITOR_TRACK_MUTE, 1).await?;

    Ok(())
}

/// How hard each note the pane is drawing was struck, in the order the roll
/// draws them.
async fn editor_velocities(driver: &TestDriver) -> Result<Vec<String>> {
    driver.find_all_attrs(EDITOR_STEM, "data-velocity").await
}

/// The first stem the pane's velocity lane draws, which is the one every
/// gesture in the reset test is aimed at.
async fn first_stem(driver: &TestDriver) -> Result<e2e::TestElement> {
    driver.find_first(EDITOR_STEM).await
}

/// **A double-click on a stem puts that note back to the default velocity**,
/// which is the roll's own and is not the Keyboard window's. A stem dragged
/// somewhere unhelpful has a way home that is not another careful drag.
#[tracing::instrument(skip_all)]
pub async fn a_double_click_on_a_stem_puts_the_velocity_back(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let was = editor_velocities(driver).await?;

    let stem = first_stem(driver).await?;
    let over = stem.rect().await?;

    stem.drag_by(0, -(over.height / 2.0).max(8.0) as i64)
        .await?;
    driver.drop_held().await?;

    driver
        .wait_until("the drag to change a velocity", async || {
            Ok(editor_velocities(driver)
                .await?
                .first()
                .is_some_and(|now| Some(now) != was.first()))
        })
        .await?;

    let moved = editor_velocities(driver).await?;

    ensure!(
        moved.first().is_some_and(|now| now != DEFAULT_VELOCITY),
        "the drag left the stem on the default, so the reset proves nothing: \
         {moved:?}"
    );

    first_stem(driver).await?.double_click().await?;

    driver
        .wait_until("the double-click to put the velocity back", async || {
            Ok(editor_velocities(driver)
                .await?
                .first()
                .is_some_and(|now| now == DEFAULT_VELOCITY))
        })
        .await?;

    let put = editor_velocities(driver).await?;

    ensure!(
        put.len() == moved.len(),
        "the reset changed how many notes the take carries: {put:?}"
    );

    ensure!(
        put[1..] == moved[1..],
        "the reset moved a stem it was not aimed at: {put:?} against {moved:?}"
    );

    Ok(())
}

/// **A key of the pane's keyboard records a note that lasts as long as it is
/// held**, once the desk is capturing.
///
/// The keyboard is an input rather than a drawing tool: a press is played into
/// the lane, and the desk records it on exactly the terms it records a keyboard
/// plugged into the strip. So this arms the lane, arms the transport and rolls
/// the tape before pressing anything, which is the whole of what the gate asks
/// for.
///
/// **Two presses at one pitch, and no step back between them**, because the
/// tape is moving: the second lands further down it than the first and is a
/// different note for that reason alone. What is asserted is the property the
/// length has to have, which is that holding longer records a longer note. An
/// exact number would be asserting the speed of a socket.
#[tracing::instrument(skip_all)]
pub async fn a_key_on_the_editors_keyboard_records_a_held_note(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let seeded = capturing_midi_lane(driver, session).await?;

    // Far apart, because the tape moves while the browser is being driven: a
    // press and its release are several round trips apart whatever the hold
    // asks for, and two holds that differ by less than that overhead would be
    // asserting the speed of a socket rather than the length of a note.
    let mut lengths = Vec::new();

    for held in [200u64, 2_500] {
        let key = driver.find_one_by(EDITOR_MIDDLE_C).await?;

        key.drag_by(0, 0).await?;
        driver.wait_count(EDITOR_KEY_HELD, 1).await?;

        tokio::time::sleep(std::time::Duration::from_millis(held)).await;
        driver.drop_held().await?;
        driver.wait_count(EDITOR_KEY_HELD, 0).await?;

        lengths.push(held);
    }

    // Stopped before the notes are read: the take is still growing while the
    // tape rolls, and what it holds is settled when it is closed.
    driver.find_one_by(TRANSPORT_STOP).await?.click().await?;

    driver
        .wait_until("the held keys to be recorded", async || {
            Ok(recorded_notes(driver, &seeded).await?.len() >= 2)
        })
        .await?;

    let recorded = recorded_notes(driver, &seeded).await?;

    ensure!(
        recorded.len() == 2,
        "two presses recorded {recorded:?}, which is not two notes"
    );

    ensure!(
        recorded[1].1 > recorded[0].1,
        "holding a key longer did not record a longer note: {recorded:?} \
         against holds of {lengths:?}ms"
    );

    driver.snapshot("tracks-note-recorded-in").await?;

    Ok(())
}

/// **A held key is on the take while it is still held, and grows there.** The
/// note is not something the release produces: it is on the tape from the press
/// onward, and what the hold does is make it longer.
///
/// That is read while the key is down and the tape is rolling, never after a
/// stop. A reading taken once the transport is stopped cannot tell a note that
/// grew under the hand from one the release wrote all at once, and those are
/// different products: the second gives a player no sight of what they are
/// recording until it is too late to stop.
///
/// Two readings under one unbroken hold, so what is asserted is growth rather
/// than presence. The key is still down when the second is taken, checked
/// rather than assumed, because a note that stopped growing because the press
/// was dropped would otherwise read as a note that stopped growing.
///
/// **And two more after the release**, with the tape still rolling, because
/// growth that never stops is not a note either. What the release does is end
/// it: the length settles where the key came up and stays there.
#[tracing::instrument(skip_all)]
pub async fn a_held_key_is_on_the_take_before_it_is_let_go(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let seeded = capturing_midi_lane(driver, session).await?;

    let key = driver.find_one_by(EDITOR_MIDDLE_C).await?;

    key.drag_by(0, 0).await?;
    driver.wait_count(EDITOR_KEY_HELD, 1).await?;

    driver
        .wait_until(
            "the held note to be on the take while it is held",
            async || Ok(!recorded_notes(driver, &seeded).await?.is_empty()),
        )
        .await?;

    let first = recorded_notes(driver, &seeded).await?;

    driver
        .snapshot("tracks-note-recording-under-the-hand")
        .await?;

    // Long enough that the growth is the tape moving rather than the jitter of
    // one round trip.
    tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;

    let grown = recorded_notes(driver, &seeded).await?;

    ensure!(
        driver.find_all(By::Css(EDITOR_KEY_HELD)).await?.len() == 1,
        "the key was let go of before the second reading, so growth proves nothing"
    );

    driver.drop_held().await?;
    driver.wait_count(EDITOR_KEY_HELD, 0).await?;

    ensure!(
        first.len() == 1 && grown.len() == 1,
        "one held key put {first:?} on the take and then {grown:?}, which is not one note"
    );

    ensure!(
        grown[0].0 == first[0].0,
        "the held note moved while it was held: {first:?} became {grown:?}"
    );

    ensure!(
        grown[0].1 > first[0].1,
        "the held note did not grow while the key was down: {first:?} against {grown:?}"
    );

    // And the release is what ends it. The tape is still rolling here, so a note
    // that went on growing after the key came up would be one nothing closed.
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;

    let settled = recorded_notes(driver, &seeded).await?;

    tokio::time::sleep(std::time::Duration::from_millis(1_200)).await;

    let after = recorded_notes(driver, &seeded).await?;

    ensure!(
        settled == after,
        "the note kept growing after the key was let go: {settled:?} became {after:?}"
    );

    ensure!(
        settled.len() == 1 && settled[0].1 >= grown[0].1,
        "the release cut the note back rather than ending it: {grown:?} became {settled:?}"
    );

    Ok(())
}

/// **Nothing is recorded unless all three are open**: the lane armed, the
/// transport recording, and the tape rolling.
///
/// Each is taken away on its own and the same press is made, so that what fails
/// names which one was missing rather than that some combination did not work.
/// The gates themselves are held to in `livemix`, where the arm the answer is
/// read off lives; what a browser can say is that a press through the whole
/// stack lands on the same answer.
///
/// **The press still sounds every time**, which is read off the bus's own
/// reading rather than off the roll: playing a pitch and recording one are two
/// paths, and a keyboard that went quiet whenever the tape was stopped would be
/// unusable for what it is mostly used for.
///
/// **On a lane with nothing on it**, because that reading is the last message
/// the bus heard and not a history of them. Two of these three iterations leave
/// the tape rolling, so a seeded take would be playing its own notes into the
/// same cell and the press would only be read there when it happened to land
/// last. See [`capturing_bare_midi_lane`].
///
/// **It ends with every gate open and the press recording**, which is what
/// makes the three refusals mean anything. Each of them asserts an absence, and
/// an absence is what a press that never reached the desk would produce as
/// well - so a test with only those three would pass just as happily against a
/// keyboard wired to nothing at all.
#[tracing::instrument(skip_all)]
pub async fn a_key_records_nothing_unless_every_gate_is_open(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    capturing_bare_midi_lane(driver).await?;

    // Rolling and recording on an armed lane, which is the state the gates are
    // taken away from one at a time.
    for missing in [Gate::Arm, Gate::Record, Gate::Play] {
        set_gate(driver, missing, false).await?;

        let key = driver.find_one_by(EDITOR_MIDDLE_C).await?;
        key.drag_by(0, 0).await?;
        driver.wait_count(EDITOR_KEY_HELD, 1).await?;
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        driver.drop_held().await?;
        driver.wait_count(EDITOR_KEY_HELD, 0).await?;

        // The pitch sounded even though nothing recorded it, which is the half
        // that has to survive the gate.
        driver.windows_run("toolbar-mixers", "mixers-open").await?;
        driver.wait_texts(MIDI_EVENT, ["C4"]).await?;
        driver.wait_texts(MIDI_AMOUNT, ["off"]).await?;
        driver.open_window(TRACKS_ENTRY).await?;
        show_pane(driver).await?;

        let recorded = editor_notes(driver).await?;

        ensure!(
            recorded.is_empty(),
            "a press was recorded with {missing:?} missing: {recorded:?}"
        );

        set_gate(driver, missing, true).await?;
    }

    // And with all three open, the same press records. Without this the three
    // above prove nothing: a press that never reached the desk at all would
    // record nothing every time and pass each of them.
    let key = driver.find_one_by(EDITOR_MIDDLE_C).await?;

    key.drag_by(0, 0).await?;
    driver.wait_count(EDITOR_KEY_HELD, 1).await?;
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    driver.drop_held().await?;
    driver.wait_count(EDITOR_KEY_HELD, 0).await?;

    driver
        .wait_until(
            "the press to be recorded with every gate open",
            async || Ok(!editor_notes(driver).await?.is_empty()),
        )
        .await?;

    Ok(())
}

/// One of the three answers that decide whether a press is recorded, as the
/// browser reaches it.
#[derive(Debug, Clone, Copy)]
enum Gate {
    /// The lane's own arm, which lives on the strip it taps.
    Arm,
    /// The transport's record arm.
    Record,
    /// The tape rolling.
    Play,
}

const TRANSPORT_PLAY: &str = ".livemix-toolbar-transport [data-test='play']";
const TRANSPORT_STOP: &str = ".livemix-toolbar-transport [data-test='stop']";
const TRANSPORT_RECORD: &str = ".livemix-toolbar-transport [data-test='record']";

/// Open one gate or shut it. The lane's arm is on its strip and the other two
/// are on the toolbar's transport, which is why this is not three presses of one row.
async fn set_gate(driver: &mut TestDriver, gate: Gate, open: bool) -> Result<()> {
    match gate {
        Gate::Arm => {
            driver.windows_run("toolbar-mixers", "mixers-open").await?;
            driver.context_press_nth(MIDI_BUS_MENU, 0).await?;
            driver
                .press_nth("menu block[data-test='strip-arm']", 0)
                .await?;
            driver.press_key(Key::Escape).await?;
            driver.wait_count("menu", 0).await?;
            driver.open_window(TRACKS_ENTRY).await?;
            show_pane(driver).await?;
        }
        Gate::Record => {
            driver.find_one_by(TRANSPORT_RECORD).await?.click().await?;
        }
        Gate::Play => match open {
            true => driver.find_one_by(TRANSPORT_PLAY).await?.click().await?,
            false => driver.find_one_by(TRANSPORT_STOP).await?.click().await?,
        },
    }

    Ok(())
}

/// **The notes of everything the lane recorded**, which is whatever the pane
/// draws that the seeded import did not put there.
///
/// **Taken away by value rather than by position.** The pane draws the take it
/// recorded before the one that was imported, so counting the seeded notes off
/// the front reads the wrong end of the list -- and reads it as a pass, because
/// what is left is still notes.
async fn recorded_notes(driver: &TestDriver, seeded: &[(u64, u64)]) -> Result<Vec<(u64, u64)>> {
    let all = editor_notes(driver).await?;
    Ok(all
        .into_iter()
        .filter(|note| !seeded.contains(note))
        .collect())
}

/// **Bring the note pane back up**, which going to another window and back
/// takes down. The gates are not all in one window -- the lane's arm is on its
/// strip and the reading that says a press sounded is beside it -- so the pane
/// is re-established rather than assumed.
async fn show_pane(driver: &TestDriver) -> Result<()> {
    driver.wait_count(LANE_HEAD, 1).await?;

    if driver.find_all(By::Css(EDITOR)).await?.is_empty() {
        driver.find_one_by(LANE_NAME).await?.double_click().await?;
    }

    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_MIDDLE_C, 1).await?;
    Ok(())
}

/// **A MIDI lane with every gate open**, which is what a press has to be made
/// against before it records anything: the lane armed by its strip, the
/// transport armed, and the tape rolling.
async fn capturing_midi_lane(
    driver: &mut TestDriver,
    session: &e2e::Session,
) -> Result<Vec<(u64, u64)>> {
    one_midi_lane(driver, session).await?;

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;
    driver.wait_count(EDITOR_MIDDLE_C, 1).await?;

    // Read before anything rolls, so what a press adds is told apart from what
    // the import put there by value rather than by where it is drawn.
    let seeded = editor_notes(driver).await?;

    driver.find_one_by(TRANSPORT_RECORD).await?.click().await?;
    driver.find_one_by(TRANSPORT_PLAY).await?.click().await?;

    driver
        .wait_until("the tape to be rolling", async || {
            driver.find_one_by(TRANSPORT_PLAY).await?.pressed().await
        })
        .await?;

    Ok(seeded)
}

async fn start_growing_capture(driver: &mut TestDriver) -> Result<()> {
    capturing_bare_midi_lane(driver).await?;
    driver
        .find_one_by(EDITOR_MIDDLE_C)
        .await?
        .drag_by(0, 0)
        .await?;
    driver.wait_count(EDITOR_NOTE, 1).await?;
    driver.drop_held().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn capture_rejects_take_mute(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    start_growing_capture(driver).await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    ensure!(
        driver
            .find_one_by(TAKE_MUTE)
            .await?
            .attr("aria-disabled")
            .await?
            == "true"
    );
    ensure!(
        driver
            .find_one_by(TAKE_MUTE)
            .await?
            .attr("title")
            .await?
            .contains("Stop recording")
    );
    driver.find_one_by(TAKE_MUTE).await?.click().await?;
    driver.close_menu().await?;
    let earlier: u64 = driver
        .find_one_by(TAKE)
        .await?
        .attr("data-len")
        .await?
        .parse()?;
    driver
        .wait_until("capture to grow after the mute request", async || {
            let len: u64 = driver
                .find_one_by(TAKE)
                .await?
                .attr("data-len")
                .await?
                .parse()?;
            Ok(len > earlier + 4_800)
        })
        .await?;
    driver.find_one_by(TRANSPORT_STOP).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    driver.reload().await?;
    driver.wait_count(TAKE, 1).await?;
    ensure!(
        driver.find_all(By::Css(TAKE_MUTED)).await?.is_empty(),
        "mute was accepted during capture and recorded a placement with unfinished lengths"
    );
    let len = driver.find_one_by(TAKE).await?.attr("data-len").await?;
    undo(driver).await?;
    driver.wait_count(TAKE, 0).await?;
    redo(driver).await?;
    driver.wait_count(TAKE, 1).await?;
    ensure!(driver.find_one_by(TAKE).await?.attr("data-len").await? == len);
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    // The same control remains usable after the writer finishes.
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_MUTE).await?.click().await?;
    driver.wait_count(TAKE_MUTED, 1).await?;
    driver.close_menu().await?;
    undo(driver).await?;
    driver.wait_count(TAKE_MUTED, 0).await?;
    ensure!(driver.find_one_by(TAKE).await?.attr("data-len").await? == len);
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn capture_rejects_lane_removal(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    start_growing_capture(driver).await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.find_one_by(CONFIG_FILE_MENU).await?.click().await?;

    ensure!(
        driver
            .find_one_by(CONFIG_REMOVE)
            .await?
            .attr("aria-disabled")
            .await?
            == "true"
    );
    ensure!(
        driver
            .find_one_by(CONFIG_REMOVE)
            .await?
            .attr("title")
            .await?
            .contains("Stop recording")
    );
    driver.find_one_by(CONFIG_REMOVE).await?.click().await?;
    driver.wait_count(CONFIG_REMOVE_CONFIRM, 0).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    // The refused press leaves the menu standing, and an open menu covers the
    // page with a catcher, so the transport below it cannot be reached until
    // the menu is closed.
    driver.close_menu().await?;
    driver.find_one_by(TRANSPORT_STOP).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    let len = driver.find_one_by(TAKE).await?.attr("data-len").await?;

    driver.find_one_by(CONFIG_FILE_MENU).await?.click().await?;
    driver.find_one_by(CONFIG_REMOVE).await?.click().await?;
    driver
        .find_one_by(CONFIG_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(LANE_HEAD, 0).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.context_press_nth(MIDI_BUS_MENU, 0).await?;
    ensure!(
        !driver
            .find_one_by("menu block[data-test='strip-arm']")
            .await?
            .pressed()
            .await?,
        "removing the last armed lane left its strip armed in the requesting browser"
    );
    driver.close_menu().await?;
    driver.open_window(TRACKS_ENTRY).await?;
    undo(driver).await?;
    driver.wait_count(TAKE, 1).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    ensure!(driver.find_one_by(TAKE).await?.attr("data-len").await? == len);
    redo(driver).await?;
    driver.wait_count(LANE_HEAD, 0).await?;
    Ok(())
}

/// A completed recording is one undo step, and redo restores its final length and notes.
#[tracing::instrument(skip_all)]
pub async fn a_recorded_take_undoes_whole_and_redoes_with_its_notes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    capturing_bare_midi_lane(driver).await?;
    let key = driver.find_one_by(EDITOR_MIDDLE_C).await?;
    key.drag_by(0, 0).await?;
    driver.wait_count(EDITOR_KEY_HELD, 1).await?;
    driver.wait_count(EDITOR_NOTE, 1).await?;
    let first = editor_notes(driver).await?;
    driver
        .wait_until("the recording to grow while the key is held", async || {
            let notes = editor_notes(driver).await?;
            Ok(notes.len() == 1 && notes[0].1 > first[0].1)
        })
        .await?;
    driver.drop_held().await?;
    driver.wait_count(EDITOR_KEY_HELD, 0).await?;
    driver.find_one_by(TRANSPORT_STOP).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    driver.wait_count(TAKE, 1).await?;
    let take = driver.find_one_by(TAKE).await?;
    let id = take.attr("data-snippet").await?;
    let len = take.attr("data-len").await?;
    ensure!(len.parse::<u64>()? > 0);
    let notes = editor_notes(driver).await?;
    ensure!(notes.len() == 1 && notes[0].1 > 0);

    undo(driver).await?;
    driver.wait_count(TAKE, 0).await?;
    driver.wait_count(EDITOR_NOTE, 0).await?;
    redo(driver).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.find_one_by(TAKE).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_NOTE, 1).await?;
    let restored_notes = editor_notes(driver).await?;
    // The live note fetch can still be showing the held note's earlier length
    // when Stop arrives. The finalized note must preserve all of that material.
    ensure!(restored_notes[0].0 == notes[0].0);
    ensure!(restored_notes[0].1 >= notes[0].1);
    let restored = driver.find_one_by(TAKE).await?;
    ensure!(restored.attr("data-snippet").await? == id);
    ensure!(restored.attr("data-len").await? == len);
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    undo(driver).await?;
    driver.wait_count(TAKE, 0).await?;
    redo(driver).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.find_one_by(TAKE).await?.double_click().await?;
    driver.wait_count(EDITOR_NOTE, 1).await?;
    ensure!(editor_notes(driver).await? == restored_notes);
    Ok(())
}

/// **Every gate open on a lane with nothing on it**, for the one thing
/// [`capturing_midi_lane`] cannot be used to ask: what the desk *heard*.
///
/// The strip's reading latches the last message that reached the bus and
/// nothing more, so under a rolling tape a seeded take is a second voice
/// writing into the same cell. A press asserted against that cell is racing the
/// take's own notes, and the take wins whenever one of them lands second. With
/// nothing to play back the only thing that can reach the bus is the press.
async fn capturing_bare_midi_lane(driver: &mut TestDriver) -> Result<()> {
    bare_midi_lane(driver).await?;

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_MIDDLE_C, 1).await?;

    driver.find_one_by(TRANSPORT_RECORD).await?.click().await?;
    driver.find_one_by(TRANSPORT_PLAY).await?.click().await?;

    driver
        .wait_until("the tape to be rolling", async || {
            driver.find_one_by(TRANSPORT_PLAY).await?.pressed().await
        })
        .await?;

    Ok(())
}

/// Making a bus that carries notes and nothing else, and its own strip.
///
/// **A bus rather than an input**, because an input strip's reading is of what
/// *arrives* at it: `event_last` is accumulated from the deliveries the graph
/// hands the port, and what a lane plays into that port is injected after it
/// has been read and never appears there. A bus reads its own event buffer
/// after playback has been summed into it, so a pitch played by hand is
/// something it can say it heard.
const ADD_BUS: &str = "[data-test='add-bus']";
const ADD_MIDI: &str = "[data-test='add-signal-midi']";
const MIDI_BUS: &str = "strip[data-target-type='bus'][data-signal='midi']";
const MIDI_BUS_MENU: &str =
    "strip[data-target-type='bus'][data-signal='midi'] [data-test='strip-menu']";

/// That reading. It is the desk's own and not the browser's - the audio pass
/// latches the last message into the meter cell it publishes every frame - so
/// it is what a page arriving after a reload is told, and the only place a note
/// off that no hand on screen asked for can be seen.
const MIDI_EVENT: &str =
    "strip[data-target-type='bus'][data-signal='midi'] [data-test='midi-event']";
const MIDI_AMOUNT: &str =
    "strip[data-target-type='bus'][data-signal='midi'] [data-test='midi-amount']";

/// Middle C of the pane's own keyboard, named rather than counted along the
/// row: the reading says the pitch it heard in the same words.
const EDITOR_MIDDLE_C: &str = "[data-test='note-key'][data-note='60']";

/// **A lane tapping a channel that carries notes and nothing else**, with the
/// seeded take on it. A pitch is heard where its lane plays back, so a lane
/// whose destination cannot take messages has nowhere to sound and nothing to
/// read; arming the bus is what makes the lane, the same way arming an input
/// makes one.
async fn one_midi_lane(driver: &mut TestDriver, session: &e2e::Session) -> Result<()> {
    bare_midi_lane(driver).await?;
    import_midi_onto_lane(driver, session).await
}

/// **The same lane with nothing on it to play back.** A take under a rolling
/// tape is a second voice into the bus, and the reading beside the strip holds
/// the last message it heard rather than the one being asked about - so a test
/// that reads what the desk heard has to be the only thing playing.
async fn bare_midi_lane(driver: &mut TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(MIDI_BUS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // What [`arm`] does, said again for a bus: the row is the same one, and the
    // strip it is on is the only difference.
    driver.context_press_nth(MIDI_BUS_MENU, 0).await?;
    driver
        .press_nth("menu block[data-test='strip-arm']", 0)
        .await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count("menu", 0).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    Ok(())
}

/// **A browser that goes while a pitch is down leaves nothing sounding.**
///
/// A key of the pane's keyboard sounds through the lane's own playback feed,
/// and the release is the one message a browser cannot send for itself: a page
/// closed, reloaded or dropped by the network sends nothing at all. The
/// desk-side releases answer the *lane* moving out from under the press -
/// repointed, silenced, deleted - and a lost browser does none of those, so on
/// a desk left alone nothing else would ever close the note.
///
/// **The reload is the gesture**, because it is what a lost browser actually
/// looks like from the desk: a socket closing with a pitch still down, rather
/// than a release asked for by another name. It is also the only way to ask
/// what the *server* holds, which is the whole of what is asserted here - the
/// reading is the desk's, and what it says is what the desk heard while no
/// page was there at all.
///
/// The reading is empty before the key goes down, which is what makes the off
/// at the end an answer rather than a default.
#[tracing::instrument(skip_all)]
pub async fn a_lost_browser_releases_the_pitch_it_was_sounding(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    one_midi_lane(driver, session).await?;

    // Nothing has been played into the channel yet, on the way past.
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.wait_texts(MIDI_EVENT, ["-"]).await?;
    driver.wait_texts(MIDI_AMOUNT, ["-"]).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;

    // Back to the start, so the press is made somewhere a reading of the take
    // means something. A key sounds wherever it is pressed -- it is played into
    // the lane rather than written into whatever is under the playhead.
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TO_START, 1).await?;
    driver.find_one_by(TO_START).await?.click().await?;

    driver.wait_count(EDITOR_MIDDLE_C, 1).await?;
    driver
        .find_one_by(EDITOR_MIDDLE_C)
        .await?
        .drag_by(0, 0)
        .await?;
    driver.wait_count(EDITOR_KEY_HELD, 1).await?;

    // The socket goes with the page, and the pitch is down when it does. The
    // pointer is held through all of this: nothing on the page that comes back
    // is holding the key, and nothing on it asks for the release being
    // asserted.
    driver.reload().await?;

    // The window layout comes back with the page, so the tracks window is what
    // claims it: the mixer has to be asked for before there is a strip to read.
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(MIDI_BUS, 1).await?;

    driver.wait_texts(MIDI_EVENT, ["C4"]).await?;
    driver.wait_texts(MIDI_AMOUNT, ["off"]).await?;

    driver.drop_held().await?;

    Ok(())
}

/// **What one second of the timeline is worth in pixels, and one grid step in
/// frames**, both read off the seeded take rather than assumed: a note sounds
/// for half the gap between two of them, and the gap is
/// [`e2e::MIDI_STEP_SECONDS`] seconds.
async fn scale(driver: &TestDriver) -> Result<(f64, u64)> {
    let held = e2e::MIDI_STEP_SECONDS as f64 / 2.0;
    let across = first_note(driver).await?.rect().await?.width / held;

    let starts = starts(driver).await?;

    let step = starts
        .get(1)
        .zip(starts.first())
        .map(|(second, first)| second.saturating_sub(*first))
        .context("the roll drew fewer than two notes")?;

    Ok((across, step / e2e::MIDI_STEP_SECONDS))
}

/// **How far a note is nudged, in seconds.** A move is snapped by whichever of
/// the note's ends lands closer, the way a take's own move is, so this is a
/// distance that leaves the head much the nearer of the two: a seeded note
/// sounds for two and a half seconds, and a move of a whole one would carry its
/// end onto a line of its own.
const NUDGE: f64 = 1.1;

/// **Note edits land on the grid when snapping is on**, which is the setting a
/// take move already honours. Move, resize and draw are one question and are
/// asserted over one fixture; turning it off again is what says the check can
/// go red, since a note the fixture seeded is already on a whole second.
#[tracing::instrument(skip_all)]
pub async fn note_edits_land_on_the_grid_when_snapping_is_on(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let (across, grid) = scale(driver).await?;
    ensure!(grid > 0, "a grid step of no frames");

    let by = |seconds: f64| (seconds * across).round() as i64;

    snapping(driver, true).await?;

    let was = starts(driver).await?;

    first_note(driver).await?.drag_by(by(NUDGE), 0).await?;
    driver.drop_held().await?;

    driver
        .wait_until("the note to have been moved along", async || {
            Ok(starts(driver).await? != was)
        })
        .await?;

    let moved = starts(driver).await?;

    ensure!(
        moved.first().is_some_and(|at| at % grid == 0),
        "a snapped move left the note off the grid: {moved:?} against {grid}"
    );

    let held = driver.find_all_attrs(NOTE, "data-len").await?;

    driver
        .find_all(By::Css(format!("{NOTE} .livemix-piano-note-tail")))
        .await?
        .get(1)
        .context("a note draws no tail to take hold of")?
        .drag_by(by(NUDGE), 0)
        .await?;

    driver.drop_held().await?;

    driver
        .wait_until("the note to have been made longer", async || {
            Ok(driver.find_all_attrs(NOTE, "data-len").await? != held)
        })
        .await?;

    let ends = ends(driver).await?;

    ensure!(
        ends.get(1).is_some_and(|end| end % grid == 0),
        "a snapped resize left the note ending off the grid: {ends:?} against {grid}"
    );

    paint_editor_note(driver, -0.25, -0.3).await?;

    driver.wait_count(NOTE, SEEDED_NOTES + 1).await?;

    let drawn = driver
        .find_all_attrs(PICKED_NOTE, "data-at")
        .await?
        .first()
        .and_then(|at| at.parse::<u64>().ok())
        .context("the note that was drawn is not the one that is picked")?;

    ensure!(
        drawn % grid == 0,
        "a drawn note landed off the grid: {drawn} against {grid}"
    );

    snapping(driver, false).await?;

    let was = starts(driver).await?;

    first_note(driver).await?.drag_by(by(NUDGE), 0).await?;
    driver.drop_held().await?;

    driver
        .wait_until("the note to have been moved along again", async || {
            Ok(starts(driver).await? != was)
        })
        .await?;

    let free = starts(driver).await?;

    ensure!(
        free.first().is_some_and(|at| at % grid != 0),
        "the same move landed on the grid with snapping off: {free:?} against {grid}"
    );

    Ok(())
}

/// Turn the snap on or off and wait for the toggle to say so: the setting is
/// the desk's and comes back over the wire, so a gesture sent on the press
/// would be measured against whichever answer arrived first.
async fn snapping(driver: &TestDriver, want: bool) -> Result<()> {
    driver.find_one_by(SNAP).await?.click().await?;

    driver
        .wait_until(format!("the snap to read as {want}"), async || {
            Ok(driver.find_one_by(SNAP).await?.pressed().await? == want)
        })
        .await
}

/// Where each note the roll is drawing stops sounding, in frames of its
/// recording.
async fn ends(driver: &TestDriver) -> Result<Vec<u64>> {
    let at = driver.find_all_attrs(NOTE, "data-at").await?;
    let len = driver.find_all_attrs(NOTE, "data-len").await?;

    Ok(at
        .iter()
        .zip(&len)
        .filter_map(|(at, len)| Some(at.parse::<u64>().ok()? + len.parse::<u64>().ok()?))
        .collect())
}

/// The line the bar says while the last note drawn was cut to fit its take.
const SHORTENED: &str = "[data-test='tracks-note-shortened']";

/// **A note drawn over the end of its take is cut to fit, and the page says
/// so.** The take is not grown to hold it - drawing a note would then quietly
/// be a take edit too - and the note is not left reaching past the take, where
/// nothing could be aimed at it. What is left is being told, on the bar where
/// the drawing tools are.
///
/// The line is taken away by the next note that fits rather than by being
/// dismissed: drawing over the end happens often enough that a press to get rid
/// of it would be worse than the silence it replaces.
#[tracing::instrument(skip_all)]
pub async fn a_note_drawn_over_the_end_of_a_take_is_cut_and_said_so(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;
    fit(driver).await?;

    driver.wait_count(SHORTENED, 0).await?;

    let (across, _) = scale(driver).await?;

    let roll = driver.find_one_by(ROLL).await?;
    let over = roll.rect().await?;

    // A quarter of a second inside the take's right edge: clear of the grip
    // that resizes it, and nowhere near the room a note one whole grid step
    // long would need.
    paint_editor_note(driver, 0.5 - across * 0.25 / over.width, -0.3).await?;

    driver.wait_count(NOTE, SEEDED_NOTES + 1).await?;
    driver.wait_count(SHORTENED, 1).await?;

    let said = driver.find_one_by(SHORTENED).await?.text().await?;
    ensure!(
        said.trim().len() > 20,
        "the bar said {said:?}, which explains nothing"
    );

    driver.snapshot("tracks-note-shortened").await?;

    // And a note with room takes the line away again, with nothing pressed.
    paint_editor_note(driver, -0.25, -0.4).await?;

    driver.wait_count(NOTE, SEEDED_NOTES + 2).await?;
    driver.wait_count(SHORTENED, 0).await?;

    Ok(())
}

/// The editor's cursor follows its own tool, independently of the take list.
#[tracing::instrument(skip_all)]
pub async fn the_editors_paint_cursor_follows_its_own_tool(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    for (list, roll, painting) in [
        ("hand", "drag", false),
        ("paint", "drag", false),
        ("hand", "paint", true),
        ("paint", "paint", true),
        ("paint", "drag", false),
    ] {
        take_up(driver, list).await?;
        roll_tool(driver, roll).await?;

        for (selector, dragging) in [(EDITOR_NOTE, "grab"), (EDITOR_STEM, "ns-resize")] {
            let elements = driver.find_all(By::Css(selector)).await?;
            ensure!(!elements.is_empty(), "no elements for {selector}");
            for element in elements {
                let cursor = driver.computed(&element, "", "cursor").await?;
                let expected = if painting { "cell" } else { dragging };
                ensure!(
                    cursor == expected,
                    "{selector}: list {list}, roll {roll}: {cursor}, expected {expected}"
                );
            }
        }
    }

    Ok(())
}

/// Existing notes and stems answer the editor's tool even when the list paints
/// takes. Paint leaves a note alone and resets a stem; Drag still moves notes.
#[tracing::instrument(skip_all)]
pub async fn editor_note_presses_use_the_roll_tool_not_the_list_tool(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;
    let takes = driver.find_all_attrs(TAKE, "data-snippet").await?;

    for list in ["hand", "paint"] {
        take_up(driver, list).await?;
        roll_tool(driver, "drag").await?;
        first_stem(driver).await?.drag_by(0, -20).await?;
        driver.drop_held().await?;
        driver
            .wait_until(
                "a non-default velocity before painting the stem",
                async || {
                    Ok(editor_velocities(driver)
                        .await?
                        .first()
                        .is_some_and(|value| value != DEFAULT_VELOCITY))
                },
            )
            .await?;
        let velocities = editor_velocities(driver).await?;
        let notes = editor_notes(driver).await?;
        roll_tool(driver, "paint").await?;

        driver.find_first(EDITOR_NOTE).await?.drag_by(60, 0).await?;
        driver.wait_count(PAINT_MARK, 0).await?;
        driver.drop_held().await?;
        ensure!(
            editor_notes(driver).await? == notes,
            "Paint moved an existing note with list {list}"
        );
        ensure!(
            driver.find_all_attrs(TAKE, "data-snippet").await? == takes,
            "an editor press painted a lane take with list {list}"
        );

        first_stem(driver).await?.click().await?;
        driver
            .wait_until("Paint to reset the stem velocity", async || {
                Ok(editor_velocities(driver)
                    .await?
                    .first()
                    .is_some_and(|value| value == DEFAULT_VELOCITY))
            })
            .await?;
        let reset = editor_velocities(driver).await?;
        ensure!(
            reset.len() == velocities.len() && reset[1..] == velocities[1..],
            "Paint changed other stems with list {list}"
        );
        driver.wait_count(PAINT_MARK, 0).await?;
        ensure!(
            driver.find_all_attrs(TAKE, "data-snippet").await? == takes,
            "a stem press painted a lane take with list {list}"
        );

        undo(driver).await?;
        driver
            .wait_until("undo to restore the stem", async || {
                Ok(editor_velocities(driver).await? == velocities)
            })
            .await?;

        roll_tool(driver, "drag").await?;
        driver.find_first(EDITOR_NOTE).await?.drag_by(60, 0).await?;
        driver.wait_count(PAINT_MARK, 0).await?;
        driver.drop_held().await?;
        driver
            .wait_until("Drag to move the editor note", async || {
                Ok(editor_notes(driver).await? != notes)
            })
            .await?;
        undo(driver).await?;
        driver
            .wait_until("undo to restore the note", async || {
                Ok(editor_notes(driver).await? == notes)
            })
            .await?;
    }
    Ok(())
}

/// The roll's Paint tool adds a note at the chosen pitch, with its own undo step.
#[tracing::instrument(skip_all)]
pub async fn the_roll_paint_tool_adds_a_note_at_the_chosen_pitch(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let was = pitches(driver).await?;
    let highest = was.last().copied().context("the roll drew no notes")?;

    paint_editor_note(driver, -0.25, -0.3).await?;

    driver.wait_count(NOTE, SEEDED_NOTES + 1).await?;

    let now = pitches(driver).await?;

    ensure!(
        now.last().copied().unwrap_or_default() > highest,
        "a note was drawn, but not at the pitch the pointer was over: {now:?}"
    );

    for (name, why) in [
        ("data-len", "a drawn note has no length"),
        ("data-velocity", "a drawn note was not struck at all"),
    ] {
        let said = driver.find_all_attrs(NOTE, name).await?;

        ensure!(
            said.iter()
                .all(|said| said.parse::<u64>().is_ok_and(|said| said > 0)),
            "{why}: {said:?}"
        );
    }

    driver.snapshot("tracks-note-drawn").await?;

    undo(driver).await?;
    driver.wait_count(NOTE, SEEDED_NOTES).await?;

    ensure!(
        pitches(driver).await? == was,
        "a step back left the roll drawing something else"
    );

    Ok(())
}

/// The three answers to what a lane records, and the marks on them - on the
/// settings page now, as three wrapping `Toggle`s rather than a segmented
/// row, so greyed reads `.disabled` where a `Block`-based control would have
/// read `.unavailable`.
const CAPTURE: &str = "[data-test='config-track-capture']";
const CAPTURE_ON: &str = "[data-test='config-track-capture'].livemix-active";
const CAPTURE_OFF: &str = "[data-test='config-track-capture'].livemix-disabled";

/// Keep the audio take's identity and growth across a MIDI capture change.
/// Nothing is played, so no note take ever opens: a lane opens one only once
/// a MIDI message is captured, and an empty pass leaves none behind.
async fn audio_survives_midi_toggle(driver: &mut TestDriver, separate: bool) -> Result<()> {
    one_lane(driver).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    if separate {
        driver.press_nth(EDIT, 0).await?;
        driver.context_press_nth(ADD_INPUT, 0).await?;
        driver.press_nth(ADD_MIDI, 0).await?;
        driver.wait_count(PORT_STRIPS, 2).await?;
        driver.press_nth(EDIT, 0).await?;
        arm(driver, 1).await?;
    } else {
        driver.strip_menu(STRIP_MENU, 0, "config").await?;
        driver
            .press_nth("[data-test='config-midi-enabled']", 0)
            .await?;
        driver
            .wait_count("[data-test='config-midi-enabled'][aria-pressed='true']", 1)
            .await?;
    }
    driver.open_window(TRACKS_ENTRY).await?;
    driver
        .wait_count(LANE_HEAD, if separate { 2 } else { 1 })
        .await?;
    driver.press_nth(TRANSPORT_RECORD, 0).await?;
    driver.press_nth(TRANSPORT_PLAY, 0).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;

    let audio = format!("{TAKE}:not(:has([data-test='piano-roll']))");
    driver.wait_count(&audio, 1).await?;
    let id = driver
        .find_one_by(&audio)
        .await?
        .attr("data-snippet")
        .await?;
    let original = format!("{TAKE}[data-snippet='{id}']");

    // Disarm the MIDI lane; or turn the shared lane's MIDI off, on, and off.
    let toggles: &[Option<(usize, &str)>] = if separate {
        &[None]
    } else {
        &[Some((1, "Audio")), Some((0, "Both")), Some((1, "Audio"))]
    };

    for &toggle in toggles {
        let before: u64 = driver
            .find_one_by(&original)
            .await?
            .attr("data-len")
            .await?
            .parse()?;

        match toggle {
            None => {
                driver.context_press_nth(LANE_HEAD, 1).await?;
                driver.press_nth("[data-test='lane-menu-arm']", 0).await?;
                driver.close_menu().await?;
            }
            Some((choice, text)) => {
                let head = driver.find_one_by(LANE_HEAD).await?;
                open_lane_settings(driver, &head).await?;
                driver.press_nth(CAPTURE, choice).await?;
                driver.wait_texts(CAPTURE_ON, [text]).await?;
            }
        }

        driver
            .wait_count(&format!("{TAKE}.livemix-recording"), 1)
            .await?;
        audio_take_keeps_growing(driver, &original, before).await?;
        driver.wait_count(TAKE, 1).await?;
    }

    ensure!(driver.find_one_by(TRANSPORT_PLAY).await?.pressed().await?);
    driver.press_nth(TRANSPORT_STOP, 0).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    driver.wait_count(TAKE, 1).await?;
    driver.reload().await?;
    driver.wait_count(&original, 1).await?;
    driver.wait_count(TAKE, 1).await?;
    Ok(())
}

async fn audio_take_keeps_growing(driver: &TestDriver, original: &str, before: u64) -> Result<()> {
    driver
        .wait_until("the original audio take to keep recording", async || {
            let take = driver.find_one_by(original).await?;
            let len: u64 = take.attr("data-len").await?.parse()?;
            ensure!(
                take.attr("class").await?.contains("livemix-recording"),
                "MIDI toggle finalized the audio take"
            );
            Ok(len > before + 24_000)
        })
        .await
}

#[tracing::instrument(skip_all)]
pub async fn audio_capture_survives_disarming_a_midi_track(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    audio_survives_midi_toggle(driver, true).await
}

#[tracing::instrument(skip_all)]
pub async fn audio_capture_survives_disabling_midi_capture(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    audio_survives_midi_toggle(driver, false).await
}

/// **A lane says what it records, and the answers its channel cannot give are
/// drawn unavailable rather than left out.** A channel carries one kind, so a
/// lane on one is offered all three and can press only the one that applies;
/// what a lane could record stays readable from a lane that cannot record it.
#[tracing::instrument(skip_all)]
pub async fn a_lane_offers_every_kind_and_disables_what_its_tap_cannot_give(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_count(CAPTURE, 3).await?;

    driver.wait_count(CAPTURE_OFF, 2).await?;
    driver.wait_count(CAPTURE_ON, 1).await?;

    let said = driver.find_all_texts(CAPTURE).await?;

    ensure!(
        said.len() == 3 && said.iter().all(|line| !line.trim().is_empty()),
        "a kind is offered with nothing said about it: {said:?}"
    );

    driver.snapshot("track-settings-capture").await?;

    driver.set_window_size(2400, 1000).await?;
    driver.snapshot("track-settings-capture-wide").await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_bus_lane_capture_picker_changes_and_restores_every_kind(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver
        .wait_count("strip[data-target-type='bus']", 1)
        .await?;
    driver
        .context_press_nth("strip[data-target-type='bus'] [data-test='strip-menu']", 0)
        .await?;
    driver
        .press_nth("menu block[data-test='strip-arm']", 0)
        .await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count("menu", 0).await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_count(CAPTURE, 3).await?;
    driver.wait_count(CAPTURE_OFF, 0).await?;
    driver.wait_texts(CAPTURE_ON, ["Both"]).await?;

    // Arming the bus itself made this lane. Unlike an audio-only port, its
    // offer includes MIDI without any device connected or process callback.
    for (choice, text, audio, midi) in [
        (1, "Audio", true, false),
        (2, "MIDI", false, true),
        (0, "Both", true, true),
    ] {
        driver.press_nth(CAPTURE, choice).await?;
        driver.wait_texts(CAPTURE_ON, [text]).await?;
        lane_formats(driver, audio, midi).await?;

        // A fresh surface reads the server's answer, not the optimistic
        // selection which was set locally by the button press.
        driver.reload().await?;
        driver.open_window(TRACKS_ENTRY).await?;
        let head = driver.find_one_by(LANE_HEAD).await?;
        open_lane_settings(driver, &head).await?;
        driver.wait_texts(CAPTURE_ON, [text]).await?;
        driver.wait_count(CAPTURE_OFF, 0).await?;
        lane_formats(driver, audio, midi).await?;
    }

    // Save a nondefault selection, and prove the bus target and its capture
    // choice survive a server restart as well as a browser reload.
    driver.press_nth(CAPTURE, 2).await?;
    driver.wait_texts(CAPTURE_ON, ["MIDI"]).await?;
    driver.reload().await?;
    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_texts(CAPTURE_ON, ["MIDI"]).await?;
    driver.wait_count(CAPTURE_OFF, 0).await?;
    lane_formats(driver, false, true).await?;

    // A genuine notes-only port has no audio width at all. Retapping this
    // lane must keep the MIDI facts while withdrawing the bus's audio offer.
    driver.press_key(Key::Escape).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.press_nth("[data-test='add-signal-midi']", 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    pick_lane_source(driver, 0).await?;
    driver.close_menu().await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_texts(CAPTURE_ON, ["MIDI"]).await?;
    driver.wait_count(CAPTURE_OFF, 2).await?;
    lane_formats(driver, false, true).await?;
    Ok(())
}

/// **One lane draws an audio take and a note take at once**, each in its own
/// shape: a waveform for the one and a roll for the other. The suite records
/// nothing, so both are brought in.
#[tracing::instrument(skip_all)]
pub async fn a_lane_draws_a_take_of_each_kind(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let wav = session.write_wav("both.wav", 44_100, 44_100)?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;

    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&wav.display().to_string())
        .await?;

    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(ROLL, 1).await?;
    driver.wait_count(NOTE, SEEDED_NOTES).await?;

    driver.snapshot("lane-of-both-kinds").await?;

    Ok(())
}

/// The note editor: the same roll given a pane of its own under the list. Its
/// own elements are named apart from the lane's, because while the pane is open
/// every take is drawn twice and a bare `[data-test='note']` would count both.
const EDITOR: &str = "[data-test='note-editor']";
const EDITOR_ROLL: &str = "[data-test='note-editor'] [data-test='piano-roll']";
const EDITOR_NOTE: &str = "[data-test='note-editor'] [data-test='note']";
const EDITOR_KEY: &str = "[data-test='note-key']";
const EDITOR_CLOSE: &str = "[data-test='note-editor-close']";
/// What the pane's head says when the pane is on one take, and the recording
/// and readouts inside it.
const EDITOR_TAKE_HEAD: &str = "[data-test='note-editor-take']";
const EDITOR_TAKE_FILE: &str = "[data-test='note-editor-file']";
const EDITOR_COPY_PATH: &str = "[data-test='note-editor-copy-path']";
const EDITOR_TAKE_READOUT: &str = "[data-test='note-editor-take-info'] .livemix-form-value";
/// The track's own mute, as the pane's head carries it. The lane head above
/// carries one too, so this is deliberately scoped to the pane.
const EDITOR_TRACK_MUTE: &str = "[data-test='note-editor'] [data-test='mute']";

/// The pane's own bar, which answers for the notes the way the transport bar
/// answers for the takes.
const EDITOR_BAR: &str = "[data-test='note-editor-bar']";
const EDITOR_TOOL: &str = "[data-test='note-editor-tools'] [data-test='select-option']";
const EDITOR_TOOL_LIT: &str =
    "[data-test='note-editor-tools'] [data-test='select-option'].livemix-active";
const EDITOR_PITCH_OUT: &str = "[data-test='note-editor-pitch-out']";
const EDITOR_PITCH_FIT: &str = "[data-test='note-editor-pitch-fit']";
const EDITOR_PICKED_NOTE: &str = "[data-test='note-editor'] [data-test='note'].livemix-picked";

/// The pane's lit tool where it is that one, since the roll's tools wear a
/// glyph apiece and there is no word left to read them by.
fn roll_lit(tool: &str) -> String {
    format!("{EDITOR_TOOL_LIT}[data-choice='{tool}']")
}

/// The take's own route into the pane, which opens it on that take alone. The
/// lane's row a few lines up opens the whole track.
const TAKE_EDIT_NOTES: &str = "[data-test='take-edit-notes']";

/// One take as the pane draws it, which is what says whether the pane was
/// opened on a take or on the track it belongs to.
const EDITOR_TAKE: &str = "[data-test='editor-take']";

/// A stem of the pane's own velocity lane, which is where a double-click puts
/// a velocity back.
const EDITOR_STEM: &str = "[data-test='note-editor'] [data-test='stem']";

/// What a note is struck at when the roll has nothing to copy, which is what a
/// reset returns one to: `DRAWN_VELOCITY`, the middle of the range.
const DEFAULT_VELOCITY: &str = "64";

/// One key of the pane's keyboard, which writes a note at the playhead for as
/// long as it is held.
const EDITOR_KEYS: &str = "[data-test='note-key']";

/// A key of it that is being held, which is what says the press landed at all.
const EDITOR_KEY_HELD: &str = "[data-test='note-key'].livemix-held";

/// **Take the roll's own tool up**, named inside the pane's own picker.
///
/// Not `TestDriver::choose`: that looks the answer up across the whole page by
/// its key and presses the first one it finds, and the two pickers both call
/// their brush paint on purpose - so it would arm the list's, which drags out
/// takes, and leave the roll's alone.
async fn roll_tool(driver: &TestDriver, tool: &str) -> Result<()> {
    driver
        .press_nth(
            By::Css(format!(
                "[data-test='note-editor-tools'] \
                 [data-test='select-option'][data-choice='{tool}']"
            )),
            0,
        )
        .await
}

/// Paint in the enlarged editor, then return to measuring the lane alone.
async fn paint_editor_note(driver: &TestDriver, x: f64, y: f64) -> Result<()> {
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_ROLL, 1).await?;
    roll_tool(driver, "paint").await?;
    let count = driver.find_all(By::Css(EDITOR_NOTE)).await?.len();
    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let rect = roll.rect().await?;
    roll.click_by((rect.width * x) as i64, (rect.height * y) as i64)
        .await?;
    driver.wait_count(EDITOR_NOTE, count + 1).await?;
    driver.find_one_by(EDITOR_CLOSE).await?.click().await?;
    driver.wait_count(EDITOR, 0).await
}

/// A take double-click selects that take in the editor without editing its notes.
#[tracing::instrument(skip_all)]
pub async fn a_double_click_opens_the_midi_take_without_adding_a_note(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;
    let second = session.write_midi("second.lmid", SEEDED_NOTES as u8)?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&second.display().to_string())
        .await?;
    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(NOTE, SEEDED_NOTES * 2).await?;
    let snippets = driver.find_all_attrs(TAKE, "data-snippet").await?;
    for snippet in snippets {
        let take = driver
            .find_one_by(&format!(
                "{TAKE}[data-snippet='{snippet}'] .livemix-piano-roll"
            ))
            .await?;
        let rect = take.rect().await?;
        take.double_click_by(0, -(rect.height * 0.3) as i64).await?;
        driver.wait_count(EDITOR_TAKE, 1).await?;
        ensure!(
            driver
                .find_one_by(EDITOR_TAKE)
                .await?
                .attr("data-snippet")
                .await?
                == snippet
        );
        driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;
        driver.wait_count(NOTE, SEEDED_NOTES * 3).await?;

        let file = driver.find_one_by(EDITOR_TAKE_FILE).await?;
        let path = file.attr("title").await?;
        ensure!(path.ends_with(&file.text().await?) && path.starts_with('/'));
        driver.capture_clipboard().await?;
        driver.find_one_by(EDITOR_COPY_PATH).await?.click().await?;
        driver.wait_copied(&path).await?;

        let roll = driver.find_one_by(EDITOR_ROLL).await?;
        let rect = roll.rect().await?;
        roll.double_click_by(0, -(rect.height * 0.3) as i64).await?;
        driver.wait_count(EDITOR_TAKE, 1).await?;
        driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;
        ensure!(
            driver
                .find_one_by(EDITOR_TAKE)
                .await?
                .attr("data-snippet")
                .await?
                == snippet
        );
    }
    Ok(())
}

/// The lane menu's own route to the pane, which is what makes the double-click
/// a shortcut rather than the only way in.
const LANE_EDIT_NOTES: &str = "[data-test='lane-menu-edit-notes']";

/// The line between the list and the pane, which is the shared component the
/// analyzer's own split is drawn with.
const EDITOR_SEAM: &str = ".livemix-tracks-split > .livemix-seam";

/// The list's own bar, which the pane's bar above the roll is meant to be a
/// second drawing of rather than a second design.
const TIMELINE_BAR: &str = "[data-test='tracks-timeline-bar']";

/// The pane's picker as a whole, beside `EDITOR_TOOL`, which is the run of
/// tools inside it.
const EDITOR_TOOLS: &str = "[data-test='note-editor-tools']";

/// The window [`a_key_keeps_its_name_in_the_pane_a_person_usually_has`] asks its
/// question at, and which its two neighbours hold so their numbers read against
/// it. Re-derived whenever the chrome above the roll changes height: a key row
/// moves about 1px for every 30px of window height.
const KEY_BAND_WINDOW: (u32, u32) = (760, 649);

/// **A key keeps its name in the pane a person usually has.** The name is
/// withheld once its row is too short to hold it without crowding the rows
/// either side, and the room asked for has twice now been set just above what
/// the pane actually draws - so the case most often on screen was the case that
/// showed no name.
///
/// The window here is sized so the rows land between the room asked for now and
/// the room asked for before it, which is the band the last change bought. A row
/// outside that band means the pane's geometry has moved and this test is asking
/// about the wrong thing, so it says which rather than failing as if the name
/// were missing.
#[tracing::instrument(skip_all)]
pub async fn a_key_keeps_its_name_in_the_pane_a_person_usually_has(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver
        .set_window_size(KEY_BAND_WINDOW.0, KEY_BAND_WINDOW.1)
        .await?;
    open_editor(driver, session).await?;

    let key = driver
        .find_all(By::Css("[data-test='note-key']"))
        .await?
        .into_iter()
        .next()
        .context("the pane drew no keys")?;

    let row = key.rect().await?.height;

    driver.snapshot("tracks-key-band").await?;

    ensure!(
        (8.0..9.0).contains(&row),
        "the pane draws its rows {row:.3}px here, outside the 8px to 9px band this \
         test is about - the geometry moved, so re-measure before reading the rest"
    );

    let name = driver
        .find_all(By::Css("[data-test='note-key-name']"))
        .await?
        .into_iter()
        .next()
        .context("the pane drew no key name to read")?;

    ensure!(
        name.visible().await?,
        "a {row:.3}px row hid its key name, so the room asked for is above what \
         the pane draws again"
    );

    Ok(())
}

/// **What the bands above the roll cost it.** Not an assertion -- a way to
/// look, and a way to put the same number on the same question from run to run.
///
/// The pane sizes its key rows in percent of the roll rather than in pixels
/// (`editor_keys` in `crates/web/src/components/tracks/editor.rs`), so every
/// band standing above the roll is divided across the whole key span and a row
/// loses a fraction of a pixel to each one. That makes "one band too many" a
/// thing measured rather than argued about: this counts the bands the window
/// actually wears, says how tall and how wide each came out, and says what a
/// key row measured underneath them.
///
/// The window is held at the size
/// [`a_key_keeps_its_name_in_the_pane_a_person_usually_has`] asks its question
/// at, so the two numbers can be read against each other. It guards only that
/// there is something to measure; what the numbers should be is the question
/// the card reading them is about.
#[tracing::instrument(skip_all)]
pub async fn the_roll_says_what_the_bands_above_it_cost(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TRACKS_WINDOW: &str = "[data-window='tracks']";

    driver
        .set_window_size(KEY_BAND_WINDOW.0, KEY_BAND_WINDOW.1)
        .await?;
    open_editor(driver, session).await?;

    let window = driver.find_one_by(TRACKS_WINDOW).await?.rect().await?;

    let bands = driver
        .find_all(By::Css(format!("{TRACKS_WINDOW} .livemix-related-toolbar")))
        .await?;

    tracing::info!(
        bands = bands.len(),
        width = window.width,
        "bands of menus the tracks window wears, and the width it wears them at"
    );

    for (at, band) in bands.iter().enumerate() {
        let rect = band.rect().await?;

        tracing::info!(
            band = at,
            height = rect.height,
            width = rect.width,
            y = rect.y,
            "a band of menus standing above the roll"
        );
    }

    let roll = driver.find_one_by(EDITOR_ROLL).await?.rect().await?;

    let key = driver
        .find_all(By::Css(EDITOR_KEY))
        .await?
        .into_iter()
        .next()
        .context("the pane drew no keys")?;

    let row = key.rect().await?.height;

    let named = driver
        .find_all(By::Css("[data-test='note-key-name']"))
        .await?
        .len();

    tracing::info!(
        roll = roll.height,
        row,
        named,
        "the roll's height, what one key row came out at, and how many keys kept a name"
    );

    // What the tab bar has spare, which is the question of whether the one
    // remaining band could stand up there instead of below it. The gap is
    // between the right edge of the last tab and the left edge of the window's
    // own buttons; what would have to fit in it is the run of menus, measured
    // from the band's left inset to the right edge of its last button.
    let title = driver
        .find_one_by(&format!("{TRACKS_WINDOW} .livemix-window-title"))
        .await?;
    let tabs = driver
        .find_all(By::Css(format!(
            "{TRACKS_WINDOW} .livemix-window-tabs .livemix-tab"
        )))
        .await?;
    let actions = driver
        .find_one_by(&format!("{TRACKS_WINDOW} .livemix-window-actions"))
        .await?
        .rect()
        .await?;

    let mut tabs_end: f64 = title.rect().await?.x;

    for tab in &tabs {
        let at = tab.rect().await?;
        tabs_end = tabs_end.max(at.x + at.width);
    }

    let buttons = driver
        .find_all(By::Css(format!("{TRACKS_WINDOW} .livemix-related-button")))
        .await?;

    let mut menus_start = f64::MAX;
    let mut menus_end: f64 = 0.0;

    for button in &buttons {
        let at = button.rect().await?;
        menus_start = menus_start.min(at.x);
        menus_end = menus_end.max(at.x + at.width);
    }

    tracing::info!(
        tabs = tabs.len(),
        spare = actions.x - tabs_end,
        menus = menus_end - menus_start,
        buttons = buttons.len(),
        "what the tab bar has spare between its tabs and its buttons, and what \
         the run of menus would need to stand there"
    );

    driver.snapshot("tracks-bands-above-the-roll").await?;

    ensure!(
        !bands.is_empty(),
        "the tracks window wears no band of menus at all, so there is nothing here to measure"
    );

    ensure!(
        row > 0.0,
        "the pane drew a key row of {row:.3}px, so the roll is not laid out yet"
    );

    Ok(())
}

/// **What each half of the tracks split gets, and what a step of the seam moves
/// between them.** The other half of the question
/// [`the_roll_says_what_the_bands_above_it_cost`] asks. That one says what the
/// bands standing above the roll cost it; this says where the rest of the
/// window went, because the roll's remaining shortfall is not paid by a band at
/// all -- it comes out of a split the list and the pane already share.
///
/// The list is the half that is sized. `Tracks::lanes_style` gives it
/// `flex: 0 1 <editor_split>%` while the pane is open and the pane takes what
/// is left, so walking the seam up by n pixels is exactly "give the roll n
/// more". This walks it up in equal steps and reports, at each one, what the
/// list kept, what the pane got, what the roll came out at and what a key row
/// measured underneath it. Whether a row follows the roll linearly is then read
/// off a table rather than extrapolated from the single step that has been
/// measured so far.
///
/// It also says what the list still has to draw with: how tall one lane row is,
/// and how many of them fit in the room the list is left with. That is the
/// number which decides whether the list is merely smaller or actually
/// unusable, and it is the question the card reading this is really about. A
/// lane row is measured at its head, because `.tracks-lane` is `display:
/// contents` and measures zero -- the row's height is on the head that carries
/// `--lane-height`.
///
/// Not an assertion. It guards only that there is something to measure, and
/// holds the window at the size
/// [`a_key_keeps_its_name_in_the_pane_a_person_usually_has`] asks its question
/// at so the numbers can be read against that one's.
#[tracing::instrument(skip_all)]
pub async fn the_tracks_split_says_what_each_half_gets(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    /// The box the seam divides, and the list that is the sized half of it.
    const TRACKS_SPLIT: &str = ".livemix-tracks-split";
    const TRACKS_LANES: &str = ".livemix-tracks-lanes";
    /// The list's own ruler, which stands above the lane rows and is room the
    /// list cannot spend on them.
    const TRACKS_LANES_RULER: &str = ".livemix-tracks-lanes > .livemix-tracks-ruler";
    const EDITOR_KEY_NAME: &str = "[data-test='note-key-name']";
    /// The pane's own ruler and the body beneath it, which is what the pane's
    /// share is spent on besides the roll.
    const EDITOR_PANE_RULER: &str = "[data-test='note-editor-ruler']";
    const EDITOR_BODY: &str = ".livemix-tracks-editor-body";

    /// How far each step moves the seam, which is the step the card is about.
    const STEP: usize = 20;
    /// How many steps to walk, counting the one the window starts at.
    const STEPS: usize = 4;

    driver
        .set_window_size(KEY_BAND_WINDOW.0, KEY_BAND_WINDOW.1)
        .await?;
    open_editor(driver, session).await?;

    let split = driver.find_one_by(TRACKS_SPLIT).await?.rect().await?.height;
    let lane = driver.find_one_by(LANE_HEAD).await?.rect().await?.height;
    let ruler = driver
        .find_one_by(TRACKS_LANES_RULER)
        .await?
        .rect()
        .await?
        .height;

    tracing::info!(
        split,
        lane,
        ruler,
        "the box the seam divides, one lane row in the list, and the ruler standing above them"
    );

    let bar = driver.find_one_by(EDITOR_BAR).await?.rect().await?.height;

    let head = driver
        .find_one_by(EDITOR_PANE_RULER)
        .await?
        .rect()
        .await?
        .height;

    let body = driver.find_one_by(EDITOR_BODY).await?.rect().await?.height;

    tracing::info!(
        bar,
        head,
        body,
        "the pane's own bar and ruler, and the body under them -- room the pane has \
         that the roll never gets, and the other place 20px could come from"
    );

    let list = async || -> Result<f64> {
        Ok(driver.find_one_by(TRACKS_LANES).await?.rect().await?.height)
    };

    for step in 0..STEPS {
        if step > 0 {
            let was = list().await?;

            driver
                .find_one_by(EDITOR_SEAM)
                .await?
                .drag_by(0, -(STEP as i64))
                .await?;

            driver.drop_held().await?;

            driver
                .wait_until("the list to hand the step to the pane", async || {
                    Ok(was - list().await? > STEP as f64 / 2.0)
                })
                .await?;
        }

        let kept = list().await?;
        let pane = driver.find_one_by(EDITOR).await?.rect().await?.height;
        let roll = driver.find_one_by(EDITOR_ROLL).await?.rect().await?.height;

        let row = driver
            .find_all(By::Css(EDITOR_KEY))
            .await?
            .into_iter()
            .next()
            .context("the pane drew no keys")?
            .rect()
            .await?
            .height;

        let mut named = 0;

        for name in driver.find_all(By::Css(EDITOR_KEY_NAME)).await? {
            named += usize::from(name.visible().await?);
        }

        tracing::info!(
            step,
            kept,
            pane,
            roll,
            row,
            named,
            rows = (kept - ruler) / lane,
            "what the list kept, what the pane got, the roll and one key row under it, \
             how many keys kept a readable name, and how many lane rows the list can still show"
        );

        driver
            .snapshot(&format!("tracks-split-at-{}", step * STEP))
            .await?;
    }

    ensure!(
        lane > 0.0 && split > 0.0,
        "the split came out {split:.3}px around a {lane:.3}px lane row, so it is not laid out yet"
    );

    Ok(())
}

/// **The pane's bar and the list's bar are one bar drawn twice.** They live in
/// two components with nothing on screen to say they belong together, so what
/// this guards is the thing a frame cannot see: a second set of rules that
/// happens to match today and drifts tomorrow. Whether the numbers they agree
/// on are the right ones is a question for the eye, and the frames answer it.
#[tracing::instrument(skip_all)]
pub async fn the_pane_bar_is_measured_like_the_list_bar(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let list = driver.find_one_by(TIMELINE_BAR).await?;
    let pane = driver.find_one_by(EDITOR_BAR).await?;

    for property in [
        "padding-top",
        "padding-bottom",
        "padding-left",
        "padding-right",
        "row-gap",
        "column-gap",
        "flex-wrap",
        "border-bottom-width",
    ] {
        let there = driver.computed(&list, "", property).await?;
        let here = driver.computed(&pane, "", property).await?;

        ensure!(
            there == here,
            "the list's bar sets {property} to {there} where the pane's sets {here}"
        );
    }

    for picker in [TOOLS, EDITOR_TOOLS] {
        let options = format!("{picker} [data-test='select-option']");
        let tools = driver.find_all(By::Css(options)).await?;

        ensure!(
            !tools.is_empty(),
            "{picker} put no tools on the row to read"
        );

        for tool in tools {
            ensure!(
                tool.text().await?.trim().is_empty(),
                "a tool of {picker} stands on the row with a word beside its glyph"
            );

            ensure!(
                !tool.attr("aria-label").await?.trim().is_empty(),
                "a tool of {picker} dropped its word without leaving a name behind"
            );
        }
    }

    let stepped = driver.find_one_by(EDITOR_PITCH_OUT).await?.rect().await?;
    let undone = driver.find_one_by(FOLLOW).await?.rect().await?;

    ensure!(
        (stepped.height - undone.height).abs() <= 1.0,
        "the pane's buttons stand {}px tall where the list's stand {}px",
        stepped.height,
        undone.height
    );

    ensure!(
        (stepped.width - undone.width).abs() <= 1.0,
        "the pane's buttons are {}px wide where the list's are {}px",
        stepped.width,
        undone.width
    );

    driver.snapshot("tracks-bars-wide").await?;

    let wide = pane.rect().await?.width;

    driver.set_window_size(760, 700).await?;

    driver
        .wait_until("the bars to settle into the narrow window", async || {
            let pane = driver.find_one_by(EDITOR_BAR).await?;
            Ok(pane.rect().await?.width < wide)
        })
        .await?;

    for bar in [TIMELINE_BAR, EDITOR_BAR] {
        let element = driver.find_one_by(bar).await?;

        let drawn = element.prop("clientWidth").await?.parse::<f64>()?;
        let whole = element.prop("scrollWidth").await?.parse::<f64>()?;

        ensure!(
            whole <= drawn + 1.0,
            "{bar} is {whole}px wide inside a {drawn}px window"
        );
    }

    driver.snapshot("tracks-bars-narrow").await?;

    Ok(())
}

/// **The pane's roll draws the grid.** The lines are what a note is placed
/// against, so a roll without them is a roll that cannot be read: the reason
/// snapping lands where it does is invisible, and so is the bar.
///
/// Counted on both sides of the split, because the lane above draws the same
/// marks from the same span and the same config. Two numbers say which of the
/// two questions is open - whether the marks are being made at all, or only
/// whether the roll is drawing them.
#[tracing::instrument(skip_all)]
pub async fn the_pane_draws_the_grid_the_lane_draws(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;

    let lane = driver
        .find_all(By::Css(".livemix-tracks-timeline .livemix-tracks-grid"))
        .await?
        .len();

    let roll = driver
        .find_all(By::Css(".livemix-tracks-editor-roll .livemix-tracks-grid"))
        .await?
        .len();

    driver.snapshot("tracks-editor-grid").await?;

    ensure!(
        roll > 0,
        "the pane's roll drew {roll} grid marks where the lane drew {lane}"
    );

    // Drawn is not the same as visible. The take fills the roll it is being
    // edited in and paints an opaque background, so a mark it covers is a mark
    // nobody can see -- which is what the marks being in the DOM cannot say.
    let mark = driver
        .find_all(By::Css(".livemix-tracks-editor-roll .livemix-tracks-grid"))
        .await?
        .into_iter()
        .next()
        .context("the pane's roll is drawing no grid marks")?;

    let take = driver
        .find_all(By::Css(".livemix-tracks-editor-roll .livemix-tracks-take"))
        .await?
        .into_iter()
        .next()
        .context("the pane's roll is drawing no take")?;

    let over = stacking(driver, &mark).await?;
    let under = stacking(driver, &take).await?;

    ensure!(
        over > under,
        "the pane's grid stacks at {over} under a take at {under}, so the take \
         hides it wherever it lies"
    );

    Ok(())
}

/// Where something sits in its stacking context, with `auto` read as the zero it
/// behaves as against a sibling that names a number.
async fn stacking(driver: &TestDriver, of: &e2e::TestElement) -> Result<i32> {
    let z = driver.computed(of, "", "z-index").await?;
    Ok(z.parse().unwrap_or(0))
}

#[tracing::instrument(skip_all)]
pub async fn an_empty_track_opens_an_editor_that_can_draw_its_first_note(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    driver
        .wait_count("[data-test='note-editor-empty']", 1)
        .await?;
    driver
        .find_one_by(".livemix-tracks-editor-roll")
        .await?
        .double_click()
        .await?;
    driver.wait_count(EDITOR_NOTE, 1).await?;
    driver
        .wait_count(".livemix-tracks-lanes [data-test='note']", 1)
        .await?;
    driver
        .wait_count("[data-test='note-editor-empty']", 0)
        .await?;
    undo(driver).await?;
    driver.wait_count(EDITOR_NOTE, 0).await?;
    driver.wait_count(TAKE, 0).await?;
    driver
        .wait_count("[data-test='note-editor-empty']", 1)
        .await?;
    driver.find_one_by(EDITOR_CLOSE).await?.click().await?;
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.find_one_by(LANE_EDIT_NOTES).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;
    Ok(())
}

/// Open the editor the way a person does, and wait until it has drawn the take.
async fn open_editor(driver: &mut TestDriver, session: &e2e::Session) -> Result<()> {
    import_midi(driver, session).await?;

    driver.find_one_by(LANE_NAME).await?.double_click().await?;

    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_ROLL, 1).await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn removing_the_edited_track_closes_the_pane_and_leaves_other_lanes_usable(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;
    driver
        .find_one_by("[data-test='add-track']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='track-pick-none']")
        .await?
        .click()
        .await?;
    driver.wait_count(LANE_HEAD, 2).await?;
    driver.find_all(By::Css(LANE_NAME)).await?[0]
        .double_click()
        .await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;
    let divided = driver
        .find_one_by(".livemix-tracks-lanes")
        .await?
        .rect()
        .await?
        .height;
    let head = driver.find_nth(LANE_HEAD, 0).await?;
    open_lane_settings(driver, &head).await?;
    driver.find_one_by(CONFIG_FILE_MENU).await?.click().await?;
    driver.find_one_by(CONFIG_REMOVE).await?.click().await?;
    driver.wait_count(CONFIG_REMOVE_CONFIRM, 1).await?;
    driver.wait_count(EDITOR, 1).await?;
    driver
        .find_one_by(CONFIG_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.wait_count(EDITOR, 0).await?;
    driver.wait_count(EDITOR_SEAM, 0).await?;
    driver.wait_count(TAKE, 0).await?;
    driver
        .wait_until(
            "the remaining lane to regain the editor's space",
            async || {
                Ok(driver
                    .find_one_by(".livemix-tracks-lanes")
                    .await?
                    .rect()
                    .await?
                    .height
                    > divided + 40.0)
            },
        )
        .await?;
    ensure!(
        driver
            .find_one_by(".livemix-tracks-lanes")
            .await?
            .attr("style")
            .await?
            .is_empty(),
        "the closed editor still reserves half the list"
    );

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver
        .wait_count("[data-test='note-editor-empty']", 1)
        .await?;
    driver
        .find_one_by(".livemix-tracks-editor-roll")
        .await?
        .double_click()
        .await?;
    driver.wait_count(EDITOR_NOTE, 1).await?;
    driver
        .wait_count(".livemix-tracks-lanes [data-test='note']", 1)
        .await?;
    driver.find_one_by(EDITOR_CLOSE).await?.click().await?;
    driver.wait_count(EDITOR, 0).await?;
    driver.wait_count(TAKE, 1).await?;
    Ok(())
}

/// The pitches the editor's own roll is drawing, low to high.
async fn editor_pitches(driver: &TestDriver) -> Result<Vec<u8>> {
    let mut said = driver
        .find_all_attrs(EDITOR_NOTE, "data-note")
        .await?
        .iter()
        .filter_map(|note| note.parse::<u8>().ok())
        .collect::<Vec<_>>();

    said.sort_unstable();
    Ok(said)
}

/// **Double-clicking a MIDI track opens the editor under the list**, with the
/// keys down the left and the velocities across the bottom; a second
/// double-click on the same track puts it away again. The lane's own roll stays
/// where it is - the pane is somewhere to work, not somewhere the take moved to.
#[tracing::instrument(skip_all)]
pub async fn a_double_click_on_a_midi_track_opens_the_note_editor(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    ensure!(
        driver.find_all(By::Css(EDITOR_KEY)).await?.len() >= 12,
        "the pane drew no keyboard down its left"
    );

    driver
        .wait_count(&format!("{EDITOR} {VELOCITY_LANE}"), 1)
        .await?;
    driver
        .wait_count(&format!("{EDITOR} {STEM}"), SEEDED_NOTES)
        .await?;

    driver
        .wait_count(".livemix-tracks-lanes [data-test='piano-roll']", 1)
        .await?;

    driver.snapshot("tracks-note-editor").await?;

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 0).await?;

    Ok(())
}

/// **The lane's menu opens the same pane**, because a gesture nothing on screen
/// mentions is one a person has to be told about.
#[tracing::instrument(skip_all)]
pub async fn the_lane_menu_opens_the_note_editor_too(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(LANE_EDIT_NOTES, 1).await?;
    driver.find_one_by(LANE_EDIT_NOTES).await?.click().await?;

    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;

    driver.find_one_by(EDITOR_CLOSE).await?.click().await?;
    driver.wait_count(EDITOR, 0).await?;

    Ok(())
}

/// **The pane's roll stands exactly under the timeline it is an editor for.**
/// Every gesture over a note reads where the pointer is as a fraction across the
/// ruler, and the ruler is in the list; a roll even a few pixels wider than it
/// would scale every drag and place a drawn note away from the pointer. This is
/// the property the whole pane is built on, so it is measured rather than
/// eyeballed.
#[tracing::instrument(skip_all)]
pub async fn the_editors_roll_stands_under_the_timeline_to_the_pixel(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let ruler = driver
        .find_one_by(".livemix-tracks-lanes .livemix-tracks-ruler")
        .await?
        .rect()
        .await?;
    let roll = driver
        .find_one_by(".livemix-tracks-editor-roll")
        .await?
        .rect()
        .await?;

    ensure!(
        (roll.x - ruler.x).abs() <= 1.0 && (roll.width - ruler.width).abs() <= 1.0,
        "the pane's roll is at {roll:?} where the ruler is at {ruler:?}"
    );

    Ok(())
}

/// The pane's own ruler, and the list's, said the same way. They are one
/// component drawn in two places, so what is worth asserting is that the two
/// agree rather than that either exists.
const EDITOR_RULER: &str = "[data-test='note-editor-ruler']";
const LIST_RULER: &str = "[data-test='tracks-ruler']";
const EDITOR_TICK: &str = "[data-test='note-editor-ruler'] .livemix-tracks-tick";
const LIST_TICK: &str = "[data-test='tracks-ruler'] .livemix-tracks-tick";
const EDITOR_RULER_HEAD: &str = "[data-test='note-editor-ruler'] .livemix-tracks-playhead";
const LIST_RULER_HEAD: &str = "[data-test='tracks-ruler'] .livemix-tracks-playhead";

/// **The pane draws the list's ruler again, rather than a ruler of its own.**
///
/// A pane deep enough to work in puts the list's readings far above the note
/// being dragged, so the editor needs one beside the notes; what it must not
/// have is a second timeline. The two are asserted to stand in the same column,
/// carry the same readings and answer a press with the same second - and the
/// pane's one is asserted to go when the pane does, because a ruler left behind
/// would be a second element claiming the same reference.
#[tracing::instrument(skip_all)]
pub async fn the_panes_ruler_is_the_lists_ruler_drawn_again(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;
    driver.wait_count(EDITOR_RULER, 1).await?;

    let list = driver.find_one_by(LIST_RULER).await?.rect().await?;
    let pane = driver.find_one_by(EDITOR_RULER).await?.rect().await?;
    let roll = driver
        .find_one_by(".livemix-tracks-editor-roll")
        .await?
        .rect()
        .await?;

    ensure!(
        (pane.x - roll.x).abs() <= 1.0 && (pane.width - roll.width).abs() <= 1.0,
        "the pane's ruler stands at {pane:?} over a roll at {roll:?}"
    );

    ensure!(
        (pane.x - list.x).abs() <= 1.0 && (pane.width - list.width).abs() <= 1.0,
        "the pane's ruler stands at {pane:?} where the list's is at {list:?}"
    );

    let readings = driver.find_all_texts(LIST_TICK).await?;

    ensure!(
        !readings.is_empty(),
        "the list's ruler carries no readings to compare against"
    );

    ensure!(
        driver.find_all_texts(EDITOR_TICK).await? == readings,
        "the pane's readings are not the list's {readings:?}"
    );

    driver.snapshot("tracks-note-editor-ruler").await?;

    // **A press on the pane's ruler is a press on the timeline.** The clock is
    // what says the playhead actually moved, and the two marks are what say
    // both rulers draw the one playhead rather than each its own.
    driver.find_one_by(EDITOR_RULER).await?.click().await?;

    driver
        .wait_until("the playhead to have been moved by the pane", async || {
            let texts = driver.find_all_texts(CLOCK).await?;
            Ok(!texts.is_empty() && texts.iter().all(|t| t != "0:00:00.000"))
        })
        .await?;

    let above = driver.find_one_by(LIST_RULER_HEAD).await?.rect().await?;
    let below = driver.find_one_by(EDITOR_RULER_HEAD).await?.rect().await?;

    ensure!(
        (above.x - below.x).abs() <= 1.0,
        "the playhead is at {} in the list and {} in the pane",
        above.x,
        below.x
    );

    driver.find_one_by(EDITOR_CLOSE).await?.click().await?;
    driver.wait_count(EDITOR_RULER, 0).await?;
    driver.wait_count(LIST_RULER, 1).await?;

    Ok(())
}

/// Wheel input over the editor only zooms pitch, including with modifiers.
#[tracing::instrument(skip_all)]
pub async fn the_wheel_over_the_pane_only_zooms_pitch(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    /// Where the first of the pane's notes is drawn, which moves sideways with
    /// time, narrows with the zoom and rides up and down with the pitches.
    async fn note_at(driver: &TestDriver) -> Result<(f64, f64, f64)> {
        let note = driver
            .find_all(By::Css(EDITOR_NOTE))
            .await?
            .into_iter()
            .next()
            .context("the pane draws no note to measure")?
            .rect()
            .await?;

        Ok((note.x, note.width, note.y))
    }

    open_editor(driver, session).await?;

    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let body = driver.find_one_by(".livemix-tracks-editor-body").await?;

    let (x, width, _) = note_at(driver).await?;
    let clock = driver.find_all_texts(CLOCK).await?;
    for modifier in 0..4 {
        let count = driver.find_all(By::Css(EDITOR_KEYS)).await?.len();
        match modifier {
            0 | 1 => ensure!(driver.wheel_over(&roll, 0.0, 120.0, modifier == 1).await?),
            _ => driver.wheel_alt(&roll, 120.0, modifier == 3).await?,
        }
        driver
            .wait_until("zooming out to reveal more pitches", async || {
                Ok(driver.find_all(By::Css(EDITOR_KEYS)).await?.len() > count)
            })
            .await?;
        let (now, held, _) = note_at(driver).await?;
        ensure!(
            (now - x).abs() <= 1.0 && (held - width).abs() <= 1.0,
            "pitch zoom changed the time axis"
        );
    }
    let count = driver.find_all(By::Css(EDITOR_KEYS)).await?.len();
    ensure!(driver.wheel_over(&roll, 40.0, 0.0, false).await?);
    ensure!(driver.find_all(By::Css(EDITOR_KEYS)).await?.len() == count);
    let (now, held, _) = note_at(driver).await?;
    ensure!((now - x).abs() <= 1.0 && (held - width).abs() <= 1.0);
    ensure!(driver.wheel_over(&roll, 40.0, -120.0, false).await?);
    driver
        .wait_until("zooming in to show fewer pitches", async || {
            Ok(driver.find_all(By::Css(EDITOR_KEYS)).await?.len() < count)
        })
        .await?;
    ensure!(
        driver.find_all_texts(CLOCK).await? == clock,
        "the wheel moved the playhead"
    );

    ensure!(
        body.prop("scrollTop").await?.parse::<f64>()? == 0.0,
        "the pane scrolled its own box while answering the wheel"
    );

    Ok(())
}

/// A shaded pitch row of the pane's roll, and a black key of the pane's own
/// keyboard. Nothing but the pitch says the two belong together: the row is
/// drawn inside a take and the key stands in the column beside it, under a
/// different parent, and each works its position out from the window separately.
const EDITOR_BLACK_ROW: &str =
    "[data-test='note-editor'] [data-test='piano-row'].livemix-piano-row-black";
const EDITOR_BLACK_KEY: &str = "[data-test='note-key'].livemix-piano-key-black";

/// The name written on the C at the foot of an octave, which is the only label
/// the keyboard carries.
const EDITOR_KEY_NAME: &str = "[data-test='note-key-name']";

/// The zoom in, which the bar offers beside the zoom out already named above.
const EDITOR_PITCH_IN: &str = "[data-test='note-editor-pitch-in']";

/// Where every match sits down the page, by the pitch it names, lowest first and
/// one pitch only once - two takes drawing the same window draw the same rows.
async fn pitch_bands(driver: &TestDriver, selector: &str) -> Result<Vec<(u8, f64, f64)>> {
    let mut bands = Vec::<(u8, f64, f64)>::new();

    for (note, top, height) in driver.bands(selector, "data-note").await? {
        let note = note
            .parse::<u8>()
            .with_context(|| format!("{selector} names no pitch"))?;

        if bands.iter().any(|&(seen, ..)| seen == note) {
            continue;
        }

        bands.push((note, top, height));
    }

    bands.sort_by_key(|&(note, ..)| note);
    Ok(bands)
}

/// The shaded rows and the black keys, said the same way, so a mismatch reads as
/// one line rather than as two lists somebody has to align by eye.
async fn rows_against_keys(driver: &TestDriver, at: &str) -> Result<()> {
    let rows = pitch_bands(driver, EDITOR_BLACK_ROW).await?;
    let keys = pitch_bands(driver, EDITOR_BLACK_KEY).await?;

    ensure!(
        rows.len() >= 5,
        "{at}: the pane shades {} rows, which is under an octave of them",
        rows.len()
    );

    let shaded = rows.iter().map(|&(note, ..)| note).collect::<Vec<_>>();
    let black = keys.iter().map(|&(note, ..)| note).collect::<Vec<_>>();

    ensure!(
        shaded == black,
        "{at}: the shaded rows are {shaded:?} where the black keys are {black:?}"
    );

    for (&(note, row, row_height), &(_, key, key_height)) in rows.iter().zip(&keys) {
        ensure!(
            (row - key).abs() <= 1.0 && (row_height - key_height).abs() <= 1.0,
            "{at}: pitch {note} is shaded at {row}+{row_height} \
             where its own key is at {key}+{key_height}"
        );
    }

    Ok(())
}

/// **The shaded rows are the black keys, and they are drawn where the black keys
/// are.** Reported as banding that looked inverted, and two things were wrong at
/// once. The band was painted with the theme's foreground, which lightens a row
/// in the dark theme rather than darkening it, so the rows that read as dark
/// were the white ones. And the take the roll is drawn in was inset three pixels
/// top and bottom with a border besides, so the rows tiled a slightly shorter
/// lane than the keyboard did and drifted out of their own keys - by most of a
/// row by the bottom of the drawing.
///
/// Neither is visible in the arithmetic, which agreed with itself throughout, so
/// this measures the rows and the keys as the browser lays them out: same pitch,
/// same band, at the opening zoom, zoomed out, and after the keyboard has been
/// panned. The band's direction is measured too, because a band on exactly the
/// right rows that lightens them is the complaint all over again.
#[tracing::instrument(skip_all)]
pub async fn the_rolls_shaded_rows_stand_on_the_keyboards_black_keys(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    rows_against_keys(driver, "at the opening zoom").await?;

    let row = driver
        .find_all(By::Css(EDITOR_BLACK_ROW))
        .await?
        .pop()
        .context("the pane shades no row to read a colour off")?;

    let shift = driver.color_shift(&row, "background-color").await?;

    ensure!(
        shift < -4.0,
        "the shaded rows move what is under them by {shift}, which is no darker band"
    );

    driver.snapshot("piano-rows-on-black-keys").await?;

    let was = pitch_bands(driver, EDITOR_BLACK_ROW).await?.len();

    for _ in 0..3 {
        driver.find_one_by(EDITOR_PITCH_OUT).await?.click().await?;
    }

    driver
        .wait_until("more of the keyboard to be on screen", async || {
            Ok(pitch_bands(driver, EDITOR_BLACK_ROW).await?.len() > was)
        })
        .await?;

    rows_against_keys(driver, "zoomed out").await?;

    let lowest = pitch_bands(driver, EDITOR_BLACK_ROW)
        .await?
        .first()
        .map(|&(note, ..)| note)
        .context("the pane shades no row to pan away from")?;

    let roll = driver.find_one_by(EDITOR_ROLL).await?;

    for _ in 0..4 {
        driver.wheel_alt(&roll, 120.0, true).await?;
    }

    driver
        .wait_until("the keyboard to have been panned", async || {
            let Some(&(now, ..)) = pitch_bands(driver, EDITOR_BLACK_ROW).await?.first() else {
                return Ok(false);
            };

            Ok(now != lowest)
        })
        .await?;

    rows_against_keys(driver, "panned down the keyboard").await?;

    Ok(())
}

/// **A note name is written on the key it belongs to, or it is not written at
/// all.** Reported as names that became unreadable: the label kept its size
/// while the row under it shrank, so it was clipped by its own key and crowded
/// the rows either side of it.
///
/// How short a row is depends on the zoom *and* on how far down the window the
/// pane has been dragged, so what withholds the name is the stylesheet measuring
/// the key it actually drew rather than anything counted from the span. That is
/// what no amount of reading the source answers, so the pane is zoomed in until
/// the names are there and sitting inside their keys, out until they are gone,
/// and in again until they are back.
#[tracing::instrument(skip_all)]
pub async fn the_keyboards_note_names_go_when_a_row_is_too_short_for_them(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    async fn zoom_in_until_named(driver: &TestDriver) -> Result<()> {
        let mut keys = Vec::new();

        for _ in 0..8 {
            if !pitch_bands(driver, EDITOR_KEY_NAME).await?.is_empty() {
                return Ok(());
            }

            keys = pitch_bands(driver, EDITOR_KEYS).await?;
            driver.find_one_by(EDITOR_PITCH_IN).await?.click().await?;
        }

        driver
            .wait_until("a name to be written on a key", async || {
                Ok(!pitch_bands(driver, EDITOR_KEY_NAME).await?.is_empty())
            })
            .await
            .with_context(|| {
                let tallest = keys
                    .iter()
                    .map(|&(.., height)| height)
                    .fold(0.0_f64, f64::max);

                format!("the pane never named a key; its rows reached {tallest}px")
            })
    }

    zoom_in_until_named(driver).await?;

    let named = pitch_bands(driver, EDITOR_KEY_NAME).await?;
    let keys = pitch_bands(driver, EDITOR_KEYS).await?;

    for &(note, top, height) in &named {
        let &(_, key, key_height) = keys
            .iter()
            .find(|&&(key, ..)| key == note)
            .with_context(|| format!("pitch {note} is named by no key of the keyboard"))?;

        ensure!(
            top >= key - 1.0 && top + height <= key + key_height + 1.0,
            "the name of pitch {note} covers {top}+{height} \
             where its key is only {key}+{key_height}"
        );
    }

    let name = driver.find_one_by(EDITOR_KEY_NAME).await?;

    ensure!(
        !name.text().await?.trim().is_empty(),
        "the keyboard draws a name with nothing written on it"
    );

    driver.snapshot("piano-key-names-shown").await?;

    for _ in 0..10 {
        driver.find_one_by(EDITOR_PITCH_OUT).await?.click().await?;
    }

    driver
        .wait_until(
            "the names to go once there is no room for them",
            async || Ok(pitch_bands(driver, EDITOR_KEY_NAME).await?.is_empty()),
        )
        .await?;

    driver.snapshot("piano-key-names-hidden").await?;

    driver.find_one_by(EDITOR_PITCH_FIT).await?.click().await?;

    zoom_in_until_named(driver).await?;

    Ok(())
}

/// The top shaded pitch is outside the imported notes. Grabbing its coordinates
/// reaches the take rather than one of the note-editing handles over it.
async fn take_grab(driver: &TestDriver, snippet: &str) -> Result<e2e::TestElement> {
    driver
        .find_all(By::Css(format!(
            "{TAKE}[data-snippet='{snippet}'] .livemix-piano-row"
        )))
        .await?
        .pop()
        .context("the take has no pitch row to grab")
}

async fn aligned_take(driver: &TestDriver, snippet: &str) -> Result<f64> {
    let list = driver
        .find_one_by(&format!("{TAKE}[data-snippet='{snippet}']"))
        .await?
        .rect()
        .await?;
    let pane = driver
        .find_one_by(&format!(
            "[data-test='editor-take'][data-snippet='{snippet}']"
        ))
        .await?
        .rect()
        .await?;
    ensure!(
        (list.x - pane.x).abs() <= 1.0 && (list.width - pane.width).abs() <= 1.0,
        "take {snippet} differs between timeline {list:?} and piano pane {pane:?}"
    );
    Ok(list.x)
}

#[tracing::instrument(skip_all)]
pub async fn the_piano_pane_previews_a_take_move_and_cancellation_discards_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;
    snapping(driver, true).await?;
    let snippet = driver.find_one_by(TAKE).await?.attr("data-snippet").await?;
    let original = aligned_take(driver, &snippet).await?;

    // Neither cancellation releases the held button. Its eventual mouse-up is
    // deliberately delivered too: Escape used to leave a restack/move armed.
    for escape in [true, false] {
        take_grab(driver, &snippet).await?.drag_by(80, 0).await?;
        driver
            .wait_until("both views to preview the held move", async || {
                Ok(aligned_take(driver, &snippet).await? > original + 20.0)
            })
            .await?;
        if escape {
            driver
                .press_key_on(".livemix-tracks-lanes", "Escape")
                .await?;
        } else {
            driver
                .cancel_pointer(&driver.find_one_by(".livemix-tracks-lanes").await?)
                .await?;
        }
        driver
            .wait_until("both views to discard the cancelled move", async || {
                Ok((aligned_take(driver, &snippet).await? - original).abs() <= 1.0)
            })
            .await?;
        driver.drop_held().await?;
        ensure!((aligned_take(driver, &snippet).await? - original).abs() <= 1.0);
    }

    driver.reload().await?;
    driver.wait_count(TAKE, 1).await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_ROLL, 1).await?;
    ensure!(
        (aligned_take(driver, &snippet).await? - original).abs() <= 1.0,
        "cancellation wrote a move to the server"
    );

    take_grab(driver, &snippet).await?.drag_by(80, 0).await?;
    driver
        .wait_until("the committed gesture to preview first", async || {
            Ok(aligned_take(driver, &snippet).await? > original + 20.0)
        })
        .await?;
    let moved = aligned_take(driver, &snippet).await?;
    driver.drop_held().await?;
    ensure!((aligned_take(driver, &snippet).await? - moved).abs() <= 1.0);
    driver.reload().await?;
    driver.wait_count(TAKE, 1).await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_ROLL, 1).await?;
    ensure!(
        (aligned_take(driver, &snippet).await? - moved).abs() <= 1.0,
        "drop did not preserve the previewed placement"
    );
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_carried_selection_previews_and_lands_in_the_edited_lane(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;
    let second = session.write_midi("second.lmid", SEEDED_NOTES as u8)?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&second.display().to_string())
        .await?;
    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(NOTE, SEEDED_NOTES * 2).await?;
    let snippets = driver.find_all_attrs(TAKE, "data-snippet").await?;
    driver
        .find_one_by("[data-test='add-track']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='track-pick-none']")
        .await?
        .click()
        .await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    let source = By::XPath("(//*[@data-test='lane'])[1]//*[@data-test='take']");
    let target = By::XPath("(//*[@data-test='lane'])[2]//*[@data-test='take']");
    let before = take_placements(driver).await?;
    // First watch the source lose the whole selection, then the destination
    // gain it. Cancelling either preview leaves both stored owners untouched.
    for (edited, cancel) in [(0, true), (1, true), (1, false)] {
        driver.find_all(By::Css(LANE_NAME)).await?[edited]
            .double_click()
            .await?;
        driver.wait_count(EDITOR, 1).await?;
        driver
            .wait_count("[data-test='editor-take']", if edited == 0 { 2 } else { 0 })
            .await?;
        take_grab(driver, &snippets[0]).await?.drag_by(0, 0).await?;
        driver.drop_held().await?;
        take_grab(driver, &snippets[1])
            .await?
            .extend_click()
            .await?;
        driver
            .wait_count(&format!("{TAKE}.livemix-selected"), 2)
            .await?;
        let grab = take_grab(driver, &snippets[0]).await?;
        let from = grab.rect().await?;
        let to = driver.find_all(By::Css(LANE_HEAD)).await?[1].rect().await?;
        grab.drag_by(
            48,
            (to.y + to.height / 2.0 - from.y - from.height / 2.0) as i64,
        )
        .await?;
        driver.wait_count(source.clone(), 0).await?;
        driver.wait_count(target.clone(), 2).await?;
        driver
            .wait_count(&format!("{TAKE}.livemix-selected"), 2)
            .await?;
        driver
            .wait_count("[data-test='editor-take']", if edited == 0 { 0 } else { 2 })
            .await?;
        if edited == 1 {
            for snippet in &snippets {
                aligned_take(driver, snippet).await?;
            }
        }
        if cancel {
            driver
                .press_key_on(".livemix-tracks-lanes", "Escape")
                .await?;
            driver.wait_count(source.clone(), 2).await?;
            driver.wait_count(target.clone(), 0).await?;
        }
        driver.drop_held().await?;
        driver
            .wait_count(source.clone(), if cancel { 2 } else { 0 })
            .await?;
        driver
            .wait_count(target.clone(), if cancel { 0 } else { 2 })
            .await?;
        driver.find_one_by(EDITOR_CLOSE).await?.click().await?;
        driver.wait_count(EDITOR, 0).await?;
    }
    driver.reload().await?;
    driver.wait_count(source.clone(), 0).await?;
    driver.wait_count(target.clone(), 2).await?;
    let moved = take_placements(driver).await?;
    ensure!(
        moved != before,
        "positive control: the selection moved in time"
    );
    undo(driver).await?;
    driver.wait_count(source.clone(), 2).await?;
    driver.wait_count(target.clone(), 0).await?;
    ensure!(
        take_placements(driver).await? == before,
        "one undo restores both exact placements"
    );
    redo(driver).await?;
    driver.wait_count(source.clone(), 0).await?;
    driver.wait_count(target.clone(), 2).await?;
    ensure!(
        take_placements(driver).await? == moved,
        "one redo restores both moved placements"
    );

    take_grab(driver, &snippets[0]).await?.drag_by(0, 0).await?;
    driver.drop_held().await?;
    take_grab(driver, &snippets[1])
        .await?
        .extend_click()
        .await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-selected"), 2)
        .await?;
    driver
        .press_key_with_ctrl(".livemix-tracks-lanes", "c")
        .await?;
    driver
        .press_key_with_ctrl(".livemix-tracks-lanes", "v")
        .await?;
    driver.wait_count(TAKE, 4).await?;
    let pasted = take_placements(driver).await?;
    undo(driver).await?;
    driver.wait_count(TAKE, 2).await?;
    ensure!(
        take_placements(driver).await? == moved,
        "one undo removes both pasted takes only"
    );
    redo(driver).await?;
    driver.wait_count(TAKE, 4).await?;
    ensure!(
        take_placements(driver).await? == pasted,
        "one redo restores both pasted identities and placements"
    );
    undo(driver).await?;
    driver.wait_count(TAKE, 2).await?;

    driver
        .press_key_on(".livemix-tracks-lanes", "Delete")
        .await?;
    driver.wait_count(TAKE, 0).await?;
    undo(driver).await?;
    driver.wait_count(TAKE, 2).await?;
    ensure!(
        take_placements(driver).await? == moved,
        "one undo restores both deleted takes"
    );
    redo(driver).await?;
    driver.wait_count(TAKE, 0).await?;
    undo(driver).await?;
    driver.wait_count(TAKE, 2).await?;
    ensure!(take_placements(driver).await? == moved);
    driver.find_all(By::Css(LANE_NAME)).await?[1]
        .double_click()
        .await?;
    driver.wait_count("[data-test='editor-take']", 2).await?;
    for snippet in &snippets {
        aligned_take(driver, snippet).await?;
    }
    Ok(())
}

async fn take_placements(driver: &TestDriver) -> Result<Vec<(String, u64, u64)>> {
    let mut placements = Vec::new();
    for take in driver.find_all(By::Css(TAKE)).await? {
        placements.push((
            take.attr("data-snippet").await?,
            take.attr("data-at").await?.parse()?,
            take.attr("data-len").await?.parse()?,
        ));
    }
    placements.sort_unstable();
    Ok(placements)
}

/// **The gestures the roll already had reach the pane.** A note dragged upward
/// in the pane lands at another pitch, the lane's own roll says the same thing
/// about it, and one step back puts it where it was played.
#[tracing::instrument(skip_all)]
pub async fn a_note_is_dragged_in_the_editor_and_the_step_comes_back(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let was = editor_pitches(driver).await?;

    let note = driver
        .find_all(By::Css(EDITOR_NOTE))
        .await?
        .into_iter()
        .next()
        .context("the pane is drawing no notes")?;

    let row = note.rect().await?.height;

    note.drag_by(0, -(row.round() as i64) * 3).await?;
    driver.drop_held().await?;

    driver
        .wait_until(
            "the note to be drawn at the pitch it was dragged to",
            async || {
                let now = editor_pitches(driver).await?;
                Ok(now != was && now.len() == was.len())
            },
        )
        .await?;

    let now = editor_pitches(driver).await?;

    let both = {
        let mut both = now.clone();
        both.extend_from_slice(&now);
        both.sort_unstable();
        both
    };

    ensure!(
        pitches(driver).await? == both,
        "the lane and the pane are not drawing the same notes"
    );

    driver
        .press_key_with_ctrl(".livemix-tracks-lanes", "z")
        .await?;

    driver
        .wait_until(
            "undo to put the note back where it was played",
            async || Ok(editor_pitches(driver).await? == was),
        )
        .await?;

    Ok(())
}

/// **The seam divides the window between the list and the pane**, and a
/// double-click on it puts the division back where it starts. That is not the
/// middle: the pane needs more than half to draw a key row tall enough to carry
/// a name, which is what `TracksConfig::EDITOR_SPLIT` is. It is the same
/// component the analyzer's split is drawn with, so what is asserted here is
/// that this window drives it, not that it works.
#[tracing::instrument(skip_all)]
pub async fn the_seam_divides_the_window_between_the_list_and_the_editor(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let pane =
        async || -> Result<f64> { Ok(driver.find_one_by(EDITOR).await?.rect().await?.height) };

    let before = pane().await?;
    ensure!(before > 0.0, "the pane was drawn with no height at all");

    driver
        .find_one_by(EDITOR_SEAM)
        .await?
        .drag_by(0, -120)
        .await?;

    driver.drop_held().await?;

    driver
        .wait_until(
            "the pane to take the room the seam was dragged",
            async || Ok(pane().await? > before + 40.0),
        )
        .await?;

    driver
        .find_one_by(EDITOR_SEAM)
        .await?
        .double_click()
        .await?;

    driver
        .wait_until("the split to be evened up again", async || {
            Ok((pane().await? - before).abs() < 4.0)
        })
        .await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn the_note_editor_keeps_its_split_across_reload(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    let before = driver.find_one_by(EDITOR_SEAM).await?.attr("style").await?;
    driver
        .find_one_by(EDITOR_SEAM)
        .await?
        .drag_by(0, -100)
        .await?;
    driver.drop_held().await?;
    driver
        .wait_until("the seam to move", async || {
            Ok(driver.find_one_by(EDITOR_SEAM).await?.attr("style").await? != before)
        })
        .await?;
    let moved = driver.find_one_by(EDITOR_SEAM).await?.attr("style").await?;
    driver.reload().await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    ensure!(
        driver.find_one_by(EDITOR_SEAM).await?.attr("style").await? == moved,
        "reloading discarded the settled split"
    );
    driver
        .find_one_by(EDITOR_SEAM)
        .await?
        .double_click()
        .await?;
    driver
        .wait_until("the split to reset", async || {
            Ok(driver.find_one_by(EDITOR_SEAM).await?.attr("style").await? == before)
        })
        .await?;
    driver.reload().await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR, 1).await?;
    ensure!(
        driver.find_one_by(EDITOR_SEAM).await?.attr("style").await? == before,
        "reset was not saved"
    );
    Ok(())
}

/// **The pane's velocity strip is a share of the roll box, not a flat height.**
/// The strip is 48px in any roll box over 160px, which is every box the default
/// split draws, so a flat 48px passes everywhere else. This drives the seam to
/// `TracksConfig::MAX_EDITOR_SPLIT`, where the pane is at its smallest, and
/// asserts the strip's share of the take's part rather than its pixels: at the
/// smallest the flat 48px took well over a third of the box, and in a shorter
/// window more of it than the roll kept.
#[tracing::instrument(skip_all)]
pub async fn the_editors_velocity_strip_is_a_share_of_the_smallest_pane(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TRACKS_SPLIT: &str = ".livemix-tracks-split";
    const TRACKS_LANES: &str = ".livemix-tracks-lanes";
    const EDITOR_PART: &str = "[data-test='editor-part']";
    const EDITOR_VELOCITY: &str = "[data-test='note-editor'] [data-test='velocity-lane']";

    /// What `$velocity-lane` asks for below its ceiling, and how far the
    /// measured share may stray from it for rounding.
    const SHARE: f64 = 0.30;
    const SLACK: f64 = 0.02;

    open_editor(driver, session).await?;
    driver.wait_count(EDITOR_VELOCITY, 1).await?;

    let split = driver.find_one_by(TRACKS_SPLIT).await?.rect().await?;
    let seam = driver.find_one_by(EDITOR_SEAM).await?.rect().await?;
    let down = (split.y + split.height - seam.y - seam.height - 2.0).floor() as i64;

    driver
        .find_one_by(EDITOR_SEAM)
        .await?
        .drag_by(0, down)
        .await?;

    driver.drop_held().await?;

    let widest = format!(
        "flex: 0 1 {:.4}%",
        api::TracksConfig::MAX_EDITOR_SPLIT * 100.0
    );

    driver
        .wait_until("the seam to stop at the widest split", async || {
            Ok(driver
                .find_one_by(TRACKS_LANES)
                .await?
                .attr("style")
                .await?
                == widest)
        })
        .await?;

    let part = driver.find_one_by(EDITOR_PART).await?.rect().await?.height;
    let strip = driver
        .find_one_by(EDITOR_VELOCITY)
        .await?
        .rect()
        .await?
        .height;

    tracing::info!(
        part,
        strip,
        "the roll box at the widest split, and the strip in it"
    );

    ensure!(
        part > 0.0 && part * SHARE < 48.0 && part * SHARE > 20.0,
        "the roll box came out {part:.1}px at the widest split, where the strip's \
         share lands on a bound of its clamp rather than on {SHARE}; the pane's \
         geometry has moved and this test is asking about the wrong window",
    );

    let share = strip / part;

    ensure!(
        (share - SHARE).abs() < SLACK,
        "the velocity strip took {strip:.1}px of a {part:.1}px roll box ({:.1}%) \
         where it should take {:.0}% of it",
        share * 100.0,
        SHARE * 100.0,
    );

    Ok(())
}

/// **The pane is usable in a narrow window and never scrolls sideways.** The
/// tracks window is one a person docks, and a panel that answers a narrow dock
/// by growing a horizontal scrollbar is broken rather than tight.
///
/// The C is read off the key rather than off the screen. A window this size
/// leaves the rows shorter than the word, and a name is withheld at that point
/// instead of being clipped by its own key - which is
/// [`the_keyboards_note_names_go_when_a_row_is_too_short_for_them`]'s subject,
/// not this one's. What is asked here is that the keyboard is still drawing the
/// pitch, and still says which pitch it is.
#[tracing::instrument(skip_all)]
pub async fn the_editor_fits_a_narrow_window_without_scrolling_sideways(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    driver.set_window_size(760, 700).await?;
    driver.wait_count(EDITOR_ROLL, 1).await?;

    let document = driver
        .find_one_by("body")
        .await?
        .prop("clientWidth")
        .await?
        .parse::<f64>()?;

    ensure!(
        (document - 760.0).abs() < 40.0,
        "the document is {document}px wide where the window was set to 760px, \
         so something else is docked and eating the rest"
    );

    for selector in [
        EDITOR,
        ".livemix-tracks-editor-body",
        ".livemix-tracks-editor-head",
    ] {
        let element = driver.find_one_by(selector).await?;

        let drawn = element.prop("clientWidth").await?.parse::<f64>()?;
        let whole = element.prop("scrollWidth").await?.parse::<f64>()?;

        ensure!(
            whole <= drawn + 1.0,
            "{selector} is {whole}px wide inside a {drawn}px pane"
        );
    }

    let keys = driver
        .find_one_by(".livemix-tracks-keys")
        .await?
        .rect()
        .await?;
    let roll = driver
        .find_one_by(".livemix-tracks-editor-roll")
        .await?
        .rect()
        .await?;

    ensure!(
        keys.width > 0.0 && roll.width > 40.0,
        "the pane left no room to work in: keys {keys:?}, roll {roll:?}"
    );

    ensure!(
        driver
            .find_one_by("[data-test='note-key'][data-note='60']")
            .await?
            .prop("textContent")
            .await?
            .trim()
            == "C4",
        "the keyboard does not name the C it is drawing"
    );

    driver.snapshot("tracks-note-editor-narrow").await?;

    driver.set_window_size(1600, 1000).await?;
    Ok(())
}

/// Quantize, which is the one gesture the pane adds rather than inherits, and
/// the two beside it that say what it moves.
const EDITOR_QUANTIZE: &str = "[data-test='note-editor-quantize']";
const QUANTIZE_STARTS: &str = "[data-test='note-editor-quantize-starts']";
const QUANTIZE_LENGTHS: &str = "[data-test='note-editor-quantize-lengths']";

/// **Quantize moves starts and lengths, and each is asked for on its own.**
/// Where a note begins and how long it is held are two things about it, so the
/// press moves whichever of the two beside it are on - and with neither on it
/// is greyed, because it would move nothing.
#[tracing::instrument(skip_all)]
pub async fn quantize_moves_starts_and_lengths_as_they_are_asked_for(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let (across, grid) = scale(driver).await?;
    ensure!(grid > 0, "a grid step of no frames");

    // Starts is what quantize did before there was anything to choose, so it is
    // what the pane opens with; lengths is the new half and is not.
    ensure!(
        driver.find_one_by(QUANTIZE_STARTS).await?.pressed().await?,
        "the pane opened with note starts left out"
    );
    ensure!(
        !driver
            .find_one_by(QUANTIZE_LENGTHS)
            .await?
            .pressed()
            .await?,
        "the pane opened already rounding lengths"
    );

    // With neither on there is nothing for the press to do, and it says so by
    // being greyed rather than by doing nothing when pressed.
    driver.find_one_by(QUANTIZE_STARTS).await?.click().await?;

    driver
        .wait_until("the press to grey with nothing to move", async || {
            driver.find_one_by(EDITOR_QUANTIZE).await?.disabled().await
        })
        .await?;

    driver.find_one_by(QUANTIZE_STARTS).await?.click().await?;
    driver.wait_count(EDITOR_QUANTIZE, 1).await?;

    // A start off the grid and a length that is not a whole number of steps.
    shove(driver, 0, ((across * 0.3).round() as i64).max(6)).await?;

    let shoved = editor_starts(driver).await?;
    ensure!(
        shoved.first().is_some_and(|at| at % grid != 0),
        "the shove left the note on a line anyway: {shoved:?}"
    );

    let held = editor_lengths(driver).await?;
    ensure!(
        held.iter().any(|len| len % grid != 0),
        "the fixture's notes are already a whole number of steps: {held:?}"
    );

    // Starts alone moves the start and leaves the length exactly as played.
    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;

    driver
        .wait_until("the shoved note to be put on a line", async || {
            Ok(editor_starts(driver)
                .await?
                .first()
                .is_some_and(|at| at % grid == 0))
        })
        .await?;

    ensure!(
        editor_lengths(driver).await? == held,
        "starts alone changed how long a note is held"
    );

    // And lengths alone rounds the lengths, leaving the starts where they are.
    // The shove picked the note it dragged, and quantize moves the pick where
    // there is one, so the pick is let go first and every note is in scope. A
    // sweep of no size over empty roll is what lets a note pick go; Escape
    // clears the takes that are selected and leaves the notes alone.
    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let over = roll.rect().await?;

    roll.click_by((over.width / 3.0) as i64, -(over.height * 0.4) as i64)
        .await?;

    driver.drop_held().await?;
    driver.wait_count(PICKED_NOTE, 0).await?;

    let put = editor_starts(driver).await?;

    driver.find_one_by(QUANTIZE_STARTS).await?.click().await?;
    driver.find_one_by(QUANTIZE_LENGTHS).await?.click().await?;
    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;

    driver
        .wait_until("every length to be a whole number of steps", async || {
            Ok(editor_lengths(driver)
                .await?
                .iter()
                .all(|len| len % grid == 0))
        })
        .await?;

    ensure!(
        editor_starts(driver).await? == put,
        "lengths alone moved where a note begins"
    );

    ensure!(
        editor_lengths(driver).await?.iter().all(|len| *len >= grid),
        "a length snap left a note shorter than one step"
    );

    driver
        .snapshot("tracks-note-editor-quantize-lengths")
        .await?;

    Ok(())
}

/// How long each note the pane is drawing is held, in frames.
async fn editor_lengths(driver: &TestDriver) -> Result<Vec<u64>> {
    Ok(driver
        .find_all_attrs(EDITOR_NOTE, "data-len")
        .await?
        .iter()
        .filter_map(|len| len.parse::<u64>().ok())
        .collect())
}

/// The interval quantize will use, read beside the press, and the menu that
/// reading opens: the same two modes the grid menu offers, asked about the
/// press instead of about the lines that are drawn.
const QUANTIZE_GRID: &str = "[data-test='note-editor-quantize-grid']";
const QUANTIZE_INTERVAL: &str = "[data-test='note-editor-quantize-interval']";
const QUANTIZE_SPACING: &str = "[data-test='quantize-spacing']";
const QUANTIZE_NOTE: &str = "[data-test='quantize-note']";
const QUANTIZE_TRIPLET: &str = "[data-test='quantize-triplet']";
const QUANTIZE_FOLLOW: &str = "[data-test='quantize-follow']";

/// Choose one of the answers a picker in that menu offers, and put the menu
/// away again. The picker's own menu closes on the choice, so one press on the
/// catcher is what is left to close.
async fn pick_quantize(driver: &TestDriver, picker: &str, choice: &str) -> Result<()> {
    driver.find_one_by(QUANTIZE_GRID).await?.click().await?;
    driver.wait_count(picker, 1).await?;
    driver.press_nth(picker, 0).await?;

    driver
        .find_one_by(&format!(
            "menu [data-test='select-option'][data-choice='{choice}']"
        ))
        .await?
        .click()
        .await?;

    driver.close_menu().await
}

/// **Quantize aligns to the interval beside it, not to the lines that are
/// drawn.** The grid is what a take is read against; a passage played against
/// beats is still a passage somebody squares up to quarters of a second, so the
/// press carries an interval of its own and says which it is rather than
/// leaving it to be inferred from the drawing.
///
/// The length half is asserted against an interval far coarser than the notes
/// are held for, which is the case that would delete them: a note shorter than
/// half a step rounds to nothing, and a press called quantize may not throw
/// away what was played.
#[tracing::instrument(skip_all)]
pub async fn quantize_uses_the_interval_chosen_beside_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    let (across, rate) = scale(driver).await?;
    ensure!(rate > 0, "a grid step of no frames");

    // The pane opens following the grid, which is one second until it is set.
    driver.wait_texts(QUANTIZE_INTERVAL, ["1s"]).await?;

    shove(driver, 0, ((across * 0.3).round() as i64).max(6)).await?;

    pick_quantize(driver, QUANTIZE_SPACING, "250ms").await?;
    driver.wait_texts(QUANTIZE_INTERVAL, ["250ms"]).await?;

    driver
        .snapshot("tracks-note-editor-quantize-interval")
        .await?;

    let step = rate / 4;

    let was = *editor_starts(driver)
        .await?
        .first()
        .context("the pane drew no notes to quantize")?;

    let want = (was as f64 / step as f64).round() as u64 * step;

    ensure!(
        !want.is_multiple_of(rate),
        "the shove left the note {was} frames along, which a quarter of a \
         second puts back on a whole one: the check would pass without the \
         chosen interval having been read at all"
    );

    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;

    driver
        .wait_until("the note to land on the chosen interval", async || {
            Ok(editor_starts(driver).await?.first() == Some(&want))
        })
        .await?;

    let put = editor_starts(driver).await?;

    ensure!(
        put.iter().all(|at| at % step == 0),
        "a note was left off the chosen interval: {put:?} against {step} frames"
    );

    // Lengths round to the same interval. Let the pick go first, so the press
    // reaches every note rather than the one the shove picked.
    let roll = driver.find_one_by(EDITOR_ROLL).await?;
    let over = roll.rect().await?;

    roll.click_by((over.width / 3.0) as i64, -(over.height * 0.4) as i64)
        .await?;

    driver.drop_held().await?;
    driver.wait_count(PICKED_NOTE, 0).await?;

    pick_quantize(driver, QUANTIZE_SPACING, "10s").await?;
    driver.wait_texts(QUANTIZE_INTERVAL, ["10s"]).await?;

    let held = editor_lengths(driver).await?;
    let step = rate * 10;

    ensure!(
        held.iter().all(|len| *len * 2 < step),
        "the seeded notes are held for at least half a step of the chosen \
         interval, so rounding them cannot delete one: {held:?} against {step}"
    );

    driver.find_one_by(QUANTIZE_STARTS).await?.click().await?;
    driver.find_one_by(QUANTIZE_LENGTHS).await?.click().await?;
    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;

    driver
        .wait_until("every note to be held for one step of it", async || {
            let held = editor_lengths(driver).await?;
            Ok(!held.is_empty() && held.iter().all(|len| *len == step))
        })
        .await?;

    ensure!(
        editor_starts(driver).await? == put,
        "rounding a length moved where a note begins"
    );

    Ok(())
}

/// **Under a tempo the interval is a note value**, and three triplets of one
/// fill the space of two straight notes: at a hundred and twenty to the minute
/// an eighth-note triplet is a sixth of a second, where a straight eighth is a
/// quarter of one.
#[tracing::instrument(skip_all)]
pub async fn a_tempo_grid_quantizes_to_a_note_value_or_its_triplet(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const CLOCK: &str = "toolbar .livemix-transport [data-test='transport-clock']";
    const TEMPO: &str = "[data-test='grid-tempo']";

    open_editor(driver, session).await?;

    let (across, rate) = scale(driver).await?;
    ensure!(rate > 0, "a grid step of no frames");

    // Four four at a hundred and twenty, which is what a tempo is until it is
    // told otherwise, and the beat is the note the time signature names.
    driver.find_one_by(CLOCK).await?.context_click().await?;
    driver.wait_count(TEMPO, 1).await?;
    driver.press_nth(TEMPO, 0).await?;
    driver.close_menu().await?;

    driver.wait_texts(QUANTIZE_INTERVAL, ["1/4 note"]).await?;

    // The clock-time half is greyed while the grid counts beats, so the pair
    // reads the same way round as the grid's own menu rather than offering an
    // answer that would not be used.
    driver.find_one_by(QUANTIZE_GRID).await?.click().await?;
    driver.wait_count(QUANTIZE_NOTE, 1).await?;

    ensure!(
        !driver
            .find_one_by(QUANTIZE_SPACING)
            .await?
            .enabled()
            .await?,
        "a clock-time interval was offered under a tempo grid"
    );

    driver.snapshot("tracks-note-editor-quantize-menu").await?;
    driver.close_menu().await?;

    pick_quantize(driver, QUANTIZE_NOTE, "8").await?;
    driver.wait_texts(QUANTIZE_INTERVAL, ["1/8 note"]).await?;

    driver.find_one_by(QUANTIZE_GRID).await?.click().await?;
    driver.find_one_by(QUANTIZE_TRIPLET).await?.click().await?;
    driver
        .wait_texts(QUANTIZE_INTERVAL, ["1/8-note triplet"])
        .await?;
    driver.close_menu().await?;

    shove(driver, 0, ((across * 0.3).round() as i64).max(6)).await?;

    let triplet = rate / 6;
    let straight = rate / 4;

    let was = *editor_starts(driver)
        .await?
        .first()
        .context("the pane drew no notes to quantize")?;

    let want = (was as f64 / triplet as f64).round() as u64 * triplet;

    ensure!(
        !want.is_multiple_of(straight),
        "the shove left the note {was} frames along, which a triplet puts \
         where a straight eighth would have put it: the check would pass \
         without the triplet having been read at all"
    );

    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;

    driver
        .wait_until("the note to land on an eighth-note triplet", async || {
            Ok(editor_starts(driver).await?.first() == Some(&want))
        })
        .await?;

    let put = editor_starts(driver).await?;

    ensure!(
        put.iter().all(|at| at % triplet == 0),
        "a note was left off the triplet: {put:?} against {triplet} frames"
    );

    // And Follow puts the press back on the lines that are drawn.
    driver.find_one_by(QUANTIZE_GRID).await?.click().await?;
    driver.find_one_by(QUANTIZE_FOLLOW).await?.click().await?;
    driver.close_menu().await?;

    driver.wait_texts(QUANTIZE_INTERVAL, ["1/4 note"]).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_razor_cut_note_has_one_editable_onset_and_quantizes_once(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;
    let (across, grid) = scale(driver).await?;
    shove(driver, 0, ((across * 0.3).round() as i64).max(6)).await?;
    let shoved = editor_starts(driver).await?[0];
    ensure!(shoved % grid != 0, "the regression needs an off-grid onset");
    driver.reload().await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.wait_count(TAKE, 1).await?;
    take_up(driver, "cut").await?;
    let take = driver.find_one_by(TAKE).await?;
    let rect = take.rect().await?;
    take.click_by(
        (across * 1.25 - rect.width / 2.0).round() as i64,
        -(rect.height / 2.0) as i64 + 2,
    )
    .await?;
    driver.wait_count(TAKE, 2).await?;
    take_up(driver, "hand").await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES + 1).await?;
    let continuation = format!("{EDITOR_NOTE}.livemix-piano-note-continuation");
    driver.wait_count(&continuation, 1).await?;
    let cut_note = driver.find_one_by(&continuation).await?;
    ensure!(cut_note.disabled().await?);

    // The two elements of a razor-cut note are not necessarily adjacent in the
    // DOM: a lane draws its takes in `lane::stack`'s packing order, and a cut
    // gives the tail the same `ord` as the head, so ties break on `at` and the
    // later-placed tail can render before the earlier head. Name the owning
    // element by the pitch and channel the continuation carries rather than by
    // position, so the comparison below is about the one physical note and not
    // about where either half of it happens to be drawn.
    let owning = format!(
        "{EDITOR_NOTE}:not(.livemix-piano-note-continuation)[data-note='{}'][data-channel='{}']",
        cut_note.attr("data-note").await?,
        cut_note.attr("data-channel").await?,
    );

    let before = editor_starts(driver).await?;
    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;
    driver
        .wait_until("the owning part to quantize the note", async || {
            Ok(driver
                .find_one_by(&owning)
                .await?
                .attr("data-at")
                .await?
                .parse::<u64>()
                .is_ok_and(|at| at % grid == 0))
        })
        .await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES + 1).await?;
    let owning_at = driver.find_one_by(&owning).await?.attr("data-at").await?;
    let continuation_at = driver
        .find_one_by(&continuation)
        .await?
        .attr("data-at")
        .await?;
    ensure!(
        owning_at == continuation_at,
        "the continuation became a second physical note: owning {owning_at}, continuation {continuation_at}"
    );
    undo(driver).await?;
    driver
        .wait_until("one undo to restore the one physical note", async || {
            Ok(editor_starts(driver).await? == before)
        })
        .await?;
    driver.find_one_by(&continuation).await?.click().await?;
    driver
        .wait_count(&format!("{EDITOR_NOTE}.livemix-picked"), 0)
        .await?;

    let cut_half = driver.find_one_by(&owning).await?;
    cut_half.drag_by((across * 5.0) as i64, 0).await?;
    driver.drop_held().await?;
    driver
        .wait_until("the onset to stop at its part boundary", async || {
            let starts = editor_starts(driver).await?;
            Ok(starts
                .first()
                .is_some_and(|at| *at > shoved && (*at as f64) < grid as f64 * 1.3))
        })
        .await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES + 1).await?;
    driver.reload().await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES + 1).await?;
    Ok(())
}

/// Where each note the pane is drawing begins, in frames of its recording.
async fn editor_starts(driver: &TestDriver) -> Result<Vec<u64>> {
    Ok(driver
        .find_all_attrs(EDITOR_NOTE, "data-at")
        .await?
        .iter()
        .filter_map(|at| at.parse::<u64>().ok())
        .collect())
}

/// Take hold of one of the pane's notes and let it go a little further along,
/// which with snapping off is how a test gets a note that is not on a line.
async fn shove(driver: &TestDriver, index: usize, by: i64) -> Result<()> {
    let was = editor_starts(driver).await?;

    driver
        .find_all(By::Css(EDITOR_NOTE))
        .await?
        .get(index)
        .context("the pane is drawing too few notes to shove one")?
        .drag_by(by, 0)
        .await?;

    driver.drop_held().await?;

    driver
        .wait_until("the note to have been moved off the grid", async || {
            Ok(editor_starts(driver).await? != was)
        })
        .await
}

/// **Quantize puts the notes on the grid, and leaves alone the ones already on
/// it.** The second half is the whole of what makes it safe to press: a passage
/// played to the grid comes back exactly as it was played, so quantizing twice
/// is quantizing once.
///
/// That is asserted through undo rather than by looking twice, which is what
/// makes it an assertion at all: if the second press had written an edit, one
/// step back would land on the quantized notes instead of on the shoved ones.
#[tracing::instrument(skip_all)]
pub async fn quantize_puts_the_notes_on_the_grid_and_leaves_the_ones_on_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let (across, grid) = scale(driver).await?;
    ensure!(grid > 0, "a grid step of no frames");

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;

    let played = editor_starts(driver).await?;

    ensure!(
        played.len() == SEEDED_NOTES && played.iter().all(|at| at % grid == 0),
        "the fixture was not played to the grid, so this proves nothing: {played:?}"
    );

    shove(driver, 0, ((across * 0.3).round() as i64).max(6)).await?;

    let shoved = editor_starts(driver).await?;

    ensure!(
        shoved.first().is_some_and(|at| at % grid != 0),
        "the shove left the note on a line anyway: {shoved:?} against {grid}"
    );

    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;

    driver
        .wait_until("the shoved note to be put on a line", async || {
            Ok(editor_starts(driver)
                .await?
                .first()
                .is_some_and(|at| at % grid == 0))
        })
        .await?;

    let put = editor_starts(driver).await?;

    let nearest = shoved
        .first()
        .map(|at| ((*at as f64 / grid as f64).round() * grid as f64) as u64)
        .context("nothing was shoved")?;

    ensure!(
        put.first() == Some(&nearest),
        "quantize landed on {put:?} rather than on the nearest line to \
         {shoved:?}, which is {nearest} (grid {grid})"
    );

    ensure!(
        put.iter().skip(1).eq(played.iter().skip(1)),
        "quantize moved the notes that were already on the grid: {put:?} \
         against {played:?}"
    );

    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;
    undo(driver).await?;

    driver
        .wait_until(
            "one step back to land on the shoved notes, which it only does if \
             the second quantize wrote nothing",
            async || Ok(editor_starts(driver).await? == shoved),
        )
        .await?;

    driver.snapshot("tracks-note-editor-quantize").await?;

    Ok(())
}

/// Two recordings require two part edits, but the button is one history step.
#[tracing::instrument(skip_all)]
pub async fn quantize_undo_and_redo_cover_every_take(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    for (index, pitch) in [60u8, 67].into_iter().enumerate() {
        let path = session.write_midi(&format!("quantize-{index}.lmid"), 1)?;
        let messages = [
            (16_000, [0x90, pitch, 100]),
            (40_000, [0x80, pitch, 0]),
            (112_000, [0x90, pitch + 1, 80]),
            (136_000, [0x80, pitch + 1, 0]),
        ];
        let messages = messages
            .iter()
            .map(|(at, data)| (*at, livemix::testing::MIDI_1_0, &data[..]))
            .collect::<Vec<_>>();
        std::fs::write(&path, livemix::testing::midi_take(48_000, &messages)?)?;
        let head = driver.find_one_by(LANE_HEAD).await?;
        open_lane_settings(driver, &head).await?;
        press_track_import(driver).await?;
        driver
            .find_one_by(IMPORT_FILE)
            .await?
            .send_keys(&path.display().to_string())
            .await?;
        driver.wait_count(TAKE, index + 1).await?;
    }
    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_NOTE, 4).await?;
    pick_quantize(driver, QUANTIZE_SPACING, "1s").await?;
    let before = quantize_note_data(driver).await?;
    ensure!(
        before.iter().all(|(_, at, _, _)| at % 48_000 != 0),
        "positive control: both takes need quantizing"
    );
    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;
    driver
        .wait_until("every take to quantize", async || {
            let notes = quantize_note_data(driver).await?;
            Ok(notes.len() == 4 && notes.iter().all(|(_, at, _, _)| at % 48_000 == 0))
        })
        .await?;
    let after = quantize_note_data(driver).await?;
    let expected = before
        .iter()
        .map(|&(pitch, at, len, velocity)| {
            (pitch, ((at + 24_000) / 48_000) * 48_000, len, velocity)
        })
        .collect::<Vec<_>>();
    ensure!(
        after == expected,
        "quantize changed data beyond the requested starts"
    );
    undo(driver).await?;
    driver
        .wait_until("one undo to restore notes in both takes", async || {
            Ok(quantize_note_data(driver).await? == before)
        })
        .await?;
    redo(driver).await?;
    driver
        .wait_until("one redo to quantize both takes", async || {
            Ok(quantize_note_data(driver).await? == after)
        })
        .await?;
    Ok(())
}

async fn quantize_note_data(driver: &TestDriver) -> Result<Vec<(u8, u64, u64, u8)>> {
    let mut notes = Vec::new();
    for note in driver.find_all(By::Css(EDITOR_NOTE)).await? {
        notes.push((
            note.attr("data-note").await?.parse()?,
            note.attr("data-at").await?.parse()?,
            note.attr("data-len").await?.parse()?,
            note.attr("data-velocity").await?.parse()?,
        ));
    }
    notes.sort_unstable();
    Ok(notes)
}

/// **Quantize moves the notes that are picked, and only those.** With nothing
/// picked it takes the whole track, so which of the two it is doing is the
/// decision a person makes here and the one worth driving both ways.
#[tracing::instrument(skip_all)]
pub async fn quantize_moves_the_picked_notes_and_leaves_the_rest(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_midi(driver, session).await?;

    let (across, grid) = scale(driver).await?;
    ensure!(grid > 0, "a grid step of no frames");

    driver.find_one_by(LANE_NAME).await?.double_click().await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;

    let by = ((across * 0.3).round() as i64).max(6);

    shove(driver, 0, by).await?;
    shove(driver, 1, by).await?;

    let shoved = editor_starts(driver).await?;

    ensure!(
        shoved.iter().take(2).all(|at| at % grid != 0),
        "both notes were meant to be off the grid: {shoved:?} against {grid}"
    );

    driver
        .find_all(By::Css(EDITOR_NOTE))
        .await?
        .first()
        .context("the pane is drawing no notes")?
        .click()
        .await?;

    driver.drop_held().await?;
    driver
        .wait_count(&format!("{EDITOR} {PICKED_NOTE}"), 1)
        .await?;

    driver.find_one_by(EDITOR_QUANTIZE).await?.click().await?;

    driver
        .wait_until("the picked note to be put on the grid", async || {
            Ok(editor_starts(driver)
                .await?
                .first()
                .is_some_and(|at| at % grid == 0))
        })
        .await?;

    let now = editor_starts(driver).await?;

    ensure!(
        now.get(1) == shoved.get(1) && now.get(1).is_some_and(|at| at % grid != 0),
        "quantize moved a note nobody picked: {now:?} against {shoved:?}"
    );

    ensure!(
        now.iter().skip(2).eq(shoved.iter().skip(2)),
        "quantize moved the notes further along: {now:?} against {shoved:?}"
    );

    Ok(())
}

/// **A note picked in the pane is removed by the same key as one picked in the
/// list**, and one step back brings it home. The keys were the list's own -
/// they hang off the element the pointer capture lands on - so a pane that did
/// not answer them would leave Delete working only where the focus happened to
/// be, which is the kind of gap nothing on screen would report.
#[tracing::instrument(skip_all)]
pub async fn a_note_is_removed_from_the_editor_by_the_delete_key(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_editor(driver, session).await?;

    driver
        .find_all(By::Css(EDITOR_NOTE))
        .await?
        .first()
        .context("the pane is drawing no notes")?
        .click()
        .await?;

    driver.drop_held().await?;
    driver
        .wait_count(&format!("{EDITOR} {PICKED_NOTE}"), 1)
        .await?;

    driver
        .find_one_by(".livemix-tracks-editor-body")
        .await?
        .focus()
        .await?;

    driver.press_key(Key::Delete).await?;

    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES - 1).await?;

    undo(driver).await?;
    driver.wait_count(EDITOR_NOTE, SEEDED_NOTES).await?;

    Ok(())
}

/// **The timeline is the same column in the list and in the note editor,
/// whether or not the list is scrolling.**
///
/// A note is dragged on the roll and read against the ruler above it, so the
/// two columns have to agree to the pixel: a roll wider than the ruler scales
/// every drag by the difference. The list reserves its scrollbar gutter
/// whether or not a scrollbar is up, which is what keeps the columns level
/// when a lane is added or the window is made short.
///
/// The short window is the half that would catch a reflow, so this asserts the
/// list really is scrolling there — a browser drawing overlay scrollbars has
/// nothing to reserve and would pass without the gutter.
#[tracing::instrument(skip_all)]
pub async fn the_roll_stands_in_the_same_column_as_the_timeline(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    async fn column(driver: &TestDriver, selector: &str) -> Result<(f64, f64)> {
        let rect = driver.find_one_by(selector).await?.rect().await?;
        Ok((rect.x, rect.width))
    }

    async fn level(driver: &TestDriver, when: &str) -> Result<(f64, f64)> {
        let ruler = column(driver, ".livemix-tracks-lanes .livemix-tracks-ruler").await?;
        let roll = column(driver, ".livemix-tracks-editor-roll").await?;

        ensure!(
            (ruler.0 - roll.0).abs() < 1.0 && (ruler.1 - roll.1).abs() < 1.0,
            "{when}: the ruler stands at {ruler:?} and the roll under it at {roll:?}"
        );

        Ok(ruler)
    }

    open_editor(driver, session).await?;

    driver.set_window_size(1200, 1000).await?;
    driver.wait_count(EDITOR_ROLL, 1).await?;

    let lanes = driver.find_one_by(".livemix-tracks-lanes").await?;
    let roomy = lanes.prop("scrollHeight").await?.parse::<f64>()?;
    let shown = lanes.prop("clientHeight").await?.parse::<f64>()?;

    ensure!(
        roomy <= shown + 1.0,
        "the list was already scrolling at full height, so this proves nothing"
    );

    let tall = level(driver, "with room to spare").await?;

    driver.set_window_size(1200, 420).await?;

    driver
        .wait_until(
            "the list to be taller than the room it is given",
            async || {
                let lanes = driver.find_one_by(".livemix-tracks-lanes").await?;
                let whole = lanes.prop("scrollHeight").await?.parse::<f64>()?;
                let shown = lanes.prop("clientHeight").await?.parse::<f64>()?;
                Ok(whole > shown + 1.0)
            },
        )
        .await?;

    let short = level(driver, "with the list scrolling").await?;

    ensure!(
        (tall.1 - short.1).abs() < 1.0,
        "the timeline is {} wide with room to spare and {} once the list scrolls",
        tall.1,
        short.1
    );

    // A narrow dock is where a column that reflows shows, and where a list
    // answering with a sideways scrollbar would be broken rather than tight.
    // Only the list is asked: the ruler and the roll are windows onto a
    // timeline longer than themselves and are meant to be clipped.
    driver.set_window_size(620, 700).await?;
    driver.wait_count(EDITOR_ROLL, 1).await?;

    let narrow = level(driver, "in a narrow window").await?;

    ensure!(
        narrow.1 > 40.0,
        "the dock left {}px of timeline to work in",
        narrow.1
    );

    let lanes = driver.find_one_by(".livemix-tracks-lanes").await?;
    let drawn = lanes.prop("clientWidth").await?.parse::<f64>()?;
    let whole = lanes.prop("scrollWidth").await?.parse::<f64>()?;

    ensure!(
        whole <= drawn + 1.0,
        "the list is {whole}px wide inside a {drawn}px window"
    );

    driver.snapshot("tracks-columns-level").await?;

    driver.set_window_size(1600, 1000).await?;
    Ok(())
}

/// **The library window lists an imported take's recording separately from
/// the take on the timeline**, since several takes can share one recording
/// after a split and the library browses recordings rather than the
/// timeline's own list. Renaming a recording and filing it under a folder are
/// checked here too, in the same window the recording appeared in.
#[tracing::instrument(skip_all)]
pub async fn the_library_lists_an_imported_recording(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LIBRARY_ENTRY: &str = "toolbar-library";
    const LIBRARY_WINDOW: &str = "[data-window='library']";
    const LIBRARY_ROW: &str = "[data-test='library-row']";
    const LIBRARY_TITLE: &str = "[data-test='library-recording-title']";
    const LIBRARY_FILED: &str = "[data-folder='Session one'] [data-test='library-row']";
    const LIBRARY_UNUSED: &str = "Not used";

    import_take(driver, session).await?;

    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.show_library_details().await?;

    ensure!(
        !driver
            .find_one_by(LIBRARY_ROW)
            .await?
            .attr("data-file")
            .await?
            .is_empty(),
        "the library's one row does not name the file it holds"
    );

    let uses = driver
        .find_one_by("[data-test='library-uses']")
        .await?
        .text()
        .await?;
    ensure!(
        uses != LIBRARY_UNUSED,
        "the library does not say the imported take still plays this recording"
    );

    driver.library_rename(0, "Guitar take").await?;

    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Session one")
        .await?;
    driver.press_key(Key::Enter).await?;
    let recording = driver
        .find_one_by("[data-test='library-recording-playback']")
        .await?;
    let folder = driver.find_one_by("[data-folder='Session one']").await?;
    driver.drag_onto(&recording, &folder).await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;
    driver
        .press_nth(
            "[data-folder='Session one'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver.wait_count(LIBRARY_FILED, 1).await?;

    driver.reload().await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.show_library_details().await?;

    let name = driver.find_one_by(LIBRARY_TITLE).await?.text().await?;
    ensure!(
        name == "Guitar take",
        "the recording's name did not survive a reload: {name:?}"
    );

    ensure!(
        driver.find_all(By::Css(LIBRARY_FILED)).await?.len() == 1,
        "the recording's folder did not survive a reload"
    );

    driver.snapshot("library-docked").await?;

    driver.hide_library_details().await?;
    driver
        .find_one_by("[data-window='library'] [data-test='window-maximize']")
        .await?
        .click()
        .await?;
    driver.snapshot("library-wide").await?;

    Ok(())
}

/// **The library's own Import brings a file in as a recording alone**, the
/// opposite of [`import_take_at`]: the same upload and storage, but nothing
/// is laid on any lane. A lane exists here so a take landing on it, wrongly,
/// would be seen.
#[tracing::instrument(skip_all)]
pub async fn the_librarys_import_creates_no_take(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LIBRARY_ENTRY: &str = "toolbar-library";
    const LIBRARY_WINDOW: &str = "[data-window='library']";
    const LIBRARY_ROW: &str = "[data-test='library-row']";

    one_lane(driver).await?;
    driver.wait_count(TAKE, 0).await?;

    let wav = session.write_wav("library-import.wav", 44_100, 44_100)?;

    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;

    driver.library_import(&wav.display().to_string()).await?;

    driver.wait_count(LIBRARY_ROW, 1).await?;

    ensure!(
        !driver
            .find_one_by(LIBRARY_ROW)
            .await?
            .attr("data-file")
            .await?
            .is_empty(),
        "the imported row does not name the file it holds"
    );

    driver.snapshot("library-import").await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(TAKE, 0).await?;

    Ok(())
}

/// **A recording imported into the Library can be placed on a lane and undone**
/// without removing the recording from the Library.
#[tracing::instrument(skip_all)]
/// **A recording carried onto a lane's timeline with the pointer lands
/// there**, driven by real pointer actions rather than dispatched events, so
/// anything that stops the browser starting the drag, or the lane taking it,
/// fails here. Chrome keeps a drag's data back until the drop, which is what
/// broke this on 2026-09-19 (de74f2ad) while the dispatched test above kept
/// passing: its made-up events carry readable data.
#[tracing::instrument(skip_all)]
pub async fn a_library_recording_is_carried_onto_a_lanes_timeline_with_the_pointer(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    let wav = session.write_wav("library-pointer.wav", 44_100, 44_100)?;
    driver.open_window("toolbar-library").await?;
    driver.wait_count("[data-window='library']", 1).await?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    let card = driver
        .find_one_by("[data-test='library-recording-playback']")
        .await?;
    let timeline = driver
        .find_one_by("[data-test='lane'] .livemix-tracks-timeline")
        .await?;
    driver.native_drag_over(&card, &timeline).await?;
    driver
        .wait_count("[data-test='library-take-ghost']", 1)
        .await?;

    // geckodriver starts a real drag and carries it, which is what the ghost
    // above says, but never lets go of one: no drop and no dragend arrive,
    // before or after a release. Only chromedriver can finish the landing.
    if e2e::harness::engine() == e2e::Engine::Firefox {
        driver.release_all_input().await?;
        return Ok(());
    }

    driver.native_release().await?;
    driver
        .wait_count("[data-test='library-take-ghost']", 0)
        .await?;
    driver.wait_count(TAKE, 1).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

pub async fn a_library_recording_can_be_dragged_onto_a_lane_and_undone(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    let wav = session.write_wav("library-drag.wav", 44_100, 44_100)?;
    driver.open_window("toolbar-library").await?;
    driver.wait_count("[data-window='library']", 1).await?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    let card = driver
        .find_one_by("[data-test='library-recording-playback']")
        .await?;
    let lane = driver.find_one_by("[data-test='lane']").await?;
    driver.drag_over(&card, &lane).await?;
    driver
        .wait_count("[data-test='library-take-ghost']", 1)
        .await?;
    let ghost = driver
        .find_one_by("[data-test='library-take-ghost']")
        .await?;
    ensure!(ghost.attr("data-len").await?.parse::<u64>()? > 0);
    driver.snapshot("library-take-ghost-docked").await?;
    driver.drag_off(&lane).await?;
    driver
        .wait_count("[data-test='library-take-ghost']", 0)
        .await?;
    // A real pointer drag (`pointer_drag_onto`) both needs an on-screen rect
    // to land on -- which the lane, `display: contents`, never has -- and
    // does not reliably raise the native HTML5 dragover/drop this landing
    // is built on (unlike the app's own pointer-driven drags, e.g. a take
    // moved within a lane). The synthetic dispatch this used before 976425c7
    // is what the card's `draggable` handlers actually answer to.
    driver.drag_onto(&card, &lane).await?;
    driver
        .wait_count("[data-test='library-take-ghost']", 0)
        .await?;
    driver.wait_count(TAKE, 1).await?;

    undo(driver).await?;
    driver.wait_count(TAKE, 0).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    Ok(())
}

/// Both upload surfaces keep the mapped invalid-take reason beside the control
/// that was used, rather than only in the toolbar.
#[tracing::instrument(skip_all)]
pub async fn import_failures_mark_both_upload_surfaces(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LIBRARY: &str = "toolbar-library";
    const CONFIG_FILE: &str = "[data-test='import-file']";
    const INVALID_REASON: &str = "The file is not a supported take";
    let invalid = session.write_wav("invalid-import.wav", 44_100, 44_100)?;
    std::fs::write(&invalid, b"not a wav")?;
    let valid_config = session.write_wav("valid-config-import.wav", 44_100, 44_100)?;
    let valid_library = session.write_wav("valid-library-import.wav", 44_100, 44_100)?;

    one_lane(driver).await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;
    driver
        .find_one_by(CONFIG_FILE)
        .await?
        .send_keys(&invalid.display().to_string())
        .await?;
    driver
        .wait_count("[data-test='config-import-problem']", 1)
        .await?;
    let config_mark = driver
        .find_one_by("[data-test='config-import-problem']")
        .await?;
    ensure!(config_mark.attr("title").await?.contains(INVALID_REASON));
    // A second identical failure cannot show a second mark: `import_problem` is an
    // Option, and config.rs's own `repeated_config_import_failure_does_not_
    // duplicate_state` already holds that natively. What only a browser shows is
    // the mark coming BACK for a fresh failure, so the success goes first and the
    // retry is asserted as a rise rather than as the count already on screen.
    press_track_import(driver).await?;
    driver
        .find_one_by(CONFIG_FILE)
        .await?
        .send_keys(&valid_config.display().to_string())
        .await?;
    driver
        .wait_count("[data-test='config-import-problem']", 0)
        .await?;
    press_track_import(driver).await?;
    driver
        .find_one_by(CONFIG_FILE)
        .await?
        .send_keys(&invalid.display().to_string())
        .await?;
    driver
        .wait_count("[data-test='config-import-problem']", 1)
        .await?;

    driver.open_window(LIBRARY).await?;
    driver
        .library_import(&invalid.display().to_string())
        .await?;
    driver
        .wait_count("[data-test='library-import-problem']", 1)
        .await?;
    let library_mark = driver
        .find_one_by("[data-test='library-import-problem']")
        .await?;
    ensure!(library_mark.attr("title").await?.contains(INVALID_REASON));
    driver.open_library_file_menu().await?;
    driver
        .wait_count("[data-test='library-import']:not([aria-disabled])", 1)
        .await?;
    driver.close_library_file_menu().await?;
    driver
        .library_import(&invalid.display().to_string())
        .await?;
    driver
        .wait_count("[data-test='library-import-problem']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-pending-import']", 2)
        .await?;
    driver.open_library_file_menu().await?;
    driver
        .wait_count("[data-test='library-import']:not([aria-disabled])", 1)
        .await?;
    driver.close_library_file_menu().await?;
    // The valid config import from the first half of this test is already a
    // library recording -- placing a take on a lane lists it in the library
    // beside one laid on no lane -- so the row this import adds is the second,
    // and a count of one here would be the count before it arrives.
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver
        .library_import(&valid_library.display().to_string())
        .await?;
    driver.wait_count("[data-test='library-row']", 2).await?;
    driver
        .wait_count("[data-test='library-pending-import']", 2)
        .await?;
    driver
        .press_nth("[data-test='library-import-dismiss']", 0)
        .await?;
    driver
        .press_nth("[data-test='library-import-dismiss']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-import-problem']", 0)
        .await?;
    Ok(())
}

/// **A library recording whose file genuinely fails to read gets a mark on
/// its row you can click to see why** (ec58a3ae, 245e219a) -- the same shape
/// `a_broken_takes_rebuild_failure_marks_it_once_and_lets_you_see_why` proved
/// for a take's own menu, now for the library's rebuild and check buttons,
/// which used to leave no visible sign at all beyond a toast that scrolled
/// away and a tooltip nobody was hovering.
#[tracing::instrument(skip_all)]
pub async fn a_librarys_rebuild_failure_marks_the_row_and_lets_you_see_why(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    const LIBRARY_ENTRY: &str = "toolbar-library";
    const LIBRARY_WINDOW: &str = "[data-window='library']";
    const LIBRARY_ROW: &str = "[data-test='library-row']";
    const LIBRARY_CHECK: &str = "[data-test='library-menu-check']";
    const LIBRARY_PROBLEM: &str = "[data-test='library-problem']";

    let wav = session.write_wav("library-broken.wav", 44_100, 44_100)?;

    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    driver.library_import(&wav.display().to_string()).await?;

    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.wait_count(LIBRARY_PROBLEM, 0).await?;

    let file = driver
        .find_one_by(LIBRARY_ROW)
        .await?
        .attr("data-file")
        .await?;

    // The same broken RIFF/WAVE header
    // `a_broken_takes_rebuild_failure_marks_it_once_and_lets_you_see_why`
    // corrupts a take's file with, written over the recording the import
    // above just stored.
    let path = std::path::Path::new(livemix::testing::TRACKS).join(&file);
    session
        .storage()
        .write(&path, b"RIFF\x04\0\0\0WAVE")
        .context("corrupting the imported recording's file")?;

    driver.library_menu(0, "library-menu-rebuild").await?;
    driver.close_menu().await?;
    driver.wait_count(LIBRARY_PROBLEM, 1).await?;
    driver.snapshot("library-rebuild-broken").await?;

    let first = driver
        .find_one_by(LIBRARY_PROBLEM)
        .await?
        .attr("title")
        .await?;
    ensure!(!first.is_empty(), "the library row's mark names no reason");

    // **A failed check (245e219a) marks the row the same way**, through the
    // same shared store: the library's check button used to leave nothing
    // but a tooltip on the check button itself.
    driver
        .find_one_by("[data-test='library-row-heading']")
        .await?
        .context_click()
        .await?;
    driver.wait_count("menu", 1).await?;
    driver.find_one_by(LIBRARY_CHECK).await?.click().await?;
    // The row is already marked, so its count answers nothing about whether the
    // check ran -- waiting for the mark to carry the check's own wording is what
    // does. Only then does the count staying at 1 say the mark was replaced
    // rather than added to.
    driver
        .wait_until("the mark to name the failed check instead", async || {
            Ok(driver
                .find_one_by(LIBRARY_PROBLEM)
                .await?
                .attr("title")
                .await?
                != first)
        })
        .await?;
    driver.wait_count(LIBRARY_PROBLEM, 1).await?;
    let checked = driver
        .find_one_by(LIBRARY_PROBLEM)
        .await?
        .attr("title")
        .await?;
    ensure!(
        !checked.is_empty(),
        "the library row's mark names no reason after a failed check"
    );

    // Retrying the identical failure must not add a second mark. Pressed after
    // the check so the wording has to come back to the rebuild's own, which is
    // the only thing that says the retry was attempted at all. The check's
    // answer can arrive a moment before the desk's own word that the check
    // has ended, and the press is withheld until then.
    driver
        .wait_library_menu_row("[data-test='library-menu-rebuild']:not([aria-disabled='true'])")
        .await?;
    driver.library_menu(0, "library-menu-rebuild").await?;
    driver.close_menu().await?;
    driver
        .wait_until("the mark to name the failed rebuild again", async || {
            Ok(driver
                .find_one_by(LIBRARY_PROBLEM)
                .await?
                .attr("title")
                .await?
                == first)
        })
        .await?;
    driver.wait_count(LIBRARY_PROBLEM, 1).await?;

    // The check opened the details over the row; its mark opens them again.
    driver.hide_library_details().await?;
    driver.find_one_by(LIBRARY_PROBLEM).await?.click().await?;
    driver.wait_count("[data-window='library']", 1).await?;
    driver
        .wait_count("[data-test='library-history']", 1)
        .await?;

    Ok(())
}

/// **A rebuild failure's mark survives an unrelated sync of the same
/// recording** -- another session renaming it. `RecordingUpdatedEvent`
/// carries `problem` on every sync, not only ones caused by an actual play,
/// rebuild, check, or repair attempt, and the browser used to fold a `None`
/// there into an unconditional clear of whatever `Global::recording_problems`
/// held for that recording -- wiping a real, still-true failure mark the
/// instant anything else about the recording changed.
///
/// Renamed from a **second tab**, not this one: `app.rs` skips a broadcast
/// echoing this very session's own request (`Msg::StateUpdate` compares
/// `packet.channel()` against `Global::channel()`), on the reasoning that a
/// client which just asked for a change already applied it locally -- so
/// renaming from the same tab this take is drawn in would never even reach
/// the code this proves.
///
/// Marked on the take (not the library row): `Tracks` listens for
/// `Global::recording_problems` changing and redraws on its own
/// (`Global::on_recording_problems`), where `Library` only ever reads the
/// map from within its own message handlers -- a rename's answering sync
/// lands inside neither, so proving this on the library row would prove
/// nothing either way.
#[tracing::instrument(skip_all)]
pub async fn a_rebuild_failure_mark_survives_a_rename(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    const LIBRARY_ENTRY: &str = "toolbar-library";

    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    let file = driver
        .find_one_by(TAKE_RECORDING)
        .await?
        .attr("value")
        .await?;
    driver.close_menu().await?;

    let path = std::path::Path::new(livemix::testing::TRACKS).join(&file);
    session
        .storage()
        .write(&path, b"RIFF\x04\0\0\0WAVE")
        .context("corrupting the take's file")?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_REBUILD).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 1)
        .await?;
    driver.close_menu().await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PROBLEM, 1).await?;
    let before = driver.find_one_by(TAKE_PROBLEM).await?.text().await?;
    ensure!(!before.is_empty(), "the take's menu names no reason");
    driver.close_menu().await?;

    // A second tab is a second client: its rename's own broadcast is not an
    // echo of anything *this* tab asked for, so it actually reaches the
    // code this test is proving.
    driver
        .in_new_tab("tracks", async || {
            driver.open_window(LIBRARY_ENTRY).await?;
            driver.wait_count("[data-test='library-row']", 1).await?;
            driver.show_library_details().await?;

            driver.library_rename(0, "Renamed while broken").await
        })
        .await?;

    // The second tab's own view of the rename settling is not proof this
    // tab has received and acted on that recording's answering sync yet --
    // a wrongly-clearing handler could still wipe the mark moments later.
    // Poll for it disappearing instead of reading it once: two seconds is a
    // large multiple of a localhost round trip, so a mark still standing at
    // the end of it is standing for good, not merely not-yet-cleared.
    let cleared = driver
        .wait_until_within(
            std::time::Duration::from_secs(2),
            "the rebuild mark to (wrongly) clear after the rename",
            async || {
                Ok(driver
                    .find_all(By::Css(format!("{TAKE}.livemix-no-audio")))
                    .await?
                    .is_empty())
            },
        )
        .await
        .is_ok();
    ensure!(!cleared, "a rename wiped the rebuild failure's own mark");

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PROBLEM, 1).await?;
    let after = driver.find_one_by(TAKE_PROBLEM).await?.text().await?;
    ensure!(
        after == before,
        "a rename changed the rebuild failure's own mark: {before:?} then {after:?}"
    );

    Ok(())
}

/// **Removing a recording still in use warns first, naming what plays it and
/// what happens to it** (3a5b818d) -- the reporter's want was that a
/// recording never leaves the library out from under a lane without saying
/// so first. The take is left exactly where it was; only the recording
/// leaves the library, which is what the row losing its own listing here
/// stands in for -- the take turning visibly broken on its lane is
/// ae467b7e's own mark, proved by its own test.
#[tracing::instrument(skip_all)]
pub async fn removing_an_in_use_recording_warns_before_it_leaves_the_library(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LIBRARY_ENTRY: &str = "toolbar-library";
    const LIBRARY_WINDOW: &str = "[data-window='library']";
    const LIBRARY_ROW: &str = "[data-test='library-row']";
    const LIBRARY_USES: &str = "[data-test='library-uses']";
    const LIBRARY_REMOVE: &str = "[data-test='library-remove']";
    const LIBRARY_REMOVE_CONFIRM: &str = "[data-test='library-remove-confirm']";
    const CONFIRM_COST: &str = "[data-test='confirm-cost']";
    const LIBRARY_UNUSED: &str = "Not used";

    import_take(driver, session).await?;

    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.show_library_details().await?;

    let uses = driver.find_one_by(LIBRARY_USES).await?.text().await?;
    ensure!(
        uses != LIBRARY_UNUSED,
        "the row does not say the take on the lane still plays this recording"
    );
    // The row's own sentence ("Used on {tracks}") and the removal warning's
    // ("Still used by {tracks}. ...") are worded differently by design, so
    // comparing the full sentences can never match even when both correctly
    // name the same track. Only the track list itself has to agree.
    let uses = uses
        .strip_prefix("Used on ")
        .context("the library row's usage line does not read as \"Used on <tracks>\"")?;

    driver.open_library_menu(0).await?;
    driver.find_one_by(LIBRARY_REMOVE).await?.click().await?;
    driver.wait_count(LIBRARY_REMOVE_CONFIRM, 1).await?;

    let cost = driver.find_one_by(CONFIRM_COST).await?.text().await?;
    ensure!(
        cost.contains(uses),
        "the warning does not name what still plays this recording: {cost:?}"
    );

    driver.snapshot("library-remove-in-use-confirm").await?;

    driver
        .find_one_by(LIBRARY_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(LIBRARY_ROW, 0).await?;
    driver.wait_count(TAKE, 1).await?;

    // ae467b7e's own mark, but the reason has to be this card's: a removed
    // recording is not a file that wandered off, and saying so would send
    // the user to put a file back in a folder rather than to the retired
    // list that actually has it.
    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 1)
        .await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PROBLEM, 1).await?;
    let reason = driver.find_one_by(TAKE_PROBLEM).await?.text().await?;
    ensure!(
        reason.contains("Trash in the library"),
        "the take's mark reads as a plain missing file rather than naming \
         the Trash a removed recording is actually found in: {reason:?}"
    );
    driver.close_menu().await?;

    // Restored from the Library's Trash the mark just named: the
    // mark clears, since restoring is exactly what it said would fix this.
    driver
        .library_file_command("[data-test='library-removed-open']")
        .await?;
    driver
        .wait_count("[data-test='library-removed-row']", 1)
        .await?;
    driver
        .press_removed_action("library-removed-restore", 0)
        .await?;
    driver
        .wait_count("[data-test='library-removed-row']", 0)
        .await?;

    driver
        .wait_count(&format!("{TAKE}.livemix-no-audio"), 0)
        .await?;

    Ok(())
}

const PROJECT_BAR: &str = "[data-test='tracks-project']";
const PROJECT_BAR_NAME: &str = "[data-test='tracks-project-label']";
const PROJECT_BAR_SAVE: &str = "[data-test='tracks-project-save']";
const PROJECT_BAR_SAVE_COPY: &str = "[data-test='tracks-project-save-copy']";
const PROJECT_COPY_FIELD: &str = "[data-test='tracks-project-copy-field']";
const PROJECT_COPY_SAVE: &str = "[data-test='tracks-project-copy-save']";

/// **Save what is on the timeline under a name**, from the editor's project
/// menu, which is where saving lives now that the library defers to it.
///
/// Save a copy rather than Save: it asks for the name whether or not a
/// project is already open, so a test that only wants a project called
/// something gets the same three presses either way.
async fn save_project_as(driver: &TestDriver, name: &str) -> Result<()> {
    driver.find_one_by(PROJECT_BAR).await?.click().await?;
    driver.wait_count(PROJECT_BAR_SAVE_COPY, 1).await?;
    driver
        .find_one_by(PROJECT_BAR_SAVE_COPY)
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECT_COPY_FIELD, 1).await?;
    driver
        .find_one_by(PROJECT_COPY_FIELD)
        .await?
        .send_keys(name)
        .await?;
    driver.find_one_by(PROJECT_COPY_SAVE).await?.click().await?;
    driver.wait_count(PROJECT_COPY_FIELD, 0).await?;
    Ok(())
}

/// Wait for the editor's bar to say it is on `name`, which is the desk's own
/// answer rather than anything this browser decided.
async fn wait_project_bar(driver: &TestDriver, name: &str) -> Result<()> {
    driver
        .wait_until(
            &format!("the editor's bar to say it is on {name:?}"),
            async || Ok(driver.find_one_by(PROJECT_BAR_NAME).await?.text().await? == name),
        )
        .await
}

/// Which row the project called `name` is in. The list is newest save first,
/// so the row a press is meant for moves as projects are saved.
async fn project_row(driver: &TestDriver, name: &str) -> Result<usize> {
    let names = driver.find_all_texts(PROJECT_NAME).await?;

    names
        .iter()
        .position(|row| row == name)
        .with_context(|| format!("no project row called {name:?} among {names:?}"))
}

/// What the projects window says the project called `name` holds.
async fn project_summary(driver: &TestDriver, name: &str) -> Result<String> {
    let row = project_row(driver, name).await?;
    let summaries = driver.find_all_attrs(PROJECT_LANES, "title").await?;

    summaries
        .get(row)
        .cloned()
        .with_context(|| format!("no summary in row {row} for {name:?}"))
}

/// **Saving from the editor, without naming a project every time.**
///
/// The whole point of the bar is that Save writes over what is open: this
/// changes the timeline after the project was saved, presses Save, takes the
/// timeline further apart, and requires the reopened project to come back as
/// the *changed* arrangement rather than the one that was first saved. Save a
/// copy then has to leave the first project alone and move the editor onto the
/// second, and removing the project that is open has to leave the bar saying
/// so rather than naming something the desk no longer has.
#[tracing::instrument(skip_all)]
pub async fn the_editor_saves_over_the_open_project_and_a_copy_becomes_the_open_one(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    // Nothing has been opened or saved yet, and the bar says that rather than
    // standing empty where a name goes.
    let said = driver.find_one_by(PROJECT_BAR_NAME).await?.text().await?;
    ensure!(
        said == "No project",
        "the bar says {said:?} with nothing open"
    );
    driver.snapshot("tracks-project-bar-none").await?;

    save_project_as(driver, "First set").await?;

    // Saving under a name is what makes that project the open one. That the
    // bar follows the desk rather than being told by whoever moved it is
    // proven further down, where opening and then removing this project from
    // the projects window moves the bar both times.
    wait_project_bar(driver, "First set").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    close_projects(driver).await?;
    driver.snapshot("tracks-project-bar-named").await?;

    // Change the timeline, then save it with the bar: no name is asked for,
    // because there is something to write over.
    driver.find_one_by(ADD_TRACK).await?.click().await?;
    driver.find_one_by(TRACK_PICK_NONE).await?.click().await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    driver.find_one_by(PROJECT_BAR).await?.click().await?;
    driver.wait_count(PROJECT_BAR_SAVE, 1).await?;
    driver.snapshot("tracks-project-menu").await?;
    driver.find_one_by(PROJECT_BAR_SAVE).await?.click().await?;
    driver.wait_count(PROJECT_COPY_FIELD, 0).await?;

    open_projects(driver).await?;
    driver
        .wait_until("the saved project to hold both lanes", async || {
            Ok(project_summary(driver, "First set")
                .await?
                .contains("2 lanes"))
        })
        .await?;
    driver.wait_count(PROJECT_CARD, 1).await?;
    close_projects(driver).await?;

    // A third lane, saved under a second name. The copy takes what is on the
    // timeline now; the project it was copied from keeps what it had.
    driver.find_one_by(ADD_TRACK).await?.click().await?;
    driver.find_one_by(TRACK_PICK_NONE).await?.click().await?;
    driver.wait_count(LANE_HEAD, 3).await?;

    driver.find_one_by(PROJECT_BAR).await?.click().await?;
    driver.wait_count(PROJECT_BAR_SAVE_COPY, 1).await?;
    driver
        .find_one_by(PROJECT_BAR_SAVE_COPY)
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECT_COPY_FIELD, 1).await?;
    driver.snapshot("tracks-project-copy-prompt").await?;
    driver
        .find_one_by(PROJECT_COPY_FIELD)
        .await?
        .send_keys("Second set")
        .await?;
    driver.find_one_by(PROJECT_COPY_SAVE).await?.click().await?;

    driver.wait_count(PROJECT_COPY_FIELD, 0).await?;
    wait_project_bar(driver, "Second set").await?;

    open_projects(driver).await?;
    driver.wait_count(PROJECT_CARD, 2).await?;

    let first = project_summary(driver, "First set").await?;
    ensure!(
        first.contains("2 lanes"),
        "the copied-from project no longer holds what it was saved with: {first:?}"
    );

    let second = project_summary(driver, "Second set").await?;
    ensure!(
        second.contains("3 lanes"),
        "the copy does not hold what was on the timeline: {second:?}"
    );

    // Opening the other one brings back the saved change rather than the
    // arrangement it was first saved with, and the bar moves with it.
    let row = project_row(driver, "First set").await?;
    driver.press_nth(PROJECT_OPEN, row).await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_OPEN_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(PROJECTS, 0).await?;
    driver.wait_count(LANE_HEAD, 2).await?;
    wait_project_bar(driver, "First set").await?;
    driver.snapshot("tracks-project-bar-reopened").await?;

    // Removing the project that is open leaves the timeline alone and leaves
    // the bar saying there is nowhere to save back to.
    open_projects(driver).await?;
    let row = project_row(driver, "First set").await?;
    arm_project_remove(driver, PROJECT_CARD, row).await?;
    driver.wait_count(PROJECT_REMOVE_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(PROJECT_CARD, 1).await?;
    close_projects(driver).await?;
    wait_project_bar(driver, "No project").await?;
    driver.wait_count(LANE_HEAD, 2).await?;
    driver.wait_count(TAKE, 1).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **The bar still names the project after a restart**, in the same words it
/// used while the desk was up: the name and nothing beside it.
///
/// Which project the timeline came from used to live only in memory, so a
/// restart came up on "No project" with the timeline exactly as it was left,
/// and the editor stopped saying where that timeline had come from.
///
/// **The timeline is not reopened from it and this test says so**: the lane is
/// required to be the one that was already there rather than one the project
/// put back, which is why it is left unsaved after the project is written. Only
/// the name is remembered.
///
/// **The page goes back to the mixers before the restart**, and that is a
/// precondition rather than a tidy-up: `page-mix` is published by a mix view
/// rendering and by nothing else, and the editor standing over one leaves
/// none. The reload restores exactly that arrangement and then waits out
/// the whole page-load timeout for a marker nothing was going to publish, which
/// reads as a page that failed to mount and is not one. The
/// editor is opened again afterwards, which asks the desk what it is on rather
/// than remembering it in the browser.
#[tracing::instrument(skip_all)]
pub async fn the_editor_still_names_the_open_project_after_a_restart(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;

    driver.find_one_by(ADD_TRACK).await?.click().await?;
    driver.find_one_by(TRACK_PICK_NONE).await?.click().await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    save_project_as(driver, "Night set").await?;
    wait_project_bar(driver, "Night set").await?;

    // A second lane, left unsaved. Nothing reopens the project, so this is what
    // has to be on the timeline afterwards -- the one lane the project holds
    // would mean the restart had put the project back over it.
    driver.find_one_by(ADD_TRACK).await?.click().await?;
    driver.find_one_by(TRACK_PICK_NONE).await?.click().await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    driver.windows_run("toolbar-mixers", "mixers-open").await?;

    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.open_window(TRACKS_ENTRY).await?;

    wait_project_bar(driver, "Night set").await?;
    driver.wait_count(LANE_HEAD, 2).await?;
    driver.snapshot("tracks-project-bar-after-restart").await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **The whole-timeline commands, in the menus they were hoisted into.**
///
/// Moving them is only worth anything if the menus dispatch and if what needs
/// a subject is not offered without one. So Edit over an empty selection
/// offers neither Cut nor Remove and dims what would do nothing; with a take
/// picked, both arrive. Copy and paste, which had no route but a key press
/// nobody is told about, put a second take on the timeline through the menu
/// alone. View's switches carry their state into the menu rather than making
/// you press one to find out, and Fit -- whose only other route is a
/// right-click on a readout -- moves the span.
///
/// File's two exports are checked for being there and for being gated, and
/// pressed nowhere here: pressing one downloads a file, which is what
/// `export_download_single_audio_take` is for, and that test now reaches it
/// through this menu.
#[tracing::instrument(skip_all)]
pub async fn the_timeline_commands_are_reached_from_the_file_edit_and_view_menus(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;
    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.wait_texts(SPAN, ["1.0m"]).await?;

    // Nothing is picked, so Edit offers nothing that needs something picked,
    // and dims the rest rather than changing height under the hand.
    driver.find_one_by(EDIT_MENU).await?.click().await?;
    driver.wait_count(EDIT_UNDO, 1).await?;
    driver.wait_count(EDIT_CUT, 0).await?;
    driver.wait_count(EDIT_REMOVE, 0).await?;
    driver
        .wait_count(&format!("{EDIT_COPY}[aria-disabled='true']"), 1)
        .await?;
    driver
        .wait_count(&format!("{EDIT_CLEAR}[aria-disabled='true']"), 1)
        .await?;
    driver
        .wait_count(&format!("{EDIT_SELECT_NOTES}[aria-disabled='true']"), 1)
        .await?;
    driver.snapshot("tracks-edit-menu-empty").await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(EDIT_UNDO, 0).await?;

    // File the same way: the whole timeline can be written out, the selected
    // takes cannot, because there are none.
    driver.find_one_by(FILE_MENU).await?.click().await?;
    driver.wait_count(PROJECT_EXPORT, 1).await?;
    driver.wait_count(PROJECT_EXPORT_TAKES, 0).await?;
    driver.snapshot("tracks-file-menu-empty").await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(PROJECT_EXPORT, 0).await?;

    // Pick the take once. It is still picked when the File menu closes, so the
    // Edit menu below is asked about that same pick -- which is what the counts
    // under it read against: with nothing picked, Cut and Remove are not offered
    // at all. Re-picking here would hide whether the pick survived a menu.
    driver.press_nth(TAKE, 0).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-selected"), 1)
        .await?;

    driver.find_one_by(FILE_MENU).await?.click().await?;
    driver.wait_count(PROJECT_EXPORT_TAKES, 1).await?;
    driver.snapshot("tracks-project-menu").await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(PROJECT_EXPORT_TAKES, 0).await?;

    driver
        .wait_count(&format!("{TAKE}.livemix-selected"), 1)
        .await?;

    driver.find_one_by(EDIT_MENU).await?.click().await?;
    driver.wait_count(EDIT_CUT, 1).await?;
    driver.wait_count(EDIT_REMOVE, 1).await?;
    driver
        .wait_count(&format!("{EDIT_COPY}[aria-disabled='true']"), 0)
        .await?;
    driver.snapshot("tracks-edit-menu-selected").await?;
    driver.find_one_by(EDIT_COPY).await?.click().await?;
    driver.wait_count(EDIT_COPY, 0).await?;

    // Paste puts the copy where the playhead is, so the playhead is moved off
    // the take first and the timeline ends up holding two.
    driver.find_one_by(RULER).await?.click().await?;
    menu_command(driver, EDIT_MENU, EDIT_PASTE).await?;
    driver.wait_count(TAKE, 2).await?;

    // A switch in View says which way it is set without being pressed, and
    // pressing it sets it the other way.
    driver.find_one_by(VIEW_MENU).await?.click().await?;
    driver.wait_count(VIEW_SNAP, 1).await?;
    driver.wait_count(VIEW_GRID, 1).await?;
    driver.wait_count(VIEW_FOLLOW, 1).await?;
    let snapping = driver.find_one_by(VIEW_SNAP).await?.pressed().await?;
    driver.snapshot("tracks-view-menu").await?;
    driver.find_one_by(VIEW_SNAP).await?.click().await?;
    driver.wait_count(VIEW_SNAP, 0).await?;

    driver.find_one_by(VIEW_MENU).await?.click().await?;
    driver.wait_count(VIEW_SNAP, 1).await?;
    let now = driver.find_one_by(VIEW_SNAP).await?.pressed().await?;
    ensure!(
        now != snapping,
        "the View menu's snap switch still reads {now} after it was pressed"
    );
    driver.press_key(Key::Escape).await?;
    driver.wait_count(VIEW_SNAP, 0).await?;

    // Fit, which nothing but a right-click on the span readout reached before.
    menu_command(driver, VIEW_MENU, VIEW_FIT).await?;
    driver
        .wait_until("the span readout to follow the fit", async || {
            Ok(driver.find_all_texts(SPAN).await? != ["1.0m"])
        })
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    // The window this bar was added to is already busy, so the frames that
    // matter are the narrow ones: at a docked width the three menus have to
    // stay inside the window rather than running out of its right edge.
    menus_at_a_docked_width(driver).await?;

    Ok(())
}

/// **The bar at the width a window docks at, in both themes.** The menus
/// themselves are popovers placed against the viewport, so what a narrow
/// window can break is the row of buttons that opens them: this requires all
/// three to still stand inside the window, and writes a frame of each theme to
/// be looked at. See `E2E_SHOTS`.
async fn menus_at_a_docked_width(driver: &TestDriver) -> Result<()> {
    const TRACKS_WINDOW: &str = "[data-window='tracks']";

    let window = driver.find_one_by(TRACKS_WINDOW).await?;
    driver.set_style(&window, "width", "320px").await?;
    driver.set_style(&window, "flex", "0 0 320px").await?;

    driver
        .wait_count(&format!("{TRACKS_WINDOW} .livemix-related-toolbar"), 1)
        .await?;

    for theme in ["light", "dark"] {
        driver.open_window("toolbar-settings").await?;
        driver.choose("settings-tab", APPEARANCE_PAGE).await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        driver.close_window("[data-window='settings']").await?;
        driver.wait_count("[data-window='settings']", 0).await?;

        let frame = driver.find_one_by(TRACKS_WINDOW).await?.rect().await?;

        for menu in [FILE_MENU, EDIT_MENU, VIEW_MENU] {
            let at = driver.find_one_by(menu).await?.rect().await?;

            ensure!(
                at.width > 0.0
                    && at.x >= frame.x - 1.0
                    && at.x + at.width <= frame.x + frame.width + 1.0,
                "{menu} stands at {}..{} where the window is {}..{} wide",
                at.x,
                at.x + at.width,
                frame.x,
                frame.x + frame.width,
            );
        }

        driver
            .snapshot(&format!("tracks-menus-docked-{theme}"))
            .await?;

        driver.find_one_by(EDIT_MENU).await?.click().await?;
        driver.wait_count(EDIT_UNDO, 1).await?;
        driver
            .snapshot(&format!("tracks-edit-menu-docked-{theme}"))
            .await?;
        driver.press_key(Key::Escape).await?;
        driver.wait_count(EDIT_UNDO, 0).await?;
    }

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn library_batches_leave_refused_recordings_and_finish_the_rest(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    one_lane(driver).await?;
    driver.find_one_by(TRANSPORT_RECORD).await?.click().await?;
    driver.find_one_by(TRANSPORT_PLAY).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;
    driver.open_window("toolbar-library").await?;
    let rows = "[data-test='library-row']";
    driver.wait_count(rows, 1).await?;
    let live = driver
        .find_one_by(rows)
        .await?
        .attr("data-recording-id")
        .await?;
    let live_row = format!("{rows}[data-recording-id='{live}']");
    let takes = std::path::Path::new(livemix::testing::TRACKS);
    let live_file = driver.find_one_by(rows).await?.attr("data-file").await?;

    for action in ["remove", "delete"] {
        let wav = session.write_wav(&format!("batch-{action}.wav"), 44_100, 441)?;
        driver.library_import(&wav.display().to_string()).await?;
        driver.wait_count(rows, 2).await?;
        let idle = driver
            .find_one_by(&format!("{rows}:not([data-recording-id='{live}'])"))
            .await?;
        let idle_file = idle.attr("data-file").await?;
        driver.press_key_with_ctrl(&live_row, "a").await?;
        driver
            .wait_texts("[data-test='library-selection-count']", ["2 selected"])
            .await?;
        driver
            .press_nth(&format!("[data-test='library-{action}-selected']"), 0)
            .await?;
        driver
            .wait_count(&format!("[data-test='library-{action}-confirm']"), 1)
            .await?;
        driver
            .press_nth(&format!("[data-test='library-{action}-confirm']"), 0)
            .await?;
        driver.wait_count(rows, 1).await?;
        driver.wait_count(&live_row, 1).await?;
        driver
            .wait_count(&format!("{TAKE}.livemix-recording"), 1)
            .await?;
        ensure!(
            session.storage().exists(&takes.join(&live_file)),
            "refused recording lost its file"
        );
        ensure!(
            session.storage().exists(&takes.join(idle_file)) == (action == "remove"),
            "successful batch member got the wrong disk action"
        );
        if action == "remove" {
            driver
                .wait_count(&format!("{live_row} [data-test='library-problem']"), 1)
                .await?;
            let reason = driver
                .find_one_by(&format!("{live_row} [data-test='library-problem']"))
                .await?
                .attr("title")
                .await?;
            ensure!(
                reason.contains("Stop recording"),
                "refusal did not explain active recording: {reason}"
            );
        }
    }
    driver.find_one_by(TRANSPORT_STOP).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;
    Ok(())
}

async fn check_breadcrumb_filing(
    driver: &mut TestDriver,
    session: &mut Session,
    host: &str,
) -> Result<()> {
    one_lane(driver).await?;
    for name in ["First", "Second"] {
        save_project_as(driver, name).await?;
    }
    driver.open_window("toolbar-library").await?;
    for name in ["one.wav", "two.wav"] {
        let wav = session.write_wav(name, 44_100, 32)?;
        driver.library_import(&wav.display().to_string()).await?;
    }
    if host == "projects" {
        open_projects(driver).await?;
    }
    let (row, source, wrong_source) = if host == "library" {
        (
            "[data-test='library-row']",
            "[data-test='library-recording-playback']",
            PROJECT_NAME,
        )
    } else {
        (
            PROJECT_CARD,
            PROJECT_NAME,
            "[data-test='library-recording-playback']",
        )
    };
    let path = format!("[data-test='{host}-path-part']");
    let crumb = |folder: &str| format!("{path}[data-path='{folder}']");
    let selected = format!("{row}[aria-selected='true']");
    driver.wait_count(row, 2).await?;
    for (parent, name, folder) in [
        ("", "Parent", "Parent"),
        ("Parent", "Child", "Parent/Child"),
    ] {
        let new_folder = format!("[data-test='{host}-new-folder-action']");
        if host == "library" {
            driver.library_file_command(&new_folder).await?;
        } else {
            driver.press_nth(&new_folder, 0).await?;
        }
        driver
            .find_one_by(&format!("[data-test='{host}-new-folder']"))
            .await?
            .send_keys(name)
            .await?;
        driver.press_key(Key::Enter).await?;
        let target = format!("[data-test='{host}-folder-item'][data-folder='{folder}']");
        driver.wait_count(&target, 1).await?;
        driver.press_key_with_ctrl(row, "a").await?;
        driver.wait_count(&selected, 2).await?;
        driver
            .drag_onto(
                &driver.find_nth(source, 0).await?,
                &driver.find_one_by(&target).await?,
            )
            .await?;
        driver.wait_count(row, 0).await?;
        driver.wait_count(&crumb(parent), 1).await?;
        driver
            .press_nth(&format!("{target} [data-test='{host}-select-folder']"), 0)
            .await?;
        driver.wait_count(row, 2).await?;
    }
    driver.wait_texts(&path, ["/", "Parent", "Child"]).await?;
    driver.press_key_with_ctrl(row, "a").await?;
    driver.wait_count(&selected, 2).await?;
    let payload = driver.find_nth(source, 0).await?;
    driver
        .drag_onto(&payload, &driver.find_one_by(&crumb("Parent/Child")).await?)
        .await?;
    driver.wait_count(row, 2).await?;
    driver
        .wait_count(&format!("{path}.livemix-drop-target"), 0)
        .await?;
    let parent = driver.find_one_by(&crumb("Parent")).await?;
    if host == "library" {
        open_projects(driver).await?;
    }
    let wrong = driver.find_nth(wrong_source, 0).await?;
    driver.drag_over(&wrong, &parent).await?;
    driver
        .wait_count(&format!("{path}.livemix-drop-target"), 0)
        .await?;
    driver.drag_onto(&wrong, &parent).await?;
    if host == "library" {
        close_projects(driver).await?;
    }
    driver.wait_count(row, 2).await?;
    driver.wait_count(&selected, 2).await?;
    driver.drag_over(&payload, &parent).await?;
    driver
        .wait_count(&format!("{}.livemix-drop-target", crumb("Parent")), 1)
        .await?;
    driver
        .snapshot(&format!("{host}-breadcrumb-drag-ancestor"))
        .await?;
    driver.drag_off(&parent).await?;
    driver
        .wait_count(&format!("{path}.livemix-drop-target"), 0)
        .await?;
    driver.drag_onto(&payload, &parent).await?;
    driver.wait_count(row, 0).await?;
    driver.wait_texts(&path, ["/", "Parent", "Child"]).await?;
    driver
        .wait_count(&format!("{path}.livemix-drop-target"), 0)
        .await?;
    driver
        .find_one_by(&crumb("Parent"))
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(row, 2).await?;
    driver.wait_texts(&path, ["/", "Parent"]).await?;
    driver.press_key_with_ctrl(row, "a").await?;
    driver.wait_count(&selected, 2).await?;
    let root = driver.find_one_by(&crumb("")).await?;
    let payload = driver.find_nth(source, 0).await?;
    driver.drag_over(&payload, &root).await?;
    driver
        .wait_count(&format!("{}.livemix-drop-target", crumb("")), 1)
        .await?;
    let panel = driver
        .find_one_by(if host == "library" {
            ".livemix-window-dock-right"
        } else {
            ".livemix-projects-panel"
        })
        .await?;
    for (width, size) in [("704px", "wide"), ("320px", "narrow")] {
        if host == "library" {
            driver
                .set_style(&panel, "flex", &format!("0 0 {width}"))
                .await?;
        }
        driver.set_style(&panel, "width", width).await?;
        root.scroll_into_view().await?;
        driver
            .snapshot(&format!("{host}-breadcrumb-drag-root-{size}"))
            .await?;
    }
    driver.drag_onto(&payload, &root).await?;
    driver.wait_count(row, 0).await?;
    driver.wait_texts(&path, ["/", "Parent"]).await?;
    driver
        .wait_count(&format!("{path}.livemix-drop-target"), 0)
        .await?;
    driver.press_nth(&crumb(""), 0).await?;
    driver.wait_count(row, 2).await?;
    driver.wait_texts(&path, ["/"]).await?;
    driver.reload().await?;
    if host == "projects" {
        driver.wait_window("tracks").await?;
        open_projects(driver).await?;
    }
    driver.wait_count(row, 2).await?;
    driver.wait_texts(&path, ["/"]).await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn library_batches_file_through_root_and_ancestor_breadcrumbs(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    check_breadcrumb_filing(driver, session, "library").await
}

#[tracing::instrument(skip_all)]
pub async fn project_batches_file_through_root_and_ancestor_breadcrumbs(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    check_breadcrumb_filing(driver, session, "projects").await
}

async fn check_explorer_search_containment(driver: &mut TestDriver, host: &str) -> Result<()> {
    let panel = driver
        .find_one_by(if host == "library" {
            ".livemix-window-dock-right"
        } else {
            ".livemix-projects-panel"
        })
        .await?;
    let nav = format!("[data-test='{host}-explorer']");
    let search = format!("[data-test='{host}-folder-search']");
    let clear = format!("[data-test='{host}-folder-search-clear']");
    let matches = format!("[data-test='{host}-folder-matches']");
    for (width, size) in [("704px", "wide"), ("320px", "narrow")] {
        if host == "library" {
            driver
                .set_style(&panel, "flex", &format!("0 0 {width}"))
                .await?;
        }
        driver.set_style(&panel, "width", width).await?;
        for state in ["empty", "populated", "cleared"] {
            match state {
                "populated" => {
                    driver
                        .find_one_by(&search)
                        .await?
                        .send_keys("First")
                        .await?;
                    driver.wait_count(&matches, 1).await?;
                    driver.wait_count(&format!("{clear}:enabled"), 1).await?;
                }
                "cleared" => {
                    driver.press_nth(&clear, 0).await?;
                    driver.wait_count(&matches, 0).await?;
                    driver.wait_count(&format!("{clear}:disabled"), 1).await?;
                }
                _ => {}
            }
            let outer = panel.rect().await?;
            let bounds = driver.find_one_by(&nav).await?.rect().await?;
            for selector in [&search, &clear] {
                let rect = driver.find_one_by(selector).await?.rect().await?;
                ensure!(
                    rect.width > 0.0
                        && rect.x >= bounds.x - 1.0
                        && rect.x + rect.width <= bounds.x + bounds.width + 1.0
                        && rect.x >= outer.x - 1.0
                        && rect.x + rect.width <= outer.x + outer.width + 1.0,
                    "{host} {size} {state}: {selector} escapes explorer or panel"
                );
            }
            let field = driver.find_one_by(&search).await?.rect().await?;
            let button = driver.find_one_by(&clear).await?.rect().await?;
            ensure!(
                field.x + field.width <= button.x + 1.0,
                "search field overlaps its clear control"
            );
            driver
                .snapshot(&format!("{host}-search-{size}-{state}"))
                .await?;
        }
    }
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn library_search_stays_inside_wide_and_narrow_panels(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    driver.open_window("toolbar-library").await?;
    let wav = session.write_wav("First.wav", 44_100, 32)?;
    driver.library_import(&wav.display().to_string()).await?;
    check_explorer_search_containment(driver, "library").await
}

#[tracing::instrument(skip_all)]
pub async fn project_search_stays_inside_wide_and_narrow_panels(
    driver: &mut TestDriver,
    _session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    save_project_as(driver, "First").await?;
    open_projects(driver).await?;
    check_explorer_search_containment(driver, "projects").await
}

#[tracing::instrument(skip_all)]
pub async fn external_files_import_to_captured_library_breadcrumbs(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    save_project_as(driver, "First").await?;
    driver.open_window("toolbar-library").await?;
    for (name, folder) in [("Parent", "Parent"), ("Child", "Parent/Child")] {
        driver
            .library_file_command("[data-test='library-new-folder-action']")
            .await?;
        driver
            .find_one_by("[data-test='library-new-folder']")
            .await?
            .send_keys(name)
            .await?;
        driver.press_key(Key::Enter).await?;
        driver
            .press_nth(&format!("[data-test='library-folder-item'][data-folder='{folder}'] [data-test='library-select-folder']"), 0)
            .await?;
    }
    const PATH: &str = "[data-test='library-path-part']";
    const ROW: &str = "[data-test='library-row']";
    driver.wait_texts(PATH, ["/", "Parent", "Child"]).await?;
    let first = session.write_wav("first.wav", 44_100, 32)?;
    let second = session.write_midi("second.lmid", 2)?;
    let invalid = session.write_wav("unsupported.txt", 44_100, 32)?;
    std::fs::write(&invalid, b"unsupported file")?;
    let files = driver
        .external_files(&format!(
            "{}\n{}\n{}",
            first.display(),
            second.display(),
            invalid.display()
        ))
        .await?;
    open_projects(driver).await?;
    let project_root = driver
        .find_one_by("[data-test='projects-path-part'][data-path='']")
        .await?;
    ensure!(
        !driver
            .drag_external_files(&files, &project_root, "dragover")
            .await?
    );
    ensure!(
        !driver
            .drag_external_files(&files, &project_root, "drop")
            .await?
    );
    driver
        .wait_count("[data-test='projects-path-part'].livemix-drop-target", 0)
        .await?;
    close_projects(driver).await?;
    driver.delay_library_import_responses(1500).await?;
    let parent = driver
        .find_one_by(&format!("{PATH}[data-path='Parent']"))
        .await?;
    ensure!(
        driver
            .drag_external_files(&files, &parent, "dragover")
            .await?
    );
    driver
        .wait_count(&format!("{PATH}.livemix-drop-target"), 1)
        .await?;
    let panel = driver.find_one_by(".livemix-window-dock-right").await?;
    for (width, size) in [("704px", "wide"), ("320px", "narrow")] {
        driver
            .set_style(&panel, "flex", &format!("0 0 {width}"))
            .await?;
        driver.set_style(&panel, "width", width).await?;
        driver
            .snapshot(&format!("library-external-drop-{size}"))
            .await?;
    }
    ensure!(driver.drag_external_files(&files, &parent, "drop").await?);
    driver
        .wait_count(&format!("{PATH}.livemix-drop-target"), 0)
        .await?;
    driver.wait_texts(PATH, ["/", "Parent", "Child"]).await?;
    driver
        .press_nth(&format!("{PATH}[data-path='']"), 0)
        .await?;
    driver
        .wait_count("[data-test='library-import-problem']", 1)
        .await?;
    driver.press_nth("[data-test='library-folder-item'][data-folder='Parent'] [data-test='library-select-folder']", 0).await?;
    driver.wait_count(ROW, 2).await?;
    driver
        .wait_count("[data-test='library-pending-import']", 1)
        .await?;
    let root = driver.find_one_by(&format!("{PATH}[data-path='']")).await?;
    ensure!(driver.drag_external_files(&files, &root, "drop").await?);
    driver.press_nth("[data-test='library-folder-item'][data-folder='Parent/Child'] [data-test='library-select-folder']", 0).await?;
    driver.wait_texts(PATH, ["/", "Parent", "Child"]).await?;
    driver.wait_count(ROW, 0).await?;
    driver
        .press_nth(&format!("{PATH}[data-path='']"), 0)
        .await?;
    driver.wait_count(ROW, 2).await?;
    driver
        .wait_count("[data-test='library-pending-import']", 1)
        .await?;
    driver.reload().await?;
    driver.wait_count(ROW, 2).await?;
    driver.press_nth("[data-test='library-folder-item'][data-folder='Parent'] [data-test='library-select-folder']", 0).await?;
    driver.wait_count(ROW, 2).await?;
    Ok(())
}

/// **A take is removed from its own menu.** The menu opens on a bar of the
/// take's primary presses, like a lane's, and removing is one of them; it asks
/// first, and the take stays until the answer is given.
#[tracing::instrument(skip_all)]
pub async fn a_take_is_removed_from_its_own_menu(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_REMOVE: &str = "menu [data-test='take-remove']";
    const TAKE_REMOVE_CONFIRM: &str = "[data-test='take-remove-confirm']";

    import_take(driver, session).await?;
    driver.wait_count(TAKE, 1).await?;

    driver.context_press_nth(TAKE, 0).await?;
    driver.press_nth(TAKE_REMOVE, 0).await?;

    driver.wait_count(TAKE_REMOVE, 0).await?;
    driver.wait_count(TAKE_REMOVE_CONFIRM, 1).await?;
    driver.wait_count(TAKE, 1).await?;

    driver.press_nth(TAKE_REMOVE_CONFIRM, 0).await?;
    driver.wait_count(TAKE, 0).await?;

    Ok(())
}
