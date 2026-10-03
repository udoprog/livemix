use pod::{ArrayBuf, DynamicBuf, Slice, Writer};

#[test]
fn write_at_checks_reserved_bytes() {
    let mut buf = ArrayBuf::<64>::from_slice(&[0u8; 8]).unwrap();
    let pos = buf.reserve(&[0u8; 8]).unwrap();
    let err = buf.write_at(pos, &[1u64; 8]).unwrap_err();
    assert_eq!(
        err.to_string(),
        "Expected reserved to write 8 bytes, but found 64"
    );
    assert_eq!(buf.as_bytes(), &[0u8; 16]);
    buf.write_at(pos, &[42u64]).unwrap();
    assert_eq!(&buf.as_bytes()[8..], &42u64.to_ne_bytes());
}

#[test]
fn write_at_checks_capacity_in_bytes() {
    let mut source = ArrayBuf::<16>::from_slice(&[0u8; 4]).unwrap();
    let pos = source.reserve(&[0u8; 8]).unwrap();
    let mut buf = ArrayBuf::<8>::from_slice(&[0u8; 8]).unwrap();
    let err = buf.write_at(pos, &[1u64]).unwrap_err();
    assert_eq!(err.to_string(), "Buffer capacity exceeded");
    assert_eq!(buf.as_bytes(), &[0u8; 8]);
}

#[test]
fn empty_owned_buffers_can_grow() {
    for mut buf in [
        DynamicBuf::from_slice(&[]).unwrap(),
        Slice::empty().to_owned().unwrap(),
    ] {
        assert!(buf.is_empty());
        assert_eq!(buf.as_bytes(), &[]);
        assert_eq!(buf.as_bytes_mut(), &[]);
        buf.extend_from_words(&[42u64]).unwrap();
        assert_eq!(buf.as_bytes(), &42u64.to_ne_bytes());
    }
}
