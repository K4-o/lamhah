use std::env;
use std::fs;
use std::path::PathBuf;

/// Pure-Rust Windows PE/COFF `.rsrc` builder (zero dependency on windres.exe or rc.exe!).
/// Embeds multi-resolution icon, VersionInfo (v1.0.0.0), and modern PerMonitorV2 + ComCtl32 v6 manifest.
fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest_dir.parent().unwrap().parent().unwrap();
    let ico_path = root.join("assets").join("lamhah.ico");
    let manifest_path = root.join("assets").join("lamhah.manifest");

    println!("cargo:rerun-if-changed={}", ico_path.display());
    println!("cargo:rerun-if-changed={}", manifest_path.display());

    let ico_bytes = fs::read(&ico_path).expect("Missing assets/lamhah.ico");
    let manifest_bytes = fs::read(&manifest_path).expect("Missing assets/lamhah.manifest");

    let (group_icon, icon_entries) = parse_ico(&ico_bytes);
    let version_info = build_version_info();

    // Resource types in strictly ascending numeric ID order (required by PE spec):
    // 3 = RT_ICON, 14 = RT_GROUP_ICON, 16 = RT_VERSION, 24 = RT_MANIFEST
    let mut types: Vec<(u32, Vec<(u32, Vec<u8>)>)> = Vec::new();
    types.push((3, icon_entries));
    types.push((14, vec![(1, group_icon)]));
    types.push((16, vec![(1, version_info)]));
    types.push((24, vec![(1, manifest_bytes)]));

    let coff = build_rsrc_coff_x64(&types);

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let obj_path = out_dir.join("lamhah_res.o");
    fs::write(&obj_path, coff).expect("Failed writing lamhah_res.o");

    // Link the compiled COFF resource object directly into lamhah.exe (works on both GNU ld and MSVC link!)
    println!("cargo:rustc-link-arg={}", obj_path.display());
}

fn parse_ico(data: &[u8]) -> (Vec<u8>, Vec<(u32, Vec<u8>)>) {
    assert!(data.len() >= 6, "Invalid ICO file");
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let mut group = Vec::with_capacity(6 + count * 14);
    group.extend_from_slice(&data[0..6]); // ICONDIR header (reserved=0, type=1, count)

    let mut icons = Vec::with_capacity(count);
    for i in 0..count {
        let base = 6 + i * 16;
        let entry = &data[base..base + 16];
        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let img_offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;

        // GRPICONDIRENTRY is first 12 bytes of ICONDIRENTRY + 2-byte resource ID (1-based)
        group.extend_from_slice(&entry[0..12]);
        let res_id = (i + 1) as u16;
        group.extend_from_slice(&res_id.to_le_bytes());

        icons.push((res_id as u32, data[img_offset..img_offset + bytes_in_res].to_vec()));
    }
    (group, icons)
}

fn push_utf16z(buf: &mut Vec<u8>, s: &str) {
    for u in s.encode_utf16() {
        buf.extend_from_slice(&u.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
}

fn pad4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn build_string_entry(key: &str, val: &str) -> Vec<u8> {
    let mut b = Vec::new();
    let val_u16_len = (val.encode_utf16().count() + 1) as u16;
    b.extend_from_slice(&0u16.to_le_bytes()); // wLength placeholder
    b.extend_from_slice(&val_u16_len.to_le_bytes()); // wValueLength (in UTF-16 words for text)
    b.extend_from_slice(&1u16.to_le_bytes()); // wType = 1 (text)
    push_utf16z(&mut b, key);
    pad4(&mut b);
    push_utf16z(&mut b, val);
    let len = b.len() as u16;
    b[0..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn build_version_info() -> Vec<u8> {
    let major: u16 = env::var("CARGO_PKG_VERSION_MAJOR").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let minor: u16 = env::var("CARGO_PKG_VERSION_MINOR").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let patch: u16 = env::var("CARGO_PKG_VERSION_PATCH").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let ver_str = format!("{major}.{minor}.{patch}.0");
    let ver_ms: u32 = ((major as u32) << 16) | (minor as u32);
    let ver_ls: u32 = (patch as u32) << 16;

    // 1. Build StringTable ("040904B0" = US English, Unicode)
    let pairs = [
        ("CompanyName", "Lamhah"),
        ("FileDescription", "Lamhah — Instant Screen Translator & Capture"),
        ("FileVersion", ver_str.as_str()),
        ("InternalName", "lamhah"),
        ("LegalCopyright", "Copyright (c) 2026 Lamhah"),
        ("OriginalFilename", "lamhah.exe"),
        ("ProductName", "Lamhah (لمحة)"),
        ("ProductVersion", ver_str.as_str()),
    ];

    let mut st = Vec::new();
    st.extend_from_slice(&0u16.to_le_bytes());
    st.extend_from_slice(&0u16.to_le_bytes());
    st.extend_from_slice(&1u16.to_le_bytes());
    push_utf16z(&mut st, "040904B0");
    pad4(&mut st);
    for (k, v) in pairs {
        pad4(&mut st);
        st.extend_from_slice(&build_string_entry(k, v));
    }
    let st_len = st.len() as u16;
    st[0..2].copy_from_slice(&st_len.to_le_bytes());

    // 2. Wrap in StringFileInfo
    let mut sfi = Vec::new();
    sfi.extend_from_slice(&0u16.to_le_bytes());
    sfi.extend_from_slice(&0u16.to_le_bytes());
    sfi.extend_from_slice(&1u16.to_le_bytes());
    push_utf16z(&mut sfi, "StringFileInfo");
    pad4(&mut sfi);
    sfi.extend_from_slice(&st);
    let sfi_len = sfi.len() as u16;
    sfi[0..2].copy_from_slice(&sfi_len.to_le_bytes());

    // 3. Build VarFileInfo -> Var ("Translation" = 0x0409, 0x04B0)
    let mut var = Vec::new();
    var.extend_from_slice(&0u16.to_le_bytes());
    var.extend_from_slice(&4u16.to_le_bytes()); // 4 bytes value
    var.extend_from_slice(&0u16.to_le_bytes()); // binary
    push_utf16z(&mut var, "Translation");
    pad4(&mut var);
    var.extend_from_slice(&0x0409u16.to_le_bytes());
    var.extend_from_slice(&0x04B0u16.to_le_bytes());
    let var_len = var.len() as u16;
    var[0..2].copy_from_slice(&var_len.to_le_bytes());

    let mut vfi = Vec::new();
    vfi.extend_from_slice(&0u16.to_le_bytes());
    vfi.extend_from_slice(&0u16.to_le_bytes());
    vfi.extend_from_slice(&1u16.to_le_bytes());
    push_utf16z(&mut vfi, "VarFileInfo");
    pad4(&mut vfi);
    vfi.extend_from_slice(&var);
    let vfi_len = vfi.len() as u16;
    vfi[0..2].copy_from_slice(&vfi_len.to_le_bytes());

    // 4. VS_FIXEDFILEINFO (52 bytes)
    let mut ffi = Vec::with_capacity(52);
    ffi.extend_from_slice(&0xFEEF04BDu32.to_le_bytes()); // dwSignature
    ffi.extend_from_slice(&0x00010000u32.to_le_bytes()); // dwStrucVersion
    ffi.extend_from_slice(&ver_ms.to_le_bytes()); // dwFileVersionMS
    ffi.extend_from_slice(&ver_ls.to_le_bytes()); // dwFileVersionLS
    ffi.extend_from_slice(&ver_ms.to_le_bytes()); // dwProductVersionMS
    ffi.extend_from_slice(&ver_ls.to_le_bytes()); // dwProductVersionLS
    ffi.extend_from_slice(&0x0000003Fu32.to_le_bytes()); // dwFileFlagsMask
    ffi.extend_from_slice(&0x00000000u32.to_le_bytes()); // dwFileFlags
    ffi.extend_from_slice(&0x00040004u32.to_le_bytes()); // dwFileOS = VOS_NT_WINDOWS32
    ffi.extend_from_slice(&0x00000001u32.to_le_bytes()); // dwFileType = VFT_APP
    ffi.extend_from_slice(&0x00000000u32.to_le_bytes()); // dwFileSubtype
    ffi.extend_from_slice(&0x00000000u32.to_le_bytes()); // dwFileDateMS
    ffi.extend_from_slice(&0x00000000u32.to_le_bytes()); // dwFileDateLS

    // 5. Root VS_VERSION_INFO
    let mut root = Vec::new();
    root.extend_from_slice(&0u16.to_le_bytes());
    root.extend_from_slice(&(ffi.len() as u16).to_le_bytes());
    root.extend_from_slice(&0u16.to_le_bytes()); // binary value
    push_utf16z(&mut root, "VS_VERSION_INFO");
    pad4(&mut root);
    root.extend_from_slice(&ffi);
    pad4(&mut root);
    root.extend_from_slice(&sfi);
    pad4(&mut root);
    root.extend_from_slice(&vfi);
    let root_len = root.len() as u16;
    root[0..2].copy_from_slice(&root_len.to_le_bytes());
    root
}

/// Builds a valid x86_64 COFF object file containing a `.rsrc` section with ADDR32NB relocations.
fn build_rsrc_coff_x64(types: &[(u32, Vec<(u32, Vec<u8>)>)]) -> Vec<u8> {
    // Layout inside `.rsrc`:
    //   [Root Dir (type level)]
    //   [Name Dirs (one per type)]
    //   [Lang Dirs (one per resource leaf)]
    //   [Data Entries (16 bytes per leaf)]
    //   [Raw Payload Data (4-byte aligned)]
    let num_types = types.len();
    let num_leaves: usize = types.iter().map(|(_, items)| items.len()).sum();

    let dir_size = |entries: usize| 16 + entries * 8;
    let root_dir_off = 0usize;
    let mut cursor = dir_size(num_types);

    let mut name_dir_offs = Vec::with_capacity(num_types);
    for (_, items) in types {
        name_dir_offs.push(cursor);
        cursor += dir_size(items.len());
    }

    let mut lang_dir_offs = Vec::with_capacity(num_leaves);
    for _ in 0..num_leaves {
        lang_dir_offs.push(cursor);
        cursor += dir_size(1);
    }

    let data_entries_off = cursor;
    cursor += num_leaves * 16;
    while cursor % 4 != 0 {
        cursor += 1;
    }

    let mut payload_offs = Vec::with_capacity(num_leaves);
    let mut payload_sizes = Vec::with_capacity(num_leaves);
    for (_, items) in types {
        for (_, bytes) in items {
            while cursor % 4 != 0 {
                cursor += 1;
            }
            payload_offs.push(cursor);
            payload_sizes.push(bytes.len());
            cursor += bytes.len();
        }
    }
    while cursor % 4 != 0 {
        cursor += 1;
    }

    let mut rsrc = Vec::with_capacity(cursor);
    let write_dir_hdr = |buf: &mut Vec<u8>, id_count: usize| {
        buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
        buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
        buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
        buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
        buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
        buf.extend_from_slice(&(id_count as u16).to_le_bytes()); // NumberOfIdEntries
    };

    // 1. Root Dir
    debug_assert_eq!(rsrc.len(), root_dir_off);
    write_dir_hdr(&mut rsrc, num_types);
    for (ti, (type_id, _)) in types.iter().enumerate() {
        rsrc.extend_from_slice(&type_id.to_le_bytes());
        let ptr = 0x8000_0000u32 | (name_dir_offs[ti] as u32);
        rsrc.extend_from_slice(&ptr.to_le_bytes());
    }

    // 2. Name Dirs
    let mut leaf_idx = 0usize;
    for (ti, (_, items)) in types.iter().enumerate() {
        debug_assert_eq!(rsrc.len(), name_dir_offs[ti]);
        write_dir_hdr(&mut rsrc, items.len());
        for (res_id, _) in items {
            rsrc.extend_from_slice(&res_id.to_le_bytes());
            let ptr = 0x8000_0000u32 | (lang_dir_offs[leaf_idx] as u32);
            rsrc.extend_from_slice(&ptr.to_le_bytes());
            leaf_idx += 1;
        }
    }

    // 3. Lang Dirs (0x0409 = en-US standard default language)
    for li in 0..num_leaves {
        debug_assert_eq!(rsrc.len(), lang_dir_offs[li]);
        write_dir_hdr(&mut rsrc, 1);
        rsrc.extend_from_slice(&0x0409u32.to_le_bytes());
        let entry_off = (data_entries_off + li * 16) as u32;
        rsrc.extend_from_slice(&entry_off.to_le_bytes());
    }

    // 4. Data Entries + track relocation offsets for OffsetToData (IMAGE_REL_AMD64_ADDR32NB = 3)
    let mut relocs = Vec::with_capacity(num_leaves);
    debug_assert_eq!(rsrc.len(), data_entries_off);
    for li in 0..num_leaves {
        let field_off = rsrc.len() as u32;
        relocs.push(field_off);
        rsrc.extend_from_slice(&(payload_offs[li] as u32).to_le_bytes()); // OffsetToData (relocated!)
        rsrc.extend_from_slice(&(payload_sizes[li] as u32).to_le_bytes()); // Size
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // CodePage
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // Reserved
    }

    // 5. Raw Payloads
    for (_, items) in types {
        for (_, bytes) in items {
            pad4(&mut rsrc);
            rsrc.extend_from_slice(bytes);
        }
    }
    pad4(&mut rsrc);

    // Assemble x86_64 COFF object
    let raw_data_ptr = 20u32 + 40u32;
    let reloc_ptr = raw_data_ptr + rsrc.len() as u32;
    let symtab_ptr = reloc_ptr + (relocs.len() as u32) * 10;

    let mut coff = Vec::with_capacity(symtab_ptr as usize + 18 + 4);
    // COFF File Header (20 bytes)
    coff.extend_from_slice(&0x8664u16.to_le_bytes()); // Machine: AMD64
    coff.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    coff.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    coff.extend_from_slice(&symtab_ptr.to_le_bytes()); // PointerToSymbolTable
    coff.extend_from_slice(&1u32.to_le_bytes()); // NumberOfSymbols
    coff.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    coff.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // Section Header ".rsrc" (40 bytes)
    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize
    coff.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    coff.extend_from_slice(&(rsrc.len() as u32).to_le_bytes()); // SizeOfRawData
    coff.extend_from_slice(&raw_data_ptr.to_le_bytes()); // PointerToRawData
    coff.extend_from_slice(&reloc_ptr.to_le_bytes()); // PointerToRelocations
    coff.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    coff.extend_from_slice(&(relocs.len() as u16).to_le_bytes()); // NumberOfRelocations
    coff.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    coff.extend_from_slice(&0x4000_0040u32.to_le_bytes()); // CNT_INITIALIZED_DATA | MEM_READ

    // Section data
    coff.extend_from_slice(&rsrc);

    // Relocations (10 bytes each: VirtualAddress, SymbolTableIndex=0, Type=3 ADDR32NB)
    for rva in relocs {
        coff.extend_from_slice(&rva.to_le_bytes());
        coff.extend_from_slice(&0u32.to_le_bytes());
        coff.extend_from_slice(&3u16.to_le_bytes());
    }

    // Symbol Table: 1 section symbol ".rsrc" (18 bytes)
    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes()); // Value
    coff.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber (1-based)
    coff.extend_from_slice(&0u16.to_le_bytes()); // Type
    coff.push(3u8); // IMAGE_SYM_CLASS_STATIC
    coff.push(0u8); // NumberOfAuxSymbols

    // Empty String Table (4 bytes size = 4)
    coff.extend_from_slice(&4u32.to_le_bytes());

    coff
}
