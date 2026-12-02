use std::io::Write;

pub(crate) fn sanitize_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars() {
        if (c as u32) < 0x20 || c == '\x7f' {
            continue;
        }
        out.push(c);
        if out.chars().count() >= 256 {
            break;
        }
    }
    out
}

pub(crate) fn emit_title(stdout: &mut impl Write, title: &str) -> std::io::Result<()> {
    write!(stdout, "\x1b]2;{}\x1b\\", sanitize_title(title))?;
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emit_title_writes_osc2_st() {
        let mut out = Vec::new();
        emit_title(&mut out, "jcode: my session").unwrap();
        assert_eq!(out, b"\x1b]2;jcode: my session\x1b\\");
    }

    #[test]
    fn sanitize_title_strips_control_and_clips() {
        assert_eq!(sanitize_title("abc 123"), "abc 123");
        assert_eq!(sanitize_title("a\x1b]0;evil\x07b"), "a]0;evilb");
        assert_eq!(sanitize_title("\x01\x02"), "");
        let long = "x".repeat(1000);
        assert_eq!(sanitize_title(&long).chars().count(), 256);
    }
}
