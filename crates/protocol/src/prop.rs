use core::{borrow::Borrow, cmp::Ordering};

use alloc::string::String;

use pod::{PodSink, UnsizedWritable, Writable};

macro_rules! properties {
    ($($name:ident = $value:literal;)*) => {
        $(
            #[doc = concat!(" A property with the value `", stringify!($value), "`.`")]
            pub const $name: &Prop = Prop::new($value);
        )*

        impl Prop {
            /// Lookup property.
            pub fn get(name: &str) -> Option<&'static Self> {
                match name {
                    $($value => Some($name),)*
                    _ => None,
                }
            }
        }
    };
}

properties! {
    APPLICATION_ICON_NAME = "application.icon-name";
    APPLICATION_ID = "application.id";
    APPLICATION_NAME = "application.name";
    APPLICATION_PROCESS_BINARY = "application.process.binary";
    APPLICATION_PROCESS_HOST = "application.process.host";
    APPLICATION_PROCESS_ID = "application.process.id";
    APPLICATION_PROCESS_USER = "application.process.user";
    AUDIO_CHANNEL = "audio.channel";
    AUDIO_CHANNELS = "audio.channels";
    AUDIO_POSITION = "audio.position";
    DEVICE_ICON_NAME = "device.icon-name";
    DEVICE_NICK = "device.nick";
    FORMAT_DSP = "format.dsp";
    MEDIA_CATEGORY = "media.category";
    MEDIA_CLASS = "media.class";
    MEDIA_NAME = "media.name";
    MEDIA_ROLE = "media.role";
    MEDIA_TYPE = "media.type";
    METADATA_NAME = "metadata.name";
    LINK_INPUT_NODE = "link.input.node";
    LINK_INPUT_PORT = "link.input.port";
    LINK_OUTPUT_NODE = "link.output.node";
    LINK_OUTPUT_PORT = "link.output.port";
    NODE_ALWAYS_PROCESS = "node.always-process";
    NODE_ASYNC = "node.async";
    NODE_AUTOCONNECT = "node.autoconnect";
    NODE_DESCRIPTION = "node.description";
    NODE_DONT_MOVE = "node.dont-move";
    NODE_GROUP = "node.group";
    NODE_ID = "node.id";
    NODE_LINK_GROUP = "node.link-group";
    NODE_NAME = "node.name";
    NODE_NICK = "node.nick";
    NODE_PASSIVE = "node.passive";
    NODE_TARGET = "node.target";
    NODE_TRIGGER = "node.trigger";
    NODE_VIRTUAL = "node.virtual";
    OBJECT_LINGER = "object.linger";
    OBJECT_PATH = "object.path";
    OBJECT_SERIAL = "object.serial";
    PORT_ALIAS = "port.alias";
    PORT_DIRECTION = "port.direction";
    PORT_GROUP = "port.group";
    PORT_ID = "port.id";
    PORT_MONITOR = "port.monitor";
    PORT_NAME = "port.name";
    STATE_RESTORE_PROPS = "state.restore-props";
    STATE_RESTORE_TARGET = "state.restore-target";
    STREAM_MONITOR = "stream.monitor";
    TARGET_OBJECT = "target.object";
}

/// The key of a property.
#[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
#[repr(transparent)]
pub struct Prop(str);

impl Prop {
    /// Construct a new property.
    pub(crate) const fn new(name: &str) -> &Self {
        // SAFETY: A property is repr transparent over a `str`.
        unsafe { &*(name as *const str as *const Prop) }
    }

    /// Get the string of the property.
    pub const fn as_str(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for Prop {
    #[inline]
    fn eq(&self, other: &str) -> bool {
        &self.0 == other
    }
}

impl PartialOrd<str> for Prop {
    #[inline]
    fn partial_cmp(&self, other: &str) -> Option<Ordering> {
        Some(self.as_str().cmp(other))
    }
}

impl AsRef<Prop> for Prop {
    #[inline]
    fn as_ref(&self) -> &Prop {
        self
    }
}

impl Borrow<str> for Prop {
    #[inline]
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl Borrow<Prop> for String {
    #[inline]
    fn borrow(&self) -> &Prop {
        Prop::new(self.as_str())
    }
}

impl AsRef<Prop> for String {
    #[inline]
    fn as_ref(&self) -> &Prop {
        Prop::new(self.as_str())
    }
}

impl AsRef<Prop> for str {
    #[inline]
    fn as_ref(&self) -> &Prop {
        Prop::new(self)
    }
}

impl UnsizedWritable for Prop {
    const TYPE: pod::Type = str::TYPE;

    #[inline]
    fn size(&self) -> Option<usize> {
        str::size(&self.0)
    }

    #[inline]
    fn write_unsized(&self, writer: impl pod::Writer) -> Result<(), pod::Error> {
        str::write_unsized(&self.0, writer)
    }
}

impl Writable for Prop {
    #[inline]
    fn write_into(&self, pod: &mut impl PodSink) -> Result<(), pod::Error> {
        str::write_into(&self.0, pod)
    }
}
