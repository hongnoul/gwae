pub const FOCUS_FIX_SWIFT: &str = include_str!("../../../../../scripts/macos/gwae-focus-fix.swift");

pub const FOCUS_FIX_PLIST: &str =
    include_str!("../../../../../scripts/macos/com.gwae.focus-fix.plist");

pub fn render_focus_plist(binary: &std::path::Path) -> String {
    FOCUS_FIX_PLIST.replace(
        "$HOME/.local/bin/gwae-focus-fix",
        &binary.display().to_string(),
    )
}

pub fn focus_binary_path() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join(".local/bin/gwae-focus-fix"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_renders_absolute_paths() {
        let bin = std::path::Path::new("/tmp/sandbox/bin/gwae-focus-fix");
        let out = render_focus_plist(bin);
        assert!(out.contains("/tmp/sandbox/bin/gwae-focus-fix"), "{out}");
        assert!(
            !out.contains("$HOME"),
            "launchd does not expand $HOME: {out}"
        );
        assert!(out.contains("com.gwae.focus-fix"), "{out}");
    }

    #[test]
    fn embedded_payloads_are_nonempty() {
        assert!(
            FOCUS_FIX_SWIFT.contains("ghosttyRefocus"),
            "swift source changed shape"
        );
        assert!(
            FOCUS_FIX_PLIST.contains("com.gwae.focus-fix"),
            "plist changed shape"
        );
    }
}
