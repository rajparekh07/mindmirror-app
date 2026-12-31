//! Arguments and environment variables as one line of text, the way a terminal reads them, so
//! the settings screen can show and edit them in a single field.
//!
//! The rules are a small, predictable subset of a POSIX shell:
//! - Words are separated by spaces or tabs.
//! - `'single quotes'` keep everything inside as it is.
//! - `"double quotes"` keep spaces; inside them `\"` and `\\` stand for `"` and `\`.
//! - Outside quotes, `\` keeps the next character as it is.
//!
//! Nothing is expanded here: `$HOME`, `~` and `*` stay as typed, because no shell runs the agent
//! (a leading `~/` is the one exception, made when the agent starts: see [`crate::from_home`]).
//!
//! [`split_command`] reads a whole start command, the line a person would type in Terminal:
//! `NAME=value` words first, then the program and its arguments. What only a shell can do (`|`,
//! `&&`, `>`) is refused with a reason rather than handed to the agent as an argument.

use std::collections::BTreeMap;
use std::fmt;

/// What's wrong with a line of words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WordsError {
    /// A quote was opened and never closed.
    OpenQuote(char),
    /// The line ends with a `\` that has nothing to keep.
    TrailingBackslash,
    /// A character that can't go to a process (NUL).
    Nul,
    /// An environment entry without `=`, or with a name that can't be used.
    BadVariable(String),
    /// A start command holds something only a shell does, such as `|` or `&&`.
    Shell(String),
}

impl fmt::Display for WordsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WordsError::OpenQuote(q) => write!(f, "a {q} quote isn't closed"),
            WordsError::TrailingBackslash => write!(f, "the line ends with a \\"),
            WordsError::Nul => write!(f, "it holds a NUL character"),
            WordsError::BadVariable(w) => {
                write!(
                    f,
                    "“{w}” isn't NAME=value with a name of letters, digits and _"
                )
            }
            WordsError::Shell(w) => write!(
                f,
                "“{w}” only works in a shell, and mindmirror starts the program itself. Put the \
                 line in a script and start that, or quote it if the program needs it"
            ),
        }
    }
}

impl std::error::Error for WordsError {}

/// Splits `line` into words.
pub fn split(line: &str) -> Result<Vec<String>, WordsError> {
    Ok(split_quoted(line)?.into_iter().map(|w| w.text).collect())
}

/// A word, and where in it the first quoted or escaped character is, if any.
struct Word {
    text: String,
    quoted: Option<usize>,
}

fn split_quoted(line: &str) -> Result<Vec<Word>, WordsError> {
    if line.contains('\0') {
        return Err(WordsError::Nul);
    }
    let mut words = Vec::new();
    let mut word = String::new();
    // A word has started, even if it is empty so far (`''`).
    let mut started = false;
    let mut quoted = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' | '\r' => {
                if started {
                    words.push(Word {
                        text: std::mem::take(&mut word),
                        quoted,
                    });
                    (started, quoted) = (false, None);
                }
            }
            '\'' => {
                started = true;
                quoted.get_or_insert(word.len());
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err(WordsError::OpenQuote('\'')),
                    }
                }
            }
            '"' => {
                started = true;
                quoted.get_or_insert(word.len());
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\')) => word.push(c),
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => return Err(WordsError::OpenQuote('"')),
                        },
                        Some(c) => word.push(c),
                        None => return Err(WordsError::OpenQuote('"')),
                    }
                }
            }
            '\\' => {
                started = true;
                quoted.get_or_insert(word.len());
                match chars.next() {
                    Some(c) => word.push(c),
                    None => return Err(WordsError::TrailingBackslash),
                }
            }
            c => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        words.push(Word { text: word, quoted });
    }
    Ok(words)
}

/// Writes `words` as one line that [`split`] reads back as the same words.
pub fn join<S: AsRef<str>>(words: &[S]) -> String {
    let mut out = String::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&quote(w.as_ref()));
    }
    out
}

/// One word, quoted only when it has to be.
pub fn quote(w: &str) -> String {
    let plain = !w.is_empty()
        && w.chars()
            .all(|c| !c.is_whitespace() && !matches!(c, '\'' | '"' | '\\'))
        && !shell_only(w)
        && !w.ends_with(';');
    if plain { w.to_owned() } else { quoted(w) }
}

/// `w` in quotes, whatever it holds.
fn quoted(w: &str) -> String {
    // Single quotes keep everything; a quote inside is closed, escaped and reopened.
    let mut out = String::from("'");
    for c in w.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// A word that a shell acts on instead of passing it on: `|`, `&&`, `;`, `>`, `2>&1` and the like.
fn shell_only(w: &str) -> bool {
    let rest = w.trim_start_matches(|c: char| c.is_ascii_digit());
    matches!(w, "|" | "||" | "|&" | "&" | "&&" | ";")
        || rest.starts_with('>')
        || rest.starts_with('<')
}

/// A start command as a person types it in Terminal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandLine {
    /// The `NAME=value` words before the program.
    pub env: BTreeMap<String, String>,
    /// The program; empty when the line has none.
    pub command: String,
    pub args: Vec<String>,
}

/// Reads a start command: `NAME=value` words, then the program, then its arguments.
pub fn split_command(line: &str) -> Result<CommandLine, WordsError> {
    let mut out = CommandLine::default();
    let mut found = false;
    for w in split_quoted(line)? {
        if w.quoted.is_none() {
            if shell_only(&w.text) {
                return Err(WordsError::Shell(w.text));
            }
            // `a; b`: only a shell ends a command there.
            if w.text.len() > 1 && w.text.ends_with(';') {
                return Err(WordsError::Shell(";".into()));
            }
        }
        if found {
            out.args.push(w.text);
            continue;
        }
        // `'A=1'` in quotes is a program's name; only the value may be quoted.
        let named = assignment(&w.text).filter(|(n, _)| w.quoted.is_none_or(|q| q > n.len()));
        match named {
            Some((name, value)) => {
                out.env.insert(name.to_owned(), value.to_owned());
            }
            None => {
                out.command = w.text;
                found = true;
            }
        }
    }
    Ok(out)
}

/// `NAME=value`, with a name a variable can have.
fn assignment(w: &str) -> Option<(&str, &str)> {
    w.split_once('=').filter(|(name, _)| valid_variable(name))
}

/// Writes a program and its arguments as one line that [`split_command`] reads back as the same.
pub fn join_command(command: &str, args: &[String]) -> String {
    let mut words = Vec::with_capacity(args.len() + 1);
    if !command.is_empty() || !args.is_empty() {
        words.push(if assignment(command).is_some() {
            quoted(command)
        } else {
            quote(command)
        });
    }
    words.extend(args.iter().map(|a| quote(a)));
    words.join(" ")
}

/// Whether `name` can be an environment variable's name: letters, digits and `_`, not starting
/// with a digit.
pub fn valid_variable(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Reads `NAME=value` words into variables. A name given twice keeps the last value, as a shell
/// would.
pub fn split_env(line: &str) -> Result<BTreeMap<String, String>, WordsError> {
    let mut vars = BTreeMap::new();
    for w in split(line)? {
        match w.split_once('=') {
            Some((name, value)) if valid_variable(name) => {
                vars.insert(name.to_owned(), value.to_owned());
            }
            _ => return Err(WordsError::BadVariable(w)),
        }
    }
    Ok(vars)
}

/// Writes variables as `NAME=value` words, quoting values when needed.
pub fn join_env(vars: &BTreeMap<String, String>) -> String {
    let words: Vec<String> = vars
        .iter()
        .map(|(k, v)| {
            let q = quote(v);
            // An empty value still needs `=`; `NAME=` reads back as an empty value.
            if v.is_empty() {
                format!("{k}=")
            } else {
                format!("{k}={q}")
            }
        })
        .collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(line: &str) -> Vec<String> {
        split(line).unwrap()
    }

    #[test]
    fn plain_words_split_on_spaces_and_tabs() {
        assert_eq!(
            w("  -y  @scope/pkg@1.2\t--flag "),
            ["-y", "@scope/pkg@1.2", "--flag"]
        );
        assert!(w("").is_empty());
        assert!(w("   ").is_empty());
    }

    #[test]
    fn quotes_keep_spaces_and_nothing_is_expanded() {
        assert_eq!(
            w(r#"--dir 'My Notes' "a \"b\" c" $HOME ~ *"#),
            ["--dir", "My Notes", "a \"b\" c", "$HOME", "~", "*"]
        );
        assert_eq!(w("''"), [""]);
        assert_eq!(w(r"a\ b"), ["a b"]);
        assert_eq!(w(r#""C:\path""#), [r"C:\path"]);
    }

    #[test]
    fn broken_lines_say_why() {
        assert_eq!(split("'open"), Err(WordsError::OpenQuote('\'')));
        assert_eq!(split("\"open"), Err(WordsError::OpenQuote('"')));
        assert_eq!(split("end\\"), Err(WordsError::TrailingBackslash));
        assert_eq!(split("a\0b"), Err(WordsError::Nul));
    }

    #[test]
    fn join_reads_back_as_the_same_words() {
        let cases: &[&[&str]] = &[
            &["-y", "@agentclientprotocol/claude-agent-acp@0.119.2"],
            &["My Notes", "it's", "", "a\"b", r"back\slash", "tab\there"],
            &[],
        ];
        for words in cases {
            let line = join(words);
            assert_eq!(split(&line).unwrap(), *words, "line: {line}");
        }
        assert_eq!(join(&["-y", "pkg"]), "-y pkg", "plain words aren't quoted");
    }

    #[test]
    fn a_start_command_reads_as_in_terminal() {
        let c = split_command("KEY=abc DEBUG='1 2' npx -y pkg@1.0 --acp A=b").unwrap();
        assert_eq!(c.env["KEY"], "abc");
        assert_eq!(c.env["DEBUG"], "1 2");
        assert_eq!(c.command, "npx");
        assert_eq!(c.args, ["-y", "pkg@1.0", "--acp", "A=b"]);
        assert_eq!(split_command("  ").unwrap(), CommandLine::default());
        assert_eq!(split_command("A=1").unwrap().command, "");
    }

    #[test]
    fn what_only_a_shell_does_is_refused_unless_quoted() {
        for (line, what) in [
            ("agent | tee log", "|"),
            ("cd x && agent", "&&"),
            ("agent > out.txt", ">"),
            ("agent 2>&1", "2>&1"),
            ("agent >out.txt", ">out.txt"),
            ("cd x; agent", ";"),
            ("agent &", "&"),
        ] {
            assert_eq!(
                split_command(line),
                Err(WordsError::Shell(what.into())),
                "{line}"
            );
        }
        assert_eq!(split_command("agent '|' \\>").unwrap().args, ["|", ">"]);
        assert_eq!(
            split_command("agent a|b x&y").unwrap().args,
            ["a|b", "x&y"],
            "inside a word it is passed on, as before"
        );
    }

    #[test]
    fn a_command_line_reads_back_as_the_same_command() {
        let cases: &[(&str, &[&str])] = &[
            ("npx", &["-y", "pkg@1.0"]),
            (
                "/Applications/My App/agent",
                &["it's", "", "|", ">", "a;", "&&"],
            ),
            ("", &[]),
            ("", &["--acp"]),
            ("agent", &["A=1", "2>&1"]),
            ("A=1", &["x"]),
            ("|", &[]),
        ];
        for (command, args) in cases {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let line = join_command(command, &args);
            let c = split_command(&line).unwrap();
            assert_eq!((c.command.as_str(), &c.args), (*command, &args), "{line}");
            assert!(c.env.is_empty());
        }
    }

    #[test]
    fn environment_lines_are_name_equals_value() {
        let vars = split_env("A=1 B='two words' C= _D=x=y").unwrap();
        assert_eq!(vars["A"], "1");
        assert_eq!(vars["B"], "two words");
        assert_eq!(vars["C"], "");
        assert_eq!(vars["_D"], "x=y");
        assert_eq!(split_env(&join_env(&vars)).unwrap(), vars);
        assert!(matches!(
            split_env("NOEQUALS"),
            Err(WordsError::BadVariable(_))
        ));
        assert!(matches!(split_env("1A=x"), Err(WordsError::BadVariable(_))));
        assert!(matches!(split_env("=x"), Err(WordsError::BadVariable(_))));
        assert!(matches!(
            split_env("A-B=x"),
            Err(WordsError::BadVariable(_))
        ));
    }
}
