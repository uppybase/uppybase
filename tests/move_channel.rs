use app::support::move_channel::{self, CHUNK, ChannelError, Keys};

fn keys() -> Keys {
    Keys::from_code(&move_channel::new_code()).expect("a fresh code is a valid one")
}

fn sealed_stream(keys: &Keys, pieces: &[&[u8]]) -> Vec<Vec<u8>> {
    let mut sealer = keys.sealer();
    let mut frames = vec![sealer.header().to_vec()];

    for (index, piece) in pieces.iter().enumerate() {
        frames.push(sealer.seal(piece, index == pieces.len() - 1));
    }

    frames
}

#[test]
fn a_code_survives_being_copied_with_spaces_and_capitals() {
    let code = move_channel::new_code();
    let keys = Keys::from_code(&code).unwrap();
    let copied = Keys::from_code(&format!(
        "  {}\n",
        code.to_uppercase().replace("UPPYMOVE-", "uppymove-")
    ))
    .unwrap();

    assert_eq!(keys.open(&copied.seal(b"hello")).unwrap(), b"hello");
    assert!(Keys::from_code("uppymove-tooshort").is_none());
    assert!(Keys::from_code(&code[..code.len() - 1]).is_none());
    assert!(Keys::from_code("not a code").is_none());
}

#[test]
fn a_signature_covers_every_part_of_the_request() {
    let keys = keys();
    let signature = keys.sign("POST", "/move/manifest", 1_000, "abc", b"{}");

    assert!(keys.verifies("POST", "/move/manifest", 1_000, "abc", b"{}", &signature));
    assert!(!keys.verifies("POST", "/move/dump", 1_000, "abc", b"{}", &signature));
    assert!(!keys.verifies("POST", "/move/manifest", 1_001, "abc", b"{}", &signature));
    assert!(!keys.verifies("POST", "/move/manifest", 1_000, "abd", b"{}", &signature));
    assert!(!keys.verifies("POST", "/move/manifest", 1_000, "abc", b"{ }", &signature));
    assert!(!keys.verifies("POST", "/move/manifes", 1_000, "tabc", b"{}", &signature));
    assert!(!self::keys().verifies("POST", "/move/manifest", 1_000, "abc", b"{}", &signature));
    assert!(!keys.verifies("POST", "/move/manifest", 1_000, "abc", b"{}", "not hex"));
}

#[test]
fn a_sealed_message_opens_only_with_the_same_code_and_unchanged() {
    let keys = keys();
    let sealed = keys.seal(b"the key to everything");

    assert_eq!(keys.open(&sealed).unwrap(), b"the key to everything");
    assert_eq!(self::keys().open(&sealed), Err(ChannelError::Tampered));

    let mut changed = sealed.clone();
    *changed.last_mut().unwrap() ^= 1;
    assert_eq!(keys.open(&changed), Err(ChannelError::Tampered));
    assert!(!sealed.windows(7).any(|window| window == b"the key"));
}

#[test]
fn a_message_of_any_size_seals_and_opens() {
    let keys = keys();

    for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK + 17] {
        let message = vec![42_u8; size];

        assert_eq!(keys.open(&keys.seal(&message)).unwrap(), message, "{size} bytes");
    }
}

#[test]
fn a_stream_opens_whatever_way_its_bytes_arrive() {
    let keys = keys();
    let big = vec![7_u8; CHUNK];
    let wire: Vec<u8> = sealed_stream(&keys, &[&big, b"middle", b""]).concat();

    for step in [1, 7, 4096, wire.len()] {
        let mut opener = keys.opener();
        let mut opened = Vec::new();

        for bytes in wire.chunks(step) {
            for piece in opener.push(bytes).unwrap() {
                opened.extend(piece);
            }
        }

        opener.finish().unwrap();
        assert_eq!(opened.len(), CHUNK + 6);
        assert_eq!(&opened[CHUNK..], b"middle");
    }
}

#[test]
fn a_stream_that_is_cut_short_reordered_or_extended_is_refused() {
    let keys = keys();
    let frames = sealed_stream(&keys, &[b"one", b"two", b"three"]);

    let mut cut = keys.opener();
    cut.push(&frames[..3].concat()).unwrap();
    assert_eq!(cut.finish(), Err(ChannelError::Truncated));

    let mut half = keys.opener();
    let whole = frames.concat();
    half.push(&whole[..whole.len() - 4]).unwrap();
    assert_eq!(half.finish(), Err(ChannelError::Truncated));

    let swapped = [&frames[0][..], &frames[2][..], &frames[1][..], &frames[3][..]].concat();
    assert_eq!(keys.opener().push(&swapped), Err(ChannelError::Tampered));

    let extended = [&whole[..], &frames[1][..]].concat();
    assert_eq!(keys.opener().push(&extended), Err(ChannelError::Tampered));

    let dropped = [&frames[0][..], &frames[1][..], &frames[3][..]].concat();
    assert_eq!(keys.opener().push(&dropped), Err(ChannelError::Tampered));
}
