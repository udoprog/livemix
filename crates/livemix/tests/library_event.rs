//! The Library a browser shows follows the open project, over a real
//! websocket.

use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use musli_web::api::Format;
use musli_web::tungstenite029::prelude::*;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

/// Wait for the `library` event naming `project`'s Library.
async fn library_of(
    state: &mut ws::Listener<api::State>,
    project: Option<api::ProjectId>,
) -> Result<api::LibraryRecordingsResponse> {
    let wait = async {
        loop {
            let Some(packet) = state.recv().await else {
                bail!("The connection closed before the Library was sent");
            };

            if let api::StateEvent::Library(library) = packet?.decode_event()?
                && library.project == project
            {
                return Ok(library);
            }
        }
    };

    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .context("No library event came")?
}

/// **Opening a project sends every browser its Library**, and starting a new
/// one (which is on no project) sends the unowned recordings' Library.
#[tokio::test]
async fn opening_a_project_sends_its_library() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let db = livemix::Db::open(format!(
        "file:library-event-{port}?mode=memory&cache=shared"
    ))?;
    let (stop, stopped) = oneshot::channel::<()>();
    let app = livemix::testing::application(listener, db)
        .without_audio()
        .with_shutdown(async move {
            _ = stopped.await;
            livemix::Exit::Quit
        });
    let app = tokio::spawn(async move { app.run().await });

    let mut service = ws::connect(format!("ws://127.0.0.1:{port}/ws"))
        .format(Format::Descriptive)
        .reconnect(false)
        .app_version(api::PROTOCOL_VERSION)
        .build();
    let handle = service.handle().clone();
    let mut state = handle.on_broadcast::<api::State>();
    let driver = tokio::spawn(async move { service.run().await });

    let outcome = async {
        handle.wait_until_open().await?;

        let saved = handle
            .call(api::SaveProjectRequest {
                name: "Song".to_owned(),
            })
            .await?;
        let song = saved.project_id;
        library_of(&mut state, Some(song)).await?;

        let fresh = handle
            .call(api::NewProjectRequest { keep_layout: false })
            .await?;
        ensure!(fresh.ok, "{:?}", fresh.refusal);
        let unowned = library_of(&mut state, None).await?;
        ensure!(unowned.recordings.is_empty());

        let opened = handle
            .call(api::OpenProjectRequest { project_id: song })
            .await?;
        ensure!(opened.ok, "{:?}", opened.refusal);
        let library = library_of(&mut state, Some(song)).await?;
        ensure!(library.recordings.is_empty() && library.folders.is_empty());

        let listed = handle.call(api::LibraryRecordingsRequest).await?;
        ensure!(listed.project == Some(song));
        anyhow::Ok(())
    }
    .await;

    handle.close();
    _ = driver.await;
    _ = stop.send(());
    app.await??;
    outcome
}
