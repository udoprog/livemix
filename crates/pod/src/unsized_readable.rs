use core::ffi::CStr;

use crate::{Bitmap, BufferUnderflow, Error, ErrorKind, Reader, Type};

mod sealed {
    use core::ffi::CStr;

    use super::Bitmap;

    pub trait Sealed {}

    impl Sealed for Bitmap {}
    impl Sealed for [u8] {}
    impl Sealed for CStr {}
    impl Sealed for str {}
}

/// A trait for unsized types that can be decoded.
pub trait UnsizedReadable<'de>
where
    Self: self::sealed::Sealed,
{
    const TYPE: Type;

    #[doc(hidden)]
    fn read_content(reader: impl Reader<'de>, size: usize) -> Result<&'de Self, Error>;
}

/// [`UnsizedReadable`] implementation for an unsized [`CStr`].
///
/// # Examples
///
/// ```
/// use core::ffi::CStr;
/// let mut pod = pod::array();
/// pod.as_mut().write_unsized(c"hello world")?;
/// assert_eq!(pod.as_ref().read_unsized::<CStr>()?, c"hello world");
/// # Ok::<_, pod::Error>(())
/// ```
impl<'de> UnsizedReadable<'de> for CStr {
    const TYPE: Type = Type::STRING;

    #[inline]
    fn read_content(mut reader: impl Reader<'de>, size: usize) -> Result<&'de Self, Error> {
        let slice = reader.split(size).ok_or(BufferUnderflow)?;

        let Ok(str) = Self::from_bytes_with_nul(slice.as_bytes()) else {
            return Err(Error::new(ErrorKind::NonTerminatedString));
        };

        Ok(str)
    }
}

/// [`UnsizedReadable`] implementation for an unsized [`str`].
///
/// # Examples
///
/// ```
/// let mut pod = pod::array();
/// pod.as_mut().write_unsized("hello world")?;
/// assert_eq!(pod.as_ref().read_unsized::<str>()?, "hello world");
/// # Ok::<_, pod::Error>(())
/// ```
impl<'de> UnsizedReadable<'de> for str {
    const TYPE: Type = Type::STRING;

    #[inline]
    fn read_content(mut reader: impl Reader<'de>, size: usize) -> Result<&'de str, Error> {
        let slice = reader.split(size).ok_or(BufferUnderflow)?;
        Ok(read_string(slice.as_bytes())?)
    }
}

/// [`UnsizedReadable`] implementation for an unsized `[u8]`.
///
/// # Examples
///
/// ```
/// let mut pod = pod::array();
/// pod.as_mut().write_unsized(&b"hello world"[..])?;
/// assert_eq!(pod.as_ref().read_unsized::<[u8]>()?, b"hello world");
/// # Ok::<_, pod::Error>(())
/// ```
impl<'de> UnsizedReadable<'de> for [u8] {
    const TYPE: Type = Type::BYTES;

    #[inline]
    fn read_content(mut reader: impl Reader<'de>, size: usize) -> Result<&'de [u8], Error> {
        Ok(reader.split(size).ok_or(BufferUnderflow)?.as_bytes())
    }
}

/// [`UnsizedReadable`] implementation for an unsized [`Bitmap`].
///
/// # Examples
///
/// ```
/// use pod::{Bitmap, Pod};
///
/// let mut pod = pod::array();
/// pod.as_mut().write_unsized(Bitmap::new(b"asdfasdf"))?;
/// assert_eq!(pod.as_ref().read_unsized::<Bitmap>()?, b"asdfasdf");
/// # Ok::<_, pod::Error>(())
/// ```
impl<'de> UnsizedReadable<'de> for Bitmap {
    const TYPE: Type = Type::BITMAP;

    #[inline]
    fn read_content(mut reader: impl Reader<'de>, size: usize) -> Result<&'de Self, Error> {
        Ok(Bitmap::new(
            reader.split(size).ok_or(BufferUnderflow)?.as_bytes(),
        ))
    }
}

fn read_string(bytes: &[u8]) -> Result<&str, Error> {
    let bytes = match bytes {
        [head @ .., 0] => head,
        _ => return Err(Error::new(ErrorKind::NonTerminatedString)),
    };

    let Ok(str) = str::from_utf8(bytes) else {
        return Err(Error::new(ErrorKind::NotUtf8));
    };

    Ok(str)
}
