//! Takes file paths and network addresses out of a system's error text, so that a user can pass the text on.
//!
//! The rules look at the shape of a word, so they also hide some words that are neither (a word with a dot in it, such as
//! `report.final`). A computer named by one plain word, such as `printserver`, looks like any other word and stays.

use std::net::Ipv6Addr;

const FILE: &str = "[file path]";
const ADDRESS: &str = "[network address]";
/// A word with dots: a computer's name or a file's.
const DOTTED: &str = "[name hidden]";

const OPENING: [char; 10] = ['"', '\'', '(', '[', '<', '\u{201c}', '\u{2018}', '\u{ab}', '`', '{'];
const CLOSING: [char; 16] = ['"', '\'', ')', ']', '>', '\u{201d}', '\u{2019}', '\u{bb}', '`', '}', ',', ';', '.', ':', '!', '?'];

/// `text` without file paths and network addresses. The name of the `printer` stays, without an address in it, and so does
/// the job's `title`, unless it is a path or an address itself.
pub(super) fn hide(text: &str, printer: Option<&str>, title: &str) -> String {
    let shown = printer.map(printer_name).unwrap_or_default();
    // A shared Windows printer's name is a path itself.
    let text = match printer {
        Some(name) if name != shown => text.replace(name, &shown),
        _ => text.to_owned(),
    };
    let text = text.split('\n').map(hide_paths).collect::<Vec<_>>().join("\n");
    let known: Vec<&str> = [shown.as_str(), title].into_iter().filter(|name| !name.trim().is_empty()).collect();
    hide_addresses(&text, &known)
}

/// A printer's name as an error may show it: the share's own name for `\\computer\printer`, and no address in it.
pub(super) fn printer_name(name: &str) -> String {
    let own = name.strip_prefix(r"\\").and_then(|rest| rest.rsplit_once('\\')).map_or(name, |(_, share)| share);
    hide_words(own, false)
}

/// One line without its paths.
fn hide_paths(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = path_start(rest) {
        let (before, path) = rest.split_at(at);
        out.push_str(before);
        out.push_str(FILE);
        rest = &path[path_len(before, path)..];
    }
    out.push_str(rest);
    out
}

/// Where the first path of `text` starts.
fn path_start(text: &str) -> Option<usize> {
    let mut before = None;
    for (at, c) in text.char_indices() {
        let starts_word = before.is_none_or(|b: char| b.is_whitespace() || OPENING.contains(&b) || matches!(b, '=' | ',' | ':' | ';'));
        let rest = &text[at..];
        // A URL is hidden whole, as an address.
        let in_url = || rest.starts_with("//") || text[..at].split(char::is_whitespace).next_back().is_some_and(|word| word.contains("://"));
        if starts_word && is_path(rest) && !(before == Some(':') && in_url()) {
            return Some(at);
        }
        before = Some(c);
    }
    None
}

/// Whether a path starts here: from a root, a home folder, a drive or a server, or relative and ending in a file name.
fn is_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    let named = |at: usize| text.get(at..).and_then(|rest| rest.chars().next()).is_some_and(|c| c.is_alphanumeric() || "._-~%$".contains(c));
    let drive = matches!(bytes, [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic()) && bytes.get(3) != Some(&b'/');
    if drive || (text.starts_with('/') && named(1)) || (text.starts_with(r"\\") && named(2)) {
        return true;
    }
    if ["~/", "./", "../", r".\", r"..\"].iter().any(|start| text.starts_with(start)) {
        return true;
    }
    let word = text.split(char::is_whitespace).next().unwrap_or_default();
    word.contains(['/', '\\']) && !word.contains("://") && names_file(word)
}

/// How many bytes of `path` belong to the path that starts it, `before` being the text up to it. Folder names may have
/// spaces, so an unquoted path goes on to the last word of the line that can be part of one.
fn path_len(before: &str, path: &str) -> usize {
    let closing = match before.chars().next_back() {
        Some('\u{201c}') => Some('\u{201d}'),
        Some('\u{2018}') => Some('\u{2019}'),
        Some('\u{ab}') => Some('\u{bb}'),
        Some(quote @ ('"' | '\'' | '`')) => Some(quote),
        _ => None,
    };
    if let Some(end) = closing.and_then(|quote| path.find(quote)) {
        return end;
    }
    let mut end = 0;
    let mut at = 0;
    for piece in path.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        if at == 0 || word.contains(['/', '\\']) || names_file(word) {
            end = at + word.trim_end_matches(CLOSING).len();
        }
        at += piece.len();
    }
    end
}

/// Whether `word` ends in a file extension.
fn names_file(word: &str) -> bool {
    word.trim_end_matches(CLOSING).rsplit_once('.').is_some_and(|(stem, extension)| {
        stem.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ')')
            && (1..=5).contains(&extension.len())
            && extension.bytes().all(|b| b.is_ascii_alphanumeric())
            && extension.bytes().any(|b| b.is_ascii_alphabetic())
    })
}

/// `text` without its addresses. In the `known` names only what is surely an address goes.
fn hide_addresses(text: &str, known: &[&str]) -> String {
    let Some((name, others)) = known.split_first() else { return hide_words(text, true) };
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(at) = find_name(text, name, from) {
        out.push_str(&hide_addresses(&text[from..at], others));
        out.push_str(&hide_words(name, false));
        from = at + name.len();
    }
    out.push_str(&hide_addresses(&text[from..], others));
    out
}

/// Where `name` stands by itself in `text`, not inside a longer word, at `from` or later.
fn find_name(text: &str, name: &str, from: usize) -> Option<usize> {
    let joins = |c: char| "._-/\\:@".contains(c);
    text.match_indices(name).map(|(at, _)| at).filter(|at| *at >= from).find(|at| {
        let free_before = text[..*at].chars().next_back().is_none_or(|c| !c.is_alphanumeric() && !joins(c));
        let mut after = text[at + name.len()..].chars();
        let free_after = match after.next() {
            None => true,
            Some(c) if joins(c) => after.next().is_none_or(|c| !c.is_alphanumeric()),
            Some(c) => !c.is_alphanumeric(),
        };
        free_before && free_after
    })
}

/// `text` with each word that is an address replaced, and with `dotted` each one that may be a computer's or a file's name.
fn hide_words(text: &str, dotted: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for piece in text.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        // An option's value stands after its name.
        let value_at = if word.contains("://") { 0 } else { word.rfind('=').map_or(0, |at| at + 1) };
        let value = &word[value_at..];
        let core = value.trim_start_matches(OPENING).trim_end_matches(CLOSING);
        let hidden = if core.starts_with("file:") {
            Some(FILE)
        } else if is_address(core) {
            Some(ADDRESS)
        } else {
            (dotted && is_dotted(core)).then_some(DOTTED)
        };
        match hidden {
            Some(hidden) => {
                let start = value_at + value.len() - value.trim_start_matches(OPENING).len();
                out.push_str(&piece[..start]);
                out.push_str(hidden);
                out.push_str(&piece[start + core.len()..]);
            }
            None => out.push_str(piece),
        }
    }
    out
}

fn is_address(word: &str) -> bool {
    let named_port = word.rsplit_once(':').is_some_and(|(host, port)| {
        (2..=5).contains(&port.len())
            && port.bytes().all(|b| b.is_ascii_digit())
            && host.contains(char::is_alphabetic)
            && host.chars().all(|c| c.is_alphanumeric() || ".-_".contains(c))
    });
    word.contains("://") || word.trim_matches('@').contains('@') || named_port || has_ipv4(word) || is_ipv6(word) || is_mac(word)
}

/// Whether four numbers of an IPv4 address stand in `word`, joined by dots, or by the underscores CUPS puts in the name of a
/// queue made from an address.
fn has_ipv4(word: &str) -> bool {
    let number = |group: &&str| group.len() <= 3 && group.parse::<u8>().is_ok();
    ['.', '_'].into_iter().any(|separator| {
        word.split(|c: char| !c.is_ascii_digit() && c != separator).any(|run| {
            let groups: Vec<&str> = run.split(separator).collect();
            groups.windows(4).any(|four| four.iter().all(number))
        })
    })
}

fn is_ipv6(word: &str) -> bool {
    let bare: String = word.chars().filter(|c| !matches!(c, '[' | ']')).collect();
    bare.split(['%', '/']).next().is_some_and(|address| address.parse::<Ipv6Addr>().is_ok())
}

fn is_mac(word: &str) -> bool {
    [':', '-'].into_iter().any(|separator| {
        let pairs: Vec<&str> = word.split(separator).collect();
        pairs.len() == 6 && pairs.iter().all(|pair| pair.len() == 2 && pair.bytes().all(|b| b.is_ascii_hexdigit()))
    })
}

fn is_dotted(word: &str) -> bool {
    let labels: Vec<&str> = word.split('.').collect();
    let named = |label: &&str| !label.is_empty() && label.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    let last = labels.last().is_some_and(|label| label.chars().count() >= 2 && label.chars().all(char::is_alphabetic));
    labels.len() >= 2 && last && labels.iter().all(named)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind of path and address, in every surrounding an error text puts it in, and none of the words around it.
    #[test]
    fn places_go_and_the_rest_of_the_text_stays() {
        let secrets = [
            "/home/ana/Secret Plans/cover.pdf",
            "/etc/cups/lp-ana",
            "~/Secret/cover.pdf",
            r"C:\Users\ana\Secret Plans\cover.pdf",
            r"\\ana-pc\Secret",
            "Secret/cover.pdf",
            "file:///home/ana/cover.pdf",
            "ipp://ana.example.com:631/printers/x",
            "http://192.0.2.15:631/ana/cover.pdf",
            "socket://192.0.2.15",
            "192.0.2.15",
            "192.0.2.15:9100",
            "_192_0_2_15",
            "[2001:db8::15]:631",
            "fe80::15%eth0",
            "00:1b:63:84:45:e6",
            "ana.example.com",
            "ana-server:631",
            "ana@example.com",
        ];
        let around = [
            ("lp: cannot open ", " for Press"),
            ("lp: \"", "\" is busy"),
            ("lp: no answer (", "). Try again."),
            ("lp: device=", ", stopped"),
            ("lp: ", ""),
        ];
        for secret in secrets {
            for (before, after) in around {
                let text = format!("{before}{secret}{after}");
                let hidden = hide(&text, Some("Press"), "Sample");
                for part in ["ana", "Secret", "cover", "192", "db8", "fe80", "84", "631"] {
                    assert!(!hidden.contains(part), "{text:?} became {hidden:?}");
                }
                assert!(hidden.starts_with("lp:") && hidden.ends_with(after.trim_start_matches([',', ')', '"'])), "{text:?} became {hidden:?}");
            }
        }
        for plain in [
            "lp: The printer or class does not exist. (process exit 1). The final outcome is unknown. Check the printer's queue.",
            "lp: Error - no default destination available.",
            "HRESULT 0x80070005 at 12:30, 8.50 × 11.00 inch paper, black and/or white",
        ] {
            assert_eq!(hide(plain, None, ""), plain);
        }
    }

    /// The printer and the job are named as the user knows them, unless the name itself is an address.
    #[test]
    fn known_names_stay() {
        assert_eq!(hide("lp: HP.Laser refused Issue.final", Some("HP.Laser"), "Issue.final"), "lp: HP.Laser refused Issue.final");
        assert_eq!(hide("HP.Laser.example.com refused", Some("HP.Laser"), ""), "[name hidden] refused");
        assert_eq!(hide(r"\\srv\Office is gone", Some(r"\\srv\Office"), ""), "Office is gone");
        assert_eq!(hide("192.0.2.15 is gone", Some("192.0.2.15"), ""), "[network address] is gone");
        assert_eq!(hide("Job: /home/ana/x.pdf", None, "/home/ana/x.pdf"), "Job: [file path]");
        // A short name is no reason to cut an address into pieces.
        assert_eq!(hide("lp: 192.0.2.15", Some("2"), ""), "lp: [network address]");
    }
}
