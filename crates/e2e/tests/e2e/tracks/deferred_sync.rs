use super::take_player::close_player;
use super::*;

const PLAYER_WINDOW: &str = "[data-window='player']";
const PLAYER_BUS: &str = "[data-test='take-player-bus']";

/// **A slower initial sync lands after the window has already mounted and
/// found nothing to attach to.** `WindowManager::restore_player` is called
/// from three places, none of them redundant; the `Msg::Changed` arm -- the
/// one driven by the buses/ports listener itself rather than by a prop
/// update -- is the one nothing exercised before this test, because nothing
/// could hold a connection's own initial sync back past mount. What this
/// proves is not particular to the player: anything that reads global state
/// at mount has this ordering, and `Session::defer_next_channels` is general
/// enough to test any of it, not only this one branch.
#[tracing::instrument(skip_all)]
pub async fn a_players_bus_arrives_after_the_window_has_already_mounted(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 5 * 44_100).await?;
    driver.wait_count(&format!("{TAKE}.recording"), 0).await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(PLAYER_BUS, 1).await?;

    let bus = driver.find_one_by(PLAYER_BUS).await?.text().await?;

    let defer = session.defer_next_channels();
    driver.reload().await?;

    // The window itself mounts on schedule -- open-window state is session
    // config, never held back -- but the bus it is meant to attach to is not
    // there yet: `restore_player`'s `target_exists` check fails at `create`,
    // exactly as it would on a real reconnect the desk's replay outran.
    driver.wait_count(PLAYER_WINDOW, 1).await?;
    driver.wait_count(PLAYER_BUS, 0).await?;

    defer.release();

    // The deferred sync lands, `Msg::Changed` fires from the buses listener,
    // and the retry `restore_player` doc comment describes is what actually
    // attaches it -- not a second one-shot attempt tied to a prop update.
    driver.wait_count(PLAYER_BUS, 1).await?;
    let restored = driver.find_one_by(PLAYER_BUS).await?.text().await?;
    ensure!(
        restored == bus,
        "the retry restored the wrong bus: was {bus:?}, now {restored:?}"
    );

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}
