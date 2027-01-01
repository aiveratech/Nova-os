extern crate std;
use std::vec::Vec;

#[path = "../src/fdt.rs"]
mod fdt;

const BEGIN_NODE: u32 = 1;
const END_NODE: u32 = 2;
const PROP: u32 = 3;
const END: u32 = 9;

fn push_u32(out: &mut Vec<u8>, value: u32) { out.extend_from_slice(&value.to_be_bytes()); }
fn pad4(out: &mut Vec<u8>) { while out.len() % 4 != 0 { out.push(0); } }
fn begin_node(out: &mut Vec<u8>, name: &str) {
    push_u32(out, BEGIN_NODE);
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    pad4(out);
}
fn prop(out: &mut Vec<u8>, name_offset: u32, value: &[u8]) {
    push_u32(out, PROP);
    push_u32(out, value.len() as u32);
    push_u32(out, name_offset);
    out.extend_from_slice(value);
    pad4(out);
}
fn be(value: u32) -> [u8; 4] { value.to_be_bytes() }

fn synthetic_tree() -> Vec<u8> {
    let strings = b"#address-cells\0#size-cells\0reg\0device_type\0";
    let address_cells = 0u32;
    let size_cells = 15u32;
    let reg = 27u32;
    let device_type = 31u32;
    let mut structure = Vec::new();
    begin_node(&mut structure, "");
    prop(&mut structure, address_cells, &be(2));
    prop(&mut structure, size_cells, &be(2));
    begin_node(&mut structure, "pcie@0");
    prop(&mut structure, address_cells, &be(3));
    prop(&mut structure, size_cells, &be(2));
    push_u32(&mut structure, END_NODE);
    begin_node(&mut structure, "ram-bank");
    let mut reg_value = Vec::new();
    reg_value.extend_from_slice(&0x4000_0000u64.to_be_bytes());
    reg_value.extend_from_slice(&0x2000_0000u64.to_be_bytes());
    prop(&mut structure, reg, &reg_value);
    prop(&mut structure, device_type, b"memory\0");
    push_u32(&mut structure, END_NODE);
    begin_node(&mut structure, "reserved-memory");
    prop(&mut structure, address_cells, &be(2));
    prop(&mut structure, size_cells, &be(2));
    begin_node(&mut structure, "reserved@41000000");
    let mut reserved_reg = Vec::new();
    reserved_reg.extend_from_slice(&0x4100_0000u64.to_be_bytes());
    reserved_reg.extend_from_slice(&0x1000u64.to_be_bytes());
    prop(&mut structure, reg, &reserved_reg);
    push_u32(&mut structure, END_NODE);
    push_u32(&mut structure, END_NODE);
    push_u32(&mut structure, END_NODE);
    push_u32(&mut structure, END);
    let struct_offset = 56usize;
    let strings_offset = struct_offset + structure.len();
    let total_size = strings_offset + strings.len();
    let mut blob = Vec::with_capacity(total_size);
    for value in [0xd00d_feed, total_size as u32, struct_offset as u32, strings_offset as u32, 40, 17, 16, 0, strings.len() as u32, structure.len() as u32] {
        push_u32(&mut blob, value);
    }
    blob.extend_from_slice(&[0; 16]);
    blob.extend_from_slice(&structure);
    blob.extend_from_slice(strings);
    blob
}

#[test]
fn accepts_three_cell_pci_and_reg_before_device_type() {
    let blob = synthetic_tree();
    let info = unsafe { fdt::inspect(blob.as_ptr() as usize) }.expect("synthetic FDT should parse");
    assert_eq!(info.total_size, blob.len());
    assert_eq!(info.version, 17);
    assert_eq!(info.memory_nodes, 1);
    assert_eq!(info.memory_range_count, 1);
    assert_eq!(info.memory_ranges[0].base, 0x4000_0000);
    assert_eq!(info.memory_ranges[0].size, 0x2000_0000);
    assert_eq!(info.memory_base, 0x4000_0000);
    assert_eq!(info.memory_size, 0x2000_0000);
}


fn ram_reg_offset(blob: &[u8]) -> usize {
    let mut pattern = Vec::new();
    pattern.extend_from_slice(&0x4000_0000u64.to_be_bytes());
    pattern.extend_from_slice(&0x2000_0000u64.to_be_bytes());
    blob.windows(pattern.len()).position(|window| window == pattern.as_slice())
        .expect("RAM reg tuple must exist in synthetic tree")
}

#[test]
fn rejects_zero_sized_ram_region() {
    let mut blob = synthetic_tree();
    let offset = ram_reg_offset(&blob);
    blob[offset + 8..offset + 16].copy_from_slice(&0u64.to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}

#[test]
fn rejects_overflowing_ram_region() {
    let mut blob = synthetic_tree();
    let offset = ram_reg_offset(&blob);
    blob[offset..offset + 8].copy_from_slice(&u64::MAX.to_be_bytes());
    blob[offset + 8..offset + 16].copy_from_slice(&2u64.to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}

#[test]
fn extracts_reserved_memory_child_regions() {
    let blob = synthetic_tree();
    let info = unsafe { fdt::inspect(blob.as_ptr() as usize) }.expect("synthetic FDT should parse");
    assert_eq!(info.reserved_range_count, 1);
    assert_eq!(info.reserved_ranges[0].base, 0x4100_0000);
    assert_eq!(info.reserved_ranges[0].size, 0x1000);
}


#[test]
fn rejects_duplicate_reg_property_on_memory_node() {
    let mut blob = synthetic_tree();
    let marker = [
        0, 0, 0, PROP as u8,
        0, 0, 0, 16,
        0, 0, 0, 27,
    ];
    let offset = blob.windows(marker.len())
        .position(|window| window == marker)
        .expect("RAM reg property header must exist");
    let property_end = offset + 12 + 16;
    let duplicate = blob[offset..property_end].to_vec();
    blob.splice(property_end..property_end, duplicate);
    let struct_size = u32::from_be_bytes(blob[36..40].try_into().unwrap()) + 28;
    blob[36..40].copy_from_slice(&struct_size.to_be_bytes());
    let strings_offset = u32::from_be_bytes(blob[12..16].try_into().unwrap()) + 28;
    blob[12..16].copy_from_slice(&strings_offset.to_be_bytes());
    let total_size = u32::from_be_bytes(blob[4..8].try_into().unwrap()) + 28;
    blob[4..8].copy_from_slice(&total_size.to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}


#[test]
fn accepts_memory_node_name_without_device_type() {
    let mut blob = synthetic_tree();
    let old = b"ram-bank";
    let new = b"memory@0";
    assert_eq!(old.len(), new.len());
    let offset = blob.windows(old.len()).position(|w| w == old)
        .expect("generic RAM node name must exist");
    blob[offset..offset + old.len()].copy_from_slice(new);
    let device_type = b"memory\0";
    let device_offset = blob.windows(device_type.len()).position(|w| w == device_type)
        .expect("device_type value must exist");
    blob[device_offset..device_offset + device_type.len()].fill(0);
    let info = unsafe { fdt::inspect(blob.as_ptr() as usize) }.expect("named RAM node should parse");
    assert_eq!(info.memory_nodes, 1);
    assert_eq!(info.memory_base, 0x4000_0000);
}

#[test]
fn rejects_unknown_structure_token() {
    let mut blob = synthetic_tree();
    let structure_offset = u32::from_be_bytes(blob[8..12].try_into().unwrap()) as usize;
    blob[structure_offset..structure_offset + 4].copy_from_slice(&0xfeed_beefu32.to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}


#[test]
fn rejects_missing_memreserve_terminator() {
    let mut blob = synthetic_tree();
    // The reservation map starts at byte 40; its terminator occupies bytes 40..56.
    blob[40..48].copy_from_slice(&0x4000_0000u64.to_be_bytes());
    blob[48..56].copy_from_slice(&0x1000u64.to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}

#[test]
fn rejects_zero_sized_memreserve_entry() {
    let mut blob = synthetic_tree();
    blob[40..48].copy_from_slice(&0x4000_0000u64.to_be_bytes());
    // Size remains zero: this is not a valid terminator because address is nonzero.
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}

#[test]
fn rejects_overflowing_memreserve_entry() {
    let mut blob = synthetic_tree();
    blob[40..48].copy_from_slice(&u64::MAX.to_be_bytes());
    blob[48..56].copy_from_slice(&2u64.to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}

#[test]
fn rejects_structure_block_with_trailing_token_after_end() {
    let mut blob = synthetic_tree();
    let structure_size = u32::from_be_bytes(blob[36..40].try_into().unwrap()) as usize;
    let strings_offset = u32::from_be_bytes(blob[12..16].try_into().unwrap()) as usize;
    blob.splice(strings_offset..strings_offset, [0, 0, 0, 4]);
    blob[36..40].copy_from_slice(&((structure_size + 4) as u32).to_be_bytes());
    blob[12..16].copy_from_slice(&((strings_offset + 4) as u32).to_be_bytes());
    let total_size = blob.len() as u32;
    blob[4..8].copy_from_slice(&total_size.to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}

#[test]
fn rejects_structure_block_overlapping_strings_block() {
    let mut blob = synthetic_tree();
    let structure_offset = u32::from_be_bytes(blob[8..12].try_into().unwrap());
    blob[12..16].copy_from_slice(&(structure_offset + 4).to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}

#[test]
fn rejects_misaligned_structure_offset() {
    let mut blob = synthetic_tree();
    blob[8..12].copy_from_slice(&57u32.to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}

#[test]
fn rejects_structure_block_outside_total_size() {
    let mut blob = synthetic_tree();
    let invalid_offset = (blob.len() as u32) - 4;
    blob[8..12].copy_from_slice(&invalid_offset.to_be_bytes());
    assert!(unsafe { fdt::inspect(blob.as_ptr() as usize) }.is_none());
}