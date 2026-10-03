use system::SendBuf;

#[test]
fn typed_read_requires_all_bytes_and_preserves_short_input() {
    let mut buf = SendBuf::new();
    assert_eq!(buf.read::<u64>(), None);
    buf.push_bytes(&0x12u8).unwrap();
    assert_eq!(buf.read::<u64>(), None);
    assert_eq!(buf.read::<[u8; 32]>(), None);
    assert_eq!(buf.as_bytes(), &[0x12]);
    buf.extend_from_words(&[0x34u8; 7]).unwrap();
    assert_eq!(
        buf.read::<u64>(),
        Some(u64::from_ne_bytes([
            0x12, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34, 0x34
        ]))
    );
    assert!(buf.is_empty());
    buf.extend_from_words(&[1u8, 2, 3]).unwrap();
    assert_eq!(buf.read::<u8>(), Some(1));
    assert_eq!(buf.read::<u16>(), Some(u16::from_ne_bytes([2, 3])));
    assert!(buf.is_empty());
}
