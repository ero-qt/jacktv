use std::{
    collections::{HashMap, HashSet},
    fs, io,
    net::{IpAddr, Ipv4Addr},
    ops::Range,
    path::Path,
};

use crate::{
    ACCOUNTS_FILE, GLUETUN_FILE, Settings, VPN_FILE,
    accounts::read_names,
    install::{CACHE_LIMIT, JACKETT_KEY_FILE, JACKUI_ENV_FILE, POSTGRES_ENV_FILE},
    vpn::{ENV_FILE, VpnStatus},
};

const ENV_FILES: [&str; 3] = [ENV_FILE, POSTGRES_ENV_FILE, JACKUI_ENV_FILE];

/// Length of the pieces that are searched for, because a log can have a value cut off or split.
const PIECE_LENGTH: usize = 8;
/// Shorter values only count as whole words because they are part of many other words.
const MIN_LENGTH: usize = 4;
/// Length of a word with letters and digits that counts as a key or token.
const TOKEN_LENGTH: usize = 20;
/// Length of the longest IPv6 address, which ends with an IPv4 address.
const MAX_ADDRESS_LENGTH: usize = 45;

/// Values that have to stay out of a report, with the text that replaces each of them.
#[derive(Default)]
pub(super) struct PrivateValues {
    /// Addresses with their replacements, like `<VPN server>`.
    addresses: HashMap<IpAddr, &'static str>,
    /// Lowercase letters and digits of the values, in pieces.
    pieces: HashMap<Vec<char>, String>,
    /// Lowercase texts that only count as whole words. Each one is a value that has less than
    /// `MIN_LENGTH` letters and digits or the start or end of a longer value.
    short_values: HashMap<Vec<char>, String>,
}

/// A lowercase character and the bytes of the original character in the log.
type Character = (char, Range<usize>);
type Replacement<'a> = (Range<usize>, &'a str);

impl PrivateValues {
    /// Reads all files with private values. Returns the name of the first unreadable file.
    pub(super) fn read(settings: &Settings, status: &VpnStatus) -> Result<Self, &'static str> {
        let mut values = Self::default();
        let data_dir = &settings.data_dir;

        for file in ENV_FILES {
            values.add_env(&read_text(data_dir, file)?);
        }
        values.add(&read_text(data_dir, JACKETT_KEY_FILE)?, "JACKETT_API_KEY");
        values.add_wireguard_file(&read_text(data_dir, VPN_FILE)?);
        // accepts a missing file because the run can fail before it writes the file
        match fs::read_to_string(data_dir.join(GLUETUN_FILE)) {
            Ok(file) => values.add_wireguard_file(&file),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(GLUETUN_FILE),
        }
        for name in read_names(data_dir).map_err(|_| ACCOUNTS_FILE)? {
            values.add(&name, "account name");
        }

        if let Some(address) = status.vpn_address {
            values.addresses.insert(address.into(), "<VPN address>");
        }
        if let Some(address) = status.public_ip {
            values.addresses.insert(address.into(), "<server address>");
        }

        Ok(values)
    }

    /// Adds the values of an `.env` file, also of lines that are commented out.
    pub(super) fn add_env(&mut self, env: &str) {
        for line in env.lines() {
            let (name, value) = line.split_once('=').unwrap_or(("value", line));
            let name = name.trim_start_matches(['#', ' ', '\t']);
            // skips the cache limit because other numbers in the log can have the same value
            if name == CACHE_LIMIT {
                continue;
            }

            self.add(value, name);
            if let Ok(json) = serde_json::from_str(value.trim().trim_matches('\'')) {
                self.add_json(&json, name);
            }
        }
    }

    /// Adds the keys, addresses and servers of all sections, also of lines that are commented out.
    pub(super) fn add_wireguard_file(&mut self, file: &str) {
        for line in file.lines() {
            let line = line.trim_start_matches(|c: char| !c.is_alphanumeric());
            let Some((key, value)) = line.split_once(['=', ':']) else {
                continue;
            };
            let value = value.split(['#', ';']).next().unwrap_or_default().trim();

            match key.trim().to_lowercase().as_str() {
                "privatekey" => self.add(value, "PrivateKey"),
                "presharedkey" => self.add(value, "PresharedKey"),
                "publickey" => self.add(value, "PublicKey"),
                "address" => self.add_addresses(value, "<VPN address>"),
                "endpoint" => {
                    self.add_addresses(value, "<VPN server>");
                    let host = value.rsplit_once(':').map_or(value, |(host, _)| host);
                    // skips an address because its digits can be part of another address
                    if [value, host].iter().all(|host| !is_address(host)) {
                        self.add(host, "VPN server");
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn add(&mut self, value: &str, name: &str) {
        let value = value.trim().trim_matches(['"', '\'']);

        // a log can have only some words of a value, for example in 2 fields
        for part in value.split_whitespace().chain([value]) {
            for form in [
                part.to_owned(),
                escape_json(part),
                // Go also escapes these characters
                escape_json(part)
                    .replace('&', "\\u0026")
                    .replace('<', "\\u003c")
                    .replace('>', "\\u003e"),
                escape_url(part),
            ] {
                // skips short words of a longer value because they are part of normal sentences
                if part == value || count_alphanumeric(&form) >= MIN_LENGTH {
                    self.add_form(&form, name);
                }
            }
        }
    }

    fn add_form(&mut self, form: &str, name: &str) {
        if form.is_empty() {
            return;
        }

        let lowercase = |(character, _)| character;
        let characters: Vec<char> = read_alphanumeric(form).into_iter().map(lowercase).collect();
        if characters.len() < MIN_LENGTH {
            let characters = read_characters(form).into_iter().map(lowercase).collect();
            self.short_values.insert(characters, format!("<{name}>"));
        } else {
            for piece in characters.windows(characters.len().min(PIECE_LENGTH)) {
                self.pieces
                    .entry(piece.to_vec())
                    .or_insert_with(|| format!("<{name}>"));
            }
            // a log can have a short password in 2 fields that are both shorter than a piece
            if form.chars().all(char::is_alphanumeric) {
                for length in MIN_LENGTH..PIECE_LENGTH.min(characters.len()) {
                    let end = characters.len() - length;
                    for part in [&characters[..length], &characters[end..]] {
                        self.short_values
                            .entry(part.to_vec())
                            .or_insert_with(|| format!("<{name}>"));
                    }
                }
            }
        }
    }

    fn add_json(&mut self, json: &serde_json::Value, name: &str) {
        match json {
            serde_json::Value::String(text) => self.add(text, name),
            serde_json::Value::Array(items) => {
                for item in items {
                    self.add_json(item, name);
                }
            }
            serde_json::Value::Object(fields) => {
                for field in fields.values() {
                    self.add_json(field, name);
                }
            }
            _ => {}
        }
    }

    fn add_addresses(&mut self, value: &str, replacement: &'static str) {
        for (_, address) in find_addresses(value) {
            self.addresses.insert(address, replacement);
        }
    }

    /// Replaces private values, links, tokens and all IP addresses outside of loopback.
    pub(super) fn replace_in(&self, log: &str) -> String {
        let log = remove_control_characters(log);

        // finds everything in the original text because a replaced part could split another value
        let mut replacements = self.find_values(&log);
        replacements.extend(self.find_known_addresses(&log));
        replacements.extend(find_links_and_tokens(&log));
        // sorts the longest first because its replacement also covers the shorter values in it
        replacements.sort_by_key(|(range, _)| (range.start, usize::MAX - range.end));

        let mut text = String::with_capacity(log.len());
        let mut end = 0;
        for (range, replacement) in replacements {
            if range.start >= end {
                text.push_str(&log[end..range.start]);
                text.push_str(replacement);
            }
            end = end.max(range.end);
        }
        text.push_str(&log[end..]);
        text
    }

    fn find_values(&self, log: &str) -> Vec<Replacement<'_>> {
        let characters = read_alphanumeric(log);
        let mut replacements = find_all(&characters, &self.pieces);

        let characters = read_characters(log);
        let is_word = |range: &Range<usize>| {
            !log[..range.start].ends_with(char::is_alphanumeric)
                && !log[range.end..].starts_with(char::is_alphanumeric)
        };
        replacements.extend(
            find_all(&characters, &self.short_values)
                .into_iter()
                .filter(|(range, _)| is_word(range)),
        );

        merge_same(replacements)
    }

    fn find_known_addresses(&self, log: &str) -> Vec<Replacement<'_>> {
        find_addresses(log)
            .into_iter()
            .filter(|(_, address)| !address.is_loopback())
            .map(|(range, address)| {
                let replacement = self.addresses.get(&address).copied();
                (range, replacement.unwrap_or("<address>"))
            })
            .collect()
    }
}

fn read_text(data_dir: &Path, file: &'static str) -> Result<String, &'static str> {
    fs::read_to_string(data_dir.join(file)).map_err(|_| file)
}

fn is_address(host: &str) -> bool {
    host.trim_matches(['[', ']', '"', '\''])
        .parse::<IpAddr>()
        .is_ok()
}

fn escape_json(text: &str) -> String {
    let json = serde_json::Value::from(text).to_string();

    json[1..json.len() - 1].to_owned()
}

fn escape_url(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

fn count_alphanumeric(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

/// Removes escape sequences for colors and all control characters except line breaks and tabs.
fn remove_control_characters(log: &str) -> String {
    let mut text = String::with_capacity(log.len());
    let mut characters = log.chars();

    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            if characters.next() == Some('[') {
                characters.find(|c| ('@'..='~').contains(c));
            }
        } else if !character.is_control() || matches!(character, '\n' | '\t') {
            text.push(character);
        }
    }

    text
}

fn read_characters(text: &str) -> Vec<Character> {
    text.char_indices()
        .flat_map(|(start, character)| {
            let range = start..start + character.len_utf8();
            character
                .to_lowercase()
                .map(move |lowercase| (lowercase, range.clone()))
        })
        .collect()
}

/// Reads letters and digits without the prefix that journalctl writes before each message, like
/// `2026-12-30T10:00:00+00:00 jacktv-vpn[7]: `, because a long message continues in the next line.
fn read_alphanumeric(text: &str) -> Vec<Character> {
    let mut start = 0;
    let mut messages = Vec::new();
    for line in text.split_inclusive('\n') {
        let prefix = match line.split_once("]: ") {
            Some((prefix, _)) if is_journal_prefix(prefix) => prefix.len() + "]: ".len(),
            _ => 0,
        };
        messages.push(start + prefix..start + line.len());
        start += line.len();
    }

    messages
        .into_iter()
        .flat_map(|message| {
            read_characters(&text[message.clone()])
                .into_iter()
                .map(move |(character, range)| {
                    let range = message.start + range.start..message.start + range.end;
                    (character, range)
                })
        })
        .filter(|(character, _)| character.is_alphanumeric())
        .collect()
}

/// Returns whether the text is like `2026-12-30T10:00:00+00:00 jacktv-vpn[7`.
fn is_journal_prefix(text: &str) -> bool {
    text.split_once(' ').is_some_and(|(time, name)| {
        time.starts_with(|c: char| c.is_ascii_digit())
            && time.contains('T')
            && time.contains(':')
            && !name.contains(' ')
    })
}

/// Finds all values in the text, also those that overlap.
fn find_all<'a>(
    characters: &[Character],
    values: &'a HashMap<Vec<char>, String>,
) -> Vec<Replacement<'a>> {
    let text: Vec<char> = characters.iter().map(|(character, _)| *character).collect();
    let lengths: HashSet<usize> = values.keys().map(Vec::len).collect();

    lengths
        .into_iter()
        .flat_map(|length| {
            text.windows(length)
                .enumerate()
                .filter_map(move |(index, window)| {
                    let replacement = values.get(window)?;
                    let start = characters[index].1.start;
                    let end = characters[index + length - 1].1.end;
                    Some((start..end, replacement.as_str()))
                })
        })
        .collect()
}

/// Merges the pieces of a value that overlap.
fn merge_same(mut replacements: Vec<Replacement<'_>>) -> Vec<Replacement<'_>> {
    replacements.sort_by_key(|(range, _)| (range.start, usize::MAX - range.end));

    let mut merged: Vec<Replacement<'_>> = Vec::new();
    for (range, replacement) in replacements {
        match merged.last_mut() {
            Some((last, _)) if range.start < last.end => last.end = last.end.max(range.end),
            _ => merged.push((range, replacement)),
        }
    }
    merged
}

fn find_addresses(text: &str) -> Vec<(Range<usize>, IpAddr)> {
    let mut addresses = Vec::new();
    let mut previous = ' ';
    let mut end = 0;

    for (start, character) in text.char_indices() {
        if start >= end
            && let Some((length, address)) = read_address(&text[start..], previous)
        {
            end = start + length;
            addresses.push((start..end, address));
        }
        previous = character;
    }

    addresses
}

/// Reads the longest address at the start of the text. IPv4 addresses can also have the form
/// `192-0-2-1`, which internet providers use in the names of servers.
fn read_address(text: &str, previous: char) -> Option<(usize, IpAddr)> {
    let length = text
        .bytes()
        .take(MAX_ADDRESS_LENGTH)
        .take_while(|byte| byte.is_ascii_hexdigit() || b".:-".contains(byte))
        .count();

    (2..=length).rev().find_map(|length| {
        let candidate = &text[..length];
        let ipv4 = || {
            let address = candidate.replace('-', ".").parse::<Ipv4Addr>().ok()?;
            (!previous.is_ascii_digit()).then_some(IpAddr::V4(address))
        };
        let ipv6 = || {
            let address = candidate.parse::<IpAddr>().ok()?;
            (!previous.is_alphanumeric()).then(|| address.to_canonical())
        };

        Some((length, ipv4().or_else(ipv6)?))
    })
}

fn find_links_and_tokens(log: &str) -> Vec<Replacement<'static>> {
    // a backslash doesn't end a link because Go writes `&` as `\u0026` in JSON
    let is_separator = |c: char| c.is_whitespace() || "\"'`,;<>()[]{}".contains(c);
    let links = split_words(log, is_separator).filter_map(|(range, word)| {
        if word.contains('@') && word.contains(char::is_alphanumeric) {
            Some((range, "<account>"))
        } else {
            is_private_link(&word.to_lowercase()).then_some((range, "<link>"))
        }
    });

    let is_token = |word: &str| {
        word.len() >= TOKEN_LENGTH
            && word.contains(|c: char| c.is_ascii_digit())
            && word.contains(|c: char| c.is_ascii_alphabetic())
    };
    let tokens = split_words(log, |c| {
        !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    })
    .filter(|(_, word)| is_token(word))
    .map(|(range, _)| (range, "<token>"));

    links.chain(tokens).collect()
}

fn split_words(
    text: &str,
    is_separator: impl Fn(char) -> bool,
) -> impl Iterator<Item = (Range<usize>, &str)> {
    text.split(is_separator)
        .filter(|word| !word.is_empty())
        .map(|word| {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            (start..start + word.len(), word)
        })
}

/// Returns whether a lowercase word is a link to another server or can have a token.
fn is_private_link(word: &str) -> bool {
    let is_remote = word.split_once("://").is_some_and(|(_, rest)| {
        let host = rest.split(['/', '?', '#', ':']).next().unwrap_or_default();
        !matches!(host, "" | "localhost" | "127.0.0.1")
    });
    let has_query = word.contains('=') && word.contains('?');
    let has_token = word.contains(['/', '='])
        && ["token", "reset", "invite"]
            .iter()
            .any(|name| word.contains(name));

    is_remote || has_query || has_token
}
