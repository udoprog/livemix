#[macro_export]
#[doc(hidden)]
macro_rules! __id {
    (
        $(
            $(#[doc = $doc:literal])*
            #[example = $example:ident]
            #[module = $module:path]
            $ty_vis:vis struct $ty:ident {
                $default:ident
                $(,
                    $(#[doc = $field_doc:literal])*
                    $(#[constant = $field_mod:ident :: $field_constant:ident])?
                    $field:ident = $field_value:expr
                )* $(,)?
            }
        )*
    ) => {
        $(
            $(#[doc = $doc])*
            #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            $ty_vis struct $ty(u32);

            impl $ty {
                $(
                    $(#[doc = $field_doc])*
                    $(
                        #[doc = ""]
                        #[doc = concat!("Equivalent to `", stringify!($field_constant), "`.")]
                    )*
                    $ty_vis const $field: Self = Self($field_value);
                )*
            }

            #[doc = concat!(" `SizedWritable` implementation for [`", stringify!($ty), "`].")]
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            /// let mut pod = pod::array();
            #[doc = concat!(" pod.write(", stringify!($ty), "::", stringify!($example), ")?;")]
            /// # Ok::<_, pod::Error>(())
            /// ```
            impl $crate::SizedWritable for $ty {
                const TYPE: $crate::Type = $crate::Type::ID;
                const SIZE: usize = <u32 as $crate::SizedWritable>::SIZE;

                #[inline]
                fn write_sized(&self, writer: impl $crate::Writer) -> Result<(), $crate::Error> {
                    $crate::Id(*self).write_sized(writer)
                }
            }

            impl $crate::Writable for $ty {
                #[inline]
                fn write_into(&self, pod: &mut impl $crate::PodSink) -> Result<(), $crate::Error> {
                    pod.next()?.write_sized(self)
                }
            }

            impl<'de> $crate::Readable<'de> for $ty {
                #[inline]
                fn read_from(pod: &mut impl $crate::PodStream<'de>) -> Result<Self, $crate::Error> {
                    $crate::PodItem::read_sized(pod.next()?)
                }
            }

            #[doc = concat!(" `SizedReadable` implementation for [`", stringify!($ty), "`].")]
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            /// let mut pod = pod::array();
            ///
            #[doc = concat!(" pod.as_mut().write_sized(", stringify!($ty), "::", stringify!($example), ")?;")]
            ///
            #[doc = concat!(" let id = pod.as_ref().read_sized::<", stringify!($ty), ">()?;")]
            #[doc = concat!(" assert_eq!(id, ", stringify!($ty), "::", stringify!($example), ");")]
            ///
            /// let mut pod = pod::array();
            #[doc = concat!(" pod.as_mut().write_sized(", stringify!($ty), "::", stringify!($example), ")?;")]
            ///
            #[doc = concat!(" let id = pod.as_ref().read_sized::<", stringify!($ty), ">()?;")]
            #[doc = concat!(" assert_eq!(id, ", stringify!($ty), "::", stringify!($example), ");")]
            /// # Ok::<_, pod::Error>(())
            /// ```
            ///
            #[doc = concat!(" Unknown identifiers will be decoded as the default value ", stringify!($default), ".")]
            ///
            /// ```
            /// use pod::Id;
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            /// let mut pod = pod::array();
            /// pod.as_mut().write(Id(u32::MAX / 2))?;
            ///
            #[doc = concat!(" let id = pod.as_ref().read_sized::<", stringify!($ty), ">()?;")]
            /// assert!(id.is_invalid());
            /// # Ok::<_, pod::Error>(())
            /// ```
            impl<'de> $crate::SizedReadable<'de> for $ty {
                #[inline]
                fn read_content(reader: impl $crate::Reader<'de>, ty: $crate::Type, len: usize) -> Result<Self, $crate::Error> {
                    let $crate::Id(id) = $crate::Id::<$ty>::read_content(reader, ty, len)?;
                    Ok(id)
                }
            }

            impl $ty {
                /// Test if the identifier is invalid.
                pub fn is_invalid(&self) -> bool {
                    match self.0 {
                        $($field_value => false,)*
                        _ => true,
                    }
                }

                /// Get the identifier value.
                #[inline]
                pub fn into_id(self) -> u32 {
                    self.0
                }

                /// Convert an identifier value into the type.
                #[inline]
                pub fn from_id(value: u32) -> Self {
                    match value {
                        $($field_value => Self::$field,)*
                        _ => Self(value),
                    }
                }
            }

            impl core::default::Default for $ty {
                #[inline]
                fn default() -> Self {
                    Self(0)
                }
            }

            /// The default value of an identifier.
            impl $crate::RawId for $ty {
                #[inline]
                fn into_id(self) -> u32 {
                    <$ty>::into_id(self)
                }

                #[inline]
                fn from_id(value: u32) -> Self {
                    <$ty>::from_id(value)
                }
            }

            impl core::fmt::Debug for $ty {
                #[inline]
                fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                    match self.0 {
                        $($field_value => write!(f, "{}", stringify!($field)),)*
                        _ => write!(f, "{}({})", stringify!($default), self.0),
                    }
                }
            }

            /// Support comparison with a raw identifier.
            impl PartialEq<u32> for $ty {
                #[inline]
                fn eq(&self, other: &u32) -> bool {
                    self.0 == *other
                }
            }
        )*

        #[cfg(all(test, feature = "test-pipewire-sys"))]
        #[test]
        fn test_constants() {
            $($(
                $(
                    assert_eq! {
                        $ty::$field.into_id(), $field_mod::$field_constant,
                        "{}::{} != {}::{}",
                        stringify!($ty), stringify!($field),
                        stringify!($field_mod), stringify!($field_constant)
                    };
                )*
            )*)*
        }
    };
}

pub use __id as id;

#[macro_export]
#[doc(hidden)]
macro_rules! __one_of {
    ($fallback:expr, $value:expr) => {
        $value
    };

    ($fallback:expr, ) => {
        $fallback
    };
}

pub use __one_of as one_of;

#[macro_export]
#[doc(hidden)]
macro_rules! __consts {
    (
        constants;

        $(
            $(#[doc = $doc:literal])*
            #[example = $example:ident]
            #[module = $module:path]
            $ty_vis:vis struct $ty:ident($repr:ty) {
                $default:ident;
                $(
                    $(#[doc = $field_doc:literal])*
                    $(#[display = $display:literal])?
                    $(#[constant = $value_mod:ident :: $value_constant:ident])?
                    $field:ident = $field_value:expr;
                )*
            }
        )*
    ) => {
        $(
            $(#[doc = $doc])*
            #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            #[repr(transparent)]
            $ty_vis struct $ty($repr);

            impl $ty {
                $(
                    $(#[doc = $field_doc])*
                    $ty_vis const $field: Self = Self($field_value);
                )*
            }

            impl $ty {
                /// Test if the identifier is invalid.
                pub fn is_invalid(&self) -> bool {
                    match self.0 {
                        $($field_value => false,)*
                        _ => true,
                    }
                }

                /// Get the identifier value.
                #[inline]
                pub fn into_raw(self) -> $repr {
                    self.0
                }

                /// Convert an identifier value into the type.
                #[inline]
                pub fn from_raw(value: $repr) -> Self {
                    match value {
                        $($field_value => Self::$field,)*
                        _ => Self(value),
                    }
                }
            }

            impl $crate::IntoRaw<$repr> for $ty {
                #[inline]
                fn into_raw(self) -> $repr {
                    $ty::into_raw(self)
                }
            }

            impl core::fmt::Debug for $ty {
                #[inline]
                fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                    match self.0 {
                        $($field_value => write!(f, "{}", stringify!($field)),)*
                        _ => write!(f, "{}({})", stringify!($default), self.0),
                    }
                }
            }

            impl core::fmt::Display for $ty {
                #[inline]
                fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                    match self.0 {
                        $(
                            $field_value => write!(f, "{}", $crate::macros::one_of!(stringify!($field), $($display)*)),
                        )*
                        _ => write!(f, "{}({})", stringify!($default), self.0),
                    }
                }
            }
        )*

        #[cfg(all(test, feature = "test-pipewire-sys"))]
        #[test]
        fn test_sys_consts() {
            $($(
                $(
                    assert_eq! {
                        $ty::$field.into_raw(), $value_mod::$value_constant as $repr,
                        "{}::{} != {}::{}",
                        stringify!($ty), stringify!($flag),
                        stringify!($value_mod), stringify!($value_constant)
                    };
                )*
            )*)*
        }
    };

    (
        readable_writable;

        $(
            $(#[doc = $doc:literal])*
            #[example = $example:ident]
            #[module = $module:path]
            $ty_vis:vis struct $ty:ident($repr:ty) {
                $default:ident;
                $(
                    $(#[$($field_meta:meta)*])*
                    $field:ident = $field_value:expr;
                )*
            }
        )*
    ) => {
        $(
            #[doc = concat!(" `SizedWritable` implementation for [`", stringify!($ty), "`].")]
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            /// let mut pod = pod::array();
            #[doc = concat!(" pod.write(", stringify!($ty), "::", stringify!($example), ")?;")]
            /// # Ok::<_, pod::Error>(())
            /// ```
            impl $crate::SizedWritable for $ty {
                const TYPE: $crate::Type = <$repr as $crate::SizedWritable>::TYPE;
                const SIZE: usize = <$repr as $crate::SizedWritable>::SIZE;

                #[inline]
                fn write_sized(&self, writer: impl $crate::Writer) -> Result<(), $crate::Error> {
                    <$repr as $crate::SizedWritable>::write_sized(&self.0, writer)
                }
            }

            impl $crate::Writable for $ty {
                #[inline]
                fn write_into(&self, pod: &mut impl $crate::PodSink) -> Result<(), $crate::Error> {
                    pod.next()?.write_sized(self)
                }
            }

            impl<'de> $crate::Readable<'de> for $ty {
                #[inline]
                fn read_from(pod: &mut impl $crate::PodStream<'de>) -> Result<Self, $crate::Error> {
                    $crate::PodItem::read_sized(pod.next()?)
                }
            }

            #[doc = concat!(" `SizedReadable` implementation for [`", stringify!($ty), "`].")]
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            /// let mut pod = pod::array();
            ///
            #[doc = concat!(" pod.as_mut().write(", stringify!($ty), "::", stringify!($example), ")?;")]
            ///
            #[doc = concat!(" let flag = pod.as_ref().read_sized::<", stringify!($ty), ">()?;")]
            #[doc = concat!(" assert_eq!(flag, ", stringify!($ty), "::", stringify!($example), ");")]
            ///
            /// let mut pod = pod::array();
            #[doc = concat!(" pod.as_mut().write(", stringify!($ty), "::", stringify!($example), ")?;")]
            ///
            #[doc = concat!(" let flag = pod.as_ref().read_sized::<", stringify!($ty), ">()?;")]
            #[doc = concat!(" assert_eq!(flag, ", stringify!($ty), "::", stringify!($example), ");")]
            /// # Ok::<_, pod::Error>(())
            /// ```
            ///
            #[doc = concat!(" Unknown identifiers will be decoded as the default value ", stringify!($default), ".")]
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            /// let mut pod = pod::array();
            /// pod.as_mut().write(u32::MAX / 2)?;
            ///
            #[doc = concat!(" let id = pod.as_ref().read_sized::<", stringify!($ty), ">()?;")]
            /// assert!(id.is_invalid());
            /// # Ok::<_, pod::Error>(())
            /// ```
            impl<'de> $crate::SizedReadable<'de> for $ty {
                #[inline]
                fn read_content(reader: impl $crate::Reader<'de>, ty: $crate::Type, len: usize) -> Result<Self, $crate::Error> {
                    Ok(Self(<$repr as $crate::SizedReadable<'de>>::read_content(reader, ty, len)?))
                }
            }
        )*
    };

    ($($tt:tt)*) => {
        $crate::macros::consts!(constants; $($tt)*);
        $crate::macros::consts!(readable_writable; $($tt)*);
    };
}

pub use __consts as consts;

#[macro_export]
#[doc(hidden)]
macro_rules! __flags {
    (
        $(
            $(#[doc = $ty_doc:literal])*
            #[examples = [$example0:ident $(, $example:ident)* $(,)?]]
            #[not_set = [$($not_set:ident),* $(,)?]]
            #[module = $module:path]
            $vis:vis struct $ty:ident($repr:ty) {
                $(#[doc = $none_doc:literal])*
                $none:ident;

                $(
                    $(#[doc = $field_doc:literal])*
                    $(#[constant = $flag_mod:ident :: $flag_constant:ident])?
                    $flag:ident = $value:expr;
                )*
            }
        )*
    ) => {
        $(
            $(#[doc = $ty_doc])*
            #[derive(Clone, Copy, PartialEq, Eq)]
            #[repr(transparent)]
            $vis struct $ty($repr);

            impl $ty {
                /// Empty flags.
                $(#[doc = $none_doc])*
                $vis const $none: Self = Self(0);

                /// All flags set.
                $vis const ALL: Self = Self(0 $(| $value)*);

                $(
                    #[doc = concat!("Flag with value `", stringify!($value), "`.")]
                    ///
                    $(#[doc = $field_doc])*
                    $(
                        #[doc = ""]
                        #[doc = concat!("Equivalent to `", stringify!($flag_constant), "`.")]
                    )*
                    $vis const $flag: Self = Self($value);
                )*

                /// Test if the set contains another set.
                ///
                /// # Examples
                ///
                /// ```
                #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
                ///
                #[doc = concat!(" let flags = ", stringify!($ty), "::", stringify!($example0) $(," | ", stringify!($ty), "::", stringify!($example))*, ";")]
                #[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example0), "));")]
                $(#[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example), "));")])*
                $(#[doc = concat!(" assert!(!flags.contains(", stringify!($ty), "::", stringify!($not_set), "));")])*
                /// ```
                #[inline]
                pub fn contains(self, other: Self) -> bool {
                    (self.0 & other.0) == other.0
                }

                /// Test if the set is empty.
                #[inline]
                pub fn is_empty(&self) -> bool {
                    self.0 == 0
                }

                /// The same set with `other` taken out of it, whether or not it
                /// was there.
                ///
                /// Said with a name rather than with `^=`, which toggles: taking
                /// a flag away and flipping it are different acts, and the one
                /// that reads as an operator is the one that was being used for
                /// both.
                ///
                /// # Examples
                ///
                /// ```
                #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
                ///
                #[doc = concat!(" let flags = ", stringify!($ty), "::", stringify!($example0), ";")]
                #[doc = concat!(" let flags = flags.without(", stringify!($ty), "::", stringify!($example0), ");")]
                #[doc = concat!(" assert!(!flags.contains(", stringify!($ty), "::", stringify!($example0), "));")]
                #[doc = concat!(" let flags = flags.without(", stringify!($ty), "::", stringify!($example0), ");")]
                #[doc = concat!(" assert!(!flags.contains(", stringify!($ty), "::", stringify!($example0), "));")]
                /// ```
                #[inline]
                pub fn without(self, other: Self) -> Self {
                    Self(self.0 & !other.0)
                }

                #[doc = concat!(" Convert the flags to a raw ", stringify!($repr), " value.")]
                #[inline]
                $vis fn into_raw(self) -> $repr {
                    self.0
                }

                #[doc = concat!(" Create a new `StreamFlags` from a raw ", stringify!($repr), " value.")]
                #[inline]
                $vis fn from_raw(value: $repr) -> Self {
                    Self(value)
                }

                #[doc = concat!(" Access unknown bits in the flag which carry no meaning.")]
                #[inline]
                $vis fn unknown_bits(&self) -> $repr {
                    self.0 $(& !$value)*
                }
            }

            impl Default for $ty {
                #[inline]
                fn default() -> Self {
                    Self(0)
                }
            }

            #[doc = concat!(" `SizedWritable` implementation for [`", stringify!($ty), "`].")]
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            /// let mut pod = pod::array();
            #[doc = concat!(" pod.write(", stringify!($ty), "::", stringify!($example0), ")?;")]
            /// # Ok::<_, pod::Error>(())
            /// ```
            impl $crate::SizedWritable for $ty {
                const TYPE: $crate::Type = <$repr as $crate::SizedWritable>::TYPE;
                const SIZE: usize = <$repr as $crate::SizedWritable>::SIZE;

                #[inline]
                fn write_sized(&self, writer: impl $crate::Writer) -> Result<(), $crate::Error> {
                    <$repr as $crate::SizedWritable>::write_sized(&self.0, writer)
                }
            }

            impl $crate::Writable for $ty {
                #[inline]
                fn write_into(&self, pod: &mut impl $crate::PodSink) -> Result<(), $crate::Error> {
                    pod.next()?.write_sized(self)
                }
            }

            impl<'de> $crate::Readable<'de> for $ty {
                #[inline]
                fn read_from(pod: &mut impl $crate::PodStream<'de>) -> Result<Self, $crate::Error> {
                    $crate::PodItem::read_sized(pod.next()?)
                }
            }

            #[doc = concat!(" `SizedReadable` implementation for [`", stringify!($ty), "`].")]
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            /// let mut pod = pod::array();
            ///
            #[doc = concat!(" pod.as_mut().write_sized(", stringify!($ty), "::", stringify!($example0), ")?;")]
            ///
            #[doc = concat!(" let flags = pod.as_ref().read_sized::<", stringify!($ty), ">()?;")]
            #[doc = concat!(" assert_eq!(flags, ", stringify!($ty), "::", stringify!($example0), ");")]
            ///
            /// let mut pod = pod::array();
            #[doc = concat!(" pod.as_mut().write_sized(", stringify!($ty), "::", stringify!($example0), ")?;")]
            ///
            #[doc = concat!(" let flags = pod.as_ref().read_sized::<", stringify!($ty), ">()?;")]
            #[doc = concat!(" assert_eq!(flags, ", stringify!($ty), "::", stringify!($example0), ");")]
            /// # Ok::<_, pod::Error>(())
            /// ```
            ///
            /// Unknown representations will be preserved but carry no meaning.
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            /// let mut pod = pod::array();
            #[doc = concat!(" pod.as_mut().write(1 | (1 as ", stringify!($repr), ").rotate_right(2))?;")]
            ///
            #[doc = concat!(" let flags = pod.as_ref().read_sized::<", stringify!($ty), ">()?;")]
            #[doc = concat!(" assert_eq!(flags.unknown_bits(), (1 as ", stringify!($repr), ").rotate_right(2));")]
            /// # Ok::<_, pod::Error>(())
            /// ```
            impl<'de> $crate::SizedReadable<'de> for $ty {
                #[inline]
                fn read_content(reader: impl $crate::Reader<'de>, ty: $crate::Type, len: usize) -> Result<Self, $crate::Error> {
                    Ok(Self(<$repr as $crate::SizedReadable<'de>>::read_content(reader, ty, len)?))
                }
            }

            /// Combine two flags with a bitwise or operation.
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            #[doc = concat!(" let flags = ", stringify!($ty), "::", stringify!($example0) $(," | ", stringify!($ty), "::", stringify!($example))*, ";")]
            #[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example0), "));")]
            $(#[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example), "));")])*
            $(#[doc = concat!(" assert!(!flags.contains(", stringify!($ty), "::", stringify!($not_set), "));")])*
            /// ```
            impl core::ops::BitOr for $ty {
                type Output = Self;

                #[inline]
                fn bitor(self, rhs: Self) -> Self::Output {
                    Self(self.0 | rhs.0)
                }
            }

            /// Test if the flags contain another set.
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            #[doc = concat!(" let flags = ", stringify!($ty), "::", stringify!($example0) $(," | ", stringify!($ty), "::", stringify!($example))*, ";")]
            #[doc = concat!(" assert!(flags & ", stringify!($ty), "::", stringify!($example0), ");")]
            $(#[doc = concat!(" assert!(flags & ", stringify!($ty), "::", stringify!($example), ");")])*
            $(#[doc = concat!(" assert!(!(flags & ", stringify!($ty), "::", stringify!($not_set), "));")])*
            /// ```
            impl core::ops::BitAnd for $ty {
                type Output = bool;

                #[inline]
                fn bitand(self, rhs: Self) -> Self::Output {
                    self.contains(rhs)
                }
            }

            /// Assign value to the flags with a bitwise or assign operation.
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            #[doc = concat!(" let mut flags = ", stringify!($ty), "::", stringify!($example0), ";")]
            #[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example0), "));")]
            $(
                #[doc = concat!(" assert!(!flags.contains(", stringify!($ty), "::", stringify!($example), "));")]
                #[doc = concat!(" flags |= ", stringify!($ty), "::", stringify!($example), ";")]
                #[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example), "));")]
            )*
            $(#[doc = concat!(" assert!(!flags.contains(", stringify!($ty), "::", stringify!($not_set), "));")])*
            /// ```
            impl core::ops::BitOrAssign for $ty {
                #[inline]
                fn bitor_assign(&mut self, rhs: Self) {
                    self.0 |= rhs.0;
                }
            }

            /// Toggle flags with a bitwise exclusive-or assign operation.
            ///
            /// **This toggles rather than clears**, which is what the operator
            /// says and what it did not do: it was written as `&= !rhs`, so
            /// `flags ^= X` took X away whether or not it was there and could
            /// never put it back. A caller wanting that reads better saying so
            /// (`without`), and one that actually wanted a toggle — a serial bit
            /// whose whole meaning is that it differs from last time — got a
            /// value that never moved and no way to tell.
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            #[doc = concat!(" let mut flags = ", stringify!($ty), "::", stringify!($example0), ";")]
            #[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example0), "));")]
            #[doc = concat!(" flags ^= ", stringify!($ty), "::", stringify!($example0), ";")]
            #[doc = concat!(" assert!(!flags.contains(", stringify!($ty), "::", stringify!($example0), "));")]
            #[doc = concat!(" flags ^= ", stringify!($ty), "::", stringify!($example0), ";")]
            #[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example0), "));")]
            /// ```
            impl core::ops::BitXorAssign for $ty {
                #[inline]
                fn bitxor_assign(&mut self, rhs: Self) {
                    self.0 ^= rhs.0;
                }
            }

            #[doc = concat!(" Debug implkementation for `", stringify!($ty), "`.")]
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!(" use ", stringify!($module), "::", stringify!($ty), ";")]
            ///
            #[doc = concat!(" let flags = ", stringify!($ty), "::", stringify!($example0) $(, " | ", stringify!($ty), "::", stringify!($example))*, ";")]
            #[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example0), "));")]
            $(#[doc = concat!(" assert!(flags.contains(", stringify!($ty), "::", stringify!($example), "));")])*
            $(#[doc = concat!(" assert!(!flags.contains(", stringify!($ty), "::", stringify!($not_set), "));")])*
            ///
            /// let string = format!("{flags:?}");
            #[doc = concat!(" let expected = ", stringify!(concat!("{", stringify!($example0) $(, ", ", stringify!($example))*, "}")), ";")]
            /// assert_eq!(string, expected);
            /// ```
            impl core::fmt::Debug for $ty {
                #[inline]
                fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                    struct Ident(&'static str);

                    impl core::fmt::Debug for Ident {
                        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                            write!(f, "{}", self.0)
                        }
                    }

                    struct Extra($repr);

                    impl core::fmt::Debug for Extra {
                        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                            write!(f, "0x{:x}", self.0)
                        }
                    }

                    if self.0 == 0 {
                        return write!(f, "{}", stringify!($none));
                    }

                    let mut f = f.debug_set();

                    let mut first = true;
                    let mut value = self.0;

                    $(
                        if value & $value != 0 {
                            f.entry(&Ident(stringify!($flag)));
                            value &= !$value;
                        }
                    )*

                    if value > 0 {
                        f.entry(&Extra(value));
                    }

                    f.finish()
                }
            }
        )*

        #[cfg(all(test, feature = "test-pipewire-sys"))]
        #[test]
        fn test_constants() {
            $($(
                $(
                    assert_eq! {
                        $ty::$flag.into_raw(), $flag_mod::$flag_constant as $repr,
                        "{}::{} != {}::{}",
                        stringify!($ty), stringify!($flag),
                        stringify!($flag_mod), stringify!($flag_constant)
                    };
                )*
            )*)*
        }
    }
}

pub use __flags as flags;

macro_rules! __encode_into_sized {
    (impl [$($tt:tt)*] $ty:ty $(where $($where:tt)*)?) => {
        impl<$($tt)*> $crate::Writable for $ty
        $(where $($where)*)*
        {
            #[inline]
            fn write_into(&self, pod: &mut impl $crate::PodSink) -> Result<(), $crate::Error> {
                pod.next()?.write_sized(self)
            }
        }
    };

    ($ty:ty) => {
        impl $crate::Writable for $ty {
            #[inline]
            fn write_into(&self, pod: &mut impl $crate::PodSink) -> Result<(), $crate::Error> {
                pod.next()?.write_sized(self)
            }
        }
    };
}

pub(crate) use __encode_into_sized as encode_into_sized;

macro_rules! __decode_from_sized {
    (impl [$($tt:tt)*] $ty:ty $(where $($where:tt)*)?) => {
        impl<'de, $($tt)*> $crate::Readable<'de> for $ty
        $(where $($where)*)*
        {
            #[inline]
            fn read_from(pod: &mut impl $crate::PodStream<'de>) -> Result<Self, $crate::Error> {
                $crate::PodItem::read_sized(pod.next()?)
            }
        }
    };

    ($ty:ty) => {
        impl<'de> $crate::Readable<'de> for $ty {
            #[inline]
            fn read_from(pod: &mut impl $crate::PodStream<'de>) -> Result<Self, $crate::Error> {
                $crate::PodItem::read_sized(pod.next()?)
            }
        }
    };
}

pub(crate) use __decode_from_sized as decode_from_sized;

macro_rules! __decode_from_borrowed {
    ($ty:ty) => {
        impl<'de> $crate::Readable<'de> for &'de $ty {
            #[inline]
            fn read_from(pod: &mut impl $crate::PodStream<'de>) -> Result<Self, $crate::Error> {
                $crate::PodItem::read_unsized(pod.next()?)
            }
        }
    };
}

pub(crate) use __decode_from_borrowed as decode_from_borrowed;

macro_rules! __encode_into_unsized {
    (impl [$($tt:tt)*] $ty:ty $(where $t_key:ident: $($t_bound:tt)*)?) => {
        impl<$($tt)*> $crate::Writable for $ty
        $(
            where
                $t_key: $($t_bound)*
        )*
        {
            #[inline]
            fn write_into(&self, pod: &mut impl $crate::PodSink) -> Result<(), $crate::Error> {
                pod.next()?.write_unsized(self)
            }
        }
    };

    ($ty:ty) => {
        impl $crate::Writable for $ty {
            #[inline]
            fn write_into(&self, pod: &mut impl $crate::PodSink) -> Result<(), $crate::Error> {
                pod.next()?.write_unsized(self)
            }
        }
    };
}

pub(crate) use __encode_into_unsized as encode_into_unsized;

#[macro_export]
#[doc(hidden)]
macro_rules! __tuple_values {
    ($_0:tt) => {
        "(1,)"
    };
    ($_0:tt, $_1:tt) => {
        "(1, \"hello world!\")"
    };
    ($_0:tt, $_1:tt, $_2:tt) => {
        "(1, \"hello world!\", 3)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt) => {
        "(1, \"hello world!\", 3, 4)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt) => {
        "(1, \"hello world!\", 3, 4, 5)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt) => {
        "(1, \"hello world!\", 3, 4, 5, 6)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt, $_6:tt) => {
        "(1, \"hello world!\", 3, 4, 5, 6, 7)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt, $_6:tt, $_7:tt) => {
        "(1, \"hello world!\", 3, 4, 5, 6, 7, 8)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt, $_6:tt, $_7:tt, $_8:tt) => {
        "(1, \"hello world!\", 3, 4, 5, 6, 7, 8, 9)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt, $_6:tt, $_7:tt, $_8:tt, $_9:tt) => {
        "(1, \"hello world!\", 3, 4, 5, 6, 7, 8, 9, 10)"
    };
}

pub(crate) use __tuple_values as tuple_values;

#[macro_export]
#[doc(hidden)]
macro_rules! __tuple_types {
    ($_0:tt) => {
        "(i32,)"
    };
    ($_0:tt, $_1:tt) => {
        "(i32, &str)"
    };
    ($_0:tt, $_1:tt, $_2:tt) => {
        "(i32, &str, i32)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt) => {
        "(i32, &str, i32, i32)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt) => {
        "(i32, &str, i32, i32, i32)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt) => {
        "(i32, &str, i32, i32, i32, i32)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt, $_6:tt) => {
        "(i32, &str, i32, i32, i32, i32, i32)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt, $_6:tt, $_7:tt) => {
        "(i32, &str, i32, i32, i32, i32, i32, i32)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt, $_6:tt, $_7:tt, $_8:tt) => {
        "(i32, &str, i32, i32, i32, i32, i32, i32, i32)"
    };
    ($_0:tt, $_1:tt, $_2:tt, $_3:tt, $_4:tt, $_5:tt, $_6:tt, $_7:tt, $_8:tt, $_9:tt) => {
        "(i32, &str, i32, i32, i32, i32, i32, i32, i32, i32)"
    };
}

pub(crate) use __tuple_types as tuple_types;

macro_rules! __repeat_tuple {
    ($macro:path) => {
        $macro!(1, A, a);
        $macro!(2, A, a, B, b);
        $macro!(3, A, a, B, b, C, c);
        $macro!(4, A, a, B, b, C, c, D, d);
        $macro!(5, A, a, B, b, C, c, D, d, E, e);
        $macro!(6, A, a, B, b, C, c, D, d, E, e, F, f);
        $macro!(7, A, a, B, b, C, c, D, d, E, e, F, f, G, g);
        $macro!(8, A, a, B, b, C, c, D, d, E, e, F, f, G, g, H, h);
        $macro!(9, A, a, B, b, C, c, D, d, E, e, F, f, G, g, H, h, I, i);
    };
}

pub(crate) use __repeat_tuple as repeat_tuple;
