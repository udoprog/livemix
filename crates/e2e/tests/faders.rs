//! A fader that has been moved stays where it was put.
//!
//! `UpdateState` carries gain, mute and solo together, and the surface reads the
//! two it is not changing out of its own copy of the model. So a move that never
//! reached that copy left the next press of mute or solo restating the gain from
//! before it — the server was told to put the fader back, and did. Pressing S
//! moved the fader, which is the one thing solo is not allowed to do.

use std::time::Duration;

use e2e::prelude::*;
use tokio::time;

/// The fader on the one bus strip.
const BUS_FADER: &str = "strip[data-target-type='bus'] input.thumb";

/// The bus strip's solo button, and the same button once it is engaged.
const BUS_SOLO: &str = "strip[data-target-type='bus'] [data-test='solo']";
const BUS_SOLO_ACTIVE: &str = "strip[data-target-type='bus'] [data-test='solo'].active";

/// How long to watch the fader after the press. The revert this guards against
/// arrives with the server's own restate rather than with the press, so the
/// check has to outlast a round trip to mean anything.
const SETTLE: Duration = Duration::from_millis(500);

#[tokio::test]
#[tracing::instrument]
async fn solo_does_not_move_the_fader() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        let fader = driver.find_one_by(BUS_FADER).await?;
        let before = fader.value().await?;

        // Down a few steps from wherever it starts. Down rather than up because
        // a fader at the top of its travel has nowhere to go and the move would
        // not be a move at all.
        fader.send_keys(&"\u{e015}".repeat(5)).await?;

        let moved = fader.value().await?;
        ensure!(moved != before, "fader did not move: still {before}");

        driver.find_one_by(BUS_SOLO).await?.click().await?;
        driver.wait_count(BUS_SOLO_ACTIVE, 1).await?;

        let deadline = time::Instant::now() + SETTLE;

        while time::Instant::now() < deadline {
            let now = fader.value().await?;

            ensure!(
                now == moved,
                "solo moved the fader from {moved} to {now} (it was {before} before the move)"
            );

            time::sleep(Duration::from_millis(25)).await;
        }

        Ok(())
    })
    .await?;

    Ok(())
}
