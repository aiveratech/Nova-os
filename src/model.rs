pub const MAGIC: [u8; 4] = *b"NMOD";
pub const VERSION: u16 = 1;
pub const QUANT_INT8: u8 = 1;
pub const HEADER_LEN: usize = 22;
pub const MAX_IN: usize = 16;
pub const MAX_HIDDEN: usize = 16;
pub const MAX_OUT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelError {
    TooShort,
    BadMagic,
    UnsupportedVersion,
    UnsupportedQuant,
    DimOutOfBounds,
    LengthMismatch,
    BadChecksum,
    UntrustedDigest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelHeader {
    pub in_dim: usize,
    pub hidden_dim: usize,
    pub out_dim: usize,
    pub payload_len: usize,
    pub crc32: u32,
}

pub struct NmodModel<'a> {
    pub header: ModelHeader,
    payload: &'a [u8],
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn build_self_test_model() -> [u8; HEADER_LEN + 34] {
    let mut raw = [0u8; HEADER_LEN + 34];
    raw[0..4].copy_from_slice(&MAGIC);
    raw[4..6].copy_from_slice(&VERSION.to_le_bytes());
    raw[6] = QUANT_INT8;
    raw[8..10].copy_from_slice(&4u16.to_le_bytes());
    raw[10..12].copy_from_slice(&2u16.to_le_bytes());
    raw[12..14].copy_from_slice(&3u16.to_le_bytes());
    raw[14..18].copy_from_slice(&34u32.to_le_bytes());

    let payload = &mut raw[HEADER_LEN..];
    payload[0..8].copy_from_slice(&[1, 1, 0, 0, 0, 0, 1, 0]);
    payload[8..16].copy_from_slice(&[0; 8]);
    payload[16..22].copy_from_slice(&[1, 0, 2, 1, 0, 3]);
    payload[22..26].copy_from_slice(&0i32.to_le_bytes());
    payload[26..30].copy_from_slice(&5i32.to_le_bytes());
    payload[30..34].copy_from_slice(&1i32.to_le_bytes());
    let checksum = crc32(payload);
    raw[18..22].copy_from_slice(&checksum.to_le_bytes());
    raw
}

pub fn infer_demo(input: &[i8; 4]) -> Result<(usize, i32), ModelError> {
    NmodModel::parse(&build_self_test_model())?.infer(input)
}

pub fn verify_digest<'a>(raw: &'a [u8], expected: &[u8; 32]) -> Result<NmodModel<'a>, ModelError> {
    let actual = crate::crypto::sha256(raw);
    if !crate::crypto::constant_time_eq(&actual, expected) {
        return Err(ModelError::UntrustedDigest);
    }
    NmodModel::parse(raw)
}

pub fn run_digest_self_test() -> bool {
    const SELF_TEST_DIGEST: [u8; 32] = [
        0x1d, 0x2a, 0x99, 0x5b, 0x89, 0xeb, 0xde, 0xec, 0x81, 0x3d, 0xe9, 0x12, 0x6e, 0xff, 0x7f,
        0xf3, 0x97, 0x84, 0x9e, 0x19, 0xee, 0x14, 0x01, 0xe0, 0x0a, 0xae, 0x59, 0x10, 0x0c, 0xf2,
        0x38, 0xe5,
    ];
    let mut raw = build_self_test_model();
    if verify_digest(&raw, &SELF_TEST_DIGEST).is_err() {
        return false;
    }
    raw[raw.len() - 1] ^= 1;
    matches!(
        verify_digest(&raw, &SELF_TEST_DIGEST),
        Err(ModelError::UntrustedDigest)
    )
}

fn u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

fn u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn i32_le(buf: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

impl<'a> NmodModel<'a> {
    pub fn parse(raw: &'a [u8]) -> Result<Self, ModelError> {
        if raw.len() < HEADER_LEN {
            return Err(ModelError::TooShort);
        }
        if raw[0..4] != MAGIC {
            return Err(ModelError::BadMagic);
        }
        if u16_le(raw, 4) != VERSION {
            return Err(ModelError::UnsupportedVersion);
        }
        if raw[6] != QUANT_INT8 {
            return Err(ModelError::UnsupportedQuant);
        }
        let in_dim = u16_le(raw, 8) as usize;
        let hidden_dim = u16_le(raw, 10) as usize;
        let out_dim = u16_le(raw, 12) as usize;
        if in_dim == 0 || hidden_dim == 0 || out_dim == 0
            || in_dim > MAX_IN || hidden_dim > MAX_HIDDEN || out_dim > MAX_OUT
        {
            return Err(ModelError::DimOutOfBounds);
        }
        let w1 = hidden_dim.checked_mul(in_dim).ok_or(ModelError::DimOutOfBounds)?;
        let b1 = hidden_dim.checked_mul(4).ok_or(ModelError::DimOutOfBounds)?;
        let w2 = out_dim.checked_mul(hidden_dim).ok_or(ModelError::DimOutOfBounds)?;
        let b2 = out_dim.checked_mul(4).ok_or(ModelError::DimOutOfBounds)?;
        let expected = w1.checked_add(b1).and_then(|v| v.checked_add(w2))
            .and_then(|v| v.checked_add(b2)).ok_or(ModelError::DimOutOfBounds)?;
        let payload_len = u32_le(raw, 14) as usize;
        if payload_len != expected || raw.len() != HEADER_LEN + expected {
            return Err(ModelError::LengthMismatch);
        }
        let payload = &raw[HEADER_LEN..];
        let want_crc = u32_le(raw, 18);
        if crc32(payload) != want_crc {
            return Err(ModelError::BadChecksum);
        }
        Ok(Self {
            header: ModelHeader { in_dim, hidden_dim, out_dim, payload_len, crc32: want_crc },
            payload,
        })
    }

    pub fn infer(&self, input: &[i8]) -> Result<(usize, i32), ModelError> {
        let h = &self.header;
        if input.len() != h.in_dim {
            return Err(ModelError::LengthMismatch);
        }
        let w1_off = 0;
        let b1_off = h.hidden_dim * h.in_dim;
        let w2_off = b1_off + h.hidden_dim * 4;
        let b2_off = w2_off + h.out_dim * h.hidden_dim;

        let mut hidden = [0i32; MAX_HIDDEN];
        for j in 0..h.hidden_dim {
            let mut acc = i32_le(self.payload, b1_off + j * 4);
            for i in 0..h.in_dim {
                acc += (self.payload[w1_off + j * h.in_dim + i] as i8) as i32 * input[i] as i32;
            }
            hidden[j] = if acc > 0 { acc } else { 0 };
        }
        let mut best_cls = 0usize;
        let mut best_score = i32::MIN;
        for k in 0..h.out_dim {
            let mut acc = i32_le(self.payload, b2_off + k * 4);
            for j in 0..h.hidden_dim {
                acc += (self.payload[w2_off + k * h.hidden_dim + j] as i8) as i32 * hidden[j];
            }
            if acc > best_score {
                best_score = acc;
                best_cls = k;
            }
        }
        Ok((best_cls, best_score))
    }
}

pub fn run_self_test() -> bool {
    let mut raw = build_self_test_model();
    let inference_passed = match NmodModel::parse(&raw) {
        Ok(model) => model.infer(&[10, 20, -5, 15]) == Ok((1, 65)),
        Err(_) => false,
    };
    if !inference_passed {
        return false;
    }

    raw[raw.len() - 1] ^= 1;
    matches!(NmodModel::parse(&raw), Err(ModelError::BadChecksum))
}