//! **The one way a test starts a livemix.**

use std::sync::Arc;

use tokio::net::TcpListener;

use crate::storage::Memory;
use crate::{Application, Db};

/// Where a test's takes are named: a name that means nothing to a filesystem,
/// so that a stray write to disk fails rather than lands somewhere real.
pub const TRACKS: &str = "/livemix-takes";
pub const PEAKS: &str = "/livemix-peaks";

pub fn peaks_path(id: api::RecordingId) -> std::path::PathBuf {
    peaks_path_in(std::path::Path::new(PEAKS), id)
}

/// Where a recording's waveform summary is kept under another folder.
pub fn peaks_path_in(directory: &std::path::Path, id: api::RecordingId) -> std::path::PathBuf {
    crate::tracks::peaks_path(directory, id)
}

/// The longest an IPv6 address is ever written, offered by [`interfaces`] so
/// a test can see how the address menu lays it out.
pub const LONG_ADDRESS: &str = "fd12:3456:789a:bcde:f012:3456:789a:bcde";

/// The interfaces a test desk offers in place of the host's own, so what the
/// address menu shows does not depend on the machine running the suite. The
/// last carries [`LONG_ADDRESS`] under a name as long as Linux allows.
pub fn interfaces() -> Vec<system::Interface> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    let interface = |name: &str, address: IpAddr| system::Interface {
        name: name.to_owned(),
        address,
    };

    vec![
        interface("lo", IpAddr::V4(Ipv4Addr::LOCALHOST)),
        interface("lo", IpAddr::V6(Ipv6Addr::LOCALHOST)),
        interface("enp13s0", IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10))),
        interface(
            "enp13s0",
            IpAddr::V6(Ipv6Addr::new(0xfd12, 0x3456, 0x789a, 0, 0, 0, 0, 0x10)),
        ),
        interface(
            "enx0123456789ab",
            IpAddr::V6(Ipv6Addr::new(
                0xfd12, 0x3456, 0x789a, 0xbcde, 0xf012, 0x3456, 0x789a, 0xbcde,
            )),
        ),
    ]
}

/// **Start a livemix for a test**, keeping its takes in memory rather than on
/// the machine running the suite, and its listener and datagrams off the
/// machine's real ports.
pub fn application(listener: TcpListener, db: Db) -> Application {
    seeded(listener, db, |_| {}).0
}

/// Configure the protocol version a browser fixture's desk states in its
/// handshake, `None` for none; `probe` adds a variable port-state frame to
/// prove a refused page decodes nothing.
pub fn with_protocol_handshake(app: Application, version: Option<u32>, probe: bool) -> Application {
    let app = app.with_protocol_version(version);
    if probe {
        app.with_protocol_probe()
    } else {
        app
    }
}

/// How many ports a test desk has stored after a browser control reaches it.
pub async fn port_count(db: &Db) -> anyhow::Result<usize> {
    Ok(db.load().await?.ports.len())
}

/// The same, with the take storage written to before the desk reads it, and
/// handed back so a caller can go on writing to it (or corrupting a take
/// already on disk) after the desk has started -- see
/// `e2e::Session::storage`. A test on the default fixture that needs a
/// set-aside take seeds it here: retiring is a consequence of recording, and
/// that fixture does not record.
pub fn seeded(
    listener: TcpListener,
    db: Db,
    write: impl FnOnce(&dyn crate::Storage),
) -> (Application, Arc<Memory>) {
    let storage = Arc::new(Memory::new());
    write(&*storage);

    (
        Application::new(listener, db, storage.clone())
            .with_logging(Arc::new(logging::Memory::new()))
            .with_tracks_dir(TRACKS)
            .with_peaks_dir(PEAKS)
            .with_pinned_ports()
            .with_interfaces(interfaces())
            .without_ctrl_c(),
        storage,
    )
}

/// Where recording `id`'s audio is kept, relative to the takes folder.
pub fn take_file(id: api::RecordingId) -> String {
    crate::tracks::recording_file(id, api::Signal::Audio)
}

/// Where recording `id`'s audio is kept under [`TRACKS`].
pub fn take_path(id: api::RecordingId) -> std::path::PathBuf {
    std::path::Path::new(TRACKS).join(take_file(id))
}

/// Where a retired take would sit, for a test that seeds one.
pub fn retired_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(TRACKS).join("removed").join(name)
}

/// **A MIDI take as a file, for a test that needs one to import.** A browser
/// test on the default fixture records nothing, so this is how it puts notes
/// in front of a piano roll; one registered `(internal_audio)` records them
/// itself.
///
/// It goes through the writer the desk itself uses rather than laying the bytes
/// out again, so a test cannot go on passing against a format that has moved.
pub fn midi_take(rate: u32, messages: &[(u64, u32, &[u8])]) -> anyhow::Result<Vec<u8>> {
    use crate::Storage;

    let storage = Memory::new();
    let path = std::path::Path::new("/fixture.lmid");

    let mut writer = crate::tracks::midi::create(&storage, path, rate)?;

    for &(frame, kind, data) in messages {
        writer.push(frame, kind, data)?;
    }

    writer.finalize()?;
    Ok(storage.read(path)?)
}

/// The control kind a MIDI 1.0 message travels as, so a fixture can say which
/// kind it is writing without the number being spelled out again.
pub const MIDI_1_0: u32 = crate::tracks::midi::MIDI_1_0;

/// **A desk's Library, on whatever storage the test gives it**, for a test of
/// the move of recordings into the identifier layout at startup: rows in
/// `db`, files under `tracks`. Built the way a desk builds itself at
/// startup, so what it writes is what a desk would have written.
pub struct Library {
    shared: crate::Shared,
    client: crate::SharedClient,
    db: Db,
}

/// One recording, as a [`Library`] test reads it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub file: String,
    pub name: String,
    pub folder: String,
    pub removed: bool,
}

impl Library {
    pub fn peaks_path(&self, id: api::RecordingId) -> Option<std::path::PathBuf> {
        self.shared.shared().track_files().peaks_path(id)
    }

    /// Load the desk with explicit audio and peaks roots in its fixture storage.
    pub async fn open(
        db: Db,
        storage: Arc<dyn crate::Storage>,
        tracks: &std::path::Path,
        peaks: &std::path::Path,
    ) -> anyhow::Result<Self> {
        let config = db.load().await?;
        let shared = crate::Shared::for_fixture(&config, storage, peaks.to_owned())?;
        shared.set_db(db.clone());
        shared.shared().set_tracks_directory(tracks.to_owned());
        let client = shared.notify_client();

        Ok(Self { shared, client, db })
    }

    /// A recording whose file is at `file`, the way a desk kept it before
    /// recordings were stored by identifier.
    pub fn add(&self, file: &str) -> api::RecordingId {
        let id = api::RecordingId::random();
        let state = self.shared.shared();

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 4,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        state.add_library_recording(id, &imported, 1);
        state.relocate_recording(id, file.to_owned(), String::new(), String::new());
        id
    }

    /// Remove `id` from the Library the way the Library does: its file
    /// marked where it is.
    pub async fn remove_in_place(&self, id: api::RecordingId) -> anyhow::Result<()> {
        let files = self.shared.shared().track_files();
        let file = self
            .row(id)
            .ok_or_else(|| anyhow::anyhow!("no recording {id}"))?
            .file;
        let path = files.directory().join(&file);

        let recorded = crate::tracks::retired::record(
            Some(&self.db),
            files.directory(),
            &path,
            api::RetiredPass::LibraryRemoved,
        )
        .await;

        blocking::spawn("test-remove-in-place", move || {
            crate::tracks::retired::retire(
                files.storage(),
                files.directory(),
                &path,
                api::RetiredPass::LibraryRemoved,
                recorded,
            )
        })
        .await??;

        self.shared.shared().set_recording_removed(id, true);
        Ok(())
    }

    /// Write everything owed to the database.
    pub async fn flush(&self) -> anyhow::Result<()> {
        self.db.drain(&self.client);
        self.db.flush(&self.client).await
    }

    /// The step a desk takes at startup.
    pub async fn migrate(&self) {
        crate::tracks::migrate::at_startup(&self.shared).await;
        crate::tracks::owners::at_startup(&self.shared).await
    }

    /// One recording as the desk holds it.
    pub fn row(&self, id: api::RecordingId) -> Option<Row> {
        self.shared.shared().recording(id).map(|recording| Row {
            name: recording.library_name().to_owned(),
            folder: recording.folder,
            file: recording.file,
            removed: recording.removed,
        })
    }

    /// Every folder of the open project's Library.
    pub fn folders(&self) -> Vec<String> {
        let state = self.shared.shared();
        state.listed_library_folders(state.open_project_id())
    }

    /// Every folder of the Library of the project called `name`.
    pub fn folders_of(&self, name: &str) -> Vec<String> {
        let state = self.shared.shared();
        let project = state
            .projects()
            .lock()
            .values()
            .find(|p| p.name == name)
            .map(|p| p.id);

        match project {
            Some(project) => state.listed_library_folders(Some(project)),
            None => Vec::new(),
        }
    }

    /// Where `id`'s file goes in the identifier layout, under the takes
    /// folder.
    pub fn recording_file(id: api::RecordingId) -> String {
        crate::tracks::recording_file(id, api::Signal::Audio)
    }

    /// The files the desk counts as removed, as its removed list reads them.
    pub async fn removed(&self) -> anyhow::Result<Vec<String>> {
        let files = self.shared.shared().track_files();
        let known = crate::tracks::retired::known(Some(&self.db)).await;

        let takes = blocking::spawn("test-removed", move || {
            crate::tracks::retired::list(files.storage(), files.directory(), &known)
        })
        .await??;

        Ok(takes.into_iter().map(|take| take.file).collect())
    }
}

#[cfg(test)]
pub(crate) fn assert_export_json(text: &str) {
    use api::{Value, ValueExt};
    use std::collections::BTreeMap;

    fn visit(value: &Value) {
        if let Some(fields) = value.decode::<BTreeMap<String, Value>>() {
            for (key, value) in fields {
                assert!(!key.contains('_'), "non-kebab-case field: {key}");
                assert!(!value.is_empty(), "null field: {key}");
                assert!(
                    value.as_str().is_none_or(|s| !s.is_empty()),
                    "empty string: {key}"
                );
                assert!(
                    value.decode::<Vec<Value>>().is_none_or(|v| !v.is_empty()),
                    "empty list: {key}"
                );
                assert!(
                    value
                        .decode::<BTreeMap<String, Value>>()
                        .is_none_or(|v| !v.is_empty()),
                    "empty object: {key}"
                );
                visit(&value);
            }
        } else if let Some(items) = value.decode::<Vec<Value>>() {
            for value in items {
                visit(&value);
            }
        }
    }

    visit(&api::value_from_json(text).expect("valid export JSON"));
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_address_is_offered_as_written() {
        let offered = super::interfaces()
            .into_iter()
            .map(|interface| interface.address.to_string())
            .collect::<Vec<_>>();

        assert!(offered.iter().any(|address| address == super::LONG_ADDRESS));
        assert_eq!(super::LONG_ADDRESS.len(), 39);
    }
}
