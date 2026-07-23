use core::fmt;

/// Failed to parse identifier.
#[derive(Debug)]
#[non_exhaustive]
pub struct ParseIdError;

impl fmt::Display for ParseIdError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invalid identifier")
    }
}

impl core::error::Error for ParseIdError {}

macro_rules! id {
    (
        $($vis:vis struct $name:ident;)*
    ) => {
        $(
            /// A client node identifier.
            #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            #[repr(transparent)]
            pub struct $name(u32);

            impl $name {
                #[doc = concat!(" Create a new `", stringify!($name), "` from a `u32`.")]
                #[inline]
                pub fn new(id: u32) -> Self {
                    Self(id)
                }

                #[doc = concat!(" Convert the `", stringify!($name), "` into a `u32`.")]
                #[inline]
                pub(crate) fn into_u32(self) -> u32 {
                    self.0
                }

                #[doc = concat!(" Get the raw `u32` value of the `", stringify!($name), "`.")]
                #[inline]
                pub fn get(self) -> u32 {
                    self.0
                }

                /// Get the index of the client node.
                ///
                /// Since it was constructed from a `u32`, it can always be
                /// safely coerced into one.
                pub fn index(self) -> usize {
                    self.0 as usize
                }
            }

            impl fmt::Display for $name {
                #[inline]
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    self.0.fmt(f)
                }
            }

            impl fmt::Debug for $name {
                #[inline]
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    self.0.fmt(f)
                }
            }

            impl pod::Writable for $name {
                #[inline]
                fn write_into(&self, pod: &mut impl pod::PodSink) -> Result<(), pod::Error> {
                    pod.next()?.write(self.0)
                }
            }

            impl<'de> pod::Readable<'de> for $name {
                #[inline]
                fn read_from(pod: &mut impl pod::PodStream<'de>) -> Result<Self, pod::Error> {
                    let pod = pod.next()?;
                    Ok($name(pod::PodItem::read_sized(pod)?))
                }
            }

            impl core::str::FromStr for $name {
                type Err = ParseIdError;

                fn from_str(s: &str) -> Result<Self, Self::Err> {
                    let Ok(id) = s.parse::<u32>() else {
                        return Err(ParseIdError);
                    };

                    Ok(Self::new(id))
                }
            }
        )*
    }
}

id! {
    pub struct LocalId;
    pub struct GlobalId;
}

impl GlobalId {
    /// An invalid global ID.
    pub const INVALID: Self = Self(u32::MAX);
}
