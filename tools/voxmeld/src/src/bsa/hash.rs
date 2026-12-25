/// Computes the standard TES4 (Oblivion v103) folder name hash.
pub fn hash_folder(folder_path: &str) -> u64 {
    let s = folder_path.to_lowercase().replace('/', "\\");
    let s = s.trim_matches('\\');
    hash_pair(s.as_bytes(), b"")
}

/// Computes the standard TES4 (Oblivion v103) file name hash.
pub fn hash_file(file_name: &str) -> u64 {
    let s = file_name.to_lowercase();
    let (stem, ext) = match s.rfind('.') {
        Some(idx) => (&s[..idx], &s[idx..]),
        None => (s.as_str(), ""),
    };
    hash_pair(stem.as_bytes(), ext.as_bytes())
}

fn hash_pair(s: &[u8], ext: &[u8]) -> u64 {
    let mut hash1: u32 = 0;
    if !s.is_empty() {
        hash1 = u32::from(s[s.len() - 1]);
        if s.len() > 2 {
            hash1 |= u32::from(s[s.len() - 2]) << 8;
        }
        hash1 |= (s.len() as u32) << 16;
        hash1 |= u32::from(s[0]) << 24;
    }
    match ext {
        b".kf" => hash1 |= 0x80,
        b".nif" => hash1 |= 0x8000,
        b".dds" => hash1 |= 0x8080,
        b".wav" => hash1 |= 0x8000_0000,
        _ => {}
    }

    let mut hash2: u32 = 0;
    if s.len() > 3 {
        for &b in &s[1..s.len() - 2] {
            hash2 = hash2.wrapping_mul(0x1003F).wrapping_add(u32::from(b));
        }
    }
    let mut hash3: u32 = 0;
    for &b in ext {
        hash3 = hash3.wrapping_mul(0x1003F).wrapping_add(u32::from(b));
    }
    hash2 = hash2.wrapping_add(hash3);

    (u64::from(hash2) << 32) | u64::from(hash1)
}
