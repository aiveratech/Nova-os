//! Allocation-free, bounds-checked Flattened Device Tree reader.
use core::option::Option::{None, Some};
const FDT_MAGIC: u32 = 0xd00d_feed;
const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_NOP: u32 = 4;
const FDT_END: u32 = 9;
const MAX_MEMORY_RANGES: usize = 8;
const MAX_RESERVED_RANGES: usize = 16;

#[derive(Clone, Copy, Default)]
pub struct Region { pub base: u64, pub size: u64 }

#[derive(Clone, Copy)]
struct Node {
    address_cells: u32,
    size_cells: u32,
    parent_address_cells: u32,
    parent_size_cells: u32,
    is_memory: bool,
    is_reserved_parent: bool,
    is_reserved_region: bool,
    reg_offset: usize,
    reg_len: usize,
    has_reg: bool,
}
impl Node {
    const EMPTY: Self = Self { address_cells: 2, size_cells: 1, parent_address_cells: 2, parent_size_cells: 1, is_memory: false, is_reserved_parent: false, is_reserved_region: false, reg_offset: 0, reg_len: 0, has_reg: false };
}
pub struct Info {
    pub total_size: usize,
    pub version: usize,
    pub memory_nodes: usize,
    pub memory_range_count: usize,
    pub memory_ranges: [Region; MAX_MEMORY_RANGES],
    pub reserved_range_count: usize,
    pub reserved_ranges: [Region; MAX_RESERVED_RANGES],
    pub memory_base: u64,
    pub memory_size: u64,
}
fn be32(data: &[u8], offset: usize) -> Option<u32> {
    let b = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}
fn align4(value: usize) -> Option<usize> { value.checked_add(3).map(|v| v & !3) }
fn cells_to_u64(data: &[u8], cells: u32) -> Option<u64> {
    if cells == 1 { return Some(be32(data, 0)? as u64); }
    if cells == 2 { return Some(((be32(data, 0)? as u64) << 32) | be32(data, 4)? as u64); }
    None
}
fn append_memory_regions(value: &[u8], address_cells: u32, size_cells: u32, ranges: &mut [Region; MAX_MEMORY_RANGES], count: &mut usize) -> Option<()> {
    let address_bytes = (address_cells as usize).checked_mul(4)?;
    let size_bytes = (size_cells as usize).checked_mul(4)?;
    let tuple_bytes = address_bytes.checked_add(size_bytes)?;
    if tuple_bytes == 0 || value.is_empty() || value.len() % tuple_bytes != 0 { return None; }
    let mut offset = 0usize;
    while offset < value.len() {
        if *count == ranges.len() { return None; }
        let base = cells_to_u64(value.get(offset..)?, address_cells)?;
        let size = cells_to_u64(value.get(offset.checked_add(address_bytes)?..)?, size_cells)?;
        if size == 0 || base.checked_add(size).is_none() { return None; }
        ranges[*count] = Region { base, size };
        *count += 1;
        offset = offset.checked_add(tuple_bytes)?;
    }
    Some(())
}

fn append_memreserve_map(blob: &[u8], offset: usize, limit: usize, ranges: &mut [Region; MAX_RESERVED_RANGES], count: &mut usize) -> Option<usize> {
    if offset < 40 || offset % 8 != 0 || limit > blob.len() || offset >= limit { return None; }
    let mut cursor = offset;
    loop {
        let end = cursor.checked_add(16)?;
        if end > limit { return None; }
        let entry = blob.get(cursor..end)?;
        let address = ((be32(entry, 0)? as u64) << 32) | be32(entry, 4)? as u64;
        let size = ((be32(entry, 8)? as u64) << 32) | be32(entry, 12)? as u64;
        cursor = end;
        if address == 0 && size == 0 { return Some(cursor); }
        if size == 0 || address.checked_add(size).is_none() || *count == ranges.len() {
            return None;
        }
        ranges[*count] = Region { base: address, size };
        *count += 1;
    }
}

fn append_reserved_regions(value: &[u8], address_cells: u32, size_cells: u32, ranges: &mut [Region; MAX_RESERVED_RANGES], count: &mut usize) -> Option<()> {
    let address_bytes = (address_cells as usize).checked_mul(4)?;
    let size_bytes = (size_cells as usize).checked_mul(4)?;
    let tuple_bytes = address_bytes.checked_add(size_bytes)?;
    if tuple_bytes == 0 || value.is_empty() || value.len() % tuple_bytes != 0 { return None; }
    let mut offset = 0usize;
    while offset < value.len() {
        if *count == ranges.len() { return None; }
        let base = cells_to_u64(value.get(offset..)?, address_cells)?;
        let size = cells_to_u64(value.get(offset.checked_add(address_bytes)?..)?, size_cells)?;
        if size == 0 || base.checked_add(size).is_none() { return None; }
        ranges[*count] = Region { base, size };
        *count += 1;
        offset = offset.checked_add(tuple_bytes)?;
    }
    Some(())
}

/// Caller guarantees address points to readable bootloader-provided memory.
pub unsafe fn inspect(address: usize) -> Option<Info> {
    if address == 0 { return None; }
    let header = core::slice::from_raw_parts(address as *const u8, 40);
    if be32(header, 0)? != FDT_MAGIC { return None; }
    let total_size = be32(header, 4)? as usize;
    let struct_offset = be32(header, 8)? as usize;
    let strings_offset = be32(header, 12)? as usize;
    let reserve_offset = be32(header, 16)? as usize;
    let version = be32(header, 20)? as usize;
    let last_comp_version = be32(header, 24)? as usize;
    let strings_size = be32(header, 32)? as usize;
    let struct_size = be32(header, 36)? as usize;
    if total_size < 40 || total_size > 16 * 1024 * 1024 { return None; }
    // This reader consumes the v17 size fields; reject unsupported or inconsistent headers.
    if version < 17 || last_comp_version > version || last_comp_version > 17 { return None; }
    if struct_offset % 4 != 0 || reserve_offset % 8 != 0 { return None; }
    let blob = core::slice::from_raw_parts(address as *const u8, total_size);
    let struct_end = struct_offset.checked_add(struct_size)?;
    let strings_end = strings_offset.checked_add(strings_size)?;
    if struct_offset < 40 || strings_offset < 40 || struct_end > total_size || strings_end > total_size { return None; }
    // The structure and strings blocks are distinct regions in a valid FDT blob.
    if struct_offset < strings_end && strings_offset < struct_end { return None; }
    let structure = blob.get(struct_offset..struct_end)?;
    let strings = blob.get(strings_offset..strings_end)?;
    let mut nodes = [Node::EMPTY; 64];
    let mut depth = 0usize;
    let mut cursor = 0usize;
    let mut memory_nodes = 0usize;
    let mut memory_base = 0u64;
    let mut memory_size = 0u64;
    let mut memory_ranges = [Region::default(); MAX_MEMORY_RANGES];
    let mut memory_range_count = 0usize;
    let mut reserved_ranges = [Region::default(); MAX_RESERVED_RANGES];
    let mut reserved_range_count = 0usize;
    // The reservation map must terminate before the structure block begins.
    let reserve_end = append_memreserve_map(blob, reserve_offset, struct_offset, &mut reserved_ranges, &mut reserved_range_count)?;
    // The reservation map must not alias the strings block either.
    if reserve_offset < strings_end && strings_offset < reserve_end { return None; }
    while cursor.checked_add(4)? <= structure.len() {
        let token = be32(structure, cursor)?;
        cursor += 4;
        match token {
            FDT_BEGIN_NODE => {
                if depth >= nodes.len() { return None; }
                let tail = structure.get(cursor..)?;
                let name_len = tail.iter().position(|b| *b == 0)?;
                let name = &tail[..name_len];
                let inherited = if depth == 0 { Node::EMPTY } else { nodes[depth - 1] };
                nodes[depth] = Node {
                    address_cells: inherited.address_cells,
                    size_cells: inherited.size_cells,
                    parent_address_cells: inherited.address_cells,
                    parent_size_cells: inherited.size_cells,
                    is_memory: name == b"memory" || name.starts_with(b"memory@"),
                    is_reserved_parent: name == b"reserved-memory",
                    is_reserved_region: inherited.is_reserved_parent,
                    reg_offset: 0,
                    reg_len: 0,
                    has_reg: false,
                };
                if nodes[depth].is_memory { memory_nodes += 1; }
                cursor = align4(cursor.checked_add(name_len)?.checked_add(1)?)?;
                depth += 1;
            }
            FDT_END_NODE => {
                if depth == 0 { return None; }
                let node = nodes[depth - 1];
                if node.has_reg {
                    if (node.is_memory || node.is_reserved_region)
                        && (node.parent_address_cells == 0 || node.parent_address_cells > 2
                            || node.parent_size_cells == 0 || node.parent_size_cells > 2) { return None; }
                    if node.reg_len == 0 && (node.is_memory || node.is_reserved_region) { return None; }
                    let reg_end = node.reg_offset.checked_add(node.reg_len)?;
                    let value = structure.get(node.reg_offset..reg_end)?;
                    if node.is_memory {
                        append_memory_regions(value, node.parent_address_cells, node.parent_size_cells, &mut memory_ranges, &mut memory_range_count)?;
                        if memory_range_count > 0 {
                            memory_base = memory_ranges[0].base;
                            memory_size = memory_ranges[0].size;
                        }
                    } else if node.is_reserved_region {
                        append_reserved_regions(value, node.parent_address_cells, node.parent_size_cells, &mut reserved_ranges, &mut reserved_range_count)?;
                    }
                }
                depth -= 1;
            }
            FDT_PROP => {
                if depth == 0 { return None; }
                let len = be32(structure, cursor)? as usize;
                let name_offset = be32(structure, cursor.checked_add(4)?)? as usize;
                cursor = cursor.checked_add(8)?;
                let value_end = cursor.checked_add(len)?;
                if value_end > structure.len() { return None; }
                let value = structure.get(cursor..value_end)?;
                let name_tail = strings.get(name_offset..)?;
                let prop_len = name_tail.iter().position(|b| *b == 0)?;
                let prop_name = &name_tail[..prop_len];
                if prop_name == b"#address-cells" {
                    if len != 4 { return None; }
                    let n = be32(value, 0)?;
                    if n > 4 { return None; }
                    nodes[depth - 1].address_cells = n;
                } else if prop_name == b"#size-cells" {
                    if len != 4 { return None; }
                    let n = be32(value, 0)?;
                    if n > 2 { return None; }
                    nodes[depth - 1].size_cells = n;
                } else if prop_name == b"device_type" {
                    // Some valid trees name RAM nodes generically; device_type is authoritative.
                    if value == b"memory\0" && !nodes[depth - 1].is_memory {
                        nodes[depth - 1].is_memory = true;
                        memory_nodes += 1;
                    }
                } else if prop_name == b"reg" {
                    let node = &mut nodes[depth - 1];
                    if node.has_reg { return None; }
                    node.reg_offset = cursor;
                    node.reg_len = len;
                    node.has_reg = true;
                }
                cursor = align4(value_end)?;
                if cursor > structure.len() { return None; }
            }
            FDT_NOP => {}
            FDT_END => {
                // FDT_END must be the final token in the declared structure block.
                if cursor != structure.len() || depth != 0 || memory_nodes == 0 || memory_size == 0 { return None; }
                return Some(Info { total_size, version, memory_nodes, memory_range_count, memory_ranges, reserved_range_count, reserved_ranges, memory_base, memory_size });
            }
            _ => return None,
        }
    }
    None
}
