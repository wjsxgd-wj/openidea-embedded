//! Pure-Rust ELF memory-usage report used by the workbench "Tools" tab.
//!
//! No external `size`/`nm` tool is required: section headers and the symbol
//! table are read directly from the ELF file, so the same code works for
//! ARM, RISC-V and other ELF toolchains (32/64-bit, little/big endian).

use serde_json::{json, Value};
use std::path::Path;

const MAX_ELF_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SECTIONS: usize = 4096;
const MAX_SYMBOLS: usize = 200_000;
const MAX_TOP_SYMBOLS: usize = 40;

const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_NOBITS: u32 = 8;
const SHT_DYNSYM: u32 = 11;

const SHF_WRITE: u64 = 0x1;
const SHF_ALLOC: u64 = 0x2;
const SHF_EXECINSTR: u64 = 0x4;

#[derive(Clone, Debug)]
struct Section {
    name: String,
    name_index: u32,
    sh_type: u32,
    flags: u64,
    addr: u64,
    offset: u64,
    size: u64,
    link: u32,
    entsize: u64,
}

struct ElfHeader {
    is_64: bool,
    little_endian: bool,
    entry: u64,
    shoff: u64,
    shentsize: u64,
    shnum: usize,
    shstrndx: usize,
}

fn read_u16(bytes: &[u8], offset: usize, little: bool) -> Option<u64> {
    let raw: [u8; 2] = bytes.get(offset..offset + 2)?.try_into().ok()?;
    Some(if little { u16::from_le_bytes(raw) } else { u16::from_be_bytes(raw) } as u64)
}

fn read_u32(bytes: &[u8], offset: usize, little: bool) -> Option<u64> {
    let raw: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(if little { u32::from_le_bytes(raw) } else { u32::from_be_bytes(raw) } as u64)
}

fn read_u64(bytes: &[u8], offset: usize, little: bool) -> Option<u64> {
    let raw: [u8; 8] = bytes.get(offset..offset + 8)?.try_into().ok()?;
    Some(if little { u64::from_le_bytes(raw) } else { u64::from_be_bytes(raw) })
}

fn parse_header(bytes: &[u8]) -> Result<ElfHeader, String> {
    if bytes.len() < 52 {
        return Err("file is too small to be an ELF".into());
    }
    if &bytes[..4] != b"\x7fELF" {
        return Err("not an ELF file (missing 0x7F 'ELF' magic)".into());
    }
    let is_64 = match bytes[4] {
        1 => false,
        2 => true,
        other => return Err(format!("unsupported ELF class {other}")),
    };
    let little_endian = match bytes[5] {
        1 => true,
        2 => false,
        other => return Err(format!("unsupported ELF data encoding {other}")),
    };
    let (entry, shoff, shentsize, shnum, shstrndx) = if is_64 {
        if bytes.len() < 64 {
            return Err("file is too small for an ELF64 header".into());
        }
        (
            read_u64(bytes, 24, little_endian).ok_or("truncated e_entry")?,
            read_u64(bytes, 40, little_endian).ok_or("truncated e_shoff")?,
            read_u16(bytes, 58, little_endian).ok_or("truncated e_shentsize")?,
            read_u16(bytes, 60, little_endian).ok_or("truncated e_shnum")? as usize,
            read_u16(bytes, 62, little_endian).ok_or("truncated e_shstrndx")? as usize,
        )
    } else {
        (
            read_u32(bytes, 24, little_endian).ok_or("truncated e_entry")?,
            read_u32(bytes, 32, little_endian).ok_or("truncated e_shoff")?,
            read_u16(bytes, 46, little_endian).ok_or("truncated e_shentsize")?,
            read_u16(bytes, 48, little_endian).ok_or("truncated e_shnum")? as usize,
            read_u16(bytes, 50, little_endian).ok_or("truncated e_shstrndx")? as usize,
        )
    };
    let min_entsize = if is_64 { 64 } else { 40 };
    if shoff == 0 || shnum == 0 {
        return Err("ELF has no section header table".into());
    }
    if shentsize < min_entsize {
        return Err(format!("invalid ELF section header size {shentsize}"));
    }
    if shnum > MAX_SECTIONS {
        return Err(format!("ELF section count {shnum} exceeds {MAX_SECTIONS}"));
    }
    // Extended section numbering: e_shnum == 0 stores the real count in the
    // first section header's sh_size; e_shstrndx == SHN_XINDEX (0xffff)
    // stores the real string-table index in sh_link.
    let mut header = ElfHeader {
        is_64,
        little_endian,
        entry,
        shoff,
        shentsize,
        shnum,
        shstrndx,
    };
    if shnum == 0 || shstrndx == 0xffff {
        let first = parse_section_header(bytes, &header, 0)?;
        if shnum == 0 {
            header.shnum = first.size as usize;
        }
        if shstrndx == 0xffff {
            header.shstrndx = first.link as usize;
        }
        if header.shnum == 0 || header.shnum > MAX_SECTIONS {
            return Err(format!("invalid extended ELF section count {}", header.shnum));
        }
    }
    Ok(header)
}

fn section_offset(header: &ElfHeader, index: usize) -> Option<usize> {
    let base = usize::try_from(header.shoff).ok()?;
    let stride = usize::try_from(header.shentsize).ok()?;
    base.checked_add(index.checked_mul(stride)?)
}

fn parse_section_header(
    bytes: &[u8],
    header: &ElfHeader,
    index: usize,
) -> Result<Section, String> {
    let offset = section_offset(header, index).ok_or("section header offset overflow")?;
    let little = header.little_endian;
    let (name, sh_type, flags, addr, file_offset, size, link, entsize) = if header.is_64 {
        (
            read_u32(bytes, offset, little).ok_or("truncated section sh_name")? as u32,
            read_u32(bytes, offset + 4, little).ok_or("truncated section sh_type")? as u32,
            read_u64(bytes, offset + 8, little).ok_or("truncated section sh_flags")?,
            read_u64(bytes, offset + 16, little).ok_or("truncated section sh_addr")?,
            read_u64(bytes, offset + 24, little).ok_or("truncated section sh_offset")?,
            read_u64(bytes, offset + 32, little).ok_or("truncated section sh_size")?,
            read_u32(bytes, offset + 40, little).ok_or("truncated section sh_link")? as u32,
            read_u64(bytes, offset + 56, little).ok_or("truncated section sh_entsize")?,
        )
    } else {
        (
            read_u32(bytes, offset, little).ok_or("truncated section sh_name")? as u32,
            read_u32(bytes, offset + 4, little).ok_or("truncated section sh_type")? as u32,
            read_u32(bytes, offset + 8, little).ok_or("truncated section sh_flags")?,
            read_u32(bytes, offset + 12, little).ok_or("truncated section sh_addr")?,
            read_u32(bytes, offset + 16, little).ok_or("truncated section sh_offset")?,
            read_u32(bytes, offset + 20, little).ok_or("truncated section sh_size")?,
            read_u32(bytes, offset + 24, little).ok_or("truncated section sh_link")? as u32,
            read_u32(bytes, offset + 36, little).ok_or("truncated section sh_entsize")?,
        )
    };
    Ok(Section {
        name: String::new(),
        name_index: name,
        sh_type,
        flags,
        addr,
        offset: file_offset,
        size,
        link,
        entsize,
    })
}

fn read_cstring(bytes: &[u8], offset: usize) -> Option<String> {
    let rest = bytes.get(offset..)?;
    let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
    Some(String::from_utf8_lossy(&rest[..end]).into_owned())
}

fn section_kind(section: &Section) -> &'static str {
    if section.sh_type == SHT_NOBITS {
        "ram"
    } else if section.flags & SHF_WRITE != 0 {
        "flash+ram"
    } else {
        "flash"
    }
}

fn flag_text(flags: u64) -> String {
    let mut out = String::new();
    // ELF standard order: W (write), A (alloc), X (execute), M (merge), S (strings), I (info), L (link order).
    for (bit, ch) in [
        (SHF_WRITE, 'W'),
        (SHF_ALLOC, 'A'),
        (SHF_EXECINSTR, 'X'),
        (0x10, 'M'),
        (0x20, 'S'),
        (0x40, 'I'),
        (0x80, 'L'),
    ] {
        if flags & bit != 0 {
            out.push(ch);
        }
    }
    out
}

fn parse_symbols(
    bytes: &[u8],
    header: &ElfHeader,
    sections: &[Section],
) -> Vec<Value> {
    let Some(sym_section) = sections
        .iter()
        .find(|section| section.sh_type == SHT_SYMTAB)
        .or_else(|| sections.iter().find(|section| section.sh_type == SHT_DYNSYM))
    else {
        return Vec::new();
    };
    let Some(strtab) = sections.get(sym_section.link as usize) else {
        return Vec::new();
    };
    if strtab.sh_type != SHT_STRTAB {
        return Vec::new();
    }
    let Some(str_bytes) = file_slice(bytes, strtab.offset, strtab.size) else {
        return Vec::new();
    };
    let default_entry = if header.is_64 { 24 } else { 16 };
    let entsize = if sym_section.entsize > 0 {
        sym_section.entsize as usize
    } else {
        default_entry
    };
    if entsize < default_entry {
        return Vec::new();
    }
    let Ok(table_offset) = usize::try_from(sym_section.offset) else {
        return Vec::new();
    };
    let Ok(table_size) = usize::try_from(sym_section.size) else {
        return Vec::new();
    };
    let count = (table_size / entsize).min(MAX_SYMBOLS);
    let little = header.little_endian;
    let mut symbols = Vec::new();
    for index in 0..count {
        let Some(base) = table_offset.checked_add(index * entsize) else {
            break;
        };
        if base + entsize > bytes.len() {
            break;
        }
        let (name_index, value, size, info, shndx) = if header.is_64 {
            (
                read_u32(bytes, base, little).unwrap_or(0) as usize,
                read_u64(bytes, base + 8, little).unwrap_or(0),
                read_u64(bytes, base + 16, little).unwrap_or(0),
                bytes[base + 4],
                read_u16(bytes, base + 6, little).unwrap_or(0) as usize,
            )
        } else {
            (
                read_u32(bytes, base, little).unwrap_or(0) as usize,
                read_u32(bytes, base + 4, little).unwrap_or(0),
                read_u32(bytes, base + 8, little).unwrap_or(0),
                bytes[base + 12],
                read_u16(bytes, base + 14, little).unwrap_or(0) as usize,
            )
        };
        if size == 0 || shndx == 0 || shndx >= sections.len() || shndx >= 0xfff1 {
            continue;
        }
        let name = read_cstring(str_bytes, name_index).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        // Keep function/object/notype symbols; skip section/file/debug entries.
        let sym_type = info & 0xf;
        if !matches!(sym_type, 0 | 1 | 2) {
            continue;
        }
        let section = &sections[shndx];
        if section.flags & SHF_ALLOC == 0 {
            continue;
        }
        symbols.push((
            size,
            json!({
                "name": name,
                "address": format!("0x{value:08X}"),
                "size": size,
                "section": section.name,
                "kind": section_kind(section),
            }),
        ));
    }
    symbols.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1["name"].as_str().cmp(&b.1["name"].as_str())));
    symbols.truncate(MAX_TOP_SYMBOLS);
    symbols.into_iter().map(|(_, item)| item).collect()
}

fn file_slice(bytes: &[u8], offset: u64, size: u64) -> Option<&[u8]> {
    let start = usize::try_from(offset).ok()?;
    let len = usize::try_from(size).ok()?;
    bytes.get(start..start.checked_add(len)?)
}

/// Parses an ELF image and returns a JSON report with allocated sections,
/// Flash/RAM byte totals and the largest symbols.
pub fn analyze_elf_bytes(bytes: &[u8]) -> Result<Value, String> {
    let header = parse_header(bytes)?;
    let mut raw_sections = Vec::with_capacity(header.shnum);
    for index in 0..header.shnum {
        raw_sections.push(parse_section_header(bytes, &header, index)?);
    }
    let names_bytes = raw_sections
        .get(header.shstrndx)
        .filter(|section| section.sh_type == SHT_STRTAB)
        .and_then(|section| file_slice(bytes, section.offset, section.size))
        .ok_or("ELF has no valid section-name string table")?;
    let mut sections = raw_sections;
    for section in &mut sections {
        section.name = read_cstring(names_bytes, section.name_index as usize).unwrap_or_default();
    }

    let mut list: Vec<Value> = Vec::new();
    let mut flash_bytes: u64 = 0;
    let mut ram_bytes: u64 = 0;
    let mut data_bytes: u64 = 0;
    let mut text_bytes: u64 = 0;
    let mut bss_bytes: u64 = 0;
    for section in sections.iter().skip(1) {
        if section.flags & SHF_ALLOC == 0 || section.size == 0 {
            continue;
        }
        let kind = section_kind(section);
        let is_nobits = section.sh_type == SHT_NOBITS;
        let writable = section.flags & SHF_WRITE != 0;
        if !is_nobits {
            flash_bytes = flash_bytes.saturating_add(section.size);
        }
        if writable || is_nobits {
            ram_bytes = ram_bytes.saturating_add(section.size);
        }
        if writable && !is_nobits {
            data_bytes = data_bytes.saturating_add(section.size);
        } else if !writable && !is_nobits {
            text_bytes = text_bytes.saturating_add(section.size);
        }
        if is_nobits {
            bss_bytes = bss_bytes.saturating_add(section.size);
        }
        list.push(json!({
            "name": if section.name.is_empty() { "(unnamed)" } else { section.name.as_str() },
            "address": format!("0x{:08X}", section.addr),
            "size": section.size,
            "flags": flag_text(section.flags),
            "type": if is_nobits { "nobits" } else { "progbits" },
            "kind": kind,
        }));
    }
    list.sort_by(|a, b| {
        let a_addr = u64::from_str_radix(a["address"].as_str().unwrap_or("0").trim_start_matches("0x"), 16).unwrap_or(0);
        let b_addr = u64::from_str_radix(b["address"].as_str().unwrap_or("0").trim_start_matches("0x"), 16).unwrap_or(0);
        a_addr.cmp(&b_addr).then_with(|| {
            a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or(""))
        })
    });

    let symbols = parse_symbols(bytes, &header, &sections);
    Ok(json!({
        "class": if header.is_64 { "ELF64" } else { "ELF32" },
        "endian": if header.little_endian { "little" } else { "big" },
        "entry": format!("0x{:08X}", header.entry),
        "sections": list,
        "symbols": symbols,
        "summary": {
            "flash": flash_bytes,
            "ram": ram_bytes,
            "text": text_bytes,
            "data": data_bytes,
            "bss": bss_bytes,
            "sectionCount": list.len(),
            "symbolCount": symbols.len(),
        }
    }))
}

/// `memory.analyze { elf }` — path may be project-relative or absolute.
pub fn analyze(root: &Path, params: &Value) -> Result<Value, (i32, String)> {
    let raw = params
        .get("elf")
        .or_else(|| params.get("path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or((-32602, "memory.analyze needs an 'elf' path".to_string()))?;
    if raw.split(['/', '\\']).any(|part| part == "..") {
        return Err((-32602, "memory.analyze path must stay inside the project".to_string()));
    }
    let path = crate::artifact::resolve_project_artifact(root, raw, "memory.analyze ELF")?;
    let meta = std::fs::metadata(&path)
        .map_err(|error| (-32000, format!("cannot read ELF `{raw}`: {error}")))?;
    if !meta.is_file() {
        return Err((-32000, format!("`{raw}` is not a file")));
    }
    if meta.len() > MAX_ELF_BYTES {
        return Err((-32000, format!("ELF `{raw}` is larger than 64 MiB")));
    }
    let bytes = std::fs::read(&path)
        .map_err(|error| (-32000, format!("cannot read ELF `{raw}`: {error}")))?;
    let mut report = analyze_elf_bytes(&bytes)
        .map_err(|error| (-32000, format!("cannot parse ELF `{raw}`: {error}")))?;
    report["path"] = json!(raw.replace('\\', "/"));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_u16(bytes: &mut Vec<u8>, value: u16) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn push_u32(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Builds a tiny valid ELF32 little-endian ARM-like image with
    /// .text/.rodata/.data/.bss, a .symtab and two symbols.
    fn sample_elf32() -> Vec<u8> {
        // File layout: ELF header (52) then section payloads, then section table.
        let text = vec![0xAAu8; 0x100];
        let rodata = vec![0x11u8; 0x40];
        let data = vec![0x22u8; 0x10];
        let shstrtab = b"\0.text\0.rodata\0.data\0.bss\0.shstrtab\0.strtab\0.symtab\0";
        let strtab = b"\0main\0buffer\0";
        let mut symtab = Vec::new();
        // Null symbol
        symtab.extend_from_slice(&[0u8; 16]);
        // main: name 1, value 0x08000000, size 0x80, info FUNC|GLOBAL, shndx .text (1)
        push_u32(&mut symtab, 1);
        push_u32(&mut symtab, 0x0800_0000);
        push_u32(&mut symtab, 0x80);
        symtab.push(0x12);
        symtab.push(0);
        push_u16(&mut symtab, 1);
        // buffer: name 6, value 0x20000000, size 0x40, info OBJECT|GLOBAL, shndx .bss (4)
        push_u32(&mut symtab, 6);
        push_u32(&mut symtab, 0x2000_0000);
        push_u32(&mut symtab, 0x40);
        symtab.push(0x11);
        symtab.push(0);
        push_u16(&mut symtab, 4);

        let mut out = vec![0u8; 52];
        out[0..4].copy_from_slice(b"\x7fELF");
        out[4] = 1; // ELFCLASS32
        out[5] = 1; // little endian
        out[6] = 1; // version
        // e_type=ET_EXEC, e_machine=EM_ARM
        out[16..18].copy_from_slice(&2u16.to_le_bytes());
        out[18..20].copy_from_slice(&40u16.to_le_bytes());
        out[20..24].copy_from_slice(&1u32.to_le_bytes());
        out[24..28].copy_from_slice(&0x0800_0000u32.to_le_bytes());
        out[28..32].copy_from_slice(&52u32.to_le_bytes()); // e_phoff
        out[40..42].copy_from_slice(&52u16.to_le_bytes()); // e_ehsize
        out[42..44].copy_from_slice(&32u16.to_le_bytes()); // e_phentsize
        out[44..46].copy_from_slice(&0u16.to_le_bytes()); // e_phnum
        out[46..48].copy_from_slice(&40u16.to_le_bytes()); // e_shentsize

        let append = |bytes: &mut Vec<u8>, payload: &[u8]| -> u32 {
            let offset = bytes.len() as u32;
            bytes.extend_from_slice(payload);
            while bytes.len() % 4 != 0 {
                bytes.push(0);
            }
            offset
        };
        let text_off = append(&mut out, &text);
        let rodata_off = append(&mut out, &rodata);
        let data_off = append(&mut out, &data);
        let shstr_off = append(&mut out, shstrtab);
        let str_off = append(&mut out, strtab);
        let sym_off = append(&mut out, &symtab);

        let shoff = out.len() as u32;
        // shstrtab name offsets: 0=null, 1=".text", 7=".rodata", 15=".data",
        // 21=".bss", 26=".shstrtab", 36=".strtab", 44=".symtab"
        let section = |name: u32, sh_type: u32, flags: u32, addr: u32, offset: u32, size: u32, link: u32, entsize: u32| {
            let mut buf = Vec::new();
            push_u32(&mut buf, name);
            push_u32(&mut buf, sh_type);
            push_u32(&mut buf, flags);
            push_u32(&mut buf, addr);
            push_u32(&mut buf, offset);
            push_u32(&mut buf, size);
            push_u32(&mut buf, link);
            push_u32(&mut buf, 0); // sh_info
            push_u32(&mut buf, 4); // sh_addralign
            push_u32(&mut buf, entsize);
            buf
        };
        let headers = vec![
            section(0, 0, 0, 0, 0, 0, 0, 0),
            section(1, 1, 0x6, 0x0800_0000, text_off, 0x100, 0, 0),
            section(7, 1, 0x2, 0x0800_0100, rodata_off, 0x40, 0, 0),
            section(15, 1, 0x3, 0x2000_0000, data_off, 0x10, 0, 0),
            section(21, 8, 0x3, 0x2000_0010, 0, 0x80, 0, 0),
            section(26, 3, 0, 0, shstr_off, shstrtab.len() as u32, 0, 0),
            section(36, 3, 0, 0, str_off, strtab.len() as u32, 0, 0),
            section(44, 2, 0, 0, sym_off, symtab.len() as u32, 6, 16),
        ];
        for header in headers {
            out.extend_from_slice(&header);
        }
        out[32..36].copy_from_slice(&shoff.to_le_bytes());
        out[48..50].copy_from_slice(&8u16.to_le_bytes()); // e_shnum
        out[50..52].copy_from_slice(&5u16.to_le_bytes()); // e_shstrndx
        out
    }

    #[test]
    fn reports_sections_regions_and_top_symbols() {
        let report = analyze_elf_bytes(&sample_elf32()).unwrap();
        assert_eq!(report["class"], "ELF32");
        assert_eq!(report["endian"], "little");
        assert_eq!(report["entry"], "0x08000000");
        assert_eq!(report["summary"]["flash"], 0x100 + 0x40 + 0x10);
        assert_eq!(report["summary"]["ram"], 0x10 + 0x80);
        assert_eq!(report["summary"]["text"], 0x100 + 0x40);
        assert_eq!(report["summary"]["data"], 0x10);
        assert_eq!(report["summary"]["bss"], 0x80);
        assert_eq!(report["summary"]["sectionCount"], 4);
        let sections = report["sections"].as_array().unwrap();
        let text = sections.iter().find(|item| item["name"] == ".text").unwrap();
        assert_eq!(text["kind"], "flash");
        assert_eq!(text["flags"], "AX");
        let bss = sections.iter().find(|item| item["name"] == ".bss").unwrap();
        assert_eq!(bss["kind"], "ram");
        assert_eq!(bss["type"], "nobits");
        let data = sections.iter().find(|item| item["name"] == ".data").unwrap();
        assert_eq!(data["kind"], "flash+ram");
        let symbols = report["symbols"].as_array().unwrap();
        assert_eq!(symbols[0]["name"], "main");
        assert_eq!(symbols[0]["size"], 0x80);
        assert_eq!(symbols[0]["section"], ".text");
        assert_eq!(symbols[1]["name"], "buffer");
        assert_eq!(symbols[1]["kind"], "ram");
    }

    #[test]
    fn rejects_non_elf_and_missing_files() {
        assert!(analyze_elf_bytes(b"not an elf").is_err());
        let dir = std::env::temp_dir().join(format!("openidea-memory-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        assert_eq!(analyze(&dir, &json!({})).unwrap_err().0, -32602);
        assert!(analyze(&dir, &json!({"elf": "missing.elf"})).is_err());
        assert_eq!(analyze(&dir, &json!({"elf": "../escape.elf"})).unwrap_err().0, -32602);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn analyze_rejects_file_and_directory_symlinks_outside_project() {
        let base = std::env::temp_dir().join(format!(
            "openidea-memory-symlink-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let project = base.join("project");
        let other = base.join("other");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("fixture.elf"), sample_elf32()).unwrap();
        let file_link = project.join("link.elf");
        let dir_link = project.join("linked");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(other.join("fixture.elf"), &file_link).unwrap();
            std::os::unix::fs::symlink(&other, &dir_link).unwrap();
        }
        #[cfg(windows)]
        {
            if std::os::windows::fs::symlink_file(other.join("fixture.elf"), &file_link).is_err()
                || std::os::windows::fs::symlink_dir(&other, &dir_link).is_err()
            {
                eprintln!("skipping symlink analyze assertion: cannot create Windows symlinks");
                let _ = std::fs::remove_dir_all(&base);
                return;
            }
        }
        let error = analyze(&project, &json!({"elf": "link.elf"})).unwrap_err();
        assert!(error.1.contains("outside the project root"), "{error:?}");
        let error = analyze(&project, &json!({"elf": "linked/fixture.elf"})).unwrap_err();
        assert!(error.1.contains("outside the project root"), "{error:?}");
        let _ = std::fs::remove_dir_all(&base);
    }
}
