mod choice;
mod object;
mod struct_;

use core::ffi::CStr;

use alloc::format;
use alloc::string::String;

use crate::buf::{ArrayVec, CapacityError};
use crate::{
    ArrayBuf, AsSlice, Bitmap, BufferUnderflow, Builder, ChoiceType, DynamicBuf, Error, ErrorKind,
    Fraction, OwnedBitmap, Pod, Reader, Rectangle, Type, Writer,
};

pub(crate) fn read(value: [u32; 2]) -> u64 {
    // SAFETY: Same size, same supported bit patterns.
    unsafe { (&[value] as *const [u32; 2]).cast::<u64>().read_unaligned() }
}

#[test]
fn sandbox() -> Result<(), Error> {
    let mut pod = crate::array();
    pod.as_mut().write_unsized(Bitmap::new(b"hello world"))?;

    assert_eq!(
        pod.as_ref().read_sized::<OwnedBitmap>()?.as_bytes(),
        b"hello world"
    );
    Ok(())
}

#[inline]
fn write_none() -> Result<Pod<impl AsSlice>, Error> {
    let mut pod = crate::array();
    pod.as_mut().write_none()?;
    Ok(pod.into_pod())
}

#[inline]
fn expected(expected: Type, actual: Type, size: usize) -> ErrorKind {
    ErrorKind::Expected {
        expected,
        actual,
        size,
    }
}

#[inline]
fn expected_number(actual: Type, size: usize) -> ErrorKind {
    ErrorKind::ExpectedNumber { actual, size }
}

#[test]
fn test_push_decode_u64() -> Result<(), Error> {
    let mut buf = ArrayBuf::<128>::new();
    buf.write(&[0x1234567890abcdefu64])?;

    let mut buf = crate::buf::slice(buf.as_bytes());

    let Ok([a, b]) = buf.peek::<[u32; 2]>() else {
        panic!();
    };

    if cfg!(target_endian = "little") {
        assert_eq!(a, 0x90abcdef);
        assert_eq!(b, 0x12345678);
        assert_eq!(0x1234567890abcdefu64, read([a, b]));
    } else {
        assert_eq!(b, 0x90abcdef);
        assert_eq!(a, 0x12345678);
        assert_eq!(0x1234567890abcdefu64, read([b, a]));
    }

    assert_eq!(buf.read::<u64>()?, 0x1234567890abcdef);
    Ok(())
}

#[test]
fn test_write_overflow() -> Result<(), Error> {
    let mut pod = Builder::new(ArrayBuf::<8>::new());
    assert!(pod.as_mut().write_none().is_ok());

    assert_eq!(
        pod.as_mut().write_none().unwrap_err().kind(),
        ErrorKind::CapacityError(CapacityError)
    );
    Ok(())
}

#[test]
fn test_slice_underflow() -> Result<(), Error> {
    let mut buf = crate::buf::slice(&[1, 2, 3]);

    assert_eq!(buf.read::<u8>()?, 1);
    assert_eq!(buf.read::<u8>()?, 2);
    assert_eq!(buf.read::<[u8; 2]>().unwrap_err(), BufferUnderflow);
    assert_eq!(buf.read::<u8>()?, 3);
    assert_eq!(buf.read::<u8>().unwrap_err(), BufferUnderflow);
    Ok(())
}

#[test]
fn test_array_underflow() -> Result<(), Error> {
    let mut buf = crate::buf::slice(&[1, 2, 3]);

    assert_eq!(buf.read::<u8>()?, 1);
    assert_eq!(buf.read::<u8>()?, 2);
    assert_eq!(buf.read::<[u8; 2]>().unwrap_err(), BufferUnderflow);
    assert_eq!(buf.read::<u8>()?, 3);
    assert_eq!(buf.read::<u8>().unwrap_err(), BufferUnderflow);
    Ok(())
}

#[test]
fn test_long() -> Result<(), Error> {
    let pod = write_none()?;

    assert!(pod.as_ref().read_option()?.is_none());

    assert_eq!(
        pod.as_ref().read_sized::<bool>().unwrap_err().kind(),
        expected(Type::BOOL, Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<i32>().unwrap_err().kind(),
        expected_number(Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<i64>().unwrap_err().kind(),
        expected_number(Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<i128>().unwrap_err().kind(),
        expected_number(Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<u32>().unwrap_err().kind(),
        expected_number(Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<u64>().unwrap_err().kind(),
        expected_number(Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<u128>().unwrap_err().kind(),
        expected_number(Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<f32>().unwrap_err().kind(),
        expected(Type::FLOAT, Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<f64>().unwrap_err().kind(),
        expected(Type::DOUBLE, Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_unsized::<CStr>().unwrap_err().kind(),
        expected(Type::STRING, Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_unsized::<[u8]>().unwrap_err().kind(),
        expected(Type::BYTES, Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<Rectangle>().unwrap_err().kind(),
        expected(Type::RECTANGLE, Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<Fraction>().unwrap_err().kind(),
        expected(Type::FRACTION, Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_unsized::<Bitmap>().unwrap_err().kind(),
        expected(Type::BITMAP, Type::NONE, 0)
    );

    assert_eq!(
        pod.as_ref().read_sized::<OwnedBitmap>().unwrap_err().kind(),
        expected(Type::BITMAP, Type::NONE, 0)
    );

    Ok(())
}

#[test]
fn test_array() -> Result<(), Error> {
    let mut pod = crate::array();

    pod.as_mut().write_unsized_array(Type::STRING, 4, |array| {
        array.child().write_unsized("foo")?;
        array.child().write_unsized("bar")?;
        array.child().write_unsized("baz")?;
        Ok(())
    })?;

    let mut array = pod.as_ref().read_array()?;

    assert_eq!(array.len(), 3);
    assert_eq!(array.next()?.unwrap().read_unsized::<CStr>()?, c"foo");
    assert_eq!(array.len(), 2);
    assert_eq!(array.next()?.unwrap().read_unsized::<CStr>()?, c"bar");
    assert_eq!(array.len(), 1);
    assert_eq!(array.next()?.unwrap().read_unsized::<CStr>()?, c"baz");

    assert!(array.is_empty());
    assert_eq!(array.len(), 0);
    Ok(())
}

#[test]
fn array_padded_decode() -> Result<(), Error> {
    let mut pod = crate::array();

    pod.as_mut().write_array(Type::INT, |array| {
        array.child().write_sized(1i32)?;
        array.child().write_sized(2i32)?;
        array.child().write_sized(3i32)?;
        Ok(())
    })?;

    let mut array = pod.as_ref().read_array()?;

    assert!(!array.is_empty());
    assert_eq!(array.next()?.unwrap().read_sized::<i32>()?, 1i32);
    assert_eq!(array.next()?.unwrap().read_sized::<i32>()?, 2i32);
    assert_eq!(array.next()?.unwrap().read_sized::<i32>()?, 3i32);
    assert!(array.is_empty());
    Ok(())
}

#[test]
fn array_decode() -> Result<(), Error> {
    let mut pod = crate::array();

    pod.as_mut().write_array(Type::LONG, |array| {
        array.child().write_sized(1i64)?;
        array.child().write_sized(2i64)?;
        array.child().write_sized(3i64)?;
        Ok(())
    })?;

    let mut array = pod.as_ref().read_array()?;

    assert!(!array.is_empty());
    assert_eq!(array.len(), 3);
    assert_eq!(array.next()?.unwrap().read_sized::<i64>()?, 1i64);
    assert_eq!(array.len(), 2);
    assert_eq!(array.next()?.unwrap().read_sized::<i64>()?, 2i64);
    assert_eq!(array.len(), 1);
    assert_eq!(array.next()?.unwrap().read_sized::<i64>()?, 3i64);
    assert!(array.is_empty());
    assert!(array.next()?.is_none());
    Ok(())
}

#[test]
fn choice_decode() -> Result<(), Error> {
    let mut pod = crate::array();
    pod.as_mut()
        .write_choice(ChoiceType::RANGE, Type::INT, |choice| {
            choice.child().write_sized(10i32)?;
            choice.child().write_sized(0i32)?;
            choice.child().write_sized(30i32)?;
            Ok(())
        })?;

    let mut choice = pod.as_ref().read_choice()?;

    assert_eq!(choice.choice_type(), ChoiceType::RANGE);
    assert_eq!(choice.child_type(), Type::INT);
    assert_eq!(choice.next().unwrap().read_sized::<i32>()?, 10i32);
    assert_eq!(choice.next().unwrap().read_sized::<i32>()?, 0i32);
    assert_eq!(choice.next().unwrap().read_sized::<i32>()?, 30i32);
    Ok(())
}

#[test]
fn object_decode() -> Result<(), Error> {
    let mut pod = crate::array();

    pod.as_mut().write_object(10, 20, |obj| {
        obj.property(1).flags(0b001).write_sized(1i32)?;
        obj.property(2).flags(0b010).write_sized(2i32)?;
        obj.property(3).flags(0b100).write_sized(3i32)?;
        Ok(())
    })?;

    let obj = pod.as_ref().read_object()?.to_owned()?;

    let mut obj = obj.as_ref();
    assert!(!obj.is_empty());

    let p = obj.property()?;
    assert_eq!(p.key::<u32>(), 1);
    assert_eq!(p.flags(), 0b001);
    assert_eq!(p.value().read_sized::<i32>()?, 1);

    let p = obj.property()?;
    assert_eq!(p.key::<u32>(), 2);
    assert_eq!(p.flags(), 0b010);
    assert_eq!(p.value().read_sized::<i32>()?, 2);

    let p = obj.property()?;
    assert_eq!(p.key::<u32>(), 3);
    assert_eq!(p.flags(), 0b100);
    assert_eq!(p.value().read_sized::<i32>()?, 3);

    assert!(obj.is_empty());
    Ok(())
}

#[test]
fn array_string_decode() -> Result<(), Error> {
    let mut pod = crate::array();

    pod.as_mut().write_unsized_array(Type::STRING, 4, |array| {
        array.child().write_unsized("foo")?;
        array.child().write_unsized("bar")?;
        array.child().write_unsized("baz")?;
        Ok(())
    })?;

    assert_eq!(pod.as_buf().len(), 32);

    let mut array = pod.as_ref().read_array()?;
    assert_eq!(array.len(), 3);
    assert_eq!(array.next()?.unwrap().read_unsized::<str>()?, "foo");
    assert_eq!(array.len(), 2);
    assert_eq!(array.next()?.unwrap().read_unsized::<str>()?, "bar");
    assert_eq!(array.len(), 1);
    assert_eq!(array.next()?.unwrap().read_unsized::<str>()?, "baz");
    assert_eq!(array.len(), 0);
    assert!(array.is_empty());
    assert!(array.next()?.is_none());
    Ok(())
}

#[test]
fn string_decode() -> Result<(), Error> {
    let mut pod = crate::array();
    pod.as_mut().write_unsized("foo")?;
    assert_eq!(pod.as_ref().read_unsized::<str>()?, "foo");
    Ok(())
}

#[test]
fn sequence_decode() -> Result<(), Error> {
    let mut pod = crate::array();
    pod.as_mut().write_sequence(|seq| {
        seq.control().write_sized(1i32)?;
        seq.control().write_sized(2i32)?;
        seq.control().write_sized(3i32)?;
        Ok(())
    })?;

    let mut seq = pod.as_ref().read_sequence()?;
    assert!(!seq.is_empty());
    assert_eq!(seq.control()?.value().read_sized::<i32>()?, 1i32);
    assert_eq!(seq.control()?.value().read_sized::<i32>()?, 2i32);
    assert_eq!(seq.control()?.value().read_sized::<i32>()?, 3i32);
    assert!(seq.is_empty());
    Ok(())
}

#[test]
fn test_format_object() -> Result<(), Error> {
    let mut pod = crate::array();

    pod.as_mut().write_object(10, 20, |obj| {
        obj.property(1).flags(0b100).write_sized(1i32)?;
        obj.property(2).flags(0b010).write_sized(2i32)?;

        obj.property(3).flags(0b001).write_struct(|st| {
            st.field().write_sized(*b"hello world")?;
            st.field().write_sized(Rectangle::new(800, 600))?;
            st.field().write_sized(*b"goodbye world")?;
            Ok(())
        })
    })?;

    assert_eq!(
        format!("{pod:?}"),
        "Object { \
            object_type: 10, \
            object_id: 20, \
            properties: [\
                Property { key: 1, flags: 4, value: 1 }, \
                Property { key: 2, flags: 2, value: 2 }, \
                Property { \
                    key: 3, \
                    flags: 1, \
                    value: Struct { \
                        fields: [\
                            b\"hello world\", \
                            Rectangle { width: 800, height: 600 }, \
                            b\"goodbye world\"\
                        ] \
                    } \
                }\
            ] \
        }"
    );
    Ok(())
}

#[test]
fn test_format_array() -> Result<(), Error> {
    let mut pod = crate::array();

    pod.as_mut().write_array(Type::INT, |array| {
        array.child().write_sized(1i32)?;
        array.child().write_sized(2i32)?;
        array.child().write_sized(3i32)?;
        Ok(())
    })?;

    assert_eq!(
        format!("{pod:?}"),
        "Array { child_type: Int, entries: [1, 2, 3] }"
    );
    Ok(())
}

#[test]
fn test_format_buggy() -> Result<(), Error> {
    let mut pod = crate::array();
    pod.as_mut()
        .write_choice(ChoiceType::RANGE, Type::INT, |choice| {
            choice.child().write_sized(10i32)?;
            choice.child().write_sized(30i32)?;
            choice.child().write_sized(0i32)?;
            Ok(())
        })?;

    let mut array = pod.into_buf();

    array.as_bytes_mut()[20] = u8::MAX; // Corrupt the pod.

    let pod = Pod::new(array.as_bytes());
    assert_eq!(
        format!("{pod:?}"),
        "Choice { \
            type: Range, \
            child_type: Unknown(255), \
            child_size: 4, \
            entries: [\
                Err(ReadNotSupported { ty: Unknown(255) }), \
                Err(ReadNotSupported { ty: Unknown(255) }), \
                Err(ReadNotSupported { ty: Unknown(255) })\
            ] \
        }"
    );
    Ok(())
}

#[test]
fn test_array_drop() -> Result<(), Error> {
    let mut array = ArrayVec::<String>::new();
    array.push(String::from("foo"))?;
    array.push(String::from("bar"))?;
    array.push(String::from("baz"))?;
    Ok(())
}

#[test]
fn test_realloc() -> Result<(), Error> {
    let mut buf = DynamicBuf::new();

    for n in 0..128 {
        buf.extend_from_words(&[n])?;
    }

    Ok(())
}

#[test]
fn choice_format() -> Result<(), Error> {
    let mut pod = crate::array();
    pod.as_mut()
        .write_choice(ChoiceType::RANGE, Type::INT, |choice| {
            choice.child().write_sized(10i32)?;
            choice.child().write_sized(0i32)?;
            choice.child().write_sized(30i32)?;
            Ok(())
        })?;

    assert_eq!(
        format!("{pod:?}"),
        "Choice { type: Range, child_type: Int, child_size: 4, entries: [10, 0, 30] }"
    );
    Ok(())
}

#[test]
fn decode_bytes_array() -> Result<(), Error> {
    let mut pod = crate::array();

    pod.as_mut().write_array(Type::INT, |array| {
        array.child().write_sized(1i32)?;
        array.child().write_sized(2i32)?;
        array.child().write_sized(3i32)?;
        Ok(())
    })?;

    let array = pod.as_ref().read_array()?;

    let mut pod2 = crate::array();
    pod2.as_mut().write(array)?;

    let mut array = pod2.as_ref().read_array()?;

    assert!(!array.is_empty());
    assert_eq!(array.len(), 3);

    assert_eq!(array.next()?.unwrap().read_sized::<i32>()?, 1i32);
    assert_eq!(array.next()?.unwrap().read_sized::<i32>()?, 2i32);
    assert_eq!(array.next()?.unwrap().read_sized::<i32>()?, 3i32);

    assert!(array.is_empty());
    assert_eq!(array.len(), 0);
    Ok(())
}

/// **An array packs its children**, so a run of an odd number of four-byte ones
/// is as long as it says it is.
///
/// `f32` used to write a padding word of its own, which is the builder's job and
/// only correct for a pod standing alone: every float in an array took eight
/// bytes while the header went on saying four, so a reader found twice as many
/// children as were written with a zero beside each. What that looked like in
/// practice was a mono `channelVolumes` read as a silent stereo pair.
#[test]
fn an_array_of_floats_is_as_long_as_it_says() {
    use crate::Type;

    for len in 1..=4 {
        let mut pod = crate::array();

        pod.as_mut()
            .write_array(Type::FLOAT, |array| {
                for n in 0..len {
                    array.write(n as f32)?;
                }

                Ok(())
            })
            .unwrap();

        let mut array = pod.as_ref().read_array().unwrap();
        assert_eq!(array.len(), len);

        for n in 0..len {
            let value = array.next().unwrap().unwrap();
            assert_eq!(value.read_sized::<f32>().unwrap(), n as f32);
        }

        assert!(array.is_empty());
    }
}
