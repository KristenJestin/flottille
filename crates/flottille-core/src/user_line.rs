//! The commands of a block of an agent's message, read as the user reads them (`docs/tools.md`,
//! "Tasks and runs").
//!
//! The user would paste it into their shell, so what it means there is what it must mean here: it
//! is split as a POSIX shell splits it (quotes, backslashes, comments, a line continued on the
//! next, a leading `~/`), and whatever a shell would do more than split (a variable, a pattern, a
//! pipe, one of its own commands…) is refused with its reason, never passed on as text. Two things
//! of a shell are done here, without one: a line, or `&&`, starts the next command, and `cd` says
//! the folder of those that follow it. An agent's own line is read by `command.rs`, where a backslash is an ordinary character.

/// Words a shell reads as its own syntax where a command starts.
const RESERVED: [&str; 24] = [
    "!", "{", "}", "[[", "]]", "if", "then", "else", "elif", "fi", "do", "done", "case", "esac",
    "while", "until", "for", "in", "function", "select", "time", "coproc", "begin", "end",
];

/// Commands that are the shell's own, with no program of their own that does the same. `cd` is
/// read here ([`Step::Folder`]).
const BUILTINS: [&str; 43] = [
    ".", ":", "alias", "bg", "bind", "break", "builtin", "command", "complete", "continue",
    "declare", "dirs", "disown", "enable", "eval", "exec", "exit", "export", "fc", "fg", "getopts",
    "hash", "history", "jobs", "let", "local", "logout", "popd", "pushd", "read", "readonly",
    "return", "set", "shift", "shopt", "source", "times", "trap", "type", "typeset", "ulimit",
    "umask", "unset",
];

/// Between two commands of one line.
pub const THEN: &str = " && ";

/// What comes back in every refusal: what the user can still do.
const TERMINAL: &str = "copy it into a terminal to run it";

fn shell_syntax(token: &str, what: &str) -> String {
    format!("“{token}” {what}, and Flottille runs a command without a shell: {TERMINAL}.")
}

/// What a block does, one after the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// `cd`: what follows runs in this folder, from the one before when it is relative.
    Folder(String),
    /// The program, then each argument as it is given.
    Command(Vec<String>),
}

impl Step {
    /// The words of a whole command, `cd` read as the folder it names.
    fn of(words: Vec<String>) -> Result<Step, String> {
        if words[0] != "cd" {
            return Ok(Step::Command(words));
        }
        match <[String; 2]>::try_from(words) {
            // `cd -` and its options are the shell's to know.
            Ok([_, folder]) if !folder.is_empty() && !folder.starts_with('-') => {
                Ok(Step::Folder(folder))
            }
            _ => Err(format!(
                "“cd” takes one folder here, written out, and nothing else: {TERMINAL}."
            )),
        }
    }
}

/// The steps of a block: its commands, a line or `&&` between two of them, their words as a POSIX
/// shell gives them to the program, a leading unquoted `~` being `home`; or why none is run, in
/// the user's words.
pub fn read(line: &str, home: &str) -> Result<Vec<Step>, String> {
    let chars: Vec<char> = line.chars().collect();
    let mut steps: Vec<Step> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = Word::default();
    // `&&` was read, and not yet the command it runs.
    let mut expects = false;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        // A line continued on the next: neither character is there.
        if c == '\\' && next == Some('\n') {
            at += 2;
            continue;
        }
        match c {
            ' ' | '\t' | '\n' => {
                word.end(&mut words)?;
                if c == '\n' && !words.is_empty() {
                    steps.push(Step::of(std::mem::take(&mut words))?);
                    expects = false;
                }
                at += 1;
                continue;
            }
            '&' if next == Some('&') => {
                word.end(&mut words)?;
                if words.is_empty() {
                    return Err(format!("“&&” has no command before it: {TERMINAL}."));
                }
                steps.push(Step::of(std::mem::take(&mut words))?);
                expects = true;
                at += 2;
                continue;
            }
            '#' if !word.begun => {
                while at < chars.len() && chars[at] != '\n' {
                    at += 1;
                }
                continue;
            }
            _ => {}
        }
        match c {
            '\\' => {
                let Some(next) = next else {
                    return Err(format!("It ends with a lone “\\”: {TERMINAL}."));
                };
                word.quoted(next);
                at += 2;
            }
            '\'' => {
                let close = chars[at + 1..].iter().position(|&c| c == '\'');
                let Some(close) = close else {
                    return Err(unclosed('\''));
                };
                word.begin_quote();
                word.text.extend(&chars[at + 1..at + 1 + close]);
                at += close + 2;
            }
            '"' => at = double_quoted(&chars, at + 1, &mut word)?,
            '$' | '`' => {
                if let Some(token) = expansion(&chars, at, false) {
                    return Err(expands(&token));
                }
                word.plain(c);
                at += 1;
            }
            '~' if !word.begun => match next {
                None | Some(' ' | '\t' | '\n' | '/') => {
                    word.begin_quote();
                    word.text.push_str(home.trim_end_matches('/'));
                    if word.text.is_empty() && next != Some('/') {
                        word.text.push('/');
                    }
                    at += 1;
                }
                _ => {
                    return Err(shell_syntax(
                        "~",
                        "names a home folder only a shell looks up here",
                    ));
                }
            },
            // Some shells expand it there (`PREFIX=~/x`), others do not.
            '~' if word.text.ends_with('=')
                || (word.text.ends_with(':') && word.text.contains('=')) =>
            {
                return Err(shell_syntax(
                    "~",
                    "is read differently from a shell to another here",
                ));
            }
            '=' if !word.begun => {
                return Err(shell_syntax(
                    "=",
                    "at the start of a word is some shells' syntax",
                ));
            }
            '|' | '&' | ';' | '<' | '>' | '(' | ')' => {
                let doubled = next == Some(c) && matches!(c, '|' | '<' | '>');
                let token = c.to_string().repeat(if doubled { 2 } else { 1 });
                return Err(shell_syntax(&token, "is shell syntax"));
            }
            '*' | '?' | '[' => {
                return Err(shell_syntax(
                    &c.to_string(),
                    "is a pattern a shell replaces with file names",
                ));
            }
            '!' if recalls(&chars, at, false) => return Err(history()),
            '{' if expands_braces(&chars[at..]) => {
                return Err(shell_syntax("{", "is a list some shells expand"));
            }
            c => {
                word.plain(c);
                at += 1;
            }
        }
    }
    word.end(&mut words)?;
    if !words.is_empty() {
        steps.push(Step::of(words)?);
    } else if expects {
        return Err(format!("“&&” has no command after it: {TERMINAL}."));
    }
    if !steps.iter().any(|step| matches!(step, Step::Command(_))) {
        return Err("There is no command here.".into());
    }
    Ok(steps)
}

/// A word being read.
#[derive(Default)]
struct Word {
    text: String,
    /// Something was read for it, even an empty quoted part.
    begun: bool,
    /// A part of it was quoted: it is then no word of the shell's own.
    any_quoted: bool,
}

impl Word {
    fn plain(&mut self, c: char) {
        self.begun = true;
        self.text.push(c);
    }

    fn begin_quote(&mut self) {
        self.begun = true;
        self.any_quoted = true;
    }

    fn quoted(&mut self, c: char) {
        self.begin_quote();
        self.text.push(c);
    }

    /// Ends the word, if one was begun. The first one names the program: it is refused when it
    /// means something else to a shell.
    fn end(&mut self, words: &mut Vec<String>) -> Result<(), String> {
        if !self.begun {
            return Ok(());
        }
        let Word {
            text, any_quoted, ..
        } = std::mem::take(self);
        if words.is_empty() {
            if text.is_empty() {
                return Err("It names no program.".into());
            }
            if !any_quoted && RESERVED.contains(&text.as_str()) {
                return Err(shell_syntax(&text, "is a word of the shell's own"));
            }
            // Quoted or not, a shell runs its own command before any program.
            if BUILTINS.contains(&text.as_str()) {
                return Err(shell_syntax(&text, "is a command of the shell itself"));
            }
            if assigns(&text) {
                return Err(shell_syntax(&text, "sets a variable in a shell"));
            }
        }
        words.push(text);
        Ok(())
    }
}

/// Whether a word is an assignment (`NAME=value`).
fn assigns(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        let name = name.strip_suffix('+').unwrap_or(name);
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn unclosed(quote: char) -> String {
    format!("It has a {quote} quote that is never closed: {TERMINAL}.")
}

fn expands(token: &str) -> String {
    shell_syntax(token, "is replaced by a shell with a value")
}

/// Reads a double-quoted part from `at`, after its opening quote; where what follows it starts.
fn double_quoted(chars: &[char], mut at: usize, word: &mut Word) -> Result<usize, String> {
    word.begin_quote();
    while let Some(&c) = chars.get(at) {
        match (c, chars.get(at + 1)) {
            ('"', _) => return Ok(at + 1),
            ('\\', Some('\n')) => at += 2,
            ('\\', Some(&next @ ('$' | '`' | '"' | '\\'))) => {
                word.text.push(next);
                at += 2;
            }
            // Neither is there for the history to read: a shell keeps both.
            ('\\', Some('!')) => {
                word.text.push_str("\\!");
                at += 2;
            }
            ('!', _) if recalls(chars, at, true) => return Err(history()),
            ('$' | '`', _) => {
                if let Some(token) = expansion(chars, at, true) {
                    return Err(expands(&token));
                }
                word.text.push(c);
                at += 1;
            }
            _ => {
                word.text.push(c);
                at += 1;
            }
        }
    }
    Err(unclosed('"'))
}

/// What a shell expands at `chars[at]`, a `$` or a backtick; none when the `$` is text.
fn expansion(chars: &[char], at: usize, in_quotes: bool) -> Option<String> {
    if chars[at] == '`' {
        return Some("`".into());
    }
    let next = *chars.get(at + 1)?;
    match next {
        '{' | '(' | '[' | '@' | '*' | '#' | '?' | '-' | '$' | '!' => Some(format!("${next}")),
        // `$'…'` and `$"…"` are quotes of some shells.
        '\'' | '"' if !in_quotes => Some(format!("${next}")),
        c if c.is_ascii_alphanumeric() || c == '_' => Some(
            std::iter::once('$')
                .chain(
                    chars[at + 1..]
                        .iter()
                        .copied()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_'),
                )
                .collect(),
        ),
        // A line continued right after it hides what follows.
        '\\' => Some("$\\".into()),
        _ => None,
    }
}

/// Whether the `!` at `chars[at]` calls a line of the history back in the shells people type in
/// (`!!`, `!$`, `!make`), quoted or not: not one that stands alone or ends its part (`! -name`,
/// `a != b`, `"done!"`).
fn recalls(chars: &[char], at: usize, in_quotes: bool) -> bool {
    match chars.get(at + 1) {
        None | Some(' ' | '\t' | '\n' | '=') => false,
        Some('"') if in_quotes => false,
        _ => true,
    }
}

fn history() -> String {
    shell_syntax("!", "calls back an earlier command in a shell")
}

/// Whether the brace at the start of `rest` is a list some shells expand (`{a,b}`, `{1..3}`), not
/// text (`{}`, `HEAD@{1}`). One whose end is not in its word is taken as one.
fn expands_braces(rest: &[char]) -> bool {
    let inside: Vec<char> = rest[1..]
        .iter()
        .copied()
        .take_while(|c| *c != '}' && !c.is_whitespace())
        .collect();
    rest.get(inside.len() + 1) != Some(&'}')
        || inside.contains(&',')
        || inside.windows(2).any(|pair| pair == ['.', '.'])
        || inside.iter().any(|c| matches!(c, '{' | '\\' | '\'' | '"'))
        || comma_in_word(&rest[inside.len() + 2..])
}

/// Whether the word goes on in `rest` with a comma no quote holds: some shells then take a brace
/// that closed for text of a longer list (`{a},b}`).
fn comma_in_word(rest: &[char]) -> bool {
    let mut quote = None;
    let mut at = 0;
    while let Some(&c) = rest.get(at) {
        match (quote, c) {
            (None | Some('"'), '\\') => at += 1,
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, ' ' | '\t' | '\n') => return false,
            (None, ',') => return true,
            _ => {}
        }
        at += 1;
    }
    false
}

/// `words` as one line that [`read`] gives back as they are: what is kept and shown of a command.
/// Those of a run are joined by [`THEN`].
pub fn written(words: &[String]) -> String {
    let plain = |c: char| {
        c.is_ascii_alphanumeric() || "-_./:,@%+".contains(c) || (!c.is_ascii() && !c.is_control())
    };
    let quoted: Vec<String> = words
        .iter()
        .map(|word| match !word.is_empty() && word.chars().all(plain) {
            true => word.clone(),
            // `--name=value` reads better as it is; `NAME=value` first would set a variable.
            false if word.starts_with('-') && word.chars().all(|c| plain(c) || c == '=') => {
                word.clone()
            }
            false => format!("'{}'", word.replace('\'', r"'\''")),
        })
        .collect();
    quoted.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/me";

    fn steps(line: &str) -> Vec<Step> {
        read(line, HOME).unwrap_or_else(|why| panic!("{line:?} is refused: {why}"))
    }

    /// The words of a line of one command.
    fn words(line: &str) -> Vec<String> {
        match <[Step; 1]>::try_from(steps(line)) {
            Ok([Step::Command(words)]) => words,
            other => panic!("{line:?} is not one command: {other:?}"),
        }
    }

    fn command(words: &[&str]) -> Step {
        Step::Command(words.iter().map(|word| (*word).to_owned()).collect())
    }

    /// The words a POSIX shell gives a program for `line`.
    fn of_a_shell(line: &str) -> Vec<String> {
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("set -- {line}\nprintf '%s\\0' \"$@\""))
            .env("HOME", HOME)
            .current_dir("/")
            .output()
            .unwrap();
        assert!(output.status.success(), "{line:?}: {output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        let mut words: Vec<String> = text.split('\0').map(str::to_owned).collect();
        words.pop();
        words
    }

    /// Common lines, each read: the split is the shell's, word for word.
    const READ: [&str; 38] = [
        "xdg-open ~/Projects/demo/proto.html",
        "ls ~",
        "rm -rf build # not src",
        "rm -rf build #not src",
        r"rm -r My\ Folder",
        "rm -r 'My Folder' \"Other Folder\"",
        "cargo test -p app --lib",
        "cargo build \\\n  --release \\\n  --locked",
        "git show HEAD~1",
        "git show HEAD@{1}",
        "git log --format='%h %s'",
        "git commit -m \"it's done\"",
        "git commit -m 'one\n\ntwo'",
        "echo a#b",
        "echo '#' \\# \"#\"",
        "echo 'a'b\"c\"d",
        "echo '' \"\" x",
        r#"echo "a\"b" "a\\b" "a\nb" "\$HOME" "\`x\`""#,
        r"echo a\\b a\'b a\$b \~ \*",
        r"echo 'a\b' 'it'\''s'",
        "echo 5$ \"5$\" $ a$/b",
        "echo '$HOME' '*.rs' 'a|b' 'a;b' 'a && b' '~/x'",
        "echo \"*.rs\" \"a|b\" \"~/x\"",
        "echo a~ a~b file.txt~",
        "echo host:~/x",
        r"find . -name '*.o' -exec rm {} \;",
        "find . -exec touch {} +",
        "find . ! -name '*.o'",
        "test a != b",
        "git commit -m \"it works!\" 'a!b' a!",
        "git show HEAD@{1} a,b {}'x,y'",
        "sed -i s/a/b/ x.txt",
        "curl -sSf 'https://example.com/a?b=c&d=e'",
        "make PREFIX=/usr/local install",
        "docker run --rm -e NAME=value alpine true",
        "echo caf\u{e9} \u{2014} \u{1f600}",
        "\n# what it does\n\necho done # yes\n# end\n",
        "  \t echo  spaced \t out  ",
    ];

    #[test]
    fn a_line_is_split_as_a_posix_shell_splits_it() {
        for line in READ {
            // The comment lines before the command are no words of `set --`.
            let command = line.trim_start_matches("\n# what it does\n\n");
            assert_eq!(words(line), of_a_shell(command), "{line:?}");
        }
    }

    #[test]
    fn a_written_line_is_read_back_and_split_by_a_shell_as_the_same_words() {
        for line in READ {
            let read_once = words(line);
            let line = written(&read_once);
            assert_eq!(words(&line), read_once, "{line:?}");
            assert_eq!(of_a_shell(&line), read_once, "{line:?}");
        }
    }

    #[test]
    fn a_line_and_a_double_ampersand_start_the_next_command() {
        let both = [command(&["make"]), command(&["make", "install"])];
        for line in [
            "make\nmake install",
            "make && make install",
            "make&&make install",
            "make &&\n  # then\n\n make install\n",
            "\nmake # a && b\n\nmake \\\n install",
        ] {
            assert_eq!(steps(line), both, "{line:?}");
        }
        assert_eq!(steps("echo 'a && b\nc'"), [command(&["echo", "a && b\nc"])]);
    }

    #[test]
    fn a_cd_is_the_folder_of_what_follows() {
        let to = |folder: &str| Step::Folder(folder.into());
        assert_eq!(
            steps("cd ~/app && make\ncd 'My Folder'\nls\n"),
            [
                to("/home/me/app"),
                command(&["make"]),
                to("My Folder"),
                command(&["ls"]),
            ]
        );
        assert_eq!(steps("cd ~\nls"), [to(HOME), command(&["ls"])]);
        for line in ["cd", "cd -", "cd -P x", "cd a b", "cd ''", "cd -- x"] {
            let why = read(&format!("{line}\nls"), HOME).expect_err(line);
            assert!(why.contains("“cd” takes one folder"), "{line:?}: {why}");
        }
    }

    #[test]
    fn a_leading_home_is_the_user_s() {
        assert_eq!(
            words("xdg-open ~/Projects/demo/proto.html"),
            ["xdg-open", "/home/me/Projects/demo/proto.html"]
        );
        assert_eq!(words("ls ~ '~' \\~/x"), ["ls", "/home/me", "~", "~/x"]);
    }

    #[test]
    fn a_comment_is_dropped_and_an_escaped_space_is_kept_in_its_word() {
        assert_eq!(words("rm -rf build # not src"), ["rm", "-rf", "build"]);
        assert_eq!(words(r"rm -r My\ Folder"), ["rm", "-r", "My Folder"]);
    }

    #[test]
    fn what_a_shell_would_do_more_than_split_is_refused() {
        for (line, said) in [
            ("ls | wc -l", "“|”"),
            ("cd app && make | cat", "“|”"),
            ("make &&", "no command after it"),
            ("&& make", "no command before it"),
            ("make && && ls", "no command before it"),
            ("make &&& ls", "“&”"),
            ("make || ls", "“||”"),
            ("sleep 9 &", "“&”"),
            ("ls; ls", "“;”"),
            ("ls\necho $HOME", "“$HOME”"),
            ("ls\nexport A=1", "command of the shell itself"),
            ("ls > out", "“>”"),
            ("cat <<EOF\nx\nEOF", "“<<”"),
            ("(ls)", "“(”"),
            ("echo $HOME", "“$HOME”"),
            ("echo \"${HOME}\"", "“${”"),
            ("echo $(pwd)", "“$(”"),
            ("echo `pwd`", "“`”"),
            ("echo $1", "“$1”"),
            ("echo $?", "“$?”"),
            ("echo $'a'", "“$'”"),
            ("rm *.o", "“*”"),
            ("ls a?", "“?”"),
            ("ls [ab]", "“[”"),
            ("echo {a,b}", "“{”"),
            ("echo {1..3}", "“{”"),
            ("echo {a},b}", "“{”"),
            ("echo {a}' x',b}", "“{”"),
            ("echo \"$[1+1]\"", "“$[”"),
            ("echo $[1+1]", "“$[”"),
            ("echo !make", "“!”"),
            ("echo !!", "“!”"),
            ("cat !$", "“!”"),
            ("echo \"now !make\"", "“!”"),
            ("echo \"!!\"", "“!”"),
            ("cat \"!$\"", "“!”"),
            ("ls ~bob/x", "“~”"),
            ("ls ~\\\n/x", "“~”"),
            ("make PREFIX=~/x", "“~”"),
            ("A=1 make", "sets a variable"),
            ("export A=1", "command of the shell itself"),
            ("source ./env", "command of the shell itself"),
            ("'cd' /", "no command"),
            ("time ls", "word of the shell's own"),
            ("if true", "word of the shell's own"),
            ("! ls", "word of the shell's own"),
            ("echo 'a", "never closed"),
            ("echo \"a", "never closed"),
            ("echo a\\", "“\\”"),
            ("'' a", "no program"),
            ("", "no command"),
            ("# only this", "no command"),
        ] {
            let why = read(line, HOME).expect_err(line);
            assert!(why.contains(said), "{line:?}: {why}");
            assert!(!why.contains("fs_") && !why.contains("run_status"), "{why}");
        }
    }
}
