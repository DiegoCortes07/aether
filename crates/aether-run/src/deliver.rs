//! Shared constants and file classification for atomic dual-platform Cloud Delivery.

pub const RECIPE: &str = "deliver";
pub const CAPABILITY: &str = "deliver_dual";
pub const REPAIR_CAPABILITY: &str = "agent_repair";
pub const MAX_REPAIRS: u8 = 5;
pub const DEFAULT_MAX_REPAIRS: u8 = 3;

pub const LINUX_FILES: [&str; 5] = [
    "aether-tui",
    "aether-observer",
    "agent-radar-history",
    "aether-agy-statusline",
    "aether-worktrees",
];

pub const WINDOWS_FILES: [&str; 5] = crate::windows_release::FILES;

pub const ALL_FILES: [&str; 10] = [
    "aether-tui",
    "aether-observer",
    "agent-radar-history",
    "aether-agy-statusline",
    "aether-worktrees",
    "aether-tui.exe",
    "aether-observer.exe",
    "agent-radar-history.exe",
    "aether-agy-statusline.exe",
    "aether-worktrees.exe",
];

pub fn is_windows_file(name: &str) -> bool {
    WINDOWS_FILES.contains(&name)
}

pub fn platform_for(name: &str) -> Option<&'static str> {
    if WINDOWS_FILES.contains(&name) {
        Some("windows")
    } else if LINUX_FILES.contains(&name) {
        Some("linux")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn constants_match_locked_dual_platform_delivery_contract() {
        assert_eq!(RECIPE, "deliver");
        assert_eq!(CAPABILITY, "deliver_dual");
        assert_eq!(REPAIR_CAPABILITY, "agent_repair");
        assert_eq!(MAX_REPAIRS, 5);
        assert_eq!(DEFAULT_MAX_REPAIRS, 3);
        assert!(DEFAULT_MAX_REPAIRS <= MAX_REPAIRS);
        assert_eq!(WINDOWS_FILES, crate::windows_release::FILES);
        let expected: Vec<&str> = LINUX_FILES.iter().chain(WINDOWS_FILES.iter()).copied().collect();
        assert_eq!(ALL_FILES.as_slice(), expected.as_slice());
        let unique: BTreeSet<&str> = ALL_FILES.iter().copied().collect();
        assert_eq!(unique.len(), ALL_FILES.len());
    }

    #[test]
    fn file_classification_separates_linux_windows_and_rejects_unknown_names() {
        for file in LINUX_FILES {
            assert!(!is_windows_file(file), "{file}");
            assert_eq!(platform_for(file), Some("linux"), "{file}");
        }
        for file in WINDOWS_FILES {
            assert!(is_windows_file(file), "{file}");
            assert_eq!(platform_for(file), Some("windows"), "{file}");
        }
        for invalid in ["", "../aether-tui", "aether-tui.EXE", "AETHER-TUI", "other.bin", "aether-node"] {
            assert!(!is_windows_file(invalid), "{invalid}");
            assert_eq!(platform_for(invalid), None, "{invalid}");
        }
    }
}
