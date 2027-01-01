#[path = "../src/crypto.rs"]
mod crypto;
#[path = "../src/model.rs"]
mod model;

#[test]
fn sha256_matches_empty_and_abc_vectors() {
    assert_eq!(
        crypto::sha256(b""),
        [
            0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f,
            0xb9, 0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b,
            0x78, 0x52, 0xb8, 0x55,
        ]
    );
    assert_eq!(
        crypto::sha256(b"abc"),
        [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ]
    );
}

#[test]
fn constant_time_comparison_reports_equal_and_different_digests() {
    let digest = crypto::sha256(b"same");
    assert!(crypto::constant_time_eq(&digest, &digest));

    let mut changed = digest;
    changed[31] ^= 1;
    assert!(!crypto::constant_time_eq(&digest, &changed));
    assert!(crypto::run_self_test());
}

fn build_valid_model() -> [u8; model::HEADER_LEN + 34] {
    let mut raw = [0u8; model::HEADER_LEN + 34];
    raw[0..4].copy_from_slice(&model::MAGIC);
    raw[4..6].copy_from_slice(&model::VERSION.to_le_bytes());
    raw[6] = model::QUANT_INT8;
    raw[8..10].copy_from_slice(&4u16.to_le_bytes());
    raw[10..12].copy_from_slice(&2u16.to_le_bytes());
    raw[12..14].copy_from_slice(&3u16.to_le_bytes());
    raw[14..18].copy_from_slice(&34u32.to_le_bytes());
    let payload = &mut raw[model::HEADER_LEN..];
    payload[0..8].copy_from_slice(&[1, 1, 0, 0, 0, 0, 1, 0]);
    payload[8..16].copy_from_slice(&[0; 8]);
    payload[16..22].copy_from_slice(&[1, 0, 2, 1, 0, 3]);
    payload[22..26].copy_from_slice(&0i32.to_le_bytes());
    payload[26..30].copy_from_slice(&5i32.to_le_bytes());
    payload[30..34].copy_from_slice(&1i32.to_le_bytes());
    let checksum = model::crc32(payload);
    raw[18..22].copy_from_slice(&checksum.to_le_bytes());
    raw
}

#[test]
fn model_digest_verification_rejects_tampering() {
    let mut raw = build_valid_model();
    let expected = crypto::sha256(&raw);
    assert!(model::verify_digest(&raw, &expected).is_ok());

    raw[raw.len() - 1] ^= 1;
    assert_eq!(
        model::verify_digest(&raw, &expected).err(),
        Some(model::ModelError::UntrustedDigest)
    );
    assert!(model::run_digest_self_test());
}
