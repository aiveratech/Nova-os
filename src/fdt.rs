//! Minimal, allocation-free Flattened Device Tree header and structure scanner.
const FDT_MAGIC: u32 = 0xd00d_feed;
const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_NOP: u32 = 4;
const FDT_END: u32 = 9;

pub struct Info {
    pub total_size: usize,
    pub version: usize,
    pub memory_nodes: usize,
}

fn be32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn align4(value: usize) -> Option<usize> {
    value.checked_add(3).map(|v| v & !3)
}

/// Inspect a bootloader-provided FDT. The caller must provide a readable pointer
/// to the complete FDT blob; all offsets inside the blob are bounds checked.
pub unsafe fn inspect(address: usize) -> Option<Info> {
    if address == 0 {
        return None;
    }
    let header = core::slice::from_raw_parts(address as *const u8, 40);
    if be32(header, 0)? != FDT_MAGIC {
        return None;
    }

    let total_size = be32(header, 4)? as usize;
    let struct_offset = be32(header, 8)? as usize;
    let version = be32(header, 20)? as usize;
    let strings_offset = be32(header, 12)? as usize;
    let strings_size = be32(header, 32)? as usize;
    let struct_size = be32(header, 36)? as usize;

    if total_size < 40 || total_size > 16 * 1024 * 1024 {
        return None;
    }
    let blob = core::slice::from_raw_parts(address as *const u8, total_size);
    let structure_end = struct_offset.checked_add(struct_size)?;
    let strings_end = strings_offset.checked_add(strings_size)?;
    if struct_offset < 40 || structure_end > total_size || strings_end > total_size {
        return None;
    }

    let structure = blob.get(struct_offset..structure_end)?;
    let strings = blob.get(strings_offset..strings_end)?;
    let mut cursor = 0usize;
    let mut depth = 0usize;
    let mut memory_nodes = 0usize;

    while cursor.checked_add(4)? <= structure.len() {
        let token = be32(structure, cursor)?;
        cursor += 4;
        match token {
            FDT_BEGIN_NODE => {
                let tail = structure.get(cursor..)?;
                let name_len = tail.iter().position(|b| *b == 0)?;
                let name = &tail[..name_len];
                if name == b"memory" || name.starts_with(b"memory@") {
                    memory_nodes += 1;
                }
                cursor = align4(cursor.checked_add(name_len)?.checked_add(1)?)?;
                depth = depth.checked_add(1)?;
            }
            FDT_END_NODE => {
                if depth == 0 { return None; }
                depth -= 1;
            }
            FDT_PROP => {
                let len = be32(structure, cursor)? as usize;
                let name_offset = be32(structure, cursor.checked_add(4)?)? as usize;
                cursor = cursor.checked_add(8)?;
                let value_end = cursor.checked_add(len)?;
                if value_end > structure.len() { return None; }
                // Validate the property-name offset is inside the strings block.
                if name_offset >= strings.len() { return None; }
                cursor = align4(value_end)?;
                if cursor > structure.len() { return None; }
            }
            FDT_NOP => {}
            FDT_END => return Some(Info { total_size, version, memory_nodes }),
            _ => return None,
        }
        if depth > 64 { return None; }
    }
    None
}
