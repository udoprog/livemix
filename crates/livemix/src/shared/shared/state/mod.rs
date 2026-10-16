mod buses;
mod dcas;
mod desk;
mod plugins;
mod ports;
mod sessions;
mod solo;
mod tracks;

pub(crate) use self::buses::{Bus, BusInput, BusOutput};
pub(crate) use self::dcas::Dca;
pub(crate) use self::plugins::{
    AtomicPluginLevels, AtomicPluginMeters, Plugin, PluginView, StoredPlugin, prune_feeds,
};
pub(crate) use self::ports::{AtomicPolarity, Port, PortOutput};
pub(crate) use self::sessions::Session;
#[cfg(test)]
pub(crate) use self::tracks::Undo;
pub(crate) use self::tracks::{
    AtomicTrack, Auditioned, History, Part, Placement, Project, ProjectFile, Recording, Snippet,
    StoredTrack, Track, TrackState, arrangement_of,
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::super::*;

    /// A spread of every shape a stored value takes, so each field meets at
    /// least one its setter will take.
    fn candidates() -> Vec<Value> {
        let style = Style::seeded(7);

        let mut out = vec![
            Value::from(String::from("contract")),
            Value::from(style.color.to_string()),
            Value::from(style.text_color.to_string()),
            Value::from(true),
            Value::from(false),
            Value::i64(1),
            Value::i64(3),
            Value::i64(120),
            Value::f64(0.5),
        ];

        out.push(Value::from(String::from("FL")));
        out.extend(api::value_of(&[api::ControllerId::new(1).to_string()]));
        out.extend(api::value_of(&[1u32, 2]));
        out
    }

    /// Every field `set` takes a value for, having checked that `get` answers
    /// for each one and that writing its answer back changes nothing.
    fn settable<T>(
        what: &str,
        entity: &mut T,
        set: impl Fn(&mut T, ConfigKey, &Value) -> bool,
        get: impl Fn(&T, ConfigField) -> Option<Value>,
    ) -> BTreeSet<ConfigField> {
        let mut out = BTreeSet::new();

        for &field in ConfigField::ALL {
            for value in candidates() {
                if !set(entity, field.key(), &value) {
                    continue;
                }

                out.insert(field);

                let Some(stored) = get(entity, field) else {
                    panic!(
                        "{what} accepts {field:?} = {value:?} but its config() does not answer \
                         for it, so the change persists and is never broadcast"
                    );
                };

                assert!(
                    !set(entity, field.key(), &stored),
                    "{what}: writing back what config() answered for {field:?} ({stored:?}) \
                     changed it, so the two disagree on what the value is"
                );
            }
        }

        out
    }

    /// **Whatever a setter accepts, its accessor answers for.** The web drain
    /// builds each per-key broadcast from `config()` and skips a key it gets
    /// `None` for, so a field the setter takes and the accessor does not know
    /// is written and never announced. The expected sets are here so a field
    /// added to a setter shows up as a failure rather than going untested.
    #[test]
    fn every_settable_field_is_answered_by_its_accessor() {
        let shared = crate::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("a shared desk");
        let state = shared.shared();

        let track_id = state
            .add_track(None, api::Insertion::Unknown)
            .expect("a track");
        let port_id = state.add_port(api::Direction::Input, api::Kind::Stereo, false);
        state.add_bus(api::Kind::Stereo, false);
        state.add_dca();
        let session_id = state.add_session();

        let track = settable(
            "Track",
            state.tracks().lock().get_mut(&track_id).unwrap(),
            |t, k, v| t.set_config(k, v),
            |t, f| t.config(f),
        );

        let port = settable(
            "Port",
            state.ports().lock().get_mut(&port_id).unwrap(),
            |p, k, v| p.set_config(k, v),
            |p, f| p.config(f),
        );

        let bus = settable(
            "Bus",
            state.buses().lock().values_mut().next().unwrap(),
            |b, k, v| b.set_config(k, v),
            |b, f| b.config(f),
        );

        let dca = settable(
            "Dca",
            state.dcas().lock().values_mut().next().unwrap(),
            |d, k, v| d.set_config(k, v),
            |d, f| d.config(f),
        );

        let session = settable(
            "Session",
            state.sessions().lock().get_mut(&session_id).unwrap(),
            |s, k, v| s.set_config(k, v),
            |s, f| s.config(f),
        );

        use ConfigField::*;

        assert_eq!(
            track,
            BTreeSet::from([
                Name,
                Color,
                TextColor,
                Height,
                PlaybackInsertion,
                AudioLayout
            ])
        );
        assert_eq!(
            port,
            BTreeSet::from([
                Name,
                Channel,
                Color,
                TextColor,
                Desktop,
                Device,
                MidiEnabled,
                Width,
                StripLayout,
                Controller,
                Connected,
                Disconnectable,
            ])
        );
        assert_eq!(
            bus,
            BTreeSet::from([
                Name,
                Color,
                TextColor,
                Desktop,
                MidiEnabled,
                Width,
                StripLayout
            ])
        );
        assert_eq!(
            dca,
            BTreeSet::from([Name, Color, TextColor, Desktop, Width, StripLayout])
        );
        assert_eq!(session, BTreeSet::from([Name, Color, TextColor]));
    }
}
