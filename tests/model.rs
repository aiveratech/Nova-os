#[path = "../src/crypto.rs"]
mod crypto;
#[path = "../src/model.rs"]
mod model;

use model::{crc32, ModelError, NmodModel, MAGIC, QUANT_INT8, VERSION};

fn build_valid_model() -> Vec<u8> {
    let mut payload = Vec::new();
    // W1 (2x4): h0 = x0 + x1, h1 = x2
    payload.extend_from_slice(&[1, 1, 0, 0, 0, 0, 1, 0]);
    // B1 (2 x i32 LE): [0, 0]
    for b in [0i32, 0] {
        payload.extend_from_slice(&b.to_le_bytes());
    }
    // W2 (3x2): c0 = h0, c1 = 2*h0 + h1, c2 = 3*h1
    payload.extend_from_slice(&[1, 0, 2, 1, 0, 3]);
    // B2 (3 x i32 LE): [0, 5, 1]
    for b in [0i32, 5, 1] {
        payload.extend_from_slice(&b.to_le_bytes());
    }

    let mut raw = Vec::new();
    raw.extend_from_slice(&MAGIC);
    raw.extend_from_slice(&VERSION.to_le_bytes());
    raw.push(QUANT_INT8);
    raw.push(0); // flags
    raw.extend_from_slice(&4u16.to_le_bytes()); // in_dim
    raw.extend_from_slice(&2u16.to_le_bytes()); // hidden_dim
    raw.extend_from_slice(&3u16.to_le_bytes()); // out_dim
    raw.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    raw.extend_from_slice(&crc32(&payload).to_le_bytes());
    raw.extend_from_slice(&payload);
    raw
}

#[test]
fn valid_nmod_parses_and_runs_relu_mlp() {
    let raw = build_valid_model();
    let m = NmodModel::parse(&raw).expect("valid model");
    // h0 = 10 + 20 = 30, h1 = ReLU(-5) = 0 -> c0=30, c1=65, c2=1
    assert_eq!(m.infer(&[10, 20, -5, 15]), Ok((1, 65)));
}

#[test]
fn self_test_checks_inference_and_checksum() {
    assert!(model::run_self_test());
}

#[test]
fn demo_inference_uses_the_supplied_int8_input() {
    assert_eq!(model::infer_demo(&[10, 20, -5, 15]), Ok((1, 65)));
    assert_eq!(model::infer_demo(&[5, 5, 20, 0]), Ok((2, 61)));
    assert_eq!(model::infer_demo(&[-10, 2, 40, 1]), Ok((2, 121)));
    assert_eq!(model::infer_demo(&[-128, 127, -128, 127]), Ok((1, 5)));
}

#[test]
fn rejects_corrupt_and_invalid_models() {
    let mut bad_magic = build_valid_model();
    bad_magic[0] = b'X';
    assert_eq!(NmodModel::parse(&bad_magic).err(), Some(ModelError::BadMagic));

    let mut bad_crc = build_valid_model();
    let last = bad_crc.len() - 1;
    bad_crc[last] ^= 0xFF;
    assert_eq!(NmodModel::parse(&bad_crc).err(), Some(ModelError::BadChecksum));

    let mut bad_dim = build_valid_model();
    bad_dim[10..12].copy_from_slice(&99u16.to_le_bytes());
    assert_eq!(NmodModel::parse(&bad_dim).err(), Some(ModelError::DimOutOfBounds));

    let mut short = build_valid_model();
    short.pop();
    assert_eq!(NmodModel::parse(&short).err(), Some(ModelError::LengthMismatch));
}