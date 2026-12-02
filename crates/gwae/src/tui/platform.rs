pub(crate) fn host_supports_kitty_graphics() -> bool {
    if let Ok(v) = std::env::var("GWAE_KITTY_GRAPHICS") {
        return matches!(v.trim(), "1" | "true" | "yes" | "on");
    }
    if std::env::var_os("KITTY_WINDOW_ID").is_some() {
        return true;
    }
    let term = std::env::var("TERM").unwrap_or_default().to_lowercase();
    if term.contains("kitty") || term.contains("ghostty") {
        return true;
    }
    let prog = std::env::var("TERM_PROGRAM")
        .unwrap_or_default()
        .to_lowercase();
    prog.contains("kitty") || prog.contains("ghostty") || prog.contains("wezterm")
}

pub(crate) fn is_ghostty() -> bool {
    let term = std::env::var("TERM").unwrap_or_default().to_lowercase();
    if term.contains("ghostty") {
        return true;
    }
    std::env::var("TERM_PROGRAM")
        .unwrap_or_default()
        .to_lowercase()
        .contains("ghostty")
}

pub(crate) fn native_modifier_poll_enabled(disable: Option<&str>) -> bool {
    disable != Some("1")
}

#[cfg(target_os = "macos")]
pub(crate) fn macos_option_held() -> bool {
    const K_COMBINED_SESSION: i32 = 0;
    const K_ALTERNATE: u64 = 0x0008_0000;
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceFlagsState(state: i32) -> u64;
    }
    let flags = unsafe { CGEventSourceFlagsState(K_COMBINED_SESSION) };
    (flags & K_ALTERNATE) != 0
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn macos_option_held() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_modifier_poll_requires_an_explicit_opt_out() {
        assert!(native_modifier_poll_enabled(None));
        assert!(native_modifier_poll_enabled(Some("0")));
        assert!(!native_modifier_poll_enabled(Some("1")));
    }
}
