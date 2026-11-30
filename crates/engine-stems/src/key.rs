//! Reads the stems key from a local Engine DJ ARM64 Mach-O binary.
//!
//! The binary is decoded, never executed. Only the known initializer layout is
//! supported; unknown layouts fail closed. Key bytes are returned to the cipher
//! and never formatted.

use anyhow::{Context, Result, bail, ensure};
use object::{
    Endianness, U32,
    macho::{CPU_TYPE_ARM64, IndirectSymbol, MachHeader64, Section64},
    read::macho::{FatArch, MachHeader, MachOFatFile32, Section, Segment},
};
use std::collections::{BTreeMap, BTreeSet};
use yaxpeax_arch::{Decoder, U8Reader};
use yaxpeax_arm::armv8::a64::{InstDecoder, Instruction, Opcode, Operand, ShiftStyle};

pub(crate) const KEY_LEN: usize = 16;

type Header = MachHeader64<Endianness>;

/// Extracts the key from a thin ARM64 binary or a universal binary's ARM64 slice.
pub(crate) fn extract(data: &[u8]) -> Result<[u8; KEY_LEN]> {
    if let Ok(fat) = MachOFatFile32::parse(data) {
        let arch = fat
            .arches()
            .iter()
            .find(|arch| arch.cputype() == CPU_TYPE_ARM64)
            .context("Engine DJ binary has no ARM64 slice")?;
        return extract_thin(arch.data(data).context("reading the ARM64 slice")?);
    }
    extract_thin(data)
}

struct Image<'data> {
    endian: Endianness,
    sections: Vec<&'data Section64<Endianness>>,
    /// Addresses of the stubs that call the imported AES initializer.
    aes_init_stubs: BTreeSet<u64>,
}

fn parse(data: &[u8]) -> Result<Image<'_>> {
    let header = Header::parse(data, 0).context("parsing Engine DJ Mach-O binary")?;
    let endian = header.endian().context("parsing Engine DJ Mach-O binary")?;
    ensure!(
        header.cputype(endian) == CPU_TYPE_ARM64,
        "unsupported Engine DJ architecture; select a macOS binary with an ARM64 slice (Engine DJ Desktop, verified against 5.1.0)"
    );
    let mut sections: Vec<&Section64<Endianness>> = Vec::new();
    let mut symbols = None;
    let mut indirect: Option<&[U32<Endianness, IndirectSymbol>]> = None;
    let mut commands = header.load_commands(endian, data, 0)?;
    while let Some(command) = commands.next()? {
        if let Some((segment, section_data)) = command.segment_64()? {
            sections.extend(segment.sections(endian, section_data)?);
        } else if let Some(table) = command.symtab()? {
            symbols = Some(table.symbols::<Header, _>(endian, data)?);
        } else if let Some(table) = command.dysymtab()? {
            indirect = Some(table.indirect_symbols(endian, data)?);
        }
    }
    let (Some(symbols), Some(indirect)) = (symbols, indirect) else {
        bail!("Engine DJ binary is missing import tables");
    };
    let mut aes_init_stubs = BTreeSet::new();
    for section in &sections {
        let stride = u64::from(section.symbol_stub_size(endian));
        if stride == 0 {
            continue;
        }
        let entries = section
            .indirect_symbols(endian, indirect)
            .context("invalid indirect symbol index")?;
        for (index, entry) in (0u64..).zip(entries) {
            let symbol = entry.get(endian).0 as usize;
            let name = symbols
                .symbol(object::SymbolIndex(symbol))
                .ok()
                .and_then(|symbol| symbols.strings().get(symbol.n_strx.get(endian)).ok());
            if name == Some(b"_av_aes_init".as_slice()) {
                aes_init_stubs.insert(
                    section
                        .addr(endian)
                        .wrapping_add(index.wrapping_mul(stride)),
                );
            }
        }
    }
    ensure!(
        !aes_init_stubs.is_empty(),
        "Engine DJ binary has no av_aes_init import"
    );
    Ok(Image {
        endian,
        sections,
        aes_init_stubs,
    })
}

fn extract_thin(data: &[u8]) -> Result<[u8; KEY_LEN]> {
    let image = parse(data)?;
    let section = image
        .sections
        .iter()
        .find(|section| section.name() == b"__text")
        .context("Engine DJ binary is missing __text")?;
    let text = section
        .data(image.endian, data, u64::from(section.offset(image.endian)))
        .ok()
        .context("reading Engine DJ instructions")?;
    let base: u64 = section.addr(image.endian);
    let address = |offset: usize| base.wrapping_add(offset as u64);

    // Locate the global key object passed to av_aes_init, then require the
    // initializer to reference that same object after building its stack bytes.
    let mut key_objects = BTreeSet::new();
    for offset in (0..text.len() / 4).map(|index| index * 4) {
        let Some(target) = call_target(text, offset) else {
            continue;
        };
        if !image
            .aes_init_stubs
            .contains(&address(offset).wrapping_add_signed(target))
        {
            continue;
        }
        key_objects.extend(
            (offset.saturating_sub(48)..offset)
                .step_by(4)
                .filter_map(|at| global_address(text, at, address(at))),
        );
    }

    let mut key = None;
    for offset in (0..text.len() / 4).map(|index| index * 4) {
        if !decode(text, offset).is_some_and(|instruction| moved_immediate(&instruction).is_some())
        {
            continue;
        }
        let Some((candidate, call)) = initializer_key(&text[offset..text.len().min(offset + 1024)])
        else {
            continue;
        };
        let references_key = (offset + call..text.len().min(offset + call + 256))
            .step_by(4)
            .filter_map(|at| global_address(text, at, address(at)))
            .any(|object| key_objects.contains(&object));
        if references_key {
            ensure!(
                key.is_none_or(|known| known == candidate),
                "ambiguous Engine DJ key initializers"
            );
            key = Some(candidate);
        }
    }
    key.context(
        "no supported Engine DJ AES key initializer found. This build extracts the \
         stack-constructed key (XOR or subtract byte deobfuscation) used by Engine DJ \
         Desktop, verified against version 5.1.0. A different or newer key layout is not \
         yet supported; please report the Engine DJ version.",
    )
}

fn decode(code: &[u8], offset: usize) -> Option<Instruction> {
    let word = code.get(offset..offset.checked_add(4)?)?;
    InstDecoder::default().decode(&mut U8Reader::new(word)).ok()
}

fn call_target(code: &[u8], offset: usize) -> Option<i64> {
    match decode(code, offset)? {
        Instruction {
            opcode: Opcode::BL,
            operands: [Operand::PCOffset(target), ..],
        } => Some(target),
        _ => None,
    }
}

/// Decodes an ADRP and ADD pair that forms the address of a global object.
fn global_address(code: &[u8], offset: usize, pc: u64) -> Option<u64> {
    let page = decode(code, offset)?;
    let add = decode(code, offset + 4)?;
    if page.opcode != Opcode::ADRP || add.opcode != Opcode::ADD {
        return None;
    }
    let (Operand::Register(_, register), Operand::PCOffset(relative)) =
        (page.operands[0], page.operands[1])
    else {
        return None;
    };
    let same = |operand: Operand| register_index(operand) == Some(register);
    if !same(add.operands[0]) || !same(add.operands[1]) {
        return None;
    }
    Some(
        (pc & !0xfff)
            .wrapping_add_signed(relative)
            .wrapping_add(immediate(add.operands[2])?),
    )
}

fn immediate(operand: Operand) -> Option<u64> {
    match operand {
        Operand::Immediate(value) => Some(u64::from(value)),
        Operand::Imm16(value) => Some(u64::from(value)),
        Operand::Imm64(value) => Some(value),
        Operand::ImmShift(value, shift) => u64::from(value).checked_shl(u32::from(shift)),
        _ => None,
    }
}

/// The value of an instruction that loads a constant into a register.
fn moved_immediate(instruction: &Instruction) -> Option<u64> {
    let operands = &instruction.operands;
    match instruction.opcode {
        Opcode::MOVZ => immediate(operands[1]),
        Opcode::MOVN => immediate(operands[1]).map(|value| !value),
        Opcode::ORR if matches!(operands[1], Operand::Register(_, 31)) => immediate(operands[2]),
        _ => None,
    }
}

fn register_index(operand: Operand) -> Option<u16> {
    match operand {
        Operand::Register(_, index) | Operand::RegisterOrSP(_, index) => Some(index),
        _ => None,
    }
}

fn stack_offset(operand: Operand) -> Option<i32> {
    match operand {
        Operand::RegPreIndex(31, offset, false) if (0..256).contains(&offset) => Some(offset),
        _ => None,
    }
}

#[derive(Default)]
struct Registers(BTreeMap<u16, u64>);

impl Registers {
    fn value(&self, operand: Operand) -> Option<u64> {
        match operand {
            Operand::Register(_, 31) | Operand::RegShift(ShiftStyle::LSL, 0, _, 31) => Some(0),
            Operand::Register(_, index)
            | Operand::RegisterOrSP(_, index)
            | Operand::RegShift(ShiftStyle::LSL, 0, _, index) => self.0.get(&index).copied(),
            other => immediate(other),
        }
    }

    fn set(&mut self, operand: Operand, value: Option<u64>) {
        let Some(index) = register_index(operand) else {
            return;
        };
        match value {
            // Register 31 is the zero register or the stack pointer.
            Some(value) if index != 31 => {
                self.0.insert(index, value);
            }
            _ => {
                self.0.remove(&index);
            }
        }
    }
}

/// Evaluates straight-line code up to its first call and returns the 16 bytes it
/// decoded in place on the stack, with the call's offset. The layout writes every
/// key byte at least twice, encoded and decoded, followed by a zero byte.
fn initializer_key(code: &[u8]) -> Option<([u8; KEY_LEN], usize)> {
    let mut registers = Registers::default();
    let mut stack = BTreeMap::<i32, u64>::new();
    let mut byte_writes = BTreeMap::<i32, usize>::new();
    for offset in (0..code.len() / 4).map(|index| index * 4) {
        let instruction = decode(code, offset)?;
        let [target, first, second, _] = instruction.operands;
        match instruction.opcode {
            Opcode::BL => {
                return byte_writes
                    .keys()
                    .find_map(|start| decoded_bytes(*start, &stack, &byte_writes))
                    .map(|key| (key, offset));
            }
            Opcode::MOVZ | Opcode::MOVN => {
                registers.set(target, moved_immediate(&instruction));
            }
            Opcode::ORR => {
                let value = if matches!(first, Operand::Register(_, 31)) {
                    registers.value(second)
                } else {
                    None
                };
                registers.set(target, value);
            }
            // Byte deobfuscation uses add, subtract, or xor against a constant.
            // Later Engine DJ builds construct the key with `SUB`.
            Opcode::ADD | Opcode::SUB | Opcode::SUBS | Opcode::EOR => {
                let value = registers
                    .value(first)
                    .zip(registers.value(second))
                    .map(|(a, b)| match instruction.opcode {
                        Opcode::ADD => a.wrapping_add(b),
                        Opcode::SUB | Opcode::SUBS => a.wrapping_sub(b),
                        _ => a ^ b,
                    });
                registers.set(target, value);
            }
            Opcode::LDR | Opcode::LDRB => {
                let value = stack_offset(first).and_then(|at| stack.get(&at).copied());
                registers.set(
                    target,
                    value.map(|value| {
                        if instruction.opcode == Opcode::LDRB {
                            value & 0xff
                        } else {
                            value
                        }
                    }),
                );
            }
            Opcode::STR | Opcode::STRB => {
                if let Some(at) = stack_offset(first) {
                    let mut value = registers.value(target)?;
                    if instruction.opcode == Opcode::STRB {
                        value &= 0xff;
                        *byte_writes.entry(at).or_default() += 1;
                    }
                    stack.insert(at, value);
                }
            }
            _ => return None,
        }
    }
    None
}

fn decoded_bytes(
    start: i32,
    stack: &BTreeMap<i32, u64>,
    byte_writes: &BTreeMap<i32, usize>,
) -> Option<[u8; KEY_LEN]> {
    let mut key = [0; KEY_LEN];
    for (at, byte) in (start..).zip(&mut key) {
        if *byte_writes.get(&at)? < 2 {
            return None;
        }
        *byte = *stack.get(&at)? as u8;
    }
    let terminator = start + KEY_LEN as i32;
    (byte_writes.contains_key(&terminator) && stack.get(&terminator) == Some(&0)).then_some(key)
}
