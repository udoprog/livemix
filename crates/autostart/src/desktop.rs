//! Writing a Desktop Entry value.
//!
//! Not autostart, and deliberately not platform-gated: this is the *file
//! format*, which is the same whether the entry is being written into
//! `autostart` so a session launches livemix, or into `applications` so a menu
//! lists it. Both are entries; only where they go differs. It lives here because
//! this crate is what already knew the format, and a second copy of the escaping
//! rules is how the two come to disagree about a path with a space in it.
//!
//! [`escape`] and [`exec`] are the two a caller wants; [`quote`] is what `exec`
//! is made of, exposed because a caller building an `Exec` some other way needs
//! the same rule.

/// Characters which end an argument unless it is quoted, per the Desktop Entry
/// specification's Exec grammar.
const RESERVED: &str = " \t\n\"'\\><~|&;$*?#()`";

/// An argument vector as an `Exec` value.
///
/// Two layers of escaping apply and the order is not a matter of taste: a value
/// is unescaped by the desktop-entry rules first, and only what comes out of
/// that is split into arguments. So the quoting goes on first and the value
/// escaping goes on over the top of it.
pub fn exec<I>(argv: I) -> String
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let mut command = String::new();

    for arg in argv {
        if !command.is_empty() {
            command.push(' ');
        }

        command.push_str(&quote(arg.as_ref()));
    }

    escape(&command)
}

/// Quote one argument so that the `Exec` parser sees it whole.
pub fn quote(arg: &str) -> String {
    // `%` introduces a field code, and is written twice to mean one of itself.
    let arg = arg.replace('%', "%%");

    if !arg.is_empty() && !arg.contains(|c: char| RESERVED.contains(c)) {
        return arg;
    }

    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');

    for c in arg.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }

        out.push(c);
    }

    out.push('"');
    out
}

/// Escape a desktop-entry value.
pub fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());

    for c in value.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            '\n' => out.push_str(r"\n"),
            '\t' => out.push_str(r"\t"),
            '\r' => out.push_str(r"\r"),
            c => out.push(c),
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::{escape, exec, quote};

    #[test]
    fn values_escape_their_separators() {
        assert_eq!(escape("one\ntwo"), r"one\ntwo");
        assert_eq!(escape(r"back\slash"), r"back\\slash");
    }

    #[test]
    fn plain_arguments_are_left_alone() {
        assert_eq!(quote("/usr/bin/livemix"), "/usr/bin/livemix");
        assert_eq!(quote("--bind"), "--bind");
        assert_eq!(
            exec(["/usr/bin/livemix", "--bind"]),
            "/usr/bin/livemix --bind"
        );
    }

    /// A path with a space in it is the case this exists for, and the one a
    /// developer running out of a source tree is most likely to hit.
    #[test]
    fn arguments_needing_quotes_get_them() {
        assert_eq!(
            quote("/home/me/my mixer/livemix"),
            "\"/home/me/my mixer/livemix\""
        );
        assert_eq!(quote(""), "\"\"");
    }

    /// A field code is what `%` means to the launcher, so one that is part of a
    /// path has to say it is not.
    #[test]
    fn percent_is_doubled() {
        assert_eq!(quote("/opt/100%/livemix"), "/opt/100%%/livemix");
    }

    /// The quoting goes on before the value escaping, so a backslash introduced
    /// by the former is escaped by the latter.
    #[test]
    fn quoting_is_escaped_by_the_value_layer() {
        assert_eq!(quote(r#"a"b"#), r#""a\"b""#);
        assert_eq!(exec([r#"a"b"#]), r#""a\\"b""#);
    }
}
