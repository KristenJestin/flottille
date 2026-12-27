//! Secrets masked out of what Flottille keeps or shows: the output of a command, a failure.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::sync::RwLock;

/// What a secret is replaced by.
pub const MASK: &str = "[masked]";

/// The values of the vault's entries (`docs/vault.md`): masked by every `Secrets` of this
/// process, whatever else it masks, so that no text the daemon stores or shows holds one.
static VAULT: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// The shortest secret the vault keeps: a shorter one is too likely to be an ordinary word, and
/// masking it would mask that word everywhere.
pub const VAULT_SHORTEST: usize = 6;

/// Masks `value` from now on, in every text of this process, with the forms a page shows a secret
/// typed into it in: an address (a form sent with GET), HTML and JSON. A value is never forgotten:
/// one replaced or removed stays masked until the daemon restarts, and another entry may hold it.
pub fn add_vault_value(value: &str) {
    add_forms(vault_forms(value));
}

/// The forms of `value` `add_vault_value` masks. JSON may write `/` as `\/`.
pub fn vault_forms(value: &str) -> Vec<String> {
    let json = serde_json::Value::from(value).to_string();
    let json = json[1..json.len() - 1].to_owned();
    vec![
        value.to_owned(),
        percent_encoded(value, true),
        percent_encoded(value, false),
        html_escaped(value, &[('&', "&amp;"), ('<', "&lt;"), ('>', "&gt;")]),
        html_escaped(value, &[('&', "&amp;"), ('"', "&quot;")]),
        html_escaped(
            value,
            &[
                ('&', "&amp;"),
                ('<', "&lt;"),
                ('>', "&gt;"),
                ('"', "&quot;"),
                ('\'', "&#39;"),
            ],
        ),
        json.replace('/', "\\/"),
        json,
    ]
}

/// `add_vault_value` for an entry's secret, and, when it has a `username`, the two as HTTP Basic
/// authentication sends them, in base64.
pub fn add_vault_login(username: Option<&str>, secret: &str) {
    add_forms(login_forms(username, secret));
}

/// The forms `add_vault_login` masks: the secret's, and the base64 of the Basic credential's, with
/// and without its padding.
pub fn login_forms(username: Option<&str>, secret: &str) -> Vec<String> {
    use base64::Engine as _;
    let mut forms = vault_forms(secret);
    if let Some(username) = username {
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{secret}"));
        forms.extend(vault_forms(encoded.trim_end_matches('=')));
        forms.extend(vault_forms(&encoded));
    }
    forms
}

/// How many values of the vault's are masked now: one added makes it more, none is ever forgotten,
/// so that a text masked before reads the same until it changes.
pub fn vault_values() -> usize {
    VAULT
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .len()
}

fn add_forms(forms: impl IntoIterator<Item = String>) {
    let mut values = VAULT
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for form in forms {
        if !form.is_empty() && !values.contains(&form) {
            values.push(form);
        }
    }
}

/// `value` as a form sent with GET writes it in an address (`form`: a space is `+`), or as
/// JavaScript's `encodeURIComponent` does.
fn percent_encoded(value: &str, form: bool) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                encoded.push(byte as char)
            }
            b' ' if form => encoded.push('+'),
            b'!' | b'~' | b'\'' | b'(' | b')' if !form => encoded.push(byte as char),
            byte => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// `value` as HTML writes it, with the characters `escapes` replaced: a text escapes `&`, `<` and
/// `>` alone, an attribute between double quotes `&` and `"` alone, a careful page all five.
fn html_escaped(value: &str, escapes: &[(char, &str)]) -> String {
    let mut escaped = String::new();
    for c in value.chars() {
        match escapes.iter().find(|(from, _)| *from == c) {
            Some((_, to)) => escaped.push_str(to),
            None => escaped.push(c),
        }
    }
    escaped
}

/// Parts of a variable's name that say its value is a secret (`PASS` covers `PASSWORD` and
/// `PASSWD`, `KEY` covers `API_KEY` and `PRIVATE_KEY`).
const SECRET_NAMES: [&str; 6] = ["TOKEN", "SECRET", "PASS", "CREDENTIAL", "KEY", "AUTH"];

/// How the tokens of the usual forges, registries and providers start.
const TOKEN_PREFIXES: [&str; 17] = [
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "sk-",
    "AKIA",
    "npm_",
    "pypi-",
    "AIza",
    // Atlassian's API tokens, and Bitbucket's and Cloud's opaque ones.
    "ATATT",
    "ATBB",
    "ATCTT",
];

/// `text` with the secrets it holds replaced by `[masked]`: the values of the variables of `env`
/// named like secrets, private key blocks, the password of a URL, and anything shaped like a known
/// kind of token or a JWT.
pub fn mask(text: &str, env: &BTreeMap<OsString, OsString>) -> String {
    mask_also(text, env, &[])
}

/// `mask`, and every one of `values` masked too: the values of the files holding secrets of the
/// place a command ran in (`file_values`).
pub fn mask_also(text: &str, env: &BTreeMap<OsString, OsString>, values: &[String]) -> String {
    Secrets::new(env, values).mask(text)
}

/// The secret values `mask_also` knows, found once for all the texts masked with them.
pub struct Secrets {
    /// The longest first: a secret holding a shorter one is masked whole. The vault's are not
    /// among them: they are read at each use (`all`), so that one set later is masked too.
    values: Vec<String>,
}

/// The most of a word (no whitespace) `settled` holds back when no secret crosses that bound: a
/// token, a JWT, a URL's password or a private key block that does is held whole, however long.
const HELD_WORD: usize = 4096;

impl Secrets {
    /// Its own values and the vault's as they are now, the longest first.
    fn all(&self) -> Vec<String> {
        let vault = VAULT
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if vault.is_empty() {
            return self.values.clone();
        }
        let mut all: Vec<String> = self.values.iter().chain(vault.iter()).cloned().collect();
        all.sort_by_key(|value| std::cmp::Reverse(value.len()));
        all
    }

    /// The values of the variables of `env` named like secrets, and `values`; the vault's values
    /// are read each time it masks.
    pub fn new(env: &BTreeMap<OsString, OsString>, values: &[String]) -> Self {
        let mut values: Vec<String> = values
            .iter()
            .filter(|value| value.len() >= 6)
            .cloned()
            .chain(
                env.iter()
                    .filter_map(|(name, value)| Some((name.to_str()?, value.to_str()?)))
                    .filter(|(name, value)| {
                        let upper = name.to_ascii_uppercase();
                        // A short value is too likely to be an ordinary word; git's
                        // `GIT_CONFIG_KEY_<n>` names a setting, its value is in `GIT_CONFIG_VALUE_<n>`.
                        value.len() >= 6
                            && SECRET_NAMES.iter().any(|part| upper.contains(part))
                            && !upper.starts_with("GIT_CONFIG_KEY_")
                    })
                    .map(|(_, value)| value.to_owned()),
            )
            .collect();
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        Secrets { values }
    }

    /// `text` with the secrets it holds replaced by `[masked]`, as `mask_also` does.
    pub fn mask(&self, text: &str) -> String {
        self.mask_with_cuts(text, &mut [])
    }

    /// `pieces`, which follow each other in one text, as they read in that text masked whole: a
    /// secret over several of them is masked in the one it starts in, and gone from the next ones.
    pub fn mask_pieces(&self, pieces: &[&str]) -> Vec<String> {
        let mut end = 0;
        let mut cuts: Vec<usize> = pieces
            .iter()
            .map(|piece| {
                end += piece.len();
                end
            })
            .collect();
        let masked = self.mask_with_cuts(&pieces.concat(), &mut cuts);
        let mut from = 0;
        cuts.into_iter()
            .map(|to| masked[std::mem::replace(&mut from, to)..to].to_owned())
            .collect()
    }

    /// `text` masked, each of `cuts`, places in it in order, moved to where it is once masked: one
    /// inside a secret is after its mask.
    fn mask_with_cuts(&self, text: &str, cuts: &mut [usize]) -> String {
        let mut masked = text.to_owned();
        for value in &self.all() {
            let found: Vec<(usize, usize)> = masked
                .match_indices(value.as_str())
                .map(|(at, found)| (at, at + found.len()))
                .collect();
            if !found.is_empty() {
                masked = mask_ranges(&masked, found, cuts);
            }
        }
        for find in [private_keys, login_values, token_ranges] {
            masked = mask_ranges(&masked, find(&masked), cuts);
        }
        masked
    }

    /// `text`, whose end a cut left out, with that end masked when it is the start of a value
    /// this masks, of `VAULT_SHORTEST` bytes or more: a secret cut in half shows not even its
    /// start. The rest of `text` is left as it is.
    pub fn mask_cut_end(&self, text: &str) -> String {
        let values = self.all();
        let longest = values.first().map_or(0, String::len);
        let start = (text.len().saturating_sub(longest)..=text.len())
            .filter(|&at| text.is_char_boundary(at) && text.len() - at >= VAULT_SHORTEST)
            .find(|&at| {
                let end = &text[at..];
                values
                    .iter()
                    .any(|value| value.len() > end.len() && value.starts_with(end))
            });
        match start {
            Some(at) => format!("{}{MASK}", &text[..at]),
            None => text.to_owned(),
        }
    }

    /// `text`, whose start a cut left out, with that start masked when it is the end of a value
    /// this masks, of `VAULT_SHORTEST` bytes or more: what a cut shows after it holds not even
    /// the end of a secret. So is the rest of a private key whose header the cut left out, when its
    /// end line says it is one (`key_rest`). The rest of `text` is left as it is.
    pub fn mask_cut_start(&self, text: &str) -> String {
        let values = self.all();
        let longest = values.first().map_or(0, String::len);
        let end = (VAULT_SHORTEST..=longest.min(text.len()))
            .rev()
            .filter(|&at| text.is_char_boundary(at))
            .find(|&at| {
                let start = &text[..at];
                values
                    .iter()
                    .any(|value| value.len() > start.len() && value.ends_with(start))
            });
        let text = match end {
            Some(at) => format!("{MASK}{}", &text[at..]),
            None => text.to_owned(),
        };
        mask_ranges(&text, key_rest(&text).into_iter().collect(), &mut [])
    }

    /// How much of `text`, a message still streaming, is settled: masked alone, it reads as it will
    /// once the message is whole, so it can be stored and shown now. The rest may still be part of
    /// a secret the next pieces complete: the last word, as long as the longest value known at
    /// least, and a private key block until its end line (all that follows, without one).
    pub fn settled(&self, text: &str) -> usize {
        let values = self.all();
        let longest = values.first().map_or(0, String::len);
        let floor = |at: usize| {
            (0..=at)
                .rev()
                .find(|&i| text.is_char_boundary(i))
                .unwrap_or(0)
        };
        let mut cut = floor(text.len().saturating_sub(longest));
        // Tokens, JWTs and a URL's password end at a whitespace: after the last one, unless the
        // word it starts is too long to hold.
        let word = text[..cut].rfind(char::is_whitespace).map_or(0, |at| {
            at + text[at..].chars().next().map_or(1, char::len_utf8)
        });
        cut = cut.min(word.max(floor(text.len().saturating_sub(longest.max(HELD_WORD)))));
        // Cut inside a word too long to hold, the cut must not split a token: a token is held or
        // settled whole.
        let tokens = tokens(text);
        loop {
            let before = cut;
            for value in &values {
                for (at, _) in text.match_indices(value.as_str()) {
                    if at < cut && cut < at + value.len() {
                        cut = at;
                    }
                }
            }
            for &(at, end) in &tokens {
                if at < cut && cut < end {
                    cut = at;
                }
            }
            // Nor start one inside a word: alone, what follows the cut would read as a token.
            if let Some(last) = text[..cut].chars().next_back()
                && token_char(last)
                && token_start(&text[cut..])
            {
                cut -= last.len_utf8();
            }
            cut = cut.min(private_key(text, cut));
            if cut == before {
                return cut;
            }
        }
    }
}

/// Where one of `values` may have started at the end of `text`, which may go on: the first place
/// from which all that is left is the start of one. The end of a value that is there whole starts
/// none, though it may read as its start; those too short to be masked are left out.
pub fn begun(text: &str, values: &[String]) -> Option<usize> {
    values
        .iter()
        .filter(|value| value.len() >= VAULT_SHORTEST)
        .filter_map(|value| {
            let whole = text.match_indices(value.as_str()).last();
            let left = text.len() - whole.map_or(0, |(at, _)| at + value.len());
            let start = (1..value.len().min(left + 1))
                .rev()
                .filter(|&end| value.is_char_boundary(end))
                .find(|&end| text.ends_with(&value[..end]))?;
            Some(text.len() - start)
        })
        .min()
}

/// Whether one of `values` may lie across the end of `piece`, a part of a longer text: it starts in
/// it, or the whole of `piece` is inside it.
pub fn goes_on(piece: &str, values: &[String]) -> bool {
    begun(piece, values).is_some()
        || values
            .iter()
            .any(|value| value.len() >= VAULT_SHORTEST && value.contains(piece))
}

/// `masked`, a text `mask` returned, cut in pieces of `chars` characters at most: never inside a
/// `[masked]`, which a reader of one piece would otherwise see as two strange words.
pub fn pieces(masked: &str, chars: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = masked;
    while !rest.is_empty() {
        let mut cut = rest
            .char_indices()
            .nth(chars)
            .map_or(rest.len(), |(at, _)| at);
        if let Some((at, _)) = rest
            .match_indices(MASK)
            .find(|&(at, _)| at < cut && cut < at + MASK.len())
        {
            // A piece too short to hold one mask still holds it whole.
            cut = if at == 0 { MASK.len() } else { at };
        }
        pieces.push(&rest[..cut]);
        rest = &rest[cut..];
    }
    pieces
}

/// Where the private key block `text` may hold before `cut` starts, a block masked to its end
/// line (`private_keys`), or `cut`. A header still coming may start one; a label of another
/// kind does not.
fn private_key(text: &str, cut: usize) -> usize {
    for begin in KEY_BEGINS {
        // Split by the cut, or still coming at the text's end: one may hold a whitespace.
        let split = text
            .match_indices(begin)
            .map(|(at, _)| at)
            .find(|&at| at < cut && cut < at + begin.len());
        let coming = (1..=begin.len())
            .rev()
            .filter(|&length| text.ends_with(&begin[..length]))
            .map(|length| text.len() - length)
            .find(|&at| at < cut);
        if let Some(at) = split.or(coming) {
            return at;
        }
    }
    let mut from = 0;
    for header in key_headers(text) {
        if header.at < from {
            continue;
        }
        if header.at >= cut {
            break;
        }
        // Without an end line, what follows is held until the message ends: it may still come.
        match header.format.end(&text[header.from..]) {
            Some((_, end)) if header.from + end <= cut => from = header.from + end,
            _ => return header.at,
        }
    }
    // A label whose closing dashes are coming too.
    let label = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' ';
    [KeyFormat::Pem, KeyFormat::Ssh2]
        .into_iter()
        .filter_map(|format| {
            let (begin, dashes) = format.begin();
            let at = text[..cut].rfind(begin)?;
            let rest = &text[at + begin.len()..];
            (!rest.contains(dashes) && rest.trim_end_matches('-').chars().all(label)).then_some(at)
        })
        .min()
        .unwrap_or(cut)
}

/// Where each token, JWT or URL's password of `text` is, or may be once the text goes on, from
/// its first byte to its last: what `token_ranges` would mask, and its start before it is whole.
fn tokens(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut previous = None;
    for (at, c) in text.char_indices() {
        let rest = &text[at..];
        if let Some(after) = rest.strip_prefix("://") {
            // To the character after the user's part, which says whether it is one.
            let end = after
                .find(|c: char| matches!(c, '@' | '/' | '?' | '#') || c.is_whitespace())
                .map_or(text.len(), |end| at + 3 + end + 1);
            found.push((at, end));
        } else if previous.is_none_or(|c| !token_char(c)) && token_start(rest) {
            let end = rest
                .find(|c| !token_char(c) && c != '.')
                .map_or(text.len(), |end| at + end);
            found.push((at, end));
        }
        previous = Some(c);
    }
    // The last line's indent and a diff's mark, while what follows them is one word, which may
    // be the key of a setting read from its line's start (`settings`).
    let line = text.rfind('\n').map_or(0, |at| at + 1);
    let word =
        line + text[line..].len() - text[line..].trim_start_matches([' ', '\t', '+', '-']).len();
    if word > line && text.len() - word <= HELD_WORD && !text[word..].contains(char::is_whitespace)
    {
        found.push((line, text.len() + 1));
    }
    // A connection string's `; ` or a `-e `, while the key it may be followed by is still coming:
    // alone, that key would read as a line's, whose value runs further.
    let last = text.rfind(char::is_whitespace).map_or(0, |at| {
        at + text[at..].chars().next().map_or(1, char::len_utf8)
    });
    if let Some(Place::Pair(at)) = place(&text[..last]) {
        found.push((at, text.len() + 1));
    }
    // A login file's field, from its key to the quote that ends its value: past the text's end
    // while that quote is still coming, even after a whitespace.
    found.extend(
        login_fields(text)
            .into_iter()
            .chain(headers(text))
            .map(|field| (field.at, field.end)),
    );
    found
}

/// How the keys whose string value is a token end, lowercase and without `_` or `-`: an agent's
/// login file (Claude's `.credentials.json`: `accessToken`, `refreshToken`; Codex's `auth.json`:
/// `id_token`, `access_token`, `refresh_token`, `OPENAI_API_KEY`) and others like it
/// (`clientSecret`, `primaryApiKey`, `password`, `passwd`, `secret_key`,
/// `aws_secret_access_key`, `private_key`, an HTTP header's `Authorization`), wherever such a
/// file is shown (a diff, a stash, a revision of it).
const LOGIN_KEY_ENDS: [&str; 9] = [
    "token",
    "apikey",
    "secret",
    "password",
    "passwd",
    "secretkey",
    "accesskey",
    "privatekey",
    "authorization",
];

/// A tokenizer's special tokens (`pad_token`: `<pad>`), which are no login.
const TOKENIZER_KEYS: [&str; 7] = [
    "padtoken",
    "bostoken",
    "eostoken",
    "unktoken",
    "septoken",
    "clstoken",
    "masktoken",
];

/// Whether `key` names a token (`LOGIN_KEY_ENDS`).
fn login_key(key: &str) -> bool {
    let key: String = key
        .chars()
        .filter(|c| !matches!(c, '_' | '-'))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    LOGIN_KEY_ENDS.iter().any(|end| key.ends_with(end)) && !TOKENIZER_KEYS.contains(&key.as_str())
}

/// A key of `LOGIN_KEY_ENDS` in a text, quoted, from its opening quote.
struct LoginField {
    at: usize,
    /// Where its string values are, without their quotes, to the text's end when one is cut
    /// short: one, or a word diff's old and new (`[-"…"-]{+"…"+}`).
    values: Vec<(usize, usize)>,
    /// Where the field ends: past the text's end while it may still be coming.
    end: usize,
}

/// Each `"<key>": "<value>"` of `text` whose key names a token, and one that may still be
/// coming at its end. A value may be on the next line of a diff (`+`, `-`), or a word diff's.
fn login_fields(text: &str) -> Vec<LoginField> {
    let bytes = text.as_bytes();
    let len = text.len();
    let coming = len + 1;
    // Whitespace, and the `+` or `-` a diff starts a line with.
    let blank = |mut at: usize| {
        let mut line = false;
        while at < len {
            match bytes[at] {
                b'\n' => line = true,
                b'+' | b'-' if line => line = false,
                byte if byte.is_ascii_whitespace() => line = false,
                _ => break,
            }
            at += 1;
        }
        at
    };
    // The quote that ends a value, or the text's end.
    let closing = |mut at: usize| {
        while at < len && !matches!(bytes[at], b'"' | b'\n') {
            at += if bytes[at] == b'\\' { 2 } else { 1 };
        }
        at.min(len)
    };
    // Whether the text ends inside `word`, which may then still come.
    let cut =
        |at: usize, word: &[u8]| bytes[at..].len() < word.len() && word.starts_with(&bytes[at..]);
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find('"').map(|i| from + i) {
        from = at + 1;
        let after = text[from..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')))
            .map_or(len, |end| from + end);
        if after == len {
            // Any key still coming may end as one.
            found.push(LoginField {
                at,
                values: Vec::new(),
                end: coming,
            });
            break;
        }
        if bytes[after] != b'"' || !login_key(&text[from..after]) {
            continue;
        }
        let colon = blank(after + 1);
        if colon == len {
            found.push(LoginField {
                at,
                values: Vec::new(),
                end: coming,
            });
            break;
        }
        if bytes[colon] != b':' {
            continue;
        }
        let mut field = LoginField {
            at,
            values: Vec::new(),
            end: coming,
        };
        let mut next = blank(colon + 1);
        // The value, or a word diff's old one and then its new one.
        let mut marks: &[&[u8]] = &[b"\"", b"[-\"", b"{+\""];
        loop {
            let Some(mark) = marks.iter().find(|mark| bytes[next..].starts_with(mark)) else {
                if !marks.iter().any(|mark| cut(next, mark)) {
                    field.end = next;
                }
                break;
            };
            let start = next + mark.len();
            let stop = closing(start);
            field.values.push((start, stop));
            if stop == len {
                field.end = coming;
                break;
            }
            field.end = stop + 1;
            // The rest of the value's word: a word diff's word runs to a whitespace (`"…",-]`).
            let word = stop
                + 1
                + bytes[stop + 1..]
                    .iter()
                    .position(u8::is_ascii_whitespace)
                    .unwrap_or(len - stop - 1);
            let shut: &[u8] = match *mark {
                b"[-\"" => b"-]",
                b"{+\"" => b"+}",
                // A porcelain word diff puts the old value on a line of its own after `-`, and
                // the new one on the next, after `+`.
                _ if next >= 2 && &bytes[next - 2..next] == b"\n-" => {
                    if word == len || cut(word, b"\n+\"") {
                        field.end = coming;
                        break;
                    }
                    if !bytes[word..].starts_with(b"\n+\"") {
                        break;
                    }
                    next = word + 2;
                    marks = &[b"\""];
                    continue;
                }
                _ => break,
            };
            let Some(shut_at) = (stop + 1..=word).find(|&at| bytes[at..].starts_with(shut)) else {
                if word == len || cut(word, shut) {
                    field.end = coming;
                }
                break;
            };
            field.end = shut_at + 2;
            if *mark != b"[-\"" {
                break;
            }
            next = blank(field.end);
            marks = &[b"{+\""];
        }
        if field.values.is_empty() && field.end != coming {
            continue;
        }
        from = field.end.min(len).max(from);
        let done = field.end == coming;
        found.push(field);
        if done {
            break;
        }
    }
    found
}

/// The schemes of an `Authorization` header said before its credentials, which are kept.
const SCHEMES: [&str; 5] = ["bearer", "basic", "digest", "token", "negotiate"];

/// The keys of `headers`: an HTTP header's that carry credentials.
const HEADERS: [&str; 3] = ["authorization", "x-api-key", "cookie"];

/// Each header of `HEADERS` whose key is not quoted (an HTTP header, YAML, `curl -v`'s
/// `> Authorization: Bearer …`, `Proxy-Authorization`, `Set-Cookie`), and one that may still be
/// coming at the text's end: its value, an `Authorization`'s scheme left out, runs to the end of
/// its line or a quote, or is the next line of a YAML block (`|`, `>`). And each setting of a key
/// that names a secret (`settings`) and each password of a MySQL command line (`mysql_passwords`).
fn headers(text: &str) -> Vec<LoginField> {
    let mut found: Vec<LoginField> = HEADERS
        .iter()
        .flat_map(|key| header(text, key))
        .chain(settings(text))
        .chain(mysql_passwords(text))
        .collect();
    found.sort_by_key(|field| field.at);
    found
}

/// `headers`, of the key `key`.
fn header(text: &str, key: &str) -> Vec<LoginField> {
    let (bytes, len) = (text.as_bytes(), text.len());
    let coming = len + 1;
    let lower = text.to_ascii_lowercase();
    let spaces = |mut at: usize| {
        while at < len && matches!(bytes[at], b' ' | b'\t') {
            at += 1;
        }
        at
    };
    let mut found = Vec::new();
    for (at, _) in lower.match_indices(key) {
        if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
            continue;
        }
        let mut field = LoginField {
            at,
            values: Vec::new(),
            end: coming,
        };
        let colon = spaces(at + key.len());
        if colon == len {
            found.push(field);
            break;
        }
        if !matches!(bytes[colon], b':' | b'=') {
            continue;
        }
        let mut start = spaces(colon + 1);
        if start < len && matches!(bytes[start], b'"' | b'\'') {
            start += 1;
        }
        // A YAML block value (`authorization: |`, `>-`): the secret is on the next line.
        if start < len && matches!(bytes[start], b'|' | b'>') {
            let mark = start
                + 1
                + bytes[start + 1..]
                    .iter()
                    .position(|byte| !matches!(byte, b'-' | b'+' | b'0'..=b'9'))
                    .unwrap_or(len - start - 1);
            let after = spaces(mark);
            let after = after + usize::from(bytes[after..].starts_with(b"\r"));
            if after == len {
                found.push(field);
                break;
            }
            if bytes[after] == b'\n' {
                start = spaces(after + 1);
            }
        }
        let word = start
            + bytes[start..]
                .iter()
                .position(|byte| !byte.is_ascii_alphabetic())
                .unwrap_or(len - start);
        if word == len {
            found.push(field);
            break;
        }
        if key == "authorization" && bytes[word] == b' ' && SCHEMES.contains(&&lower[start..word]) {
            start = spaces(word);
        }
        let Some(stop) = bytes[start..]
            .iter()
            .position(|byte| matches!(byte, b'\r' | b'\n' | b'"' | b'\''))
            .map(|stop| start + stop)
        else {
            field.values.push((start, len));
            found.push(field);
            break;
        };
        // Its spaces at the end are not part of it.
        let end = start + text[start..stop].trim_end().len();
        if end == start {
            continue;
        }
        field.values.push((start, end));
        field.end = stop;
        found.push(field);
    }
    found
}

/// Whether `key`, lowercase and without `_` or `-`, ends with `end`.
fn key_ends(key: &str, end: &str) -> bool {
    let mut key = key
        .bytes()
        .rev()
        .filter(|byte| !matches!(byte, b'_' | b'-'))
        .map(|byte| byte.to_ascii_lowercase());
    end.bytes().rev().all(|byte| key.next() == Some(byte))
}

/// Where the key of a setting is written, which says how its value ends.
#[derive(PartialEq)]
enum Place {
    /// At the start of its line but for a diff's mark, a YAML list's dash and its quote, an
    /// `export`, a Dockerfile's `ENV`, cmd's `set` or PowerShell's `$env:`.
    Line,
    /// After a URL's `?` or `&`: its value ends at the next `&` or `#` too.
    Query,
    /// After a connection string's `;` or a `docker run -e` (`--env`), which starts at its byte.
    Pair(usize),
    /// After a whitespace or a `(`, in the middle of a line: only as `key=value` with no space, which
    /// reads as it does at a line's start, so a text cut before it reads the same
    /// (`login failed, token=…`). A password's value, which runs to a line's end there, is the
    /// exception: streamed, it masks more than whole, never less.
    Word,
}

/// Where the key that starts after `before` is written, if it is where a setting is.
fn place(before: &str) -> Option<Place> {
    let line = before.rsplit('\n').next().unwrap_or_default();
    if line.ends_with(['?', '&']) {
        return Some(Place::Query);
    }
    let words = line.trim_end_matches([' ', '\t']);
    let at = before.len() - line.len() + words.len();
    if words.ends_with(';') {
        return Some(Place::Pair(at - 1));
    }
    let option = |name: &str| {
        words
            .strip_suffix(name)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with([' ', '\t']))
    };
    if words.len() < line.len()
        && let Some(name) = ["-e", "--env"].into_iter().find(|name| option(name))
    {
        return Some(Place::Pair(at - name.len()));
    }
    let line = line.trim_start_matches([' ', '\t', '+', '-']);
    let line = line.strip_prefix(['"', '\'']).unwrap_or(line);
    let prefixed = |prefix: &str| {
        line.get(..prefix.len())
            .filter(|start| start.eq_ignore_ascii_case(prefix))
            .map(|_| &line[prefix.len()..])
    };
    let line = ["export", "env", "set"]
        .iter()
        .find_map(|prefix| prefixed(prefix).filter(|rest| rest.starts_with([' ', '\t'])))
        .or_else(|| prefixed("$env:"))
        .unwrap_or(line);
    line.chars()
        .all(|c| matches!(c, ' ' | '\t'))
        .then_some(Place::Line)
        .or_else(|| line.ends_with([' ', '\t', '(']).then_some(Place::Word))
}

/// Whether `text` is a name of code: a letter or `_` first, then letters, digits, `_`, `.` or `:`.
fn name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':'))
}

/// Whether an unquoted value is code rather than a secret: a call or a generic type whose
/// arguments are none or a name (`read()`, `Optional[str]`, `Vec<u8>`).
fn code(value: &str) -> bool {
    let Some(open) = value.find(['(', '[', '<']) else {
        return false;
    };
    let close = match value.as_bytes()[open] {
        b'(' => ')',
        b'[' => ']',
        _ => '>',
    };
    let Some(inside) = value[open + 1..].strip_suffix(close) else {
        return false;
    };
    name(&value[..open]) && (inside.is_empty() || name(inside))
}

/// Whether an unquoted value set with spaces around its `=` is an expression of code: a dotted
/// name (`self.token`, `resp.json()[…`), a call or an index (`read()`, `os.getenv(` and
/// `config[` cut at their quote).
fn expression(value: &str) -> bool {
    let head = value
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.')))
        .map_or(value, |end| &value[..end]);
    name(head)
        && ((head.contains('.') && !head.ends_with('.'))
            || code(value)
            || matches!(&value[head.len()..], "(" | "["))
}

/// Whether the tight value of a `key=value` in the middle of a line is code, read back from a
/// diff, a file or a command's output (`Client(url, token=self.token)`, `local token=$(gh auth
/// token)`, `--token=$GH_TOKEN`): a variable's expansion, a dotted name or a call (`expression`),
/// with or without the `)`, `,` or `;` that ends it. That end alone makes no code: an opaque
/// value followed by punctuation (`token=AbC123…,`) is masked, and so is a bare name
/// (`token=token)`, `let token=foo_bar;`), which no shape tells from one.
fn in_code(value: &str) -> bool {
    let core = value.strip_suffix([')', ',', ';']).unwrap_or(value);
    [value, core]
        .into_iter()
        .any(|part| part.starts_with('$') || expression(part) || code(part))
}

/// Whether a value set to a password with spaces around its `=` is plainly code, for an ini
/// file's password may hold dots and brackets: a name of lowercase letters (`password`, `pw`), a
/// member of `self`, `this` or of a password's name (`self.password`, `cfg.password`), or a call
/// of such a name with no argument or names (`hash(pw)`, `read()`). Not `Welcome(x)`, `abc.def`.
fn plain_code(value: &str) -> bool {
    let lower = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            && part.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
    };
    if let Some((call, arguments)) = value.split_once('(') {
        return call.split('.').all(lower)
            && arguments.strip_suffix(')').is_some_and(|arguments| {
                arguments.is_empty() || arguments.split(',').all(|argument| lower(argument.trim()))
            });
    }
    let parts: Vec<&str> = value.split('.').collect();
    parts.iter().all(|part| lower(part))
        && (parts.len() == 1
            || matches!(parts[0], "self" | "this")
            || parts.last().is_some_and(|last| login_key(last)))
}

/// Whether a password's setting is a list's requirement, prose: `- Password: 8 chars minimum`, a
/// capitalised key after `- `, its colon, a number and words.
fn requirement(before: &str, key: &str, sign: u8, value: &str) -> bool {
    let mut words = value.split_whitespace();
    before.trim_start_matches([' ', '\t']) == "- "
        && key.starts_with(|c: char| c.is_ascii_uppercase())
        && sign == b':'
        && words
            .next()
            .is_some_and(|number| number.chars().all(|c| c.is_ascii_digit()))
        && words
            .next()
            .is_some_and(|word| word.chars().all(char::is_alphabetic))
}

/// Each setting whose key is not quoted and names a secret (`login_key`: `password`, `passwd`,
/// `secret`, `token`, `api_key`, `client_secret`…), and one that may still be coming at the text's
/// end: where a setting is written (`place`), YAML's `  db_password: …`, a diff's
/// `+token: …`, a list's `- POSTGRES_PASSWORD=…`, `export PASSWORD=…`, a Dockerfile's
/// `ENV PASSWORD=…`, cmd's `set PASSWORD=…`, PowerShell's `$env:PASSWORD = "…"`, a URL's
/// `?password=…`, a connection string's `;Password=…;`, `docker run -e POSTGRES_PASSWORD=…`. In
/// prose, its colon starts a sentence. Its value runs to the end of its line or a quote, or, as
/// `key=value` with no space, to a whitespace, and a `;` or `&` too in a URL's query (`#` too), a
/// connection string or after `-e`; a YAML block's (`|`, `>`) is each of its lines, a diff's
/// mark left out.
fn settings(text: &str) -> Vec<LoginField> {
    let (bytes, len) = (text.as_bytes(), text.len());
    let coming = len + 1;
    let spaces = |mut at: usize| {
        while at < len && matches!(bytes[at], b' ' | b'\t') {
            at += 1;
        }
        at
    };
    let key_char = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
    let mut found = Vec::new();
    let mut at = 0;
    while at < len {
        if !key_char(bytes[at]) {
            at += 1;
            continue;
        }
        let key_start = at;
        while at < len && key_char(bytes[at]) {
            at += 1;
        }
        let key = &text[key_start..at];
        // A key still coming is the text's last word, which `settled` holds.
        if at == len {
            break;
        }
        // An `Authorization`'s scheme is kept: `header` masks it.
        if !LOGIN_KEY_ENDS.iter().any(|end| key_ends(key, end))
            || key_ends(key, "authorization")
            || !login_key(key)
        {
            continue;
        }
        let Some(place) = place(&text[..key_start]) else {
            continue;
        };
        // At a line's start, from the line's start: what is before the key (a diff's mark, the
        // indent of a YAML block's key) says how its value is read.
        let from = match place {
            Place::Line => text[..key_start].rfind('\n').map_or(0, |at| at + 1),
            Place::Pair(at) => at,
            Place::Query | Place::Word => key_start,
        };
        let mut field = LoginField {
            at: from,
            values: Vec::new(),
            end: coming,
        };
        let sign = spaces(at);
        if sign + 1 >= len {
            if sign == len || matches!(bytes[sign], b':' | b'=') {
                found.push(field);
                break;
            }
            continue;
        }
        if !matches!(bytes[sign], b':' | b'=') {
            continue;
        }
        let tight = sign == at && bytes[sign] == b'=' && !matches!(bytes[sign + 1], b' ' | b'\t');
        // A dotted key is a setting's only as `key=value` (`spring.datasource.password=…`): with
        // spaces around it, it is code (`self.password = password`).
        if !tight && (place != Place::Line || key.contains('.')) {
            continue;
        }
        let mut start = spaces(sign + 1);
        if start == len {
            found.push(field);
            break;
        }
        let password = key_ends(key, "password") || key_ends(key, "passwd");
        // A token's value between angle brackets ends at its `>`, as at a quote
        // (`token=<…>dir=<…>`); a password's may hold them.
        let angled = !password && bytes[start] == b'<';
        let quoted = angled || matches!(bytes[start], b'"' | b'\'');
        if quoted {
            start += 1;
        } else if bytes[sign] == b':'
            && matches!(bytes[start], b'|' | b'>')
            && let Some((values, end)) = block(text, key_start, start)
        {
            field.values = values;
            field.end = end;
            at = end.min(len);
            found.push(field);
            if end == coming {
                break;
            }
            continue;
        }
        let ends: &[u8] = match (quoted, tight, &place) {
            _ if angled => b"\r\n>",
            (false, false, _) if password => b"\r\n",
            (true, ..) | (false, false, _) => b"\r\n\"'",
            (false, true, Place::Query) => b"\"'&#",
            (false, true, Place::Pair(_)) => b"\"'&;",
            (false, true, Place::Line | Place::Word) => b"\r\n\"'",
        };
        // At a line's start, a password's value runs to the line's end (`.env`, `- PASSWORD=a b`,
        // `password = my secret phrase`), but for a `; ` that ends a connection string's pair
        // after `key=`; elsewhere, and a token's after `key=`, to a whitespace.
        let line = !quoted && place == Place::Line && password;
        let stop = (start..len).find(|&at| {
            ends.contains(&bytes[at])
                || (!quoted
                    && tight
                    && if line {
                        bytes[at] == b';' && bytes.get(at + 1).is_some_and(u8::is_ascii_whitespace)
                    } else {
                        bytes[at].is_ascii_whitespace()
                    })
        });
        let mut end = stop.unwrap_or(len);
        if line {
            // Without a comment after it.
            end = text[start..end]
                .find(" #")
                .or_else(|| text[start..end].find("\t#"))
                .map_or(end, |comment| start + comment);
        }
        end = start + text[start..end].trim_end().len();
        // A `;` that ends it is the end of a pair: cut where it ends, a connection string's
        // `; Password=…;` reads as one at a line's start.
        if !quoted && tight && place == Place::Line && stop.is_some() {
            end -= usize::from(text[start..end].ends_with(';'));
        }
        let value = &text[start..end];
        // Unquoted, code passes a name on (`password=password,`). A password's value, with spaces
        // or a colon, is code only plainly (`password = hash(pw)`, `dbPassword: string;`, a
        // colon's only with its `;`), and prose only as a list's requirement. A token's or a
        // secret's is prose with several words, and code ends in `;` or `,` (`token: string;`,
        // `secret: Secret,`), is an expression set with spaces around its `=`
        // (`token = self.token`), calls or names a type (`Optional[str]`), or is a word or a
        // number (`token: str`, `max_token: 100`). Punctuation alone is no secret (`token=<>`).
        let clear = !value.contains(char::is_alphanumeric)
            || (!quoted
                && (place == Place::Word && in_code(value)
                    || value.strip_suffix(',') == Some(key)
                    || if password {
                        let statement = value.strip_suffix(';');
                        !tight
                            && ((bytes[sign] == b'=' && plain_code(statement.unwrap_or(value)))
                                || statement.is_some_and(plain_code)
                                || requirement(&text[from..key_start], key, bytes[sign], value))
                    } else {
                        (!tight && (value.contains([' ', '\t']) || value.ends_with(';')))
                            || (bytes[sign] == b'=' && !tight && expression(value))
                            || (place != Place::Word && value.ends_with(','))
                            || code(value)
                            || value.chars().all(|c| c.is_alphabetic())
                            || value.chars().all(|c| c.is_ascii_digit())
                    }));
        let Some(stop) = stop else {
            // Cut short, it may still change.
            if !clear && end > start {
                field.values.push((start, end));
            }
            found.push(field);
            break;
        };
        if clear || end == start {
            continue;
        }
        field.values.push((start, end));
        field.end = stop;
        found.push(field);
    }
    found
}

/// The lines of the YAML block whose mark (`|`, `>-`, with a comment after it or not) is at
/// `mark`, of the key at `key`, and where the block ends, past the text's end while it may still
/// be coming; `None` if it is not a block. Its lines are those indented more than its key's, the
/// first may be blank.
fn block(text: &str, key: usize, mark: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let (bytes, len) = (text.as_bytes(), text.len());
    let coming = len + 1;
    let spaces = |mut at: usize| {
        while at < len && matches!(bytes[at], b' ' | b'\t') {
            at += 1;
        }
        at
    };
    let indicators = mark
        + 1
        + bytes[mark + 1..]
            .iter()
            .position(|byte| !matches!(byte, b'-' | b'+' | b'0'..=b'9'))
            .unwrap_or(len - mark - 1);
    let mut after = spaces(indicators);
    if after < len && bytes[after] == b'#' && after > indicators {
        after = text[after..].find('\n').map_or(len, |end| after + end);
    }
    after += usize::from(bytes[after..].starts_with(b"\r"));
    if after == len {
        return Some((Vec::new(), coming));
    }
    if bytes[after] != b'\n' {
        return None;
    }
    let line_start = text[..key].rfind('\n').map_or(0, |at| at + 1);
    // In a diff, each line's first byte is its mark (`+`, `-`, ` `), which is no indent: a key
    // line of context starts with a space, and an indent measured after one more space reads
    // the same. A key may hold the `-` it starts with (`-password: |`), and a key line may be
    // unmarked while its block's lines are (`password: |` then `-  old` and `+  new`).
    let marked = line_start < key && matches!(bytes[line_start], b'+' | b'-' | b' ');
    let diff = marked
        || text[after + 1..]
            .split('\n')
            .find(|line| !line.trim().is_empty())
            .is_some_and(|line| line.starts_with(['+', '-']));
    let key_line = &text[line_start + usize::from(marked)..key];
    let indent = key_line.len() - key_line.trim_start_matches(' ').len();
    let mut values = Vec::new();
    let mut inner = None;
    let mut line = after + 1;
    loop {
        if line >= len {
            return Some((values, coming));
        }
        let from = line + usize::from(diff && matches!(bytes[line], b'+' | b'-' | b' '));
        let first = spaces(from);
        let width = first - from;
        let eol = text[line..].find('\n').map(|end| line + end);
        let body = first + text[first..eol.unwrap_or(len)].trim_end().len();
        if body == first {
            match eol {
                Some(eol) => {
                    line = eol + 1;
                    continue;
                }
                // Blank so far: its indent may still grow.
                None => return Some((values, coming)),
            }
        }
        if width <= indent || inner.is_some_and(|inner| width < inner) {
            return Some((values, line));
        }
        inner.get_or_insert(width);
        values.push((first, body));
        match eol {
            Some(eol) => line = eol + 1,
            None => return Some((values, coming)),
        }
    }
}

/// The commands of MySQL and MariaDB that take a password as `-p<password>`.
const MYSQL: [&str; 4] = ["mysql", "mysqldump", "mysqladmin", "mariadb"];

/// Each line that runs a command of `MYSQL`, from its command to the line's end, past the text's
/// end while the line may still be coming, with the password of each of its `-p<password>`: a
/// `-p` alone asks for it.
fn mysql_passwords(text: &str) -> Vec<LoginField> {
    let len = text.len();
    let mut found = Vec::new();
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        let whole = line.ends_with('\n');
        let words: Vec<(usize, &str)> = line
            .split_ascii_whitespace()
            .map(|word| {
                (
                    line_start + (word.as_ptr() as usize - line.as_ptr() as usize),
                    word,
                )
            })
            .collect();
        line_start += line.len();
        let Some(command) = words
            .iter()
            .position(|(_, word)| MYSQL.contains(&word.rsplit('/').next().unwrap_or(word)))
        else {
            continue;
        };
        // Its arguments end where another command starts.
        let mut values = Vec::new();
        for &(at, word) in &words[command + 1..] {
            if matches!(word, "|" | "||" | "&&" | ";") {
                break;
            }
            if word.len() > 2 && word.starts_with("-p") {
                values.push((at + 2, at + word.trim_end_matches(';').len()));
            }
            if word.ends_with(';') {
                break;
            }
        }
        if whole && values.is_empty() {
            continue;
        }
        found.push(LoginField {
            at: words[command].0,
            values,
            end: if whole { line_start - 1 } else { len + 1 },
        });
    }
    found
}

/// Where the string value of each key that names a token is, and the credentials of each header
/// that carries them.
fn login_values(text: &str) -> Vec<(usize, usize)> {
    login_fields(text)
        .into_iter()
        .chain(headers(text))
        .flat_map(|field| field.values)
        .filter(|(start, end)| end > start)
        .collect()
}

/// `text` with each of `values` (where a secret starts and ends) masked, and `cuts` moved as
/// `Secrets::mask_with_cuts` says.
fn mask_ranges(text: &str, mut values: Vec<(usize, usize)>, cuts: &mut [usize]) -> String {
    values.sort();
    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(values.len());
    for (start, end) in values {
        match ranges.last_mut() {
            // Inside a value already masked, or past its end: the mask goes on to its end.
            Some(last) if start < last.1 => last.1 = last.1.max(end),
            _ => ranges.push((start, end)),
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    let mut cuts = cuts.iter_mut().peekable();
    for (start, end) in ranges {
        while let Some(cut) = cuts.next_if(|cut| **cut <= start) {
            *cut = out.len() + *cut - from;
        }
        out.push_str(&text[from..start]);
        out.push_str(MASK);
        while let Some(cut) = cuts.next_if(|cut| **cut < end) {
            *cut = out.len();
        }
        from = end;
    }
    for cut in cuts {
        *cut = out.len() + *cut - from;
    }
    out.push_str(&text[from..]);
    out
}

/// Whether `text` starts like a known kind of token or a JWT, at the start of a word.
fn token_start(text: &str) -> bool {
    text.starts_with("eyJ") || TOKEN_PREFIXES.iter().any(|prefix| text.starts_with(prefix))
}

/// Whether a file of that name holds secrets as `KEY=VALUE` lines: `.env`, `.env.local`…
pub fn secret_file(name: &str) -> bool {
    name == ".env" || name.starts_with(".env.")
}

/// The values of the `KEY=VALUE` lines of a file holding secrets, every one of them: whatever its
/// key, a value of such a file is not for a command's output to show. Comments, an `export` in
/// front and the quotes around a value are left out.
pub fn file_values(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line);
            if line.starts_with('#') {
                return None;
            }
            let (_, value) = line.split_once('=')?;
            let value = value.trim();
            let value = [('"', '"'), ('\'', '\'')]
                .iter()
                .find_map(|(open, close)| value.strip_prefix(*open)?.strip_suffix(*close))
                .unwrap_or(value);
            (!value.is_empty()).then(|| value.to_owned())
        })
        .collect()
}

/// The values of the files holding secrets that a diff in `text` shows, as they were and as they
/// are: those of its lines below the header of such a file (`diff --git a/.env b/.env`,
/// `+++ b/.env`), up to the next file or the next commit.
pub fn diff_values(text: &str) -> Vec<String> {
    let secret = |header: &str| {
        let path = header.split('\t').next().unwrap_or(header).trim_end();
        let name = path.rsplit(['/', ' ']).next().unwrap_or(path);
        secret_file(name.trim_matches('"'))
    };
    let mut values = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        // A line of a file starts with its mark: these are never one.
        if line.starts_with("diff ") || line.starts_with("commit ") {
            inside = line.starts_with("diff ") && secret(line);
        } else if (line.starts_with("--- ") || line.starts_with("+++ ")) && secret(line) {
            inside = true;
        } else if inside {
            values.extend(file_values(line.trim_start_matches(['+', '-', ' '])));
        }
    }
    values
}

/// How a file writes a private key.
#[derive(Clone, Copy, PartialEq)]
enum KeyFormat {
    /// `-----BEGIN … PRIVATE KEY-----`, and PGP's `-----BEGIN PGP PRIVATE KEY BLOCK-----`.
    Pem,
    /// `---- BEGIN SSH2 ENCRYPTED PRIVATE KEY ----`.
    Ssh2,
    /// `PuTTY-User-Key-File-3: …`, to its `Private-MAC: …`.
    Putty,
}

/// How each header of a private key starts.
const KEY_BEGINS: [&str; 4] = [
    "-----BEGIN ",
    "---- BEGIN ",
    "PuTTY-User-Key-File-",
    "Private-Lines: ",
];

impl KeyFormat {
    /// How its header starts, and what closes the header's label; PuTTY's has none.
    fn begin(self) -> (&'static str, &'static str) {
        match self {
            KeyFormat::Pem => (KEY_BEGINS[0], "-----"),
            KeyFormat::Ssh2 => (KEY_BEGINS[1], "----"),
            KeyFormat::Putty => (KEY_BEGINS[2], ""),
        }
    }

    /// Where the first end line of `text` starts and ends. An end with no label and dashes after
    /// it is prose naming one, or a line cut short; so is a `Private-MAC:` with no digest.
    fn end(self, text: &str) -> Option<(usize, usize)> {
        self.ends(text).next()
    }

    fn ends(self, text: &str) -> impl Iterator<Item = (usize, usize)> {
        let begin = match self {
            KeyFormat::Pem => "-----END ",
            KeyFormat::Ssh2 => "---- END ",
            KeyFormat::Putty => "Private-",
        };
        text.match_indices(begin).filter_map(move |(at, begin)| {
            let from = at + begin.len();
            let rest = &text[from..];
            if self == KeyFormat::Putty {
                // Its first version says `Private-Hash`.
                let digest = ["MAC:", "Hash:"]
                    .iter()
                    .find_map(|name| rest.strip_prefix(name))?
                    .trim_start_matches(' ');
                let length = digest
                    .find(|c: char| !c.is_ascii_hexdigit())
                    .unwrap_or(digest.len());
                return (length >= 32).then_some((at, text.len() - digest.len() + length));
            }
            let (_, dashes) = self.begin();
            let close =
                rest.find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' '))?;
            rest[close..]
                .starts_with(dashes)
                .then_some((at, from + close + dashes.len()))
        })
    }
}

/// A private key's header in a text.
struct KeyHeader {
    format: KeyFormat,
    at: usize,
    /// Where it ends.
    from: usize,
    /// The `Private-Lines: 14` of a PuTTY key, which starts one only when its header is not shown.
    lines: bool,
}

/// Whether the label of a header or an end line is a private key's.
fn private_label(label: &str) -> bool {
    let label = label.trim_end();
    ["PRIVATE KEY", "PRIVATE KEY BLOCK"]
        .iter()
        .any(|end| label.ends_with(end))
}

/// The private keys' headers of `text`, in its order.
fn key_headers(text: &str) -> Vec<KeyHeader> {
    let mut found = Vec::new();
    for format in [KeyFormat::Pem, KeyFormat::Ssh2] {
        let (begin, dashes) = format.begin();
        for (at, _) in text.match_indices(begin) {
            let label = at + begin.len();
            let Some(close) = text[label..].find(dashes) else {
                break;
            };
            if private_label(&text[label..label + close]) {
                found.push(KeyHeader {
                    format,
                    at,
                    from: label + close + dashes.len(),
                    lines: false,
                });
            }
        }
    }
    for (begin, close, lines) in [(KEY_BEGINS[2], ":", false), (KEY_BEGINS[3], "", true)] {
        for (at, _) in text.match_indices(begin) {
            let number = &text[at + begin.len()..];
            let rest = number.trim_start_matches(|c: char| c.is_ascii_digit());
            if rest.len() < number.len() && rest.starts_with(close) {
                found.push(KeyHeader {
                    format: KeyFormat::Putty,
                    at,
                    from: text.len() - rest.len() + close.len(),
                    lines,
                });
            }
        }
    }
    found.sort_by_key(|header| header.at);
    found
}

/// Where each private key block is, to its end line or, without one, what may be a part of the key after
/// its header (`key_parts`).
fn private_keys(text: &str) -> Vec<(usize, usize)> {
    let headers = key_headers(text);
    let mut keys = Vec::new();
    let mut done = 0;
    // The formats with no end line after one header: there is none after the next ones.
    let mut endless = Vec::new();
    // Whether a part of a key cut short was found, which the next blocks may go on with.
    let mut found = false;
    for (index, header) in headers.iter().enumerate() {
        if header.at < done {
            continue;
        }
        if !endless.contains(&header.format) {
            if let Some((_, end)) = header.format.end(&text[header.from..]) {
                done = header.from + end;
                keys.push((header.at, done));
                found = false;
                continue;
            }
            endless.push(header.format);
        }
        // Only a private key's header starts another block: a key's lines may still come after
        // one of another kind, or after a prose that names its prefix.
        let next = headers[index + 1..]
            .iter()
            .find(|next| next.at >= header.from && !next.lines)
            .map(|next| next.at);
        done = next.unwrap_or(text.len());
        let block = &text[header.at..done];
        let parts = key_parts(block, header.from - header.at, next.is_some(), &mut found);
        keys.extend(
            parts
                .into_iter()
                .map(|(start, end)| (header.at + start, header.at + end)),
        );
    }
    keys
}

/// The most words between two lines of a key `key_rest` reads through: a log's prefix, a remark.
/// The numbers of a prefix (a date, a time, a process) are not counted.
const KEY_REST_WORDS: usize = 24;

/// Where the rest of a private key is in `text`, whose start a cut left out with the key's header:
/// the lines that look like a key's before an end line no header comes before. Without that end
/// line, nothing tells them from any other base64.
fn key_rest(text: &str) -> Option<(usize, usize)> {
    let headers = key_headers(text);
    [KeyFormat::Pem, KeyFormat::Ssh2, KeyFormat::Putty]
        .into_iter()
        .filter_map(|format| {
            let (at, end) = format.ends(text).find(|&(at, end)| {
                format == KeyFormat::Putty || private_label(text[at..end].trim_end_matches('-'))
            })?;
            let headed =
                |header: &KeyHeader| header.format == format && header.at < at && !header.lines;
            if headers.iter().any(headed) {
                return None;
            }
            key_before(&text[..at]).map(|start| (start, end))
        })
        .min()
}

/// Where the lines of a key `text` ends with start, if it ends with some.
fn key_before(text: &str) -> Option<usize> {
    let mut words = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let gap = key_gap(&text[at..]);
        if gap > 0 {
            at += gap;
            continue;
        }
        let unit = &text[at..at + key_unit(&text[at..])];
        let core = unit.trim_matches(|c| !key_char(c));
        if !core.is_empty() {
            words.push((at, core));
        }
        at += unit.len();
    }
    let mut start = None;
    let mut others = 0;
    for (index, &(at, core)) in words.iter().rev().enumerate() {
        let pure = core.chars().all(key_char);
        // Its last line may be short.
        let last = index == 0 && pure && !ordinary_word(core);
        let line = core.split(|c| !key_char(c)).any(|run| {
            run.len() >= 40 && run.contains(|c: char| c.is_ascii_uppercase())
                || run.len() >= 16 && mixed(run)
        });
        if last || line {
            (start, others) = (Some(at), 0);
        } else if key_field(core) {
            others = 0;
        } else if !core.chars().all(|c| c.is_ascii_digit()) {
            others += 1;
            if others > KEY_REST_WORDS {
                return start;
            }
        }
    }
    // All the cut left before the end line is the key's.
    start.map(|_| 0)
}

/// The lines an encrypted key has before its base64.
const KEY_HEADERS: [&str; 2] = ["Proc-Type", "DEK-Info"];

/// The fields of a PGP, an SSH2 or a PuTTY key, whose value, any text, runs to its line's end.
const KEY_FIELDS: [&str; 16] = [
    "Version",
    "Comment",
    "MessageID",
    "Hash",
    "Charset",
    "Subject",
    "Encryption",
    "Public-Lines",
    "Key-Derivation",
    "Argon2-Memory",
    "Argon2-Passes",
    "Argon2-Parallelism",
    "Argon2-Salt",
    "Private-Lines",
    "Private-MAC",
    "Private-Hash",
];

/// How the kinds of key a PuTTY key's first line names start.
const KEY_KINDS: [&str; 4] = ["ssh-rsa", "ssh-dss", "ssh-ed", "ecdsa-sha"];

/// Whether `word` ends with the name of a field, a line's prefix before it (`+`, `./a.ppk-`).
fn key_field(word: &str) -> bool {
    KEY_FIELDS.iter().any(|name| {
        word.strip_suffix(name)
            .is_some_and(|before| !before.ends_with(|c: char| c.is_ascii_alphanumeric()))
    })
}

fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "+/=%\\".contains(c)
}

/// Whether `run` holds an uppercase letter, a lowercase one and a digit.
fn mixed(run: &str) -> bool {
    run.contains(|c: char| c.is_ascii_uppercase())
        && run.contains(|c: char| c.is_ascii_lowercase())
        && run.contains(|c: char| c.is_ascii_digit())
}

/// What to mask of `text`, a private key's header (to `from`) and what follows it with no end
/// line: a key cut short, or a text that only names the header. The mask goes on until what is
/// surely prose, two ordinary words in a row on a line or a word no key holds, and starts again at
/// anything later that looks like a key's line. In doubt, it masks. `more`: another private key's
/// header follows `text`. `found`: whether a part of a key was found, rather than its header
/// alone, before `text`, then in it too.
fn key_parts(text: &str, from: usize, more: bool, found: &mut bool) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    // Where the mask being made starts, and the end of the last thing it covers.
    let mut start = Some(0);
    let mut end = from;
    // The end of an ordinary word the line has just shown: the end of a key, or prose starting.
    let mut word: Option<usize> = None;
    let mut at = from;
    while at < text.len() {
        let gap = key_gap(&text[at..]);
        if gap > 0 {
            if line_break(&text[at..at + gap]) {
                end = word.take().unwrap_or(end);
            }
            at += gap;
            continue;
        }
        let unit = &text[at..at + key_unit(&text[at..])];
        let core = unit.trim_matches(|c| !key_char(c));
        let core_at = at + unit.find(core).unwrap_or(0);
        let core_end = core_at + core.len();
        at += unit.len();
        if start.is_some()
            && key_field(core)
            && text[at..]
                .strip_prefix(':')
                .is_some_and(|value| value.is_empty() || value.starts_with(char::is_whitespace))
        {
            let value = &text[at..at + key_line(&text[at..])];
            end = at + value.trim_end().len();
            (word, *found) = (None, true);
            at += value.len();
            continue;
        }
        let pure = core.chars().all(key_char);
        // 16 characters: those a key starts with only say its format. After a part of a key, any
        // but a long word may be the end of its last line. Before one, a run glued to a prefix
        // (`./ca.key-`, a colour's code) is a key's when it ends its line, and no address does.
        let line = core.split(|c| !key_char(c)).any(|run| {
            run.len() >= 40 && run.contains(|c: char| c.is_ascii_uppercase())
                || run.len() >= 16
                    && (*found && !ordinary_word(run)
                        || mixed(run)
                            && (pure
                                || start.is_some()
                                || core.ends_with(run)
                                    && !unit.starts_with("//")
                                    && ends_line(&text[at..])))
        });
        if line {
            start = start.or(Some(core_at));
            (end, word, *found) = (core_end, None, true);
            continue;
        }
        let Some(masked) = start else {
            continue;
        };
        // A diff's mark is left out of a word.
        let bare = core.trim_start_matches('+');
        let closed = unit.ends_with(['.', '!', '?']);
        let hyphen = bare.contains('-');
        let header = hyphen && KEY_HEADERS.iter().any(|name| name.starts_with(bare));
        // Only named, a kind of key says no more of one than its header does.
        let kind = hyphen
            && KEY_KINDS
                .iter()
                .any(|kind| bare.starts_with(kind) || kind.starts_with(bare));
        let ordinary = !header && !kind && ordinary_word(bare);
        let number = !core.is_empty() && core.chars().all(|c| c.is_ascii_digit());
        let prose = unit.chars().any(|c| !c.is_ascii() && c.is_alphanumeric())
            || ordinary && (word.is_some() || closed)
            || !*found && !header && !kind && (!pure || number && closed);
        if prose {
            parts.push((masked, end));
            (start, word) = (None, None);
        } else if ordinary {
            word = Some(core_end);
        } else if !core.is_empty() {
            (end, word) = (core_end, None);
            *found |= header;
        } else if *found && unit.contains('-') {
            // The dashes of an end line cut short.
            (end, word) = (at, None);
        }
    }
    if let Some(masked) = start {
        let last = if more && !*found { None } else { word };
        parts.push((masked, last.unwrap_or(end)));
    }
    parts
}

/// The length of what `text` starts with when it separates two words: a whitespace, a quote, a
/// bracket or the like, or a line break written as two characters (`\n`, whatever escapes its
/// backslash).
fn key_gap(text: &str) -> usize {
    let after = text.trim_start_matches('\\');
    let escapes = text.len() - after.len();
    if escapes > 0 {
        return match after.starts_with(['n', 'r', 't']) {
            true => escapes + 1,
            false => 0,
        };
    }
    text.chars()
        .next()
        .filter(|&c| c.is_whitespace() || "\"'`,:|<>()[]{}".contains(c))
        .map_or(0, char::len_utf8)
}

/// Whether `gap`, which `key_gap` found, ends a line.
fn line_break(gap: &str) -> bool {
    gap.ends_with(['\n', '\r', 'n', 'r'])
}

/// The length of the line `text` starts with, and of those it goes on with after a `\` at its end
/// (an SSH2 key's field).
fn key_line(text: &str) -> usize {
    let mut at = 0;
    while at < text.len() {
        let gap = key_gap(&text[at..]);
        if gap == 0 {
            at += key_unit(&text[at..]);
            continue;
        }
        let piece = &text[at..at + gap];
        // Written as two characters, a break has 1, 2, 4… backslashes, and three times as many
        // when the line goes on.
        let goes_on = match piece.matches('\\').count() {
            0 => text[..at].trim_end_matches('\r').ends_with('\\'),
            escapes => !escapes.is_power_of_two(),
        };
        if line_break(piece) && !goes_on {
            return at;
        }
        at += gap;
    }
    at
}

/// Whether nothing but marks and the end of a colour (`[0m`) comes before the end of the line
/// `text` starts in.
fn ends_line(text: &str) -> bool {
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let gap = key_gap(&text[at..]);
        if gap > 0 && line_break(&text[at..at + gap]) {
            return true;
        }
        if gap == 0 && c.is_alphabetic() && c != 'm' {
            return false;
        }
        at += gap.max(c.len_utf8());
    }
    true
}

/// The length of what `text` starts with, up to what `key_gap` finds.
fn key_unit(text: &str) -> usize {
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if key_gap(&text[at..]) > 0 {
            break;
        }
        // A run of backslashes is read once.
        at += match text[at..].len() - text[at..].trim_start_matches('\\').len() {
            0 => c.len_utf8(),
            escapes => escapes,
        };
    }
    at
}

/// Whether `word` is written as an ordinary word is: letters (a hyphen among them), lowercase
/// after the first, and not as long as a key's line.
fn ordinary_word(word: &str) -> bool {
    word.len() <= 24
        && word.starts_with(|c: char| c.is_ascii_alphabetic())
        && word[1..]
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '-')
}

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// The length of the JWT `text` starts with: three parts of base64url joined by dots, the first
/// two not empty.
fn jwt(text: &str) -> Option<usize> {
    if !text.starts_with("eyJ") {
        return None;
    }
    let part = |from: usize| {
        text[from..]
            .find(|c| !token_char(c))
            .map_or(text.len(), |n| from + n)
    };
    let header = part(0);
    let payload = text[header..].strip_prefix('.').map(|_| part(header + 1))?;
    let signature = text[payload..]
        .strip_prefix('.')
        .map(|_| part(payload + 1))?;
    (payload > header + 1).then_some(signature)
}

/// The length of the `user:password` part of the URL whose `://` `text` follows.
fn userinfo(text: &str) -> Option<usize> {
    let end = text.find(|c: char| matches!(c, '@' | '/' | '?' | '#') || c.is_whitespace())?;
    (end > 0 && text[end..].starts_with('@') && text[..end].contains(':')).then_some(end)
}

/// Where each token, JWT and URL's password of `text` is.
fn token_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    // The character before `at`, none after what is masked: a token may start there.
    let mut previous = None;
    'scan: while at < text.len() {
        let rest = &text[at..];
        if let Some(after) = rest.strip_prefix("://")
            && let Some(end) = userinfo(after)
        {
            found.push((at + 3, at + 3 + end));
            at += 3 + end;
            previous = None;
            continue;
        }
        if previous.is_none_or(|c| !token_char(c)) {
            if let Some(end) = jwt(rest) {
                found.push((at, at + end));
                at += end;
                previous = None;
                continue;
            }
            for prefix in TOKEN_PREFIXES {
                if let Some(after) = rest.strip_prefix(prefix) {
                    let body = after.find(|c| !token_char(c)).unwrap_or(after.len());
                    if body >= 16 {
                        let end = at + prefix.len() + body;
                        found.push((at, end));
                        at = end;
                        previous = None;
                        continue 'scan;
                    }
                }
            }
        }
        let c = rest.chars().next().expect("rest is not empty");
        at += c.len_utf8();
        previous = Some(c);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_of_a_basic_credential_is_masked() {
        use base64::Engine as _;
        // Invented: the secret holds a `/`, and its base64 a `+`, a `/` and padding.
        let secret = "pw/9xQ2vab~cd?e";
        let encoded = base64::engine::general_purpose::STANDARD.encode(format!("sam:{secret}"));
        assert!(
            encoded.contains(['+', '/']) && encoded.ends_with('='),
            "{encoded}"
        );
        // The forms `add_vault_login` registers, given here: the vault's values are this
        // process's, and its other tests would see them.
        let forms = login_forms(Some("sam"), secret);
        let unpadded = encoded.trim_end_matches('=');
        let percent = |text: &str| {
            text.replace('+', "%2B")
                .replace('/', "%2F")
                .replace('=', "%3D")
                .replace('~', "%7E")
                .replace('?', "%3F")
        };
        let slashed = |text: &str| text.replace('/', "\\/");
        for form in [
            encoded.clone(),
            unpadded.to_owned(),
            percent(&encoded),
            percent(unpadded),
            slashed(&encoded),
            slashed(unpadded),
            slashed(secret),
        ] {
            let masked = mask_also(&format!("said {form} back"), &BTreeMap::new(), &forms);
            assert_eq!(masked, "said [masked] back", "{form}");
        }
    }

    #[test]
    fn the_value_of_a_variable_named_like_a_secret_is_masked() {
        let env = BTreeMap::from([
            ("NPM_TOKEN".into(), "s3cr3t-value".into()),
            ("COMPOSE_PROJECT_NAME".into(), "app-login".into()),
        ]);

        assert_eq!(
            mask("auth s3cr3t-value for app-login", &env),
            "auth [masked] for app-login"
        );
    }

    #[test]
    fn a_variable_named_with_key_auth_or_pass_is_a_secret() {
        for name in [
            "STRIPE_KEY",
            "NPM_AUTH",
            "DB_PASS",
            "api_key",
            "PRIVATE_KEY",
        ] {
            let env = BTreeMap::from([(name.into(), "0123456789abcdef".into())]);

            assert_eq!(
                mask("value 0123456789abcdef.", &env),
                "value [masked].",
                "{name}"
            );
        }
    }

    #[test]
    fn a_git_setting_s_name_is_not_a_secret() {
        let env = BTreeMap::from([
            (
                "GIT_CONFIG_KEY_0".into(),
                "url.nowhere.pushInsteadOf".into(),
            ),
            ("GIT_CONFIG_VALUE_0".into(), "".into()),
        ]);

        assert_eq!(
            mask("GIT_CONFIG_KEY_0=url.nowhere.pushInsteadOf", &env),
            "GIT_CONFIG_KEY_0=url.nowhere.pushInsteadOf"
        );
    }

    #[test]
    fn a_longer_secret_holding_a_shorter_one_is_masked_whole() {
        let env = BTreeMap::from([
            ("A_TOKEN".into(), "abcdef".into()),
            ("B_TOKEN".into(), "abcdefghijkl".into()),
        ]);

        assert_eq!(
            mask("abcdefghijkl and abcdef", &env),
            "[masked] and [masked]"
        );
    }

    #[test]
    fn the_tokens_of_known_shapes_are_masked() {
        let env = BTreeMap::new();
        let table = [
            (
                "npm npm_aBcDeFgHiJkLmNoPqRsTuVwXyZ0123456789 ok",
                "npm [masked] ok",
            ),
            ("pypi-AgEIcHlwaS5vcmcCJDAwMDAwMDAw-fake ok", "[masked] ok"),
            (
                "key=AIzaSyFAKEfakeFAKEfakeFAKEfakeFAKE012 ok",
                "key=[masked] ok",
            ),
            (
                "Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJmYWtlIn0.c2lnbmF0dXJl-x_y done",
                "Bearer [masked] done",
            ),
            (
                "before\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAA\nZmFrZQ==\n\
                 -----END OPENSSH PRIVATE KEY-----\nafter",
                "before\n[masked]\nafter",
            ),
            (
                "-----BEGIN RSA PRIVATE KEY-----\nZmFrZSBrZXkgY3V0IHNob3J0",
                "[masked]",
            ),
            (
                "fetch https://someone:hunter2-fake@forge.example/app.git failed",
                "fetch https://[masked]@forge.example/app.git failed",
            ),
            // Neither a password nor a JWT nor a token: kept.
            (
                "ssh://git@forge.example/app.git",
                "ssh://git@forge.example/app.git",
            ),
            ("eyJ.short", "eyJ.short"),
            ("risk-taking sk-short npm_x", "risk-taking sk-short npm_x"),
        ];
        for (text, masked) in table {
            assert_eq!(mask(text, &env), masked, "{text}");
        }
    }

    #[test]
    fn a_diff_of_a_secret_file_gives_its_values_of_both_moments_and_of_no_other_file() {
        let text = "commit 1234\n\n    TITLE=not-a-secret\n\n\
                    diff --git a/api/.env b/api/.env\n--- a/api/.env\n+++ b/api/.env\n\
                    @@ -1,2 +1,2 @@\n-TOKEN=old-value\n+TOKEN=\"new-value\"\n KEPT=same-value\n\
                    diff --git a/notes.md b/notes.md\n--- a/notes.md\n+++ b/notes.md\n\
                    @@ -1 +1 @@\n-LEVEL=plain-words\n";
        assert_eq!(diff_values(text), ["old-value", "new-value", "same-value"]);
        let plain = "--- .env.old\t2026-01-01\n+++ .env\t2026-01-02\n-TOKEN=old-value\n";
        assert_eq!(diff_values(plain), ["old-value"]);
        assert!(diff_values("TOKEN=told-by-a-program\n").is_empty());
    }

    #[test]
    fn the_values_of_a_secret_file_are_masked_whatever_their_key() {
        let file = "# the database\nDATABASE_URL=postgres://app@db/app\nexport \
                    SIGNING=\"0123456789abcdef\"\nSHORT=ab\nEMPTY=\n";
        let values = file_values(file);
        assert_eq!(values, ["postgres://app@db/app", "0123456789abcdef", "ab"]);

        assert_eq!(
            mask_also(
                "url postgres://app@db/app key 0123456789abcdef ab",
                &BTreeMap::new(),
                &values
            ),
            "url [masked] key [masked] ab"
        );
        assert!(secret_file(".env") && secret_file(".env.local"));
        assert!(!secret_file("env") && !secret_file(".envrc"));
    }

    #[test]
    fn a_masked_text_is_cut_in_pieces_never_inside_a_mask() {
        let masked = format!("{}{MASK} and more", "w".repeat(1_995));

        let cut = pieces(&masked, 2_000);

        assert_eq!(cut, ["w".repeat(1_995), format!("{MASK} and more")]);
        assert_eq!(pieces("ab[masked]cd", 4), ["ab", "[masked]", "cd"]);
        assert_eq!(pieces(&"é".repeat(5), 2), ["éé", "éé", "é"]);
        assert!(pieces("", 2).is_empty());
    }

    #[test]
    fn the_pieces_of_a_text_read_as_they_do_in_it_masked_whole() {
        let env = BTreeMap::from([("API_TOKEN".into(), "s3cr3t-token-value".into())]);
        let secrets = Secrets::new(&env, &["open sesame".to_owned()]);
        for text in [REPLY, "ab open sesame, open sesameopen sesame"] {
            let masked = secrets.mask(text);
            for cut in (0..=text.len()).filter(|&at| text.is_char_boundary(at)) {
                let pieces = secrets.mask_pieces(&[&text[..cut], "", &text[cut..]]);
                assert_eq!(pieces.concat(), masked, "{cut}");
                assert!(pieces[1].is_empty(), "{cut}");
                assert!(!pieces[2].starts_with("sesame"), "{cut}");
            }
        }
        assert_eq!(
            secrets.mask_pieces(&["an op", "en ses", "ame opens"]),
            ["an [masked]", "", " opens"]
        );
        assert!(secrets.mask_pieces(&[]).is_empty());
    }

    #[test]
    fn a_value_is_begun_where_the_end_of_a_text_is_its_start() {
        let values = ["open sesame".to_owned(), "élan vital".to_owned()];

        assert_eq!(begun("say open ses", &values), Some(4));
        assert_eq!(begun("say o", &values), Some(4));
        assert_eq!(begun("un é", &values), Some(3));
        assert_eq!(begun("say open sesame", &values), None);
        assert_eq!(begun("say open it", &values), None);
        assert_eq!(begun("a", &["abc".to_owned()]), None);
        for (piece, across) in [("say open ", true), ("n ses", true), ("say it", false)] {
            assert_eq!(goes_on(piece, &values), across, "{piece}");
        }
        // A value that ends as it starts.
        let twice = ["hunter2-hunter2".to_owned()];
        assert_eq!(begun("is hunter2-hunter2", &twice), None);
        assert_eq!(begun("is hunter2-hunter2h", &twice), Some(18));
        assert_eq!(begun("is hunter2", &twice), Some(3));
    }

    /// `text` streamed in the pieces `pieces` cuts it into, each settled part masked as it comes and
    /// the rest at the end, as the recorder does.
    fn streamed(text: &str, pieces: &[usize], env: &BTreeMap<OsString, OsString>) -> String {
        let secrets = Secrets::new(env, &[]);
        let (mut shown, mut held, mut from) = (String::new(), String::new(), 0);
        for &to in pieces.iter().chain([&text.len()]) {
            held.push_str(&text[from..to]);
            from = to;
            let cut = secrets.settled(&held);
            shown.push_str(&secrets.mask(&held[..cut]));
            held.drain(..cut);
        }
        shown + &secrets.mask(&held)
    }

    /// A reply holding every kind of secret `mask` knows, all invented.
    const REPLY: &str = "Done: the value s3cr3t-token-value is set, \
        token=ghp_abcdefghijklmnopqrstuvwxyz0123 ok, \
        Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJmYWtlIn0.c2lnbmF0dXJl-x_y done, \
        fetch https://someone:hunter2-fake@forge.example/app.git, a key\n\
        -----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAA\nZmFrZQ==\n\
        -----END OPENSSH PRIVATE KEY-----\nand é, ok.";

    /// A reply with no whitespace, longer than `HELD_WORD`, holding secrets: minified JSON.
    fn long_word() -> String {
        format!(
            "{{\"a\":\"{}\",\"token\":\"ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789\",\
             \"jwt\":\"eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJmYWtlIn0.c2lnbmF0dXJl-x_y\",\
             \"url\":\"https://someone:hunter2-fake@forge.example/app.git\",\
             \"value\":\"s3cr3t-token-value\",\"b\":\"{}\"}}",
            "x".repeat(5000),
            "y".repeat(5000)
        )
    }

    #[test]
    fn a_message_streamed_in_any_pieces_reads_as_it_would_whole() {
        let env = BTreeMap::from([("API_TOKEN".into(), "s3cr3t-token-value".into())]);
        for reply in [REPLY.to_owned(), long_word()] {
            let whole = mask(&reply, &env);
            assert!(
                ["s3cr3t", "hunter2", "ghp_", "eyJ"]
                    .iter()
                    .all(|secret| !whole.contains(secret)),
                "a secret is left whole"
            );
            let bounds: Vec<usize> = (1..reply.len())
                .filter(|&i| reply.is_char_boundary(i))
                .collect();
            // Cut in two anywhere (every few bytes of the long one, for time), and in pieces of
            // every size up to 10. No secret in a failure message.
            let step = if reply.len() > HELD_WORD { 13 } else { 1 };
            for &at in bounds.iter().step_by(step) {
                assert!(streamed(&reply, &[at], &env) == whole, "cut at {at}");
            }
            for size in 1..=10 {
                let pieces: Vec<usize> = bounds.iter().copied().filter(|i| i % size == 0).collect();
                assert!(streamed(&reply, &pieces, &env) == whole, "pieces of {size}");
            }
        }
    }

    /// The header of a private key of `kind` (`RSA `, or nothing).
    fn key_header(kind: &str) -> String {
        format!("-----BEGIN {kind}PRIVATE KEY-----")
    }

    /// `lines` lines of base64 drawn at random, 64 characters each, and a short last one: what a
    /// key looks like, and no key.
    fn key_lines(lines: usize) -> String {
        key_lines_of(lines, 64)
    }

    /// `key_lines`, its lines of `width` characters.
    fn key_lines_of(lines: usize, width: usize) -> String {
        const BASE64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut seed: u64 = 2233;
        let mut line = |length: usize| -> String {
            (0..length)
                .map(|_| {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    BASE64[(seed >> 33) as usize % 64] as char
                })
                .collect()
        };
        let mut text: String = (0..lines).map(|_| line(width) + "\n").collect();
        text.push_str(&line(10));
        text + "=="
    }

    #[test]
    fn a_text_that_names_a_key_header_is_kept() {
        let (rsa, plain) = (key_header("RSA "), key_header(""));
        let table = [
            (
                format!("It masks from `{rsa}` to the end of the text.\n\nThe rest matters."),
                "It masks from `[masked]` to the end of the text.\n\nThe rest matters.".to_owned(),
            ),
            (
                format!("A key starts with {plain}, and its lines follow.\n\n- See a.rs:12.\n"),
                "A key starts with [masked], and its lines follow.\n\n- See a.rs:12.\n".to_owned(),
            ),
            (
                format!("{plain}\n\n- `secrets.rs` holds it\n- fixed by 18d1d0719\n"),
                "[masked]\n\n- `secrets.rs` holds it\n- fixed by 18d1d0719\n".to_owned(),
            ),
            (
                format!("Two forms: {rsa} and {plain} are both known."),
                "Two forms: [masked] and [masked] are both known.".to_owned(),
            ),
            // Its end line named without its label.
            (
                format!("From {rsa} to its `-----END ` line, all is masked. The rest is kept."),
                "From [masked] to its `-----END ` line, all is masked. The rest is kept."
                    .to_owned(),
            ),
            (
                format!("{{\"said\":\"the header {plain}\\nis named here\",\"next\":\"kept\"}}"),
                "{\"said\":\"the header [masked]\\nis named here\",\"next\":\"kept\"}".to_owned(),
            ),
            (
                format!("L'en-tête {plain} é"),
                "L'en-tête [masked] é".to_owned(),
            ),
        ];
        for (text, masked) in table {
            assert_eq!(mask(&text, &BTreeMap::new()), masked, "{text}");
        }
    }

    #[test]
    fn a_truncated_key_is_masked() {
        let headers =
            "Proc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,0A1B2C3D4E5F60718293A4B5C6D7E8F9\n\n";
        let body = key_lines(3);
        let whole = |kind: &str, headers: &str| {
            format!(
                "{}\n{headers}{body}\n-----END {kind}PRIVATE KEY-----",
                key_header(kind)
            )
        };
        let (plain, encrypted) = (whole("", ""), whole("RSA ", headers));
        let each_line = |text: &str, before: &str| {
            let lines: Vec<String> = text.lines().map(|line| format!("{before}{line}")).collect();
            lines.join("\n")
        };
        for key in [&plain, &encrypted] {
            for text in [
                key.clone(),
                key.replace('\n', "\r\n"),
                key.replace('\n', "\\n"),
                key.replace('\n', "\\r\\n"),
                key.replace('\n', "\\\\n"),
                key.replace('/', "\\/").replace('\n', "\\n"),
                key.replace('\n', " "),
                each_line(key, "    "),
                each_line(key, "\t"),
                each_line(key, "> "),
                each_line(key, "-"),
                each_line(key, "+"),
                each_line(key, "12:"),
                each_line(key, "\""),
                key.replace('\n', "\" +\n  \""),
            ] {
                // Cut anywhere after its header, and before the dashes that close its end line.
                let header = text.find("KEY-----").unwrap() + "KEY-----".len();
                for cut in header..text.len() {
                    let masked = mask(&text[..cut], &BTreeMap::new());
                    let (_, shown) = masked.split_once(MASK).expect("the header is masked");
                    // What is left: marks, and the line breaks written as two characters.
                    let shown = shown.replace("\\n", "").replace("\\r", "");
                    assert!(
                        !shown.contains(char::is_alphanumeric),
                        "cut at {cut} of {text:?}: {masked:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn what_follows_a_truncated_key_is_kept() {
        let header = key_header("OPENSSH ");
        let body = key_lines(2);
        for body in [&body[..], &body[..70], &body[..20], "Zm", "Zm\nabc"] {
            assert_eq!(
                mask(
                    &format!("before\n{header}\n{body}\n\nThe rest of the report.\n"),
                    &BTreeMap::new()
                ),
                "before\n[masked]\n\nThe rest of the report.\n",
                "{body}"
            );
        }
    }

    #[test]
    fn the_lines_of_a_key_are_masked_past_what_comes_between_them() {
        let body = key_lines(3);
        let log: String = [&key_header("")[..]]
            .into_iter()
            .chain(body.lines())
            .map(|line| format!("app-1  | {line}\n"))
            .collect();
        for text in [
            format!("{} (the key of the server)\n{body}\n", key_header("")),
            format!(
                "{}\n{}",
                key_header(""),
                body.replacen('\n', "\nthe server is up\n", 1)
            ),
            log,
        ] {
            let masked = mask(&text, &BTreeMap::new());
            for line in body.lines() {
                assert!(!masked.contains(line), "{masked}");
            }
        }
    }

    /// Whether no line of `body` is in `text` once masked.
    fn shows_no_line_of(body: &str, text: &str) {
        let masked = mask(text, &BTreeMap::new());
        for line in body.lines() {
            assert!(
                !masked.contains(line),
                "{line} of {text:?} is in {masked:?}"
            );
        }
    }

    #[test]
    fn a_key_after_the_prefix_of_a_header_is_masked() {
        let (header, body) = (key_header(""), key_lines(3));
        shows_no_line_of(
            &body,
            &format!("It looks for `{header}` (the prefix `-----BEGIN `). The file has:\n{body}\n"),
        );
    }

    #[test]
    fn a_key_after_the_header_of_a_certificate_named_in_prose_is_masked() {
        let (header, body) = (key_header(""), key_lines(3));
        shows_no_line_of(
            &body,
            &format!("It starts with {header}, not -----BEGIN CERTIFICATE-----:\n{body}\n"),
        );
    }

    #[test]
    fn a_key_after_the_header_of_another_log_is_masked() {
        let (header, body) = (key_header(""), key_lines(3));
        for other in ["CERTIFICATE", "PUBLIC KEY"] {
            shows_no_line_of(
                &body,
                &format!("{header}\n-----BEGIN {other}-----\n{body}\n"),
            );
        }
    }

    #[test]
    fn a_key_goes_on_past_a_remark_that_names_a_header() {
        let (header, body) = (key_header(""), key_lines(4));
        let lines: Vec<&str> = body.lines().collect();
        let (first, last) = (lines[..2].join("\n"), lines[2..].join("\n"));
        shows_no_line_of(
            &body,
            &format!("{header}\n{first}\nthe line after `-----BEGIN ` is next\n{last}\n"),
        );
    }

    #[test]
    fn a_cut_last_line_without_a_digit_or_a_case_is_masked_behind_a_log_s_prefix() {
        let body = key_lines(3);
        let lines: Vec<&str> = body.lines().collect();
        let drawn =
            |keep: fn(&char) -> bool| -> String { body.chars().filter(keep).take(16).collect() };
        for last in [
            drawn(char::is_ascii_alphabetic),
            drawn(char::is_ascii_uppercase),
            drawn(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
        ] {
            let text: String = [&key_header("")[..], lines[0], &last]
                .iter()
                .map(|line| format!("the web server said {line}\n"))
                .collect();
            shows_no_line_of(&last, &text);
        }
        // A long word of the prose after the key is kept.
        let text = format!(
            "{}\n{}\n\nThe internationalization of it.",
            key_header(""),
            lines[0]
        );
        assert_eq!(
            mask(&text, &BTreeMap::new()),
            "[masked]\n\nThe internationalization of it."
        );
    }

    #[test]
    fn a_named_header_or_a_truncated_key_streams_as_it_reads_whole() {
        let env = BTreeMap::new();
        for reply in [
            format!(
                "It masks from `{}` to the end.\n\nThe rest.",
                key_header("")
            ),
            format!(
                "A key:\n{}\n{}\nThe rest is kept.",
                key_header(""),
                key_lines(1)
            ),
            format!(
                "From {} to its `-----END ` line, then\n{}\n{}\n-----END PRIVATE KEY-----\nafter it.",
                key_header(""),
                key_header(""),
                key_lines(1)
            ),
        ] {
            let whole = mask(&reply, &env);
            for at in 1..reply.len() {
                assert_eq!(streamed(&reply, &[at], &env), whole, "cut at {at}");
            }
        }
    }

    const PGP: &str = "-----BEGIN PGP PRIVATE KEY BLOCK-----";
    const SSH2: &str = "---- BEGIN SSH2 ENCRYPTED PRIVATE KEY ----";
    const PUTTY: &str = "PuTTY-User-Key-File-3:";

    /// Private keys of the formats that are not PEM's, whole, each with its header: what they hold
    /// is drawn at random.
    fn other_keys() -> Vec<(&'static str, String)> {
        let (body, wide) = (key_lines(3), key_lines_of(3, 70));
        let hex: String = body
            .bytes()
            .take(64)
            .map(|byte| char::from_digit(u32::from(byte) % 16, 16).unwrap())
            .collect();
        let pgp = |fields: &str| {
            format!("{PGP}\n{fields}\n{body}\n=aB3d\n-----END PGP PRIVATE KEY BLOCK-----")
        };
        let ssh2 = |fields: &str| {
            format!("{SSH2}\n{fields}{wide}\n---- END SSH2 ENCRYPTED PRIVATE KEY ----")
        };
        vec![
            (PGP, pgp("")),
            (
                PGP,
                pgp("Version: GnuPG v2\nComment: the key of the server\n"),
            ),
            (SSH2, ssh2("")),
            (
                SSH2,
                ssh2("Subject: sam\nComment: \"the key of the server\"\n"),
            ),
            (
                PUTTY,
                format!(
                    "{PUTTY} ssh-ed25519\nEncryption: aes256-cbc\nComment: the key of the server\n\
                     Public-Lines: 4\n{body}\nKey-Derivation: Argon2id\nArgon2-Memory: 8192\n\
                     Argon2-Passes: 13\nArgon2-Parallelism: 1\nArgon2-Salt: {}\n\
                     Private-Lines: 4\n{body}\nPrivate-MAC: {hex}",
                    &hex[..32]
                ),
            ),
            (
                "PuTTY-User-Key-File-2:",
                format!(
                    "PuTTY-User-Key-File-2: ssh-rsa\nEncryption: none\nComment: rsa-key-20240101\n\
                     Public-Lines: 4\n{body}\nPrivate-Lines: 4\n{body}\nPrivate-MAC: {}",
                    &hex[..40]
                ),
            ),
        ]
    }

    /// `key` as the texts that show one write it: indented, quoted, in JSON, in a diff…
    fn shown_forms(key: &str) -> Vec<String> {
        let each_line = |before: &str| {
            let lines: Vec<String> = key.lines().map(|line| format!("{before}{line}")).collect();
            lines.join("\n")
        };
        vec![
            key.to_owned(),
            key.replace('\n', "\r\n"),
            key.replace('\n', "\\n"),
            key.replace('\n', "\\r\\n"),
            key.replace('\n', "\\\\n"),
            key.replace('/', "\\/").replace('\n', "\\n"),
            key.replace('\n', " "),
            each_line("    "),
            each_line("\t"),
            each_line("> "),
            each_line("-"),
            each_line("+"),
            each_line("12:"),
            each_line("\""),
            key.replace('\n', "\" +\n  \""),
        ]
    }

    #[test]
    fn a_pgp_an_ssh2_or_a_putty_key_is_masked_whole() {
        for (_, key) in other_keys() {
            for text in shown_forms(&key) {
                // The mark before the first line stays.
                let start = text.find(['P', '-']).unwrap();
                let masked = mask(&format!("before\n{text}\nafter"), &BTreeMap::new());
                let (before, after) = masked.split_once(MASK).expect("the key is masked");
                assert!(before.len() <= "before\n".len() + start + 1, "{masked:?}");
                assert_eq!(after, "\nafter", "{text:?}");
            }
            let json = serde_json::json!({"key": key, "next": "kept"}).to_string();
            assert_eq!(
                mask(&json, &BTreeMap::new()),
                "{\"key\":\"[masked]\",\"next\":\"kept\"}"
            );
        }
    }

    #[test]
    fn keys_of_several_formats_in_one_text_are_each_masked() {
        let (mut text, mut masked) = (String::new(), String::new());
        for (_, key) in other_keys() {
            text.push_str(&format!("the next one:\n{key}\n"));
            masked.push_str("the next one:\n[masked]\n");
        }
        assert_eq!(mask(&text, &BTreeMap::new()), masked);
    }

    #[test]
    fn a_truncated_pgp_ssh2_or_putty_key_is_masked() {
        for (header, key) in other_keys() {
            for text in shown_forms(&key) {
                let from = text.find(header).unwrap() + header.len();
                for cut in from..text.len() {
                    let masked = mask(&text[..cut], &BTreeMap::new());
                    let (_, shown) = masked.split_once(MASK).expect("the header is masked");
                    let shown = shown.replace("\\n", "").replace("\\r", "");
                    assert!(
                        !shown.contains(char::is_alphanumeric),
                        "cut at {cut} of {text:?}: {masked:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_text_that_names_a_pgp_an_ssh2_or_a_putty_header_is_kept() {
        for header in [PGP, SSH2, PUTTY] {
            for (before, after) in [
                ("It masks from `", "` to the end of the text.\n\nThe rest."),
                (
                    "A key starts with ",
                    ", and its lines follow.\n\n- See a.rs:12.\n",
                ),
                ("", "\n\n- `secrets.rs` holds it\n- fixed by 18d1d0719\n"),
                (
                    "{\"said\":\"the header ",
                    "\\nis named here\",\"next\":\"kept\"}",
                ),
            ] {
                assert_eq!(
                    mask(&format!("{before}{header}{after}"), &BTreeMap::new()),
                    format!("{before}{MASK}{after}")
                );
            }
        }
        for text in [
            "PuTTY-User-Key-File-3 is its first line, then `Private-Lines:` and `Private-MAC:`.",
            "The markers `---- BEGIN ` and `---- END ` have four dashes.",
            "-----BEGIN PGP PUBLIC KEY BLOCK-----\n\nmQENBFfake0123456789\n\
             -----END PGP PUBLIC KEY BLOCK-----",
            "---- BEGIN SSH2 PUBLIC KEY ----\nAAAAB3fake0123456789\n---- END SSH2 PUBLIC KEY ----",
        ] {
            assert_eq!(mask(text, &BTreeMap::new()), text);
        }
    }

    #[test]
    fn what_follows_a_truncated_pgp_ssh2_or_putty_key_is_kept() {
        for (_, key) in other_keys() {
            let lines: Vec<&str> = key.lines().collect();
            let cut = lines[..lines.len() - 2].join("\n");
            assert_eq!(
                mask(
                    &format!("before\n{cut}\n\nThe rest of the report.\n"),
                    &BTreeMap::new()
                ),
                "before\n[masked]\n\nThe rest of the report.\n",
                "{cut}"
            );
        }
    }

    #[test]
    fn a_pgp_an_ssh2_or_a_putty_key_streams_as_it_reads_whole() {
        let env = BTreeMap::new();
        for (header, key) in other_keys() {
            let half = &key[..key.len() / 2];
            for reply in [
                format!("A key:\n{key}\nThe rest is kept."),
                format!("A key:\n{half}\n\nThe rest is kept."),
                format!("It starts with `{header}` and goes on.\n\nThe rest."),
            ] {
                let whole = mask(&reply, &env);
                assert!(whole.contains(MASK), "{whole}");
                for at in 1..reply.len() {
                    assert_eq!(streamed(&reply, &[at], &env), whole, "cut at {at}");
                }
                for size in 1..=10 {
                    let pieces: Vec<usize> = (1..reply.len()).filter(|i| i % size == 0).collect();
                    assert_eq!(streamed(&reply, &pieces, &env), whole, "pieces of {size}");
                }
            }
        }
    }

    #[test]
    fn a_comment_that_goes_on_the_next_line_is_part_of_an_ssh2_key() {
        let key = format!("{SSH2}\nComment: \"the key \\\nof the server\"\n{}", "aB3d");
        let json = serde_json::Value::from(key.clone()).to_string();
        assert_eq!(mask(&key, &BTreeMap::new()), "[masked]");
        assert_eq!(mask(&json, &BTreeMap::new()), "\"[masked]\"");
    }

    #[test]
    fn the_private_lines_of_a_putty_key_are_masked_without_its_header() {
        let body = key_lines(3);
        assert_eq!(
            mask(
                &format!("found:\nPrivate-Lines: 4\n{body}\n\nThe rest is kept."),
                &BTreeMap::new()
            ),
            "found:\n[masked]\n\nThe rest is kept."
        );
    }

    #[test]
    fn a_piece_of_a_key_glued_to_a_prefix_is_masked_once_a_line_was_found() {
        let body = key_lines(2);
        let lines: Vec<&str> = body.lines().collect();
        let piece = &lines[1][..20];
        for prefix in ["./ca.key-", "\u{1b}[38;5;2m"] {
            shows_no_line_of(
                piece,
                &format!(
                    "{}\n{}\nthe web server said {prefix}{piece} again\n",
                    key_header(""),
                    lines[0]
                ),
            );
        }
    }

    #[test]
    fn a_key_wrapped_short_behind_a_glued_prefix_is_masked() {
        let body = key_lines_of(4, 32);
        let body = body.rsplit_once('\n').unwrap().0;
        for (prefix, suffix) in [("./ca.key-", ""), ("\u{1b}[38;5;2m", "\u{1b}[0m")] {
            for line_break in ["\n", "\\n"] {
                let text: String = [&key_header("")[..]]
                    .into_iter()
                    .chain(body.lines())
                    .map(|line| format!("the web server said {prefix}{line}{suffix}{line_break}"))
                    .collect();
                shows_no_line_of(body, &text);
            }
        }
        // An address of the prose after a header that is only named is kept.
        let text = "[masked] is named in the page\nhttps://example.org/Docs2/KeyFormats\n";
        assert_eq!(
            mask(&text.replace(MASK, &key_header("")), &BTreeMap::new()),
            text
        );
    }

    #[test]
    fn the_rest_of_a_key_whose_start_was_cut_is_masked() {
        let secrets = Secrets::new(&BTreeMap::new(), &[]);
        let pem = format!(
            "{}\n{}\n-----END RSA PRIVATE KEY-----",
            key_header("RSA "),
            key_lines(3)
        );
        let keys = other_keys();
        for (header, key) in keys
            .iter()
            .map(|(header, key)| (*header, key))
            .chain([(&key_header("RSA ")[..], &pem)])
        {
            let end = key
                .rfind("Private-MAC")
                .or_else(|| key.rfind("-----END"))
                .or_else(|| key.rfind("---- END"))
                .unwrap();
            for text in shown_forms(key) {
                let last = text.len() - (key.len() - end);
                // To the middle of its last line: less of it is no more told from a word.
                for cut in text.find(header).unwrap() + header.len()..last.saturating_sub(20) {
                    let rest = &text[cut..];
                    let masked = secrets.mask(&secrets.mask_cut_start(&format!("{rest}\nafter")));
                    let (_, after) = masked.rsplit_once(MASK).expect("the rest is masked");
                    assert_eq!(after, "\nafter", "cut at {cut} of {text:?}");
                    for line in key.lines().filter(|line| line.len() >= 64) {
                        assert!(!masked.contains(&line[44..]), "cut at {cut}: {masked:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_report_that_names_a_putty_file_by_its_first_line_is_kept() {
        let after = "and is now masked.\n\n- crates/flottille-core/src/secrets.rs\n\
                     - fixed by 18d1d0719a6b5c4d3e2f18d1d0719a6b5c4d3e2f\n\
                     - https://example.org/projects/fleet/pull/2306\n";
        for kind in ["ssh-rsa", "ssh-ed25519", "ecdsa-sha2-nistp256"] {
            assert_eq!(
                mask(
                    &format!("A PuTTY file starts with `{PUTTY} {kind}` {after}"),
                    &BTreeMap::new()
                ),
                format!("A PuTTY file starts with `[masked]` {after}")
            );
        }
    }

    #[test]
    fn a_cut_key_goes_on_past_another_format_s_header_named_in_its_middle() {
        let body = key_lines(3);
        let line = body.lines().next().unwrap();
        // Neither two cases nor a length says it: only the line found before does.
        let piece: String = body
            .chars()
            .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            .take(20)
            .collect();
        for header in [PGP, SSH2, PUTTY] {
            shows_no_line_of(
                &piece,
                &format!(
                    "{}\n{line}\nthis is no {header} file\nthe web server said {piece}\n",
                    key_header("")
                ),
            );
        }
    }

    #[test]
    fn the_rest_of_a_key_behind_a_syslog_s_prefix_is_masked() {
        let secrets = Secrets::new(&BTreeMap::new(), &[]);
        let body = key_lines(3);
        for prefix in [
            "Dec 23 06:51:21 web-1 app[812]: ",
            "2026-12-23T06:51:21.123Z web-1 app: ",
        ] {
            let rest: String = body
                .lines()
                .chain(["=aB3d", "-----END PGP PRIVATE KEY BLOCK-----"])
                .map(|line| format!("{prefix}{line}\n"))
                .collect();
            assert_eq!(
                secrets.mask(&secrets.mask_cut_start(&format!("{rest}after\n"))),
                "[masked]\nafter\n",
                "{prefix}"
            );
        }
    }

    #[test]
    fn the_private_lines_of_a_putty_key_stream_as_they_read_whole() {
        let env = BTreeMap::new();
        let start = "found:\nPrivate-Lines: ";
        assert_eq!(
            Secrets::new(&env, &[]).settled(start),
            "found:\n".len(),
            "the number is still coming"
        );
        let text = format!("{start}4\n{}\n\nThe rest is kept.", key_lines(3));
        let whole = mask(&text, &env);
        for at in 1..text.len() {
            assert_eq!(streamed(&text, &[at], &env), whole, "cut at {at}");
        }
    }

    #[test]
    fn ordinary_base64_after_a_cut_start_is_kept() {
        let secrets = Secrets::new(&BTreeMap::new(), &[]);
        let body = key_lines(3);
        for text in [
            format!("{body}\n"),
            format!("{body}\n-----END CERTIFICATE-----\nafter\n"),
            format!(
                "{body}\n\nThis picture is in base64, as the page wants it, and it has been \
                 there for years: nobody reads it, and nothing in it is a secret of ours.\n\
                 A key ends with `-----END PRIVATE KEY-----`, a PuTTY one with `Private-MAC:`.\n"
            ),
        ] {
            assert_eq!(secrets.mask(&secrets.mask_cut_start(&text)), text);
        }
    }

    #[test]
    fn a_reply_explaining_pem_streams_on() {
        let secrets = Secrets::new(&BTreeMap::new(), &[]);
        let reply = "A key file starts with `-----BEGIN ` and a label, then the key. \
                     It goes on and on without one, ";

        assert_eq!(secrets.settled(reply), reply.len());
    }

    #[test]
    fn an_unclosed_pgp_signed_message_streams_on() {
        let secrets = Secrets::new(&BTreeMap::new(), &[]);
        let reply = "-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n\nThe text, ";

        assert_eq!(secrets.settled(reply), reply.len());
    }

    #[test]
    fn what_is_settled_holds_no_part_of_a_secret_still_coming() {
        let env = BTreeMap::from([("API_TOKEN".into(), "s3cr3t-token-value".into())]);
        // Each is the start of a secret its next piece would complete.
        for (start, settles) in [
            (
                "the value is set, the value s3cr3t-tok",
                "the value is set, ",
            ),
            ("token=ghp_abcdefghij", ""),
            (
                "a key\n-----BEGIN RSA PRIVATE KEY-----\nMIIfake\n",
                "a key\n",
            ),
        ] {
            assert_eq!(&start[..Secrets::new(&env, &[]).settled(start)], settles);
        }
    }

    #[test]
    fn a_long_word_is_held_back_no_more_than_a_bound() {
        let word = "x".repeat(10_000);

        let secrets = Secrets::new(&BTreeMap::new(), &[]);

        assert_eq!(secrets.settled(&word), 10_000 - HELD_WORD);
        assert_eq!(
            secrets.settled("plain words and more"),
            "plain words and ".len()
        );
    }

    #[test]
    fn a_token_of_a_known_shape_is_masked() {
        let env = BTreeMap::new();

        assert_eq!(
            mask("token=ghp_abcdefghijklmnopqrstuvwxyz0123 ok", &env),
            "token=[masked] ok"
        );
        assert_eq!(mask("risk-taking sk-short", &env), "risk-taking sk-short");
    }

    #[test]
    fn the_opaque_tokens_of_atlassian_are_masked() {
        let env = BTreeMap::new();
        // Invented: the shapes of the prefixes of Atlassian's and Bitbucket's tokens, no more.
        for prefix in ["ATATT", "ATBB", "ATCTT"] {
            let token = format!("{prefix}3xExampleOnlyFake-0000_aaaa-bbbb-cccc");
            assert_eq!(
                mask(&format!("sign-in with {token} failed"), &env),
                "sign-in with [masked] failed",
                "{prefix}"
            );
        }
        // A word that only starts alike is kept.
        assert_eq!(
            mask("ATBB is short, ATATTENTION", &env),
            "ATBB is short, ATATTENTION"
        );
    }

    #[test]
    fn a_token_set_in_the_middle_of_a_line_is_masked() {
        let env = BTreeMap::new();
        let table = [
            (
                "login failed, token=example-opaque-0000 and more",
                "login failed, token=[masked] and more",
            ),
            (
                "login failed with access_token=example-opaque-0000 and more",
                "login failed with access_token=[masked] and more",
            ),
            (
                "run --token=example-opaque-0000 again",
                "run --token=[masked] again",
            ),
            // Prose, a word or a number after a token's name, code: kept.
            ("an invalid token: expired", "an invalid token: expired"),
            (
                "the token: a short-lived credential",
                "the token: a short-lived credential",
            ),
            ("max token: 100", "max token: 100"),
            ("then token = self.token", "then token = self.token"),
            ("a token is needed", "a token is needed"),
        ];
        for (text, masked) in table {
            assert_eq!(mask(text, &env), masked, "{text}");
        }
    }

    #[test]
    fn a_token_set_by_code_in_the_middle_of_a_line_is_kept() {
        let env = BTreeMap::new();
        // Code read back from a diff, a file or a command's output: an agent that sees
        // `[masked]` in it may write it back.
        for text in [
            "client = Client(url, token=self.token)",
            "local token=$(gh auth token)",
            "run --token=$GH_TOKEN now",
            "set(a, token=cfg.token, b)",
            "max_token=4096 and max_token=4096",
            "set token=None here",
            "see https://example.org/api?token= for it",
        ] {
            assert_eq!(mask(text, &env), text, "{text}");
        }
        // A real opaque value stays masked.
        for (text, masked) in [
            (
                "then token=AbC123xyz987QwErTy now",
                "then token=[masked] now",
            ),
            (
                "then token=example-opaque-0000 now",
                "then token=[masked] now",
            ),
            // A bare name, with or without its end, reads as an opaque value.
            ("api(url, token=token)", "api(url, token=[masked]"),
            ("let token=foo_bar;", "let token=[masked]"),
        ] {
            assert_eq!(mask(text, &env), masked, "{text}");
        }
    }

    #[test]
    fn an_opaque_token_followed_by_punctuation_is_still_masked() {
        let env = BTreeMap::new();
        // The `)`, `,` or `;` after a value alone makes it no code.
        for (text, masked) in [
            (
                "login failed, token=AbC123xyz987QwErTy, retry",
                "login failed, token=[masked] retry",
            ),
            ("(token=AbC123xyz987QwErTy)", "(token=[masked]"),
            ("then token=example-opaque-0000;", "then token=[masked]"),
        ] {
            assert_eq!(mask(text, &env), masked, "{text}");
        }
    }

    #[test]
    fn a_token_in_the_middle_of_a_line_streams_as_it_reads_whole() {
        let text = "login failed, token=example-opaque-0000 then access_token=example-0000-fake \
                    and ATATT3xExampleOnlyFake-0000_aaaa-bbbb done";
        let whole = mask(text, &BTreeMap::new());
        assert!(!whole.contains("example-"), "{whole}");
        assert!(!whole.contains("ATATT"), "{whole}");
        for at in (1..text.len()).filter(|&at| text.is_char_boundary(at)) {
            assert_eq!(
                streamed(text, &[at], &BTreeMap::new()),
                whole,
                "cut at {at}"
            );
        }
    }

    #[test]
    fn a_password_in_the_middle_of_a_line_streams_masking_no_less_than_whole() {
        // Read whole, its value is one word (`password=a b c` masks `a`); streamed, a cut before
        // its key leaves the key at the start of the text left, which reads it as a line's and
        // masks the line to its end. Holding every last word of a text to avoid it would settle
        // no prose at once: the stream masks more, and never lets a part of the value out.
        let text = "login failed, password=aaaa bbbb cccc done";
        let whole = mask(text, &BTreeMap::new());
        assert_eq!(whole, "login failed, password=[masked] bbbb cccc done");
        for at in (1..text.len()).filter(|&at| text.is_char_boundary(at)) {
            let out = streamed(text, &[at], &BTreeMap::new());
            assert!(
                out.starts_with("login failed, password=[masked]"),
                "{at}: {out}"
            );
            assert!(!out.contains("aaaa"), "{at}: {out}");
        }
    }

    /// A Claude login file and a Codex one, their tokens invented and of no known prefix.
    const LOGINS: &str = "{\"claudeAiOauth\":{\"accessToken\":\"fake-access-0123456789abcdef\",\
        \"refreshToken\":\"fake-refresh-0123456789abcdef\",\"expiresAt\":1762700000000}}\n\
        +{\n+  \"OPENAI_API_KEY\": \"fake-key-0123456789abcdef\",\n+  \"tokens\": {\n\
        +    \"id_token\": \"fake-id-0123456789abcdef\",\n\
        +    \"access_token\" : \"fake-codex-access-0123456789\",\n\
        +    \"refresh_token\":\"fake-codex-refresh-0123456789\",\n\
        +    \"account_id\": \"account-1\"\n+  }\n+}\n";

    #[test]
    fn the_tokens_of_an_agent_s_login_file_are_masked_wherever_they_appear() {
        let masked = mask(LOGINS, &BTreeMap::new());

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.contains("\"accessToken\":\"[masked]\""), "{masked}");
        assert!(
            masked.contains("\"refresh_token\":\"[masked]\""),
            "{masked}"
        );
        assert!(masked.contains("\"expiresAt\":1762700000000"), "{masked}");
        assert!(masked.contains("\"account_id\": \"account-1\""), "{masked}");
        // Streamed in any pieces, it reads the same.
        for cut in 1..LOGINS.len() {
            if LOGINS.is_char_boundary(cut) {
                assert_eq!(streamed(LOGINS, &[cut], &BTreeMap::new()), masked, "{cut}");
            }
        }
    }

    #[test]
    fn a_token_key_of_any_login_file_is_masked_in_a_diff_and_a_word_diff() {
        let text = "+  \"clientSecret\": \"fake-client-0123456789\",\n\
            -  \"primaryApiKey\":\n\
            -    \"fake-primary-0123456789\",\n\
            +  \"ACCESS_TOKEN\" :\n+  \"fake-upper-0123456789\"\n\
            \"accessToken\": [-\"fake-old-0123456789\"-]{+\"fake-new-0123456789\"+},\n\
            \"refreshToken\": {+\"fake-added-0123456789\"+}\n";
        let masked = mask(text, &BTreeMap::new());

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("\"accessToken\": [-\"[masked]\"-]{+\"[masked]\"+}"),
            "{masked}"
        );
        for cut in 1..text.len() {
            assert_eq!(streamed(text, &[cut], &BTreeMap::new()), masked, "{cut}");
        }
    }

    #[test]
    fn a_token_value_with_its_comma_is_masked_in_a_word_diff_and_a_porcelain_one() {
        // A word diff's word runs to the next whitespace: the comma after a value is in it.
        let text = "\"accessToken\": [-\"fake-old-0123456789\",-]{+\"fake-new-0123456789\",+}\n\
            \"refreshToken\": [-\"fake-old-9876543210\"-]{+\"fake-new-9876543210\"},+}\n\
            @@ -2 +2 @@\n \"id_token\": \n-\"fake-porcelain-old-0123\",\n+\"fake-porcelain-new-0123\",\n~\n\
             \"note\": \n-\"old text\"\n+\"new text\"\n~\n";
        let masked = mask(text, &BTreeMap::new());

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("\"accessToken\": [-\"[masked]\",-]{+\"[masked]\",+}"),
            "{masked}"
        );
        assert!(masked.contains("-\"old text\"\n+\"new text\""), "{masked}");
        for cut in 1..text.len() {
            assert_eq!(streamed(text, &[cut], &BTreeMap::new()), masked, "{cut}");
        }
    }

    #[test]
    fn a_password_or_an_authorization_key_is_masked() {
        let text = "{\"password\": \"fake-pass-0123456789\", \"db_password\": \"fake-db-0123\", \
            \"Authorization\": \"Bearer fake-bearer-0123456789\", \
            \"proxy-authorization\": \"Basic fake-basic-0123\"}\n";
        let masked = mask(text, &BTreeMap::new());

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.contains("\"password\": \"[masked]\""), "{masked}");
        assert!(
            masked.contains("\"Authorization\": \"[masked]\""),
            "{masked}"
        );
    }

    #[test]
    fn an_unquoted_authorization_header_is_masked() {
        let text = "> GET / HTTP/1.1\r\n> Authorization: Bearer fake-bearer-0123456789\r\n\
            headers:\n  authorization: \"Bearer fake-yaml-0123456789\"\n\
            curl -H 'Proxy-Authorization: Basic fake-basic-0123456789' https://example.test\n\
            Authorization=fake-plain-0123456789\n\
            {\"passwd\": \"fake-passwd-0123\", \"aws_secret_key\": \"fake-secret-key-0123\"}\n";
        let masked = mask(text, &BTreeMap::new());

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("> Authorization: Bearer [masked]\r\n"),
            "{masked}"
        );
        assert!(
            masked.contains("Basic [masked]' https://example.test"),
            "{masked}"
        );
        for cut in 1..text.len() {
            assert_eq!(streamed(text, &[cut], &BTreeMap::new()), masked, "{cut}");
        }
        // Prose that names the header keeps its words.
        let prose = "Send the token in the Authorization header.\n";
        assert_eq!(mask(prose, &BTreeMap::new()), prose);
    }

    #[test]
    fn a_tokenizer_s_special_token_is_not_masked() {
        let text = "{\"pad_token\": \"<pad>\", \"bos_token\": \"<s>\", \"eos_token\": \"</s>\", \
            \"unk_token\": \"<unk>\", \"sep_token\": \"[SEP]\", \"cls_token\": \"[CLS]\", \
            \"mask_token\": \"[MASK]\"}\n";
        assert_eq!(mask(text, &BTreeMap::new()), text);
    }

    #[test]
    fn an_ordinary_key_near_a_token_s_name_is_not_masked() {
        let text = "{\"token_type\": \"Bearer\", \"tokenizer\": \"cl100k\", \
            \"secretName\": \"db-password\", \"max_tokens\": 100, \
            \"description\": \"the access token\", \"tokens\": {}}\n\
            +    \"note\": [-\"old text\"-]{+\"new text\"+}\n";
        assert_eq!(mask(text, &BTreeMap::new()), text);
    }

    #[test]
    fn an_access_key_or_a_private_key_key_is_masked() {
        let text = "{\"aws_secret_access_key\": \"fake-secret-access-0123\", \
            \"AccessKey\": \"fake-access-0123\", \"private_key\": \"fake-private-0123\", \
            \"privateKey\": \"fake-private-key-0123\"}\n";
        let masked = mask(text, &BTreeMap::new());

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.contains("\"private_key\": \"[masked]\""), "{masked}");
    }

    #[test]
    fn an_unquoted_password_api_key_or_cookie_is_masked() {
        let text = "database:\n  password: fake-yaml-pass-0123\n\
            > X-Api-Key: fake-api-key-0123\r\n\
            > Cookie: session=fake-session-0123; theme=fake-theme\r\n\
            < Set-Cookie: id=fake-cookie-0123; Path=/\r\n\
            curl -H 'x-api-key: fake-curl-0123' https://example.test\n";
        let masked = mask(text, &BTreeMap::new());

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.contains("  password: [masked]\n"), "{masked}");
        assert!(masked.contains("> X-Api-Key: [masked]\r\n"), "{masked}");
        assert!(
            masked.contains("[masked]' https://example.test"),
            "{masked}"
        );
        for cut in 1..text.len() {
            assert_eq!(streamed(text, &[cut], &BTreeMap::new()), masked, "{cut}");
        }
        // Prose that names them keeps its words.
        let prose = "Forgot your password? Reset the password: open the settings. \
            Send the X-Api-Key header and accept cookies.\n";
        assert_eq!(mask(prose, &BTreeMap::new()), prose);
    }

    #[test]
    fn a_value_overlapping_an_earlier_one_extends_the_mask() {
        assert_eq!(
            mask_ranges("abcdefghij", vec![(1, 4), (3, 8)], &mut []),
            "a[masked]ij"
        );
        assert_eq!(
            mask_ranges("abcdefghij", vec![(1, 8), (3, 5)], &mut []),
            "a[masked]ij"
        );
    }

    /// `text` masked, the same whole and streamed cut at each byte.
    fn masked_at_each_cut(text: &str) -> String {
        let masked = mask(text, &BTreeMap::new());
        for cut in 1..text.len() {
            assert_eq!(streamed(text, &[cut], &BTreeMap::new()), masked, "{cut}");
        }
        masked
    }

    #[test]
    fn an_unquoted_key_ending_in_password_is_masked() {
        let text = "services:\n  db:\n    environment:\n      POSTGRES_PASSWORD: fake-env-0123\n\
            environment:\n  - POSTGRES_PASSWORD=fake-list-0123\n\
            db_password: fake-db-0123\n+db-password: fake-diff-0123\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("      POSTGRES_PASSWORD: [masked]\n"),
            "{masked}"
        );
        assert!(
            masked.contains("  - POSTGRES_PASSWORD=[masked]\n"),
            "{masked}"
        );
        assert!(masked.contains("\ndb_password: [masked]\n"), "{masked}");
    }

    #[test]
    fn an_exported_password_is_masked() {
        let text = "export PASSWORD=fake-export-0123\n+export DB_PASSWORD=\"fake-quoted-0123\"\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.contains("export PASSWORD=[masked]\n"), "{masked}");
    }

    #[test]
    fn a_dotted_password_key_is_masked() {
        let text = "spring.datasource.url=jdbc:postgresql://db.example.test/app\n\
            spring.datasource.password=fake-dotted-0123\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("spring.datasource.password=[masked]\n"),
            "{masked}"
        );
        assert!(masked.contains("db.example.test/app\n"), "{masked}");
    }

    #[test]
    fn a_yaml_block_password_is_masked() {
        let text = "database:\n  password: |\n    fake-block-0123\n  user: app\n\
            db_password: >-\n  fake-folded-0123\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("  password: |\n    [masked]\n  user: app\n"),
            "{masked}"
        );
    }

    #[test]
    fn prose_about_a_password_stays_clear() {
        let prose = "the password is wrong\n\
            The password is wrong: try again.\n\
            Set POSTGRES_PASSWORD in the .env file.\n\
            Check that db_password: is set, then export it.\n\
            password_hash: a column of the users table\n\
            Passwords: see the docs.\n";
        assert_eq!(mask(prose, &BTreeMap::new()), prose);
    }

    #[test]
    fn code_and_a_bullet_naming_a_password_stay_clear() {
        let code = "    self.password = password\n\
            this.dbPassword = hash(pw);\n\
            interface Db {\n  dbPassword: string;\n}\n\
            - Password: 8 chars minimum\n";
        assert_eq!(masked_at_each_cut(code), code);
    }

    #[test]
    fn a_quoted_compose_list_item_password_is_masked() {
        let text = "environment:\n  - \"POSTGRES_PASSWORD=fake-double-0123\"\n\
            \x20 - 'POSTGRES_PASSWORD=fake-single-0123'\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("  - \"POSTGRES_PASSWORD=[masked]\"\n"),
            "{masked}"
        );
        assert!(
            masked.contains("  - 'POSTGRES_PASSWORD=[masked]'\n"),
            "{masked}"
        );
    }

    #[test]
    fn a_password_in_a_url_query_is_masked() {
        let text = "curl \"https://api.example.test/login?user=app&password=fake-query-0123&next=/\"\n\
            open https://app.example.test/cb?access_token=fake-access-0123#top now\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("?user=app&password=[masked]&next=/\""),
            "{masked}"
        );
        assert!(
            masked.contains("?access_token=[masked]#top now"),
            "{masked}"
        );
    }

    #[test]
    fn a_password_in_a_connection_string_is_masked() {
        let text = "Server=db.example.test;Database=app;User Id=app;Password=fake-conn-0123;\n\
            Host=db.example.test; Password=fake-spaced-0123; Port=5432\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("User Id=app;Password=[masked];\n"),
            "{masked}"
        );
        assert!(
            masked.contains("; Password=[masked]; Port=5432"),
            "{masked}"
        );
    }

    #[test]
    fn a_docker_env_password_is_masked() {
        let text = "docker run -e POSTGRES_PASSWORD=fake-docker-0123 -d postgres\n\
            docker run --env API_TOKEN=fake-env-0123 app\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("-e POSTGRES_PASSWORD=[masked] -d postgres"),
            "{masked}"
        );
    }

    #[test]
    fn a_mysql_dash_p_password_is_masked() {
        let text = "mysql -uapp -pfake-mysql-0123 app\n\
            /usr/bin/mysqldump -h db -pfake-dump-0123 app > out.sql\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.contains("mysql -uapp -p[masked] app\n"), "{masked}");
        // A `-p` alone prompts for it; other commands' `-p` is no password.
        let clear = "mysql -p app\nmkdir -p build\ngcc -pthread main.c\n\
            mysql -p app -e status | grep -piq uptime\nmysql -p app; grep -piq x log\n";
        assert_eq!(masked_at_each_cut(clear), clear);
    }

    #[test]
    fn a_dockerfile_cmd_or_powershell_password_is_masked() {
        let text = "ENV PASSWORD=fake-dockerfile-0123\n\
            set PASSWORD=fake-cmd-0123\n\
            $env:PASSWORD = \"fake-powershell-0123\"\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.contains("ENV PASSWORD=[masked]\n"), "{masked}");
        assert!(
            masked.contains("$env:PASSWORD = \"[masked]\"\n"),
            "{masked}"
        );
    }

    #[test]
    fn an_unquoted_passwd_secret_token_or_api_key_is_masked() {
        let text = "passwd: fake-passwd-0123\nsecret: fake-secret-0123\n\
            token: fake-token-0123\napi_key: fake-api-0123\n\
            oauth:\n  client_secret: fake-client-0123\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.contains("  client_secret: [masked]\n"), "{masked}");
    }

    #[test]
    fn a_yaml_block_whose_first_line_is_blank_is_masked() {
        let text = "database:\n  password: |\n\n    fake-blank-0123\n  user: app\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.contains("\n  user: app\n"), "{masked}");
    }

    #[test]
    fn a_yaml_block_with_a_comment_after_its_mark_is_masked() {
        let text =
            "database:\n  password: | # the database's\n    fake-comment-0123\n  user: app\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("| # the database's\n    [masked]\n  user: app\n"),
            "{masked}"
        );
    }

    #[test]
    fn every_line_of_a_yaml_block_is_masked() {
        let text = "private_key: |\n  fake-first-0123\n  fake-second-0123\n\n  fake-third-0123\nuser: app\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(masked.ends_with("\nuser: app\n"), "{masked}");
    }

    #[test]
    fn prose_and_code_naming_a_token_or_secret_stay_clear() {
        let text = "the token expired\n\
            interface Login {\n  token: string;\n}\n\
            secret: Secret,\n\
            let password = read()\n\
            let token = read_token()\n\
            class Login:\n    token: str\n\
            max_tokens: 100\n\
            Token: paste it in the settings\n\
            cd app && pwd\n\
            login(\n    token=token,\n    api_key=api_key,\n    password=password,\n)\n\
            SECRET_KEY = os.getenv(\"X\")\n\
            token = self.token\n\
            access_token = resp.json()[\"access_token\"]\n\
            password = password\n\
            password = self.password\n\
            password = cfg.password\n\
            password = hash(pw)\n";
        assert_eq!(masked_at_each_cut(text), text);
    }

    #[test]
    fn a_yaml_block_in_a_diff_is_masked() {
        let text = "+  password: |\n+    fake-added-0123\n+  user: app\n\
            -  password: |\n-    fake-removed-0123\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
        assert!(
            masked.contains("+  password: |\n+    [masked]\n+  user: app\n"),
            "{masked}"
        );
    }

    #[test]
    fn a_password_holding_a_semicolon_or_an_ampersand_is_masked_whole() {
        let text = "      - POSTGRES_PASSWORD=fake7;k9&q-0123\nexport PASSWORD=fake;0123&x\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake"), "{masked}");
        assert!(!masked.contains("0123"), "{masked}");
        assert!(
            masked.contains("      - POSTGRES_PASSWORD=[masked]\n"),
            "{masked}"
        );
    }

    #[test]
    fn a_password_shaped_like_a_call_or_a_type_is_masked() {
        let text = "password: fakeSummer2024(!)\nDB_PASSWORD=fakeWelcome1[x]\n\
            PASSWORD=fakeSecret<1>\npassword = fakeSummer(1)\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake"), "{masked}");
    }

    #[test]
    fn a_password_ending_in_a_comma_is_masked() {
        let text = "password: fake-hunter2,\n";
        let masked = masked_at_each_cut(text);

        assert!(!masked.contains("fake-"), "{masked}");
    }

    #[test]
    fn a_yaml_block_changed_under_a_context_key_line_is_masked() {
        let text = "   password: |\n-    fake-old-0123\n+    fake-new-0123\n   user: app\n";
        let masked = masked_at_each_cut(text);

        assert_eq!(
            masked,
            "   password: |\n-    [masked]\n+    [masked]\n   user: app\n"
        );
    }

    #[test]
    fn a_spaced_password_of_an_ini_file_is_masked() {
        let text = "[client]\npassword = fake-mycnf-0123\npassword = Welcome1.x\n\
            password = abc.def\npassword = My.Secret.2024\npassword = Welcome(x)\n";
        let masked = masked_at_each_cut(text);

        assert_eq!(
            masked,
            "[client]\npassword = [masked]\npassword = [masked]\npassword = [masked]\n\
             password = [masked]\npassword = [masked]\n"
        );
    }

    #[test]
    fn a_tight_value_with_spaces_at_a_line_start_is_masked_whole() {
        let text = "PASSWORD=correct horse battery\n  - PASSWORD=fake a b  # the db\n";
        let masked = masked_at_each_cut(text);

        assert_eq!(
            masked,
            "PASSWORD=[masked]\n  - PASSWORD=[masked]  # the db\n"
        );
    }

    /// Forms `dev` masked before the unquoted keys were widened (#750), each with its secret:
    /// none may come out clear.
    const DEV_MASKED: [(&str, &str); 38] = [
        ("database:\n  password: fake-yaml-0123\n", "fake"),
        ("      POSTGRES_PASSWORD: fake-env-0123\n", "fake"),
        (
            "environment:\n  - POSTGRES_PASSWORD=fake-list-0123\n",
            "fake",
        ),
        ("  - \"POSTGRES_PASSWORD=fake-double-0123\"\n", "fake"),
        (
            "db_password: fake-db-0123\n+db-password: fake-diff-0123\n",
            "fake",
        ),
        ("export PASSWORD=fake-export-0123\n", "fake"),
        ("+export DB_PASSWORD=\"fake-quoted-0123\"\n", "fake"),
        ("spring.datasource.password=fake-dotted-0123\n", "fake"),
        ("  password: |\n    fake-block-0123\n  user: app\n", "fake"),
        ("db_password: >-\n  fake-folded-0123\n", "fake"),
        ("+  password: |\n+    fake-added-0123\n", "fake"),
        (
            "   password: |\n-    fake-old-0123\n+    fake-new-0123\n",
            "fake-old",
        ),
        ("      - POSTGRES_PASSWORD=Xy7;k9&q\n", "k9&q"),
        ("password: Summer2024(!)\n", "Summer"),
        ("DB_PASSWORD=Welcome1[x]\n", "Welcome"),
        ("PASSWORD=Secret<1>\n", "Secret"),
        ("password: hunter2,\n", "hunter2"),
        ("password = Welcome1.x\n", "Welcome"),
        ("password = My.Secret.2024\n", "Secret"),
        ("password = Welcome(x)\n", "Welcome"),
        ("PASSWORD=correct horse battery\n", "horse"),
        ("> Authorization: Bearer fake-bearer-0123456789\r\n", "fake"),
        // `dev` masks these when the text ends on their line.
        ("password = s3cret # db", "s3cret"),
        ("password = s3cret ; db", "s3cret"),
        ("password = s3cret x", "s3cret"),
        ("password = s3cret\t# tab", "s3cret"),
        ("DB_PASSWORD = s3cret # db", "s3cret"),
        ("  password = s3cret # db", "s3cret"),
        ("  password: Hunter2x  # TODO rotate", "Hunter2x"),
        ("POSTGRES_PASSWORD: s3cret # x", "s3cret"),
        ("password: correct horse battery", "horse"),
        ("password = my secret phrase", "secret phrase"),
        ("password: |\n-  oldsec\n+  newsec\n", "oldsec"),
        ("password: |\n-  oldsec\n+  newsec\n", "newsec"),
        ("-password: |\n-  fake-removed\n", "fake"),
        ("-token: |\n  fake-token-0123\n", "fake"),
        ("-db_password: >-\n  fake-folded\n", "fake"),
        ("password: hunter\n", "hunter"),
    ];

    #[test]
    fn nothing_dev_masks_comes_out_clear() {
        for (text, secret) in DEV_MASKED {
            let masked = masked_at_each_cut(text);
            assert!(!masked.contains(secret), "{text:?} gives {masked:?}");
        }
    }

    #[test]
    fn a_removed_line_opening_a_yaml_block_does_not_panic() {
        for text in [
            "-password: |\n-  x",
            "-token: |\n  x",
            "-db_password: >-\n  x",
            "-password: |",
        ] {
            masked_at_each_cut(text);
        }
    }

    #[test]
    fn a_spaced_or_colon_password_followed_by_more_text_is_masked() {
        let text = "password = s3cret # db\nDB_PASSWORD = s3cret ; db\n\
            \x20 password: Hunter2x  # TODO rotate\npassword: correct horse battery\n";
        let masked = masked_at_each_cut(text);

        assert_eq!(
            masked,
            "password = [masked] # db\nDB_PASSWORD = [masked]\n\
             \x20 password: [masked]  # TODO rotate\npassword: [masked]\n"
        );
    }

    #[test]
    fn a_yaml_block_of_marked_lines_under_an_unmarked_key_is_masked() {
        let text = "password: |\n-  fake-old-0123\n+  fake-new-0123\nuser: app\n";
        let masked = masked_at_each_cut(text);

        assert_eq!(masked, "password: |\n-  [masked]\n+  [masked]\nuser: app\n");
    }

    #[test]
    fn an_index_into_a_setting_is_code() {
        let text = "api_key = config[\"api_key\"]\ntoken = settings[key]\n";
        assert_eq!(masked_at_each_cut(text), text);
    }

    #[test]
    fn a_value_of_punctuation_alone_is_not_a_secret() {
        for text in [
            "token=<>",
            "token=<>\n",
            "token=<",
            "token=\"\"\n",
            "token=",
            "token=\n",
            "password: ***\n",
            "secret = <>\n",
        ] {
            assert_eq!(masked_at_each_cut(text), text);
        }
        // A placeholder holding a word may be one: the safe side.
        assert_eq!(masked_at_each_cut("token=<none>\n"), "token=<[masked]>\n");
    }

    #[test]
    fn a_token_between_angle_brackets_ends_at_its_bracket() {
        assert_eq!(masked_at_each_cut("token=<>dir=<>"), "token=<>dir=<>");
        assert_eq!(
            masked_at_each_cut("token=<s3cr3t-0123>dir=<x>\n"),
            "token=<[masked]>dir=<x>\n"
        );
        // A password's runs to its line's end.
        assert_eq!(
            masked_at_each_cut("PASSWORD=<a>b c\n"),
            "PASSWORD=[masked]\n"
        );
    }

    #[test]
    fn masking_generated_lines_never_panics() {
        let parts: [&[&str]; 6] = [
            &["", "+", "-", " ", "  ", "- ", "+- "],
            &[
                "password",
                "-password",
                "token",
                "DB_PASSWORD",
                "api_key",
                "x.password",
                "Password",
            ],
            &["", " "],
            &[":", "=", " = ", ": "],
            &[
                "", "|", ">-", "| # c", "\"q", "'", "s3cret", "a b", "f(x)", "8 chars", "a;b&c",
            ],
            &["\n", "\n  x\n", "\n-  x\n+  y\n", "\n\n   z", "", "\r\n"],
        ];
        // A small linear congruential generator: the same lines at every run.
        let mut seed: u64 = 750;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        for _ in 0..400 {
            let text: String = parts
                .iter()
                .map(|choices| choices[next(choices.len())])
                .collect();
            mask(&text, &BTreeMap::new());
            for cut in 1..text.len() {
                streamed(&text, &[cut], &BTreeMap::new());
            }
            let bytes: Vec<usize> = (1..text.len()).collect();
            streamed(&text, &bytes, &BTreeMap::new());
        }
    }

    #[test]
    fn the_start_of_a_text_that_ends_a_secret_is_masked_from_6_bytes() {
        let known = Secrets::new(&BTreeMap::new(), &["pc-only-token-7f3a9c".to_owned()]);
        assert_eq!(known.mask_cut_start("token-7f3a9c rest"), "[masked] rest");
        assert_eq!(known.mask_cut_start("7f3a9c rest"), "[masked] rest");
        // Shorter than `VAULT_SHORTEST`: too likely an ordinary word.
        assert_eq!(known.mask_cut_start("f3a9c rest"), "f3a9c rest");
        assert_eq!(known.mask_cut_start("nothing of it"), "nothing of it");
    }

    #[test]
    fn a_value_shorter_than_6_bytes_never_masks_the_start_of_a_text() {
        let known = Secrets::new(&BTreeMap::new(), &["ab-12".to_owned()]);
        assert_eq!(known.mask_cut_start("ab-12 rest"), "ab-12 rest");
        assert_eq!(known.mask_cut_start("b-12 rest"), "b-12 rest");
    }

    #[test]
    fn the_start_of_a_text_that_ends_a_secret_of_several_bytes_a_character_is_masked() {
        let known = Secrets::new(&BTreeMap::new(), &["clé-sécrète-42".to_owned()]);
        assert_eq!(known.mask_cut_start("crète-42 fin"), "[masked] fin");
        assert_eq!(known.mask_cut_start("ète-42 fin"), "[masked] fin");
        // No bound inside a character is tried.
        assert_eq!(known.mask_cut_start("éééééééééé"), "éééééééééé");
    }

    #[test]
    fn a_whole_secret_at_the_start_of_a_text_is_left_to_mask() {
        let known = Secrets::new(&BTreeMap::new(), &["pc-only-token-7f3a9c".to_owned()]);
        // Only a value longer than the start is a secret cut: the whole one is `mask`'s.
        let text = "pc-only-token-7f3a9c rest";
        assert_eq!(known.mask_cut_start(text), text);
        assert_eq!(known.mask(text), "[masked] rest");
    }
}
