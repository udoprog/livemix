use core::fmt;
use core::mem;

use alloc::vec::Vec;

use std::collections::btree_map::{self, BTreeMap};

use anyhow::Result;
use pod::{AsSlice, DynamicBuf};
use protocol::{flags, id};

use crate::PortParam;

#[derive(Debug)]
struct Entry {
    values: Vec<PortParam<DynamicBuf>>,
    flags: flags::ParamFlags,
}

impl Default for Entry {
    #[inline]
    fn default() -> Self {
        Self {
            values: Vec::with_capacity(1),
            flags: flags::ParamFlags::NONE,
        }
    }
}

/// A collection of parameters for pipewire objects.
pub struct Parameters {
    data: BTreeMap<id::Param, Entry>,
    modified: bool,
}

impl Parameters {
    /// Construct a new collection of parameters.
    #[inline]
    pub fn new() -> Self {
        Self {
            data: BTreeMap::new(),
            modified: false,
        }
    }

    /// Clear the collection of parameters.
    #[inline]
    pub fn clear(&mut self) {
        if !self.data.is_empty() {
            self.data.clear();
        }

        self.modified = false;
    }

    /// Test if the parameters collection has been modified.
    #[inline]
    pub(crate) fn is_modified(&self) -> bool {
        self.modified
    }

    /// Indicate that the collection is modified.
    #[inline]
    pub fn set_modified(&mut self) {
        self.modified = true;
    }

    /// Take the modified state of the parameters.
    #[inline]
    pub(crate) fn take_modified(&mut self) -> bool {
        mem::take(&mut self.modified)
    }

    /// Set a parameter flag.
    #[inline]
    pub fn set_readable(&mut self, id: id::Param) {
        self.data.entry(id).or_default().flags |= flags::ParamFlags::READ;
        self.modified = true;
    }

    /// Set that a parameter is writable.
    #[inline]
    pub fn set_writable(&mut self, id: id::Param) {
        self.data.entry(id).or_default().flags |= flags::ParamFlags::WRITE;
        self.modified = true;
    }

    /// Set a parameter.
    ///
    /// This overrides all values for the parameter and marks the collection as
    /// modified.
    ///
    /// **Overriding means the previous values are dropped**, which is what tells
    /// this apart from [`Parameters::push`] beside it and is the whole of why
    /// both exist. It used to append either way, so a parameter restated — a
    /// format renegotiated, a volume followed as a fader moves — grew the list
    /// by one every time and shipped every value it had ever held on each
    /// update.
    #[inline]
    pub fn set<V, S>(&mut self, id: id::Param, values: V) -> Result<()>
    where
        V: IntoIterator<IntoIter: ExactSizeIterator>,
        PortParam<S>: From<V::Item>,
        S: AsSlice,
    {
        let e = self.data.entry(id).or_default();
        e.values.clear();

        for param in values {
            let param = PortParam::from(param);

            e.values.push(PortParam::with_flags(
                param.value.as_ref().to_owned()?,
                param.flags,
            ));
        }

        e.flags |= flags::ParamFlags::READ;
        // **A value that moved says so by flipping the serial bit.** PipeWire
        // decides a param has changed by comparing the *flags* it was last told
        // and nothing else (`node_info` in `impl-node.c`), so a param restated
        // at read/write with a new value inside it is one every reader goes on
        // holding the old value of: the update lands, `update_params` stores it,
        // and nobody is told to read it again. `SPA_PARAM_INFO_SERIAL` is the
        // bit that exists for exactly this, and toggling is the whole of what it
        // means — it is a difference to be noticed rather than a state.
        e.flags ^= flags::ParamFlags::SERIAL;
        self.modified = true;
        Ok(())
    }

    /// Take a value the *server* has set on this parameter.
    ///
    /// The values are replaced exactly as [`Parameters::set`] replaces them, and
    /// nothing else moves: no serial to flip, and nothing marked modified. This
    /// is not a value to announce — the server is where it came from, and
    /// telling it back is at best a wasted round trip and at worst an update
    /// whose serial cancels out the one the *answer* is carrying, which is a
    /// change that lands and is never noticed.
    #[inline]
    pub fn accept<V, S>(&mut self, id: id::Param, values: V) -> Result<()>
    where
        V: IntoIterator<IntoIter: ExactSizeIterator>,
        PortParam<S>: From<V::Item>,
        S: AsSlice,
    {
        let e = self.data.entry(id).or_default();
        e.values.clear();

        for param in values {
            let param = PortParam::from(param);

            e.values.push(PortParam::with_flags(
                param.value.as_ref().to_owned()?,
                param.flags,
            ));
        }

        Ok(())
    }

    /// Push a parameter.
    ///
    /// This will append to the given parameter and mark the collection as
    /// modified.
    #[inline]
    pub fn push<S, V>(&mut self, value: V) -> Result<()>
    where
        S: AsSlice,
        PortParam<S>: From<V>,
    {
        let value = PortParam::from(value);
        let id = value.value.object_id();
        let e = self.data.entry(id).or_default();

        e.values.push(PortParam::with_flags(
            value.value.as_ref().to_owned()?,
            value.flags,
        ));

        e.flags |= flags::ParamFlags::READ;
        self.modified = true;
        Ok(())
    }

    /// Remove a parameter from the port and return the values of the removed
    /// parameter if it exists.
    #[inline]
    pub fn remove(&mut self, id: id::Param) -> bool {
        let e = self.data.entry(id).or_default();
        let removed = !e.values.is_empty();

        e.values.clear();
        // If we remove a parameter it is no longer readable.
        e.flags = e.flags.without(flags::ParamFlags::READ);

        self.modified = true;
        removed
    }

    /// Get the values of a parameter.
    pub fn get(&self, id: id::Param) -> &[PortParam<DynamicBuf>] {
        match self.data.get(&id) {
            Some(entry) => entry.values.as_slice(),
            None => &[],
        }
    }

    /// Get parameters from the port.
    pub(crate) fn values(&self) -> impl ExactSizeIterator<Item = &[PortParam<DynamicBuf>]> {
        self.data.values().map(|e| e.values.as_slice())
    }

    /// Get parameters from the port.
    pub(crate) fn flags(&self) -> impl ExactSizeIterator<Item = (id::Param, flags::ParamFlags)> {
        self.data.iter().map(|(id, e)| (*id, e.flags))
    }
}

impl fmt::Debug for Parameters {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parameters")
            .field("values", &self.data)
            .field("modified", &self.modified)
            .finish()
    }
}

impl Default for Parameters {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use anyhow::Result;
    use protocol::{flags, id};

    use super::Parameters;

    /// **Setting a parameter replaces it, and says it moved.**
    ///
    /// Both halves were missing and both are invisible until something restates
    /// a parameter rather than stating it once: the values were appended, so a
    /// volume followed as a fader moves shipped every value it had ever held;
    /// and the flags never changed, so PipeWire — which decides a parameter
    /// moved by comparing exactly those — went on serving the first one.
    #[test]
    fn a_parameter_restated_replaces_itself_and_says_so() -> Result<()> {
        let mut params = Parameters::new();
        params.set_writable(id::Param::PROPS);

        let mut seen = Vec::new();
        let mut pod = pod::array();

        for volume in [0.25f32, 0.5, 1.0] {
            params.set(
                id::Param::PROPS,
                [pod.clear_mut()
                    .embed_object(id::ObjectType::PROPS, id::Param::PROPS, |obj| {
                        obj.property(id::Prop::VOLUME).write(volume)?;
                        Ok(())
                    })?],
            )?;

            assert_eq!(params.get(id::Param::PROPS).len(), 1);

            let (_, flags) = params
                .flags()
                .find(|&(id, _)| id == id::Param::PROPS)
                .expect("no flags for the parameter");

            assert!(flags.contains(flags::ParamFlags::READ));
            assert!(flags.contains(flags::ParamFlags::WRITE));
            seen.push(flags.contains(flags::ParamFlags::SERIAL));
        }

        // The serial is a difference rather than a state, so what is asserted is
        // that no two updates in a row carry the same one.
        assert_eq!(seen, [true, false, true]);
        Ok(())
    }

    /// A value the *server* set is not one to announce back, so it moves neither
    /// the serial nor the modified flag — otherwise the answer this client is
    /// about to give carries a serial that cancels the one it just took.
    #[test]
    fn a_parameter_accepted_is_not_a_parameter_to_announce() -> Result<()> {
        let mut params = Parameters::new();
        let mut pod = pod::array();

        params.set(
            id::Param::PROPS,
            [pod.clear_mut()
                .embed_object(id::ObjectType::PROPS, id::Param::PROPS, |obj| {
                    obj.property(id::Prop::VOLUME).write(1.0f32)?;
                    Ok(())
                })?],
        )?;

        assert!(params.take_modified());

        let before = params
            .flags()
            .find(|&(id, _)| id == id::Param::PROPS)
            .map(|(_, flags)| flags);

        params.accept(
            id::Param::PROPS,
            [pod.clear_mut()
                .embed_object(id::ObjectType::PROPS, id::Param::PROPS, |obj| {
                    obj.property(id::Prop::VOLUME).write(0.5f32)?;
                    Ok(())
                })?],
        )?;

        assert_eq!(params.get(id::Param::PROPS).len(), 1);
        assert!(!params.take_modified());
        assert_eq!(
            params
                .flags()
                .find(|&(id, _)| id == id::Param::PROPS)
                .map(|(_, flags)| flags),
            before
        );

        Ok(())
    }
}
