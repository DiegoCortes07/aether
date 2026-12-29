//! A Windows artifact is not evidence of a Windows run. The builder still runs on Linux.
pub const RECIPE: &str = "release-windows";
pub const CAPABILITY: &str = "release_windows";
pub const FILES: [&str; 5] = [
    "aether-tui.exe",
    "aether-observer.exe",
    "agent-radar-history.exe",
    "aether-agy-statusline.exe",
    "aether-worktrees.exe",
];

/// Static format check only, never a signature, safety or runtime verdict.
pub fn valid_exe(bytes: &[u8]) -> bool {
    fn word(data: &[u8], index: usize) -> u16 {
        u16::from_le_bytes([data[index], data[index + 1]])
    }
    fn dword(data: &[u8], index: usize) -> usize {
        u32::from_le_bytes([data[index], data[index + 1], data[index + 2], data[index + 3]]) as usize
    }
    if bytes.len() < 64 || !bytes.starts_with(b"MZ") { return false; }
    let offset = dword(bytes, 60);
    let Some(pe) = bytes.get(offset..) else { return false };
    if offset < 64 || pe.len() < 24 || !pe.starts_with(b"PE\0\0") || word(pe, 4) != 0x8664
        || word(pe, 22) & 0x2002 != 2 { return false; } // Executable, not DLL.
    let count = usize::from(word(pe, 6));
    let optional = usize::from(word(pe, 20));
    let headers = 24 + optional;
    let end = headers + count * 40;
    if !(1..=96).contains(&count) || optional < 112 || pe.len() < end || word(pe, 24) != 0x20b {
        return false;
    }
    let entry = dword(pe, 40);
    let mut found = false;
    for section in pe[headers..end].chunks_exact(40) {
        let size = dword(section, 16);
        if size == 0 { continue; }
        let start = dword(section, 20);
        if start < offset + end || bytes.len().saturating_sub(start) < size { return false; }
        if dword(section, 36) & 0x2000_0000 != 0
            && entry.checked_sub(dword(section, 12)).is_some_and(|delta| delta < size)
        {
            found = true;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_an_amd64_program_with_a_backed_executable_entry_point() {
        let mut exe = vec![0u8; 1024];
        exe[..2].copy_from_slice(b"MZ");
        exe[60] = 64;
        exe[64..70].copy_from_slice(b"PE\0\0\x64\x86");
        exe[70] = 1; // one section
        exe[84] = 240; // PE32+ optional header
        exe[86] = 2;
        exe[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
        exe[104..108].copy_from_slice(&4096u32.to_le_bytes());
        let section = 88 + 240;
        exe[section + 12..section + 16].copy_from_slice(&4096u32.to_le_bytes());
        exe[section + 16..section + 20].copy_from_slice(&512u32.to_le_bytes());
        exe[section + 20..section + 24].copy_from_slice(&512u32.to_le_bytes());
        exe[section + 39] = 0x20;
        assert!(valid_exe(&exe));
        assert!(!valid_exe(b"\x7fELF"));
        for length in 0..exe.len() { assert!(!valid_exe(&exe[..length])); }
        for (offset, value) in [(63, 255), (69, 1), (87, 0x20), (89, 1), (105, 32), (section + 39, 0)] {
            let mut bad = exe.clone();
            bad[offset] = value;
            assert!(!valid_exe(&bad));
        }
    }
}
