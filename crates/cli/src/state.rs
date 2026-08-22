//! What livemix is holding, as much of it as a terminal has anything to say
//! about.
//!
//! Assembled from the same burst of `StateEvent`s a browser is assembled from,
//! and for the same reason: livemix states everything on connect and then
//! reports each change, so there is no "read the mixer" request to make and
//! nothing here that could ask for a different answer than the surface gets.
//!
//! It stops at [`api::StateEvent::Started`], which is livemix saying it has
//! finished. A session is deliberately not joined: what a session holds is
//! windows and which strips are on show, and neither is a thing a command line
//! is looking at.

use std::collections::BTreeMap;
use std::fmt::Write;

use anyhow::{Result, anyhow, bail};
use api::ValueExt;
use musli_web::tungstenite029::prelude::*;

use crate::channel::{Kind, Selector};

/// One strip that carries a fader.
pub(crate) struct Strip {
    pub(crate) kind: Kind,
    /// What livemix calls it, which is a configuration value and may be empty.
    pub(crate) name: String,
    /// Its identifier, as it is written everywhere else livemix writes one.
    pub(crate) id: String,
    /// Where it stands among the strips of its kind.
    order: u32,
    pub(crate) target: api::ControlTarget,
    gain: f32,
    mute: bool,
    solo: bool,
    /// `None` for a DCA, which carries a fader and no signal, so there are no
    /// channels for anything to sit between.
    balance: Option<f32>,
}

impl Strip {
    /// Apply one change, which is one or two requests.
    ///
    /// Gain, mute and solo are one request because they are one *state*: solo
    /// is exclusive by default, so setting it is a statement about the whole
    /// desk, and sending a fader without the mute beside it would be a
    /// half-stated strip. Balance is its own request per kind, as it is for the
    /// surface.
    pub(crate) async fn apply(&self, handle: &ws::Handle, change: &crate::Change) -> Result<()> {
        if change.gain.is_some() || change.mute.is_some() || change.solo.is_some() {
            let gain = match &change.gain {
                Some(gain) => gain_from_db(gain)?,
                None => self.gain,
            };

            let request = api::UpdateStateRequest {
                target: self.target,
                gain,
                mute: change.mute.unwrap_or(self.mute),
                solo: change.solo.unwrap_or(self.solo),
            };

            handle
                .request()
                .body(request)
                .send()
                .await
                .map_err(|error| anyhow!("{error}"))?;
        }

        let Some(balance) = change.balance else {
            return Ok(());
        };

        if !(api::MIN_BALANCE..=api::MAX_BALANCE).contains(&balance) {
            bail!(
                "A balance is between {} and {}, not {balance}",
                api::MIN_BALANCE,
                api::MAX_BALANCE
            );
        }

        match self.target {
            api::ControlTarget::Port { id } => {
                handle
                    .request()
                    .body(api::SetPortBalanceRequest {
                        port_id: id,
                        balance,
                    })
                    .send()
                    .await
                    .map_err(|error| anyhow!("{error}"))?;
            }
            api::ControlTarget::Bus { id } => {
                handle
                    .request()
                    .body(api::SetBusBalanceRequest {
                        bus_id: id,
                        balance,
                    })
                    .send()
                    .await
                    .map_err(|error| anyhow!("{error}"))?;
            }
            api::ControlTarget::BusInput { bus, port } => {
                handle
                    .request()
                    .body(api::SetBusInputBalanceRequest {
                        bus_id: bus,
                        from_port: port,
                        balance,
                    })
                    .send()
                    .await
                    .map_err(|error| anyhow!("{error}"))?;
            }
            // A DCA carries a fader and no signal, so it has no channels for
            // anything to sit between. Said out loud rather than ignored: a
            // flag that was accepted and did nothing is worse than one refused.
            api::ControlTarget::Dca { .. } => {
                bail!("A DCA carries no signal, so it has no balance to set")
            }
        }

        Ok(())
    }

    /// What this strip is called on a command line, which is its name where it
    /// has one and its identifier where it has not.
    fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
}

/// Every strip livemix is holding, in the order the surface draws them.
pub(crate) struct Strips {
    strips: Vec<Strip>,
}

impl Strips {
    /// Listen until livemix says it has finished.
    ///
    /// The events are applied in the order they arrive, exactly as the browser
    /// applies them: a strip's columns arrive first and its configuration
    /// behind them, so a name never lands for a strip nothing has been told
    /// about.
    pub(crate) async fn collect(mut state: ws::Listener<api::State>) -> Result<Self> {
        let name = api::ConfigField::Name.key();

        let mut ports = BTreeMap::new();
        let mut buses = BTreeMap::new();
        let mut dcas = BTreeMap::new();
        let mut names = BTreeMap::new();

        loop {
            let Some(packet) = state.recv().await else {
                bail!("The connection closed before livemix had finished");
            };

            let packet = packet.map_err(|error| anyhow!("{error}"))?;

            let event = packet
                .decode_event()
                .map_err(|error| anyhow!("{error}"))?;

            match event {
                api::StateEvent::Started => break,
                api::StateEvent::PortUpdated(event) => {
                    ports.insert(event.port_id, event);
                }
                api::StateEvent::PortRemoved(event) => {
                    ports.remove(&event.port_id);
                }
                api::StateEvent::BusUpdated(event) => {
                    buses.insert(event.bus_id, event);
                }
                api::StateEvent::BusRemoved(event) => {
                    buses.remove(&event.bus_id);
                }
                api::StateEvent::DcaUpdated(event) => {
                    dcas.insert(event.dca_id, event);
                }
                api::StateEvent::DcaRemoved(event) => {
                    dcas.remove(&event.dca_id);
                }
                // A name is a keyed configuration value like any other, so it
                // is picked out by its key rather than by the event carrying
                // it. Everything else a strip stores is no business of a
                // terminal's and is walked past.
                api::StateEvent::PortConfigUpdated(event) if event.key == name => {
                    if let Some(name) = event.value.as_string() {
                        names.insert(api::ControlTarget::Port { id: event.port_id }, name);
                    }
                }
                api::StateEvent::BusConfigUpdated(event) if event.key == name => {
                    if let Some(name) = event.value.as_string() {
                        names.insert(api::ControlTarget::Bus { id: event.bus_id }, name);
                    }
                }
                api::StateEvent::DcaConfigUpdated(event) if event.key == name => {
                    if let Some(name) = event.value.as_string() {
                        names.insert(api::ControlTarget::Dca { id: event.dca_id }, name);
                    }
                }
                _ => {}
            }
        }

        let mut strips = Vec::new();

        for (id, port) in ports {
            let target = api::ControlTarget::Port { id };

            strips.push(Strip {
                kind: match port.direction {
                    api::Direction::Input => Kind::Input,
                    api::Direction::Output => Kind::Output,
                },
                name: names.get(&target).cloned().unwrap_or_default(),
                id: id.to_string(),
                order: port.order,
                target,
                gain: port.gain,
                mute: port.mute,
                solo: port.solo,
                balance: Some(port.balance),
            });
        }

        for (id, bus) in buses {
            let target = api::ControlTarget::Bus { id };

            strips.push(Strip {
                kind: Kind::Bus,
                name: names.get(&target).cloned().unwrap_or_default(),
                id: id.to_string(),
                order: bus.order,
                target,
                gain: bus.gain,
                mute: bus.mute,
                solo: bus.solo,
                balance: Some(bus.balance),
            });
        }

        for (id, dca) in dcas {
            let target = api::ControlTarget::Dca { id };

            strips.push(Strip {
                kind: Kind::Dca,
                name: names.get(&target).cloned().unwrap_or_default(),
                id: id.to_string(),
                order: dca.order,
                target,
                gain: dca.gain,
                mute: dca.mute,
                solo: dca.solo,
                balance: None,
            });
        }

        // Inputs, outputs, buses and DCAs, each run in the order the surface
        // draws it: a list read down a terminal and a list read across the
        // mixer are the same list, or one of them is lying about which strip is
        // which.
        strips.sort_by_key(|strip| (kind_order(strip.kind), strip.order));
        Ok(Self { strips })
    }

    /// The one strip a selector names.
    pub(crate) fn find(&self, selector: &Selector) -> Result<&Strip> {
        let mut found = self
            .strips
            .iter()
            .filter(|strip| selector.matches(strip.kind, &strip.name, &strip.id));

        let Some(strip) = found.next() else {
            bail!("No strip called {selector}");
        };

        // Named rather than counted, and by the prefix that would tell them
        // apart: what somebody has to type next is more use than knowing how
        // many there were.
        let rest = found.collect::<Vec<_>>();

        if !rest.is_empty() {
            let mut candidates = format!("{}:{}", strip.kind, strip.label());

            for other in rest {
                _ = write!(candidates, ", {}:{}", other.kind, other.label());
            }

            bail!("{selector} names more than one strip: {candidates}");
        }

        Ok(strip)
    }

    /// Every strip, one to a line.
    ///
    /// Columns wide enough for what is in them rather than a fixed width: a desk
    /// of four channels should not be read across a gap sized for one nobody
    /// has.
    pub(crate) fn table(&self) -> String {
        let mut out = String::new();

        let kind = self
            .strips
            .iter()
            .map(|strip| strip.kind.as_str().len())
            .max()
            .unwrap_or(0);

        let name = self
            .strips
            .iter()
            .map(|strip| strip.label().len())
            .max()
            .unwrap_or(0);

        for strip in &self.strips {
            let gain = dsp::to_db(strip.gain);

            let gain = if gain <= dsp::SILENCE_DB {
                String::from("  -inf")
            } else {
                format!("{gain:+6.1}")
            };

            let balance = match strip.balance {
                Some(balance) => format!("{balance:+.2}"),
                None => String::from("    -"),
            };

            _ = writeln!(
                out,
                "{:<kind$}  {:<name$}  {gain} dB  {balance}  {}{}",
                strip.kind.as_str(),
                strip.label(),
                if strip.mute { "M" } else { "-" },
                if strip.solo { "S" } else { "-" },
            );
        }

        out
    }
}

/// Where a run of strips sits in the listing, which is the order the surface
/// draws them in.
fn kind_order(kind: Kind) -> u8 {
    match kind {
        Kind::Input => 0,
        Kind::Output => 1,
        Kind::Bus => 2,
        Kind::Dca => 3,
    }
}

/// Read a fader position off the command line.
///
/// `-inf` all the way down, because that is what the surface prints there and
/// what a person would therefore type back; anything else is decibels, which is
/// the only unit a fader is ever labelled in.
fn gain_from_db(written: &str) -> Result<f32> {
    let written = written.trim();

    if written.eq_ignore_ascii_case("-inf") || written.eq_ignore_ascii_case("inf-") {
        return Ok(0.0);
    }

    let db = written
        .trim_end_matches("dB")
        .trim_end_matches("db")
        .trim()
        .parse::<f32>()
        .map_err(|_| anyhow!("{written} is not a number of decibels"))?;

    Ok(dsp::from_db(db))
}

#[cfg(test)]
mod tests {
    use super::gain_from_db;

    #[test]
    fn a_fader_is_read_in_decibels() {
        assert_eq!(gain_from_db("0").unwrap(), 1.0);
        assert_eq!(gain_from_db("0 dB").unwrap(), 1.0);
        assert_eq!(gain_from_db("-inf").unwrap(), 0.0);
        assert!((gain_from_db("-6").unwrap() - 0.501_187).abs() < 1e-5);
        assert!(gain_from_db("loud").is_err());
    }
}
