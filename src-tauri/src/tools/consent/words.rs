//! Just enough of sh to tell which programs a command runs, and on what.
//! What it is not sure to read as the shell would, it does not read at all.

/// A word once its quotes are gone.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    /// Holds a `*` the shell replaces with names of files.
    pub glob: bool,
}

/// The commands of a line, in order, each as its words. None when part of it
/// is beyond this reader: a variable, a file written by `>`, a loop…
pub fn steps(command: &str) -> Option<Vec<Vec<Word>>> {
    let mut chars = command.chars().peekable();
    let mut reader = Reader::default();
    while let Some(c) = chars.next() {
        match c {
            '\'' => loop {
                match chars.next()? {
                    '\'' => {
                        reader.word();
                        break;
                    }
                    c => reader.push(c)?,
                }
            },
            '"' => {
                reader.word();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '`' => return None,
                        '$' => reader.dollar(&mut chars, " \"'/|)\n,.")?,
                        '\\' => match chars.next()? {
                            '\n' => {}
                            c @ ('$' | '`' | '"' | '\\') => reader.push(c)?,
                            c => {
                                reader.push('\\')?;
                                reader.push(c)?;
                            }
                        },
                        c => reader.push(c)?,
                    }
                }
            }
            '\\' => match chars.next()? {
                '\n' => {}
                c => reader.push(c)?,
            },
            // `$'…'` and `$"…"` have rules of their own.
            '$' => reader.dollar(&mut chars, " /\n,.")?,
            ' ' | '\t' => reader.end_word()?,
            '\n' | ';' => reader.end_step()?,
            '|' => {
                chars.next_if_eq(&'|');
                if chars.peek() == Some(&'&') {
                    return None;
                }
                reader.end_step()?;
            }
            '&' => match chars.next()? {
                '&' => reader.end_step()?,
                '>' => {
                    reader.end_word()?;
                    redirect(&mut chars)?;
                }
                _ => return None,
            },
            '>' => {
                // `2>` : the digit is not an argument.
                if !reader
                    .current
                    .as_ref()
                    .is_some_and(|word| word.text.chars().all(|c| c.is_ascii_digit()))
                {
                    reader.end_word()?;
                }
                reader.current = None;
                redirect(&mut chars)?;
            }
            // A file the command reads, like any it names.
            '<' if !matches!(chars.peek(), Some('<' | '(' | '&' | '>') | None) => {
                reader.end_word()?
            }
            '#' if reader.current.is_none() => while chars.next_if(|c| *c != '\n').is_some() {},
            '*' => {
                reader.push('*')?;
                reader.word().glob = true;
            }
            '~' if reader.current.is_none() => {
                if !chars.peek().is_none_or(|next| "/ \t\n;&|".contains(*next)) {
                    return None;
                }
                reader.push('~')?;
            }
            '!' if reader.current.is_none() => return None,
            '<' | '(' | ')' | '{' | '}' | '`' | '?' | '[' | ']' => return None,
            c => reader.push(c)?,
        }
    }
    reader.end_step()?;
    Some(reader.steps)
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

#[derive(Default)]
struct Reader {
    steps: Vec<Vec<Word>>,
    words: Vec<Word>,
    current: Option<Word>,
}

impl Reader {
    fn word(&mut self) -> &mut Word {
        self.current.get_or_insert_default()
    }

    fn push(&mut self, c: char) -> Option<()> {
        // A carriage return or an escape reads one way and runs another.
        if c.is_control() && !matches!(c, '\n' | '\t') {
            return None;
        }
        self.word().text.push(c);
        Some(())
    }

    /// `$?` and `$HOME` are known; a `$` before one of `plain` is a character
    /// like any other.
    fn dollar(&mut self, chars: &mut Chars, plain: &str) -> Option<()> {
        let rest: String = chars.clone().take(7).collect();
        if chars.next_if_eq(&'?').is_some() {
            return self.push('0');
        }
        let home = if rest.starts_with("{HOME}") {
            6
        } else if rest.starts_with("HOME")
            && !rest[4..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
        {
            4
        } else {
            0
        };
        if home > 0 {
            chars.nth(home - 1);
            self.word()
                .text
                .push_str(&dirs::home_dir()?.to_string_lossy());
            return Some(());
        }
        rest.chars()
            .next()
            .is_none_or(|next| plain.contains(next))
            .then_some(())?;
        self.push('$')
    }

    fn end_word(&mut self) -> Option<()> {
        if let Some(word) = self.current.take() {
            // `.*` is also `.env`.
            let hidden = |part: &str| part.starts_with('.') && part.contains('*');
            if word.glob && word.text.split('/').any(hidden) {
                return None;
            }
            self.words.push(word);
        }
        Some(())
    }

    fn end_step(&mut self) -> Option<()> {
        self.end_word()?;
        if !self.words.is_empty() {
            self.steps.push(std::mem::take(&mut self.words));
        }
        Some(())
    }
}

/// Where the output goes, read after `>`: another output, or nowhere.
fn redirect(chars: &mut Chars) -> Option<()> {
    chars.next_if_eq(&'>');
    if chars.next_if_eq(&'&').is_some() {
        chars.next_if(|c| matches!(c, '1' | '2'))?;
    } else {
        while chars.next_if_eq(&' ').is_some() {}
        for expected in "/dev/null".chars() {
            chars.next_if_eq(&expected)?;
        }
    }
    chars
        .peek()
        .is_none_or(|next| " \t\n;&|".contains(*next))
        .then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(command: &str) -> Option<Vec<Vec<String>>> {
        steps(command).map(|steps| {
            steps
                .into_iter()
                .map(|words| words.into_iter().map(|word| word.text).collect())
                .collect()
        })
    }

    #[test]
    fn a_line_is_read_as_the_shell_reads_it() {
        for (command, expected) in [
            ("ls -la src", vec![vec!["ls", "-la", "src"]]),
            (
                "cd a && npm test 2>&1 | tail -n 5",
                vec![
                    vec!["cd", "a"],
                    vec!["npm", "test"],
                    vec!["tail", "-n", "5"],
                ],
            ),
            ("grep 'a b;rm' \"c d\"", vec![vec!["grep", "a b;rm", "c d"]]),
            (
                "a >/dev/null 2>&1; b &>/dev/null || c",
                vec![vec!["a"], vec!["b"], vec!["c"]],
            ),
            ("# un mot\nls # rm -rf\npwd", vec![vec!["ls"], vec!["pwd"]]),
            ("awk '{print $1}' f", vec![vec!["awk", "{print $1}", "f"]]),
            (
                "echo \"fin $?\" a\\ b ''",
                vec![vec!["echo", "fin 0", "a b", ""]],
            ),
            ("grep \"x$\" a#b", vec![vec!["grep", "x$", "a#b"]]),
            ("r'm' -rf x", vec![vec!["rm", "-rf", "x"]]),
            ("a \\\n  b", vec![vec!["a", "b"]]),
            ("wc -l <a b", vec![vec!["wc", "-l", "a", "b"]]),
            ("test 2 -gt 1", vec![vec!["test", "2", "-gt", "1"]]),
        ] {
            let expected: Vec<Vec<String>> = expected
                .into_iter()
                .map(|words| words.into_iter().map(String::from).collect())
                .collect();
            assert_eq!(read(command), Some(expected), "{command}");
        }
        assert!(steps("ls *.rs").unwrap()[0][1].glob);
        assert!(!steps("ls '*.rs'").unwrap()[0][1].glob);
    }

    #[test]
    fn what_it_cannot_be_sure_of_is_not_read() {
        for command in [
            "echo $(rm x)",
            "echo `rm x`",
            "echo \"$(rm x)\"",
            "cat $FILE",
            "cat \"${X}\"",
            "ls > a",
            "ls >> a",
            "ls 2> a",
            "ls >/dev/nullx",
            "cat <<EOF\na\nEOF",
            "cat <(rm x)",
            "cat <&3",
            "cat <>a",
            "sleep 9 & rm x",
            "(rm x)",
            "{ rm x; }",
            "ls a{b,c}",
            "ls ?",
            "ls [a]",
            "cat .*",
            "cat a/.e*",
            "! ls",
            "ls ~bob",
            "ls\r rm",
            "ls 'a",
            "ls \"a",
            "ls \\",
            "a |& b",
            "echo $HOMER",
            "ls \u{1b}[2J",
            "echo $'\\x2f'",
            "echo $\"a\"",
        ] {
            assert_eq!(read(command), None, "{command}");
        }
    }
}
