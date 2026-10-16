//! A capture or playback stream's volume, as a desktop mixer shows it: the
//! faders of the strips it carries.
//!
//! A stream has one channel volume per port, and each port carries one channel
//! of one strip, so each port's volume is its strip's fader; its mute is on
//! when every strip it carries is muted. Moving a port's volume moves its
//! strip's fader, and muting the stream mutes every strip it carries. The gain
//! is applied once, by the mix: a stream is a client node of livemix's own,
//! so nothing else between it and its device applies the volume it states.
//! Virtual devices keep their own volume, in `device`.

use std::collections::BTreeMap;

use anyhow::Result;
use api::PortId as ApiPortId;
use client::{ClientNodeId, PortId, Stream};
use pod::Type;
use protocol::id;

use crate::shared::{SharedState, State};

use super::Bridge;

/// What a stream says of its volume: one volume per port, and its mute.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Levels {
    pub(super) volumes: Vec<f32>,
    pub(super) mute: bool,
}

/// What a desktop mixer asked of a stream, as it was written into its Props.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Asked {
    pub(super) volume: Option<f32>,
    pub(super) volumes: Option<Vec<f32>>,
    pub(super) mute: Option<bool>,
}

/// A stream's levels, from the strip each port belongs to (in port order) and
/// what each strip's fader stands at.
pub(super) fn levels(
    strips: &[Option<ApiPortId>],
    state: impl Fn(ApiPortId) -> Option<State>,
) -> Levels {
    let states = strips
        .iter()
        .map(|strip| strip.and_then(&state))
        .collect::<Vec<_>>();

    Levels {
        volumes: states
            .iter()
            .map(|state| state.map_or(1.0, |state| state.gain))
            .collect(),
        mute: states.iter().any(Option::is_some) && states.iter().flatten().all(|state| state.mute),
    }
}

/// What changes for which strip, given what was last said and what was asked:
/// each strip whose port volume moved takes the loudest of its ports that
/// moved, and a mute that moved is every strip's.
pub(super) fn changes(
    strips: &[Option<ApiPortId>],
    published: &Levels,
    asked: &Asked,
) -> BTreeMap<ApiPortId, (Option<f32>, Option<bool>)> {
    let volumes = match (&asked.volumes, asked.volume) {
        (Some(volumes), _) => volumes.clone(),
        (None, Some(volume)) if volume != 1.0 => vec![volume; strips.len()],
        (None, _) => Vec::new(),
    };

    let mut out = BTreeMap::<ApiPortId, (Option<f32>, Option<bool>)>::new();

    for ((strip, &volume), &was) in strips.iter().zip(&volumes).zip(&published.volumes) {
        let Some(strip) = *strip else {
            continue;
        };

        if volume == was {
            continue;
        }

        let gain = &mut out.entry(strip).or_default().0;
        *gain = Some(gain.map_or(volume, |gain: f32| gain.max(volume)));
    }

    if let Some(mute) = asked.mute.filter(|&mute| mute != published.mute) {
        for strip in strips.iter().flatten() {
            out.entry(*strip).or_default().1 = Some(mute);
        }
    }

    out
}

impl Bridge {
    /// Follow every audio stream's strips, saying so only when one has moved.
    pub(super) fn sync_stream_props(&mut self, stream: &mut Stream) -> Result<()> {
        for (key, node) in &mut self.streams {
            if key.midi || node.ports.is_empty() {
                continue;
            }

            let strips = node
                .ports
                .keys()
                .map(|id| node.strips.get(id).copied())
                .collect::<Vec<_>>();

            let levels = levels(&strips, |strip| {
                Some(self.labels.get(&strip)?.control.load())
            });

            if node.published.as_ref() == Some(&levels) {
                continue;
            }

            publish(stream, node.node, &levels)?;
            node.published = Some(levels);
        }

        Ok(())
    }

    /// Take a volume set on a stream from outside and put it through the
    /// faders of the strips it carries. Answers whether the node was one of
    /// livemix's streams.
    pub(super) fn apply_stream_props(
        &mut self,
        node_id: ClientNodeId,
        shared: &SharedState,
        stream: &Stream,
    ) -> Result<bool> {
        let Some(node) = self.streams.values_mut().find(|s| s.node == node_id) else {
            return Ok(false);
        };

        let Some(published) = &node.published else {
            return Ok(true);
        };

        let strips = node
            .ports
            .keys()
            .map(|id: &PortId| node.strips.get(id).copied())
            .collect::<Vec<_>>();

        let asked = asked(stream, node_id)?;
        let changes = changes(&strips, published, &asked);

        for (strip, (gain, mute)) in changes {
            shared.update_state(api::ControlTarget::Port { id: strip }, |update| {
                if let Some(gain) = gain {
                    update.gain = gain;
                }

                if let Some(mute) = mute {
                    update.mute = mute;
                }
            });
        }

        // Said again, from the faders as they now stand, on the next pass.
        node.published = None;
        Ok(true)
    }
}

/// Read what was last written into a node's Props.
fn asked(stream: &Stream, node_id: ClientNodeId) -> Result<Asked> {
    let node = stream.node(node_id)?;
    let mut asked = Asked::default();

    for param in node.params.get(id::Param::PROPS) {
        let mut obj = param.value.as_ref();

        while !obj.is_empty() {
            let property = obj.property()?;

            match property.key::<id::Prop>() {
                id::Prop::VOLUME => {
                    asked.volume = Some(property.value().read_sized::<f32>()?);
                }
                id::Prop::CHANNEL_VOLUMES => {
                    let mut array = property.value().read_array()?;
                    let mut volumes = Vec::new();

                    while let Some(value) = array.next()? {
                        volumes.push(value.read_sized::<f32>()?);
                    }

                    asked.volumes = Some(volumes);
                }
                id::Prop::MUTE => {
                    asked.mute = Some(property.value().read_sized::<bool>()?);
                }
                _ => {}
            }
        }
    }

    Ok(asked)
}

/// Say a stream's levels, in the words a desktop mixer reads, and that it
/// may write them.
fn publish(stream: &mut Stream, node_id: ClientNodeId, levels: &Levels) -> Result<()> {
    let node = stream.node_mut(node_id)?;
    let mut pod = pod::array();

    node.params.set(
        id::Param::PROPS,
        [pod.clear_mut()
            .embed_object(id::ObjectType::PROPS, id::Param::PROPS, |obj| {
                obj.property(id::Prop::VOLUME).write(1.0f32)?;
                obj.property(id::Prop::MUTE).write(levels.mute)?;
                obj.property(id::Prop::CHANNEL_VOLUMES)
                    .write_array(Type::FLOAT, |array| {
                        for &volume in &levels.volumes {
                            array.write(volume)?;
                        }

                        Ok(())
                    })?;
                Ok(())
            })?],
    )?;

    node.params.set_writable(id::Param::PROPS);
    stream.node_updated(node_id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIC: ApiPortId = ApiPortId::new(1);
    const TALKBACK: ApiPortId = ApiPortId::new(2);

    fn state(gain: f32, mute: bool) -> State {
        State {
            gain,
            mute,
            ..State::default()
        }
    }

    /// **A stream shows its strips' faders**, port by port, and is muted
    /// only when all of them are.
    #[test]
    fn a_stream_shows_its_strips_faders() {
        let strips = [Some(MIC), Some(MIC), Some(TALKBACK)];
        let faders = |mic: State, talkback: State| {
            move |strip| Some(if strip == MIC { mic } else { talkback })
        };

        let shown = levels(&strips, faders(state(0.5, false), state(0.25, true)));
        assert_eq!(shown.volumes, [0.5, 0.5, 0.25]);
        assert!(!shown.mute);

        let shown = levels(&strips, faders(state(0.5, true), state(0.25, true)));
        assert!(shown.mute);

        let retiring = levels(&[None], |_| None);
        assert_eq!(retiring.volumes, [1.0]);
        assert!(!retiring.mute, "a port no strip stands behind is not muted");
    }

    /// **A slider moved in a desktop mixer moves the strip's fader**, and
    /// only the strip whose port moved; what livemix said itself, coming back,
    /// moves nothing.
    #[test]
    fn a_slider_moves_the_strip_behind_it() {
        let strips = [Some(MIC), Some(MIC), Some(TALKBACK)];
        let published = Levels {
            volumes: vec![0.5, 0.5, 0.25],
            mute: false,
        };

        let echo = Asked {
            volume: Some(1.0),
            volumes: Some(published.volumes.clone()),
            mute: Some(false),
        };
        assert!(changes(&strips, &published, &echo).is_empty());

        let moved = Asked {
            volumes: Some(vec![0.8, 0.5, 0.25]),
            ..Asked::default()
        };
        assert_eq!(
            changes(&strips, &published, &moved),
            BTreeMap::from([(MIC, (Some(0.8), None))])
        );

        let both = Asked {
            volumes: Some(vec![0.7, 0.75, 0.1]),
            ..Asked::default()
        };
        assert_eq!(
            changes(&strips, &published, &both),
            BTreeMap::from([(MIC, (Some(0.75), None)), (TALKBACK, (Some(0.1), None))])
        );
    }

    /// Muting the stream mutes every strip it carries; a master volume with
    /// no channel volumes moves them all.
    #[test]
    fn muting_a_stream_mutes_its_strips() {
        let strips = [Some(MIC), Some(TALKBACK), None];
        let published = Levels {
            volumes: vec![1.0, 1.0, 1.0],
            mute: false,
        };

        let muted = Asked {
            mute: Some(true),
            ..Asked::default()
        };
        assert_eq!(
            changes(&strips, &published, &muted),
            BTreeMap::from([(MIC, (None, Some(true))), (TALKBACK, (None, Some(true)))])
        );

        let master = Asked {
            volume: Some(0.5),
            ..Asked::default()
        };
        assert_eq!(
            changes(&strips, &published, &master),
            BTreeMap::from([(MIC, (Some(0.5), None)), (TALKBACK, (Some(0.5), None))])
        );
    }
}
