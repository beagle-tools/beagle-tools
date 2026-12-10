//! Splits a Bash command line into simple commands, conservatively.
//!
//! ```text
//! "cd x && git push origin $(git branch --show-current) > /tmp/log"
//!   ├─ Simple { words: [cd, x] }
//!   ├─ Simple { words: [git, push, origin, "$(git branch --show-current)"],
//!   │           writes: [/tmp/log] }
//!   └─ nested: ["git branch --show-current"]   (classified on its own)
//! ```
//!
//! Separators are `;`, `&`, `&&`, `||`, `|`, `|&`, newlines and `( )`.
//! `$( )`, `<( )` and `>( )` bodies are returned in `nested` and keep their
//! raw text in the word, so a path built from one never resolves. Quotes,
//! backslashes and heredocs are understood. Anything it is not sure of
//! (backticks, `case`, unterminated quotes, a heredoc whose body would run
//! a substitution) is an error, which the hook turns into a refusal.

/// One simple command: its words (quotes removed) and the files its
/// output redirections write to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Simple {
    /// Command name and arguments.
    pub words: Vec<String>,
    /// Targets of `>`, `>>`, `>|`, `&>`, `<>` and `>&file`.
    pub writes: Vec<String>,
}

/// A parsed command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// Every simple command, in order.
    pub commands: Vec<Simple>,
    /// Bodies of command and process substitutions, to classify too.
    pub nested: Vec<String>,
}

/// What the next finished word is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    Word,
    Write,
    Discard,
    Heredoc { strip_tabs: bool },
}

struct Lexer {
    c: Vec<char>,
    i: usize,
    out: Parsed,
    cur: Simple,
    word: Option<String>,
    quoted: bool,
    pending: Pending,
    heredocs: Vec<(String, bool, bool)>,
}

/// Parses `src`; `Err` names what could not be parsed safely.
pub fn parse(src: &str) -> Result<Parsed, String> {
    let mut lx = Lexer {
        c: src.chars().collect(),
        i: 0,
        out: Parsed::default(),
        cur: Simple::default(),
        word: None,
        quoted: false,
        pending: Pending::Word,
        heredocs: Vec::new(),
    };
    lx.run()?;
    Ok(lx.out)
}

impl Lexer {
    fn at(&self, k: usize) -> Option<char> {
        self.c.get(self.i + k).copied()
    }

    fn push(&mut self, ch: char) {
        self.word.get_or_insert_with(String::new).push(ch);
    }

    fn push_str(&mut self, s: &str) {
        self.word.get_or_insert_with(String::new).push_str(s);
    }

    fn run(&mut self) -> Result<(), String> {
        while let Some(ch) = self.at(0) {
            match ch {
                ' ' | '\t' => {
                    self.finish_word();
                    self.i += 1;
                }
                '\n' => {
                    self.finish_command();
                    self.i += 1;
                    self.read_heredocs()?;
                }
                '#' if self.word.is_none() => {
                    while self.at(0).is_some_and(|c| c != '\n') {
                        self.i += 1;
                    }
                }
                '\'' => self.single_quoted()?,
                '"' => self.double_quoted()?,
                '\\' => {
                    match self.at(1) {
                        Some('\n') => {}
                        Some(c) => self.push(c),
                        None => return Err("trailing backslash".to_owned()),
                    }
                    self.quoted = true;
                    self.i += 2;
                }
                '`' => return Err("backtick command substitution; use $( ) instead".to_owned()),
                '$' => self.dollar()?,
                '<' | '>' if self.at(1) == Some('(') => {
                    self.i += 2;
                    let body = self.balanced()?;
                    self.push_str(&format!("{ch}({body})"));
                    self.out.nested.push(body);
                }
                '<' | '>' => self.redirect()?,
                '&' if self.at(1) == Some('>') => {
                    self.finish_word();
                    self.i += if self.at(2) == Some('>') { 3 } else { 2 };
                    self.expect_target(Pending::Write)?;
                }
                ';' | '&' | '|' | '(' | ')' => {
                    if ch == ';' && self.at(1) == Some(';') {
                        return Err("`case` statements are not supported".to_owned());
                    }
                    self.finish_command();
                    self.i += 1;
                    if matches!((ch, self.at(0)), ('&', Some('&')) | ('|', Some('|' | '&'))) {
                        self.i += 1;
                    }
                }
                c => {
                    self.push(c);
                    self.i += 1;
                }
            }
        }
        self.finish_command();
        if self.heredocs.is_empty() {
            Ok(())
        } else {
            Err("heredoc without a body".to_owned())
        }
    }

    fn single_quoted(&mut self) -> Result<(), String> {
        self.i += 1;
        self.quoted = true;
        self.word.get_or_insert_with(String::new);
        loop {
            match self.at(0) {
                None => return Err("unterminated single quote".to_owned()),
                Some('\'') => {
                    self.i += 1;
                    return Ok(());
                }
                Some(c) => {
                    self.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn double_quoted(&mut self) -> Result<(), String> {
        self.i += 1;
        self.quoted = true;
        self.word.get_or_insert_with(String::new);
        loop {
            match self.at(0) {
                None => return Err("unterminated double quote".to_owned()),
                Some('"') => {
                    self.i += 1;
                    return Ok(());
                }
                Some('\\') => {
                    match self.at(1) {
                        Some(c @ ('$' | '`' | '"' | '\\')) => self.push(c),
                        Some('\n') => {}
                        Some(c) => {
                            self.push('\\');
                            self.push(c);
                        }
                        None => return Err("unterminated double quote".to_owned()),
                    }
                    self.i += 2;
                }
                Some('`') => {
                    return Err("backtick command substitution; use $( ) instead".to_owned())
                }
                Some('$') => self.dollar()?,
                Some(c) => {
                    self.push(c);
                    self.i += 1;
                }
            }
        }
    }

    /// `$(…)`, `${…}` or a plain `$`; the raw text stays in the word.
    fn dollar(&mut self) -> Result<(), String> {
        match self.at(1) {
            Some('(') => {
                self.i += 2;
                let body = self.balanced()?;
                self.push_str(&format!("$({body})"));
                self.out.nested.push(body);
            }
            Some('{') => {
                let start = self.i;
                while self.at(0).is_some_and(|c| c != '}') {
                    self.i += 1;
                }
                if self.at(0).is_none() {
                    return Err("unterminated ${".to_owned());
                }
                self.i += 1;
                let raw: String = self.c[start..self.i].iter().collect();
                self.push_str(&raw);
            }
            _ => {
                self.push('$');
                self.i += 1;
            }
        }
        Ok(())
    }

    /// Reads up to the `)` matching an already-consumed `(`; returns the
    /// text between them.
    fn balanced(&mut self) -> Result<String, String> {
        let start = self.i;
        let mut depth = 1usize;
        while let Some(c) = self.at(0) {
            match c {
                '\\' => self.i += 1,
                '\'' => {
                    self.i += 1;
                    while self.at(0).is_some_and(|c| c != '\'') {
                        self.i += 1;
                    }
                }
                '"' => {
                    self.i += 1;
                    while let Some(d) = self.at(0) {
                        if d == '"' {
                            break;
                        }
                        if d == '\\' {
                            self.i += 1;
                        }
                        self.i += 1;
                    }
                }
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        let body: String = self.c[start..self.i].iter().collect();
                        self.i += 1;
                        return Ok(body);
                    }
                }
                _ => {}
            }
            self.i += 1;
        }
        Err("unterminated $( or ( )".to_owned())
    }

    fn redirect(&mut self) -> Result<(), String> {
        // A word made only of digits right before the operator is a fd.
        if !self.quoted
            && self
                .word
                .as_deref()
                .is_some_and(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()))
        {
            self.word = None;
        }
        self.finish_word();
        let op: String = self.c[self.i..].iter().take(3).collect();
        let (len, kind) = if op.starts_with("<<<") {
            (3, Pending::Discard)
        } else if op.starts_with("<<-") {
            (3, Pending::Heredoc { strip_tabs: true })
        } else if op.starts_with("<<") {
            (2, Pending::Heredoc { strip_tabs: false })
        } else if op.starts_with(">>")
            || op.starts_with(">|")
            || op.starts_with(">&")
            || op.starts_with("<>")
        {
            (2, Pending::Write)
        } else if op.starts_with("<&") {
            (2, Pending::Discard)
        } else if op.starts_with('>') {
            (1, Pending::Write)
        } else {
            (1, Pending::Discard)
        };
        self.i += len;
        self.expect_target(kind)
    }

    fn expect_target(&mut self, kind: Pending) -> Result<(), String> {
        while matches!(self.at(0), Some(' ' | '\t')) {
            self.i += 1;
        }
        match self.at(0) {
            None | Some('\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')') => {
                Err("redirection without a target".to_owned())
            }
            Some(_) => {
                self.pending = kind;
                Ok(())
            }
        }
    }

    fn finish_word(&mut self) {
        let Some(w) = self.word.take() else {
            return;
        };
        let quoted = std::mem::take(&mut self.quoted);
        match std::mem::replace(&mut self.pending, Pending::Word) {
            Pending::Word => self.cur.words.push(w),
            // `>&2`, `2>&1`, `>&-` duplicate a descriptor; no file.
            Pending::Write
                if w == "-" || (!w.is_empty() && w.bytes().all(|b| b.is_ascii_digit())) => {}
            Pending::Write => self.cur.writes.push(w),
            Pending::Discard => {}
            Pending::Heredoc { strip_tabs } => self.heredocs.push((w, quoted, strip_tabs)),
        }
    }

    fn finish_command(&mut self) {
        self.finish_word();
        let cmd = std::mem::take(&mut self.cur);
        if !cmd.words.is_empty() || !cmd.writes.is_empty() {
            self.out.commands.push(cmd);
        }
    }

    /// Consumes the bodies of the heredocs opened on the line just ended.
    fn read_heredocs(&mut self) -> Result<(), String> {
        for (delim, quoted, strip_tabs) in std::mem::take(&mut self.heredocs) {
            loop {
                if self.i >= self.c.len() {
                    return Err(format!("heredoc `{delim}` is not closed"));
                }
                let start = self.i;
                while self.at(0).is_some_and(|c| c != '\n') {
                    self.i += 1;
                }
                let line: String = self.c[start..self.i].iter().collect();
                self.i += 1;
                let line = if strip_tabs {
                    line.trim_start_matches('\t')
                } else {
                    &line
                };
                if line == delim {
                    break;
                }
                if !quoted && (line.contains("$(") || line.contains('`')) {
                    return Err(
                        "heredoc body runs a command substitution; quote the delimiter (<<'EOF')"
                            .to_owned(),
                    );
                }
            }
        }
        Ok(())
    }
}
