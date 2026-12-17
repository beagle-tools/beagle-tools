//! Just enough of a GraphQL reader to tell a read from a mutation, and a
//! mutation's one top-level field and review thread. Strings and comments
//! are skipped as tokens, so `"mutation"` in a string is no mutation.
//!
//! ```text
//! document ─▶ tokens (names, strings, punctuation; comments and commas dropped)
//!   every definition `query …` / `{ … }` / `fragment …` ─▶ Read
//!   exactly one definition, `mutation …`, one field from MUTATIONS, no `...`
//!     ─▶ its threadId / pullRequestReviewThreadId: "literal" or $variable ─▶ Mutation
//!   anything else ─▶ Err
//! ```

/// The mutations crew runs: a review thread's resolve, unresolve and reply.
pub const MUTATIONS: [&str; 3] = [
    "resolveReviewThread",
    "unresolveReviewThread",
    "addPullRequestReviewThreadReply",
];

/// The argument names that hold a mutation's thread id.
const THREAD_ARGS: [&str; 2] = ["threadId", "pullRequestReviewThreadId"];

/// What a document does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Doc {
    /// Only queries (and fragments).
    Read,
    /// One allowed mutation.
    Mutation {
        /// Its field (one of [`MUTATIONS`]).
        field: String,
        /// The review thread it acts on.
        thread: Thread,
    },
}

/// Where a mutation's thread id is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Thread {
    /// Written in the document.
    Literal(String),
    /// A variable, given as the field of that name.
    Variable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok<'a> {
    Name(&'a str),
    Str(&'a str),
    Num,
    Punct(u8),
    Spread,
}

/// The document's tokens; `Err` for an unterminated string or a
/// character GraphQL doesn't have.
fn tokens(doc: &str) -> Result<Vec<Tok<'_>>, String> {
    let b = doc.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() || c == b',' {
            i += 1;
        } else if c == b'#' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if doc[i..].starts_with("\"\"\"") {
            let body = i + 3;
            let mut j = body;
            loop {
                let end = doc[j..].find("\"\"\"").ok_or("unterminated block string")? + j;
                if b[end - 1] != b'\\' {
                    out.push(Tok::Str(&doc[body..end]));
                    i = end + 3;
                    break;
                }
                j = end + 3;
            }
        } else if c == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' {
                if b[j] == b'\n' {
                    return Err("unterminated string".to_owned());
                }
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            if j >= b.len() {
                return Err("unterminated string".to_owned());
            }
            out.push(Tok::Str(&doc[i + 1..j]));
            i = j + 1;
        } else if doc[i..].starts_with("...") {
            out.push(Tok::Spread);
            i += 3;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(Tok::Name(&doc[start..i]));
        } else if c.is_ascii_digit() || c == b'-' {
            // A number: a value, never a name crew looks at.
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b"_+-.".contains(&b[i])) {
                if doc[i..].starts_with("...") {
                    break;
                }
                i += 1;
            }
            out.push(Tok::Num);
        } else if b"{}()[]:=@!$|&".contains(&c) {
            out.push(Tok::Punct(c));
            i += 1;
        } else {
            return Err(format!(
                "unexpected `{}` in the document",
                doc[i..].chars().next().unwrap_or('?')
            ));
        }
    }
    Ok(out)
}

/// A top-level definition: its keyword (`query` for `{ … }`) and the
/// token range it spans.
struct Def {
    keyword: String,
    start: usize,
    end: usize,
}

/// The document's top-level definitions.
fn definitions(toks: &[Tok<'_>]) -> Result<Vec<Def>, String> {
    let mut defs: Vec<Def> = Vec::new();
    let (mut braces, mut parens, mut open) = (0_i32, 0_i32, false);
    for (i, t) in toks.iter().enumerate() {
        if !open {
            match t {
                Tok::Name(k @ ("query" | "mutation" | "subscription" | "fragment")) => {
                    defs.push(Def {
                        keyword: (*k).to_owned(),
                        start: i,
                        end: toks.len(),
                    });
                }
                Tok::Punct(b'{') => defs.push(Def {
                    keyword: "query".to_owned(),
                    start: i,
                    end: toks.len(),
                }),
                _ => return Err("not a GraphQL document crew can read".to_owned()),
            }
            open = true;
        }
        match t {
            Tok::Punct(b'{') => braces += 1,
            Tok::Punct(b'}') => braces -= 1,
            Tok::Punct(b'(') => parens += 1,
            Tok::Punct(b')') => parens -= 1,
            _ => {}
        }
        if braces < 0 || parens < 0 {
            return Err("unbalanced brackets in the document".to_owned());
        }
        if braces == 0 && parens == 0 && *t == Tok::Punct(b'}') {
            open = false;
            if let Some(d) = defs.last_mut() {
                d.end = i + 1;
            }
        }
    }
    if open || defs.is_empty() {
        return Err("an incomplete GraphQL document".to_owned());
    }
    Ok(defs)
}

/// What `doc` (the `query` field) does; `Err` refuses it.
pub(super) fn read(doc: &str) -> Result<Doc, String> {
    let toks = tokens(doc)?;
    let defs = definitions(&toks)?;
    if defs
        .iter()
        .all(|d| d.keyword == "query" || d.keyword == "fragment")
    {
        return Ok(Doc::Read);
    }
    if defs.iter().any(|d| d.keyword == "subscription") {
        return Err("subscriptions are not allowed".to_owned());
    }
    let [def] = &defs[..] else {
        return Err("a mutation document holds that one mutation and nothing else".to_owned());
    };
    mutation(&toks[def.start..def.end])
}

/// Whether `doc` holds a definition other than a query or a fragment.
pub(super) fn mutates(doc: &str) -> bool {
    tokens(doc)
        .ok()
        .and_then(|t| definitions(&t).ok())
        .is_some_and(|defs| {
            defs.iter()
                .any(|d| d.keyword != "query" && d.keyword != "fragment")
        })
}

/// One `mutation … { field(…) { … } }` definition.
fn mutation(toks: &[Tok<'_>]) -> Result<Doc, String> {
    let (mut sel, mut parens) = (0_i32, 0_i32);
    let mut fields: Vec<(&str, usize)> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        let top = sel == 1 && parens == 0;
        match t {
            Tok::Spread if top => {
                return Err("fragments are not allowed in a mutation".to_owned());
            }
            Tok::Name(n) if top => {
                let directive = i > 0 && toks[i - 1] == Tok::Punct(b'@');
                let alias = toks.get(i + 1) == Some(&Tok::Punct(b':'));
                if !directive && !alias {
                    fields.push((n, i));
                }
            }
            Tok::Punct(b'{') if parens == 0 => sel += 1,
            Tok::Punct(b'}') if parens == 0 => sel -= 1,
            Tok::Punct(b'(') => parens += 1,
            Tok::Punct(b')') => parens -= 1,
            _ => {}
        }
    }
    let (field, at) = match fields[..] {
        [one] => one,
        [] => return Err("the mutation has no field".to_owned()),
        _ => {
            let names: Vec<&str> = fields.iter().map(|f| f.0).collect();
            return Err(format!("one mutation at a time, not {}", names.join(", ")));
        }
    };
    if !MUTATIONS.contains(&field) {
        return Err(format!("the mutation `{field}` is not allowed"));
    }
    Ok(Doc::Mutation {
        field: field.to_owned(),
        thread: thread(&toks[at + 1..])?,
    })
}

/// The thread id in a field's arguments (`toks` starts right after the
/// field's name).
fn thread(toks: &[Tok<'_>]) -> Result<Thread, String> {
    let missing = "give the thread id as `threadId: \"…\"` (or \
                   `pullRequestReviewThreadId`) or as a variable of its own";
    if toks.first() != Some(&Tok::Punct(b'(')) {
        return Err(missing.to_owned());
    }
    let mut depth = 0;
    let mut found = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Punct(b'(') => depth += 1,
            Tok::Punct(b')') => depth -= 1,
            Tok::Name(n)
                if THREAD_ARGS.contains(n) && toks.get(i + 1) == Some(&Tok::Punct(b':')) =>
            {
                found.push(match (toks.get(i + 2), toks.get(i + 3)) {
                    (Some(Tok::Str(s)), _) if !s.contains('\\') => Thread::Literal((*s).to_owned()),
                    (Some(Tok::Punct(b'$')), Some(Tok::Name(v))) => {
                        Thread::Variable((*v).to_owned())
                    }
                    _ => return Err(missing.to_owned()),
                });
            }
            _ => {}
        }
        if depth == 0 {
            break;
        }
    }
    match &found[..] {
        [one] => Ok(one.clone()),
        _ => Err(missing.to_owned()),
    }
}
