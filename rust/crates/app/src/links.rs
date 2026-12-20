//! Opening a link clicked in the terminal. Only `http` and `https` addresses are opened, by the system (default browser);
//! the text of the address is never passed through a shell.

/// Is this a safe address to hand to the system: `http(s)://` and no whitespace or control characters?
pub fn is_openable(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && url.len() > 8
        && url.len() <= 4096
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Open `url` in the default browser. `Err` has a message for a toast.
pub fn open_link(url: &str) -> Result<(), String> {
    if !is_openable(url) {
        return Err("Only http and https links can be opened.".into());
    }
    open::that_detached(url).map_err(|_| "Could not open the link.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_web_addresses_are_openable() {
        assert!(is_openable("https://example.com/a?b=1&c=2"));
        assert!(is_openable("HTTP://EXAMPLE.COM"));
        assert!(!is_openable("file:///etc/passwd"));
        assert!(!is_openable("javascript:alert(1)"));
        assert!(!is_openable("ftp://example.com"));
        assert!(!is_openable("https://a b"));
        assert!(!is_openable("https://a\u{1b}b"));
        assert!(!is_openable("https://"));
        assert!(!is_openable("calc.exe"));
    }
}
