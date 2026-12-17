//! `beagle crew gh api …`: the GitHub API calls crew runs for its sessions.
//! Every crew session is denied `gh api` itself (`rules.rs`: its writes
//! have too many spellings for prefix rules), so leads and the manager ask
//! crew, which checks the call against a short allowlist scoped to the
//! session's own repo and runs it as that repo's GitHub login (`run.rs`).
//!
//! This file is the allowlist, pure: gh api's arguments and the own repo
//! in, an allowed [`Call`] or a [`Refusal`] out.
//!
//! ```text
//! args ─▶ gh api's flags (unknown, -H, --input, --hostname, -F k=@file ─▶ refused)
//!   graphql ─▶ only `query` / `{` operations          ─▶ GraphqlRead (any repo)
//!           ─▶ one mutation, one allowed field, its thread id
//!                                                      ─▶ GraphqlMutation (run.rs
//!                                                         checks the thread's repo)
//!   REST GET repos/<own>/…                             ─▶ RestGet
//!   REST POST repos/<own>/pulls/<n>/comments {body, in_reply_to}
//!           | …/pulls/<n>/comments/<id>/replies {body}
//!           | …/pulls/comments/<id>/reactions {content}  ─▶ RestWrite
//!   anything else ─▶ refused, with what is allowed
//! ```

pub mod cli;
mod graphql;
pub mod run;

pub use graphql::MUTATIONS;

/// What kind of call an allowed one is (the audit's `kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A GraphQL document with only query operations.
    GraphqlRead,
    /// One allowed review-thread mutation.
    GraphqlMutation,
    /// A REST GET in the own repo.
    RestGet,
    /// A REST POST on the short list, in the own repo.
    RestWrite,
}

impl Kind {
    /// The word in the audit log.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GraphqlRead => "graphql_read",
            Self::GraphqlMutation => "graphql_mutation",
            Self::RestGet => "rest_get",
            Self::RestWrite => "rest_write",
        }
    }
}

/// A call crew may run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// Which kind.
    pub kind: Kind,
    /// The REST path without its `?query`, the mutation's name, or
    /// `graphql` for a read. Never a field value.
    pub endpoint: String,
    /// A mutation's review thread id, whose repo crew checks first.
    pub thread: Option<String>,
}

/// A call crew refuses, with what it could tell about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The kind, when crew got that far.
    pub kind: Option<Kind>,
    /// The endpoint, when crew got that far.
    pub endpoint: Option<String>,
    /// Why, in plain words.
    pub reason: String,
}

impl Refusal {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            kind: None,
            endpoint: None,
            reason: reason.into(),
        }
    }

    fn at(kind: Kind, endpoint: &str, reason: impl Into<String>) -> Self {
        Self {
            kind: Some(kind),
            endpoint: Some(endpoint.to_owned()),
            reason: reason.into(),
        }
    }
}

/// One line on what crew runs, for a refusal in `own`.
pub fn allowed(own: &str) -> String {
    format!(
        "crew runs only GraphQL queries; the mutations {} on a review thread in {own}; \
         GET repos/{own}/…; and POST repos/{own}/pulls/<n>/comments (-f body, -F in_reply_to), \
         repos/{own}/pulls/<n>/comments/<id>/replies (-f body) and \
         repos/{own}/pulls/comments/<id>/reactions (-f content)",
        MUTATIONS.join(", ")
    )
}

/// gh api's arguments, as gh reads them.
#[derive(Debug, Default)]
struct Parsed {
    endpoint: String,
    /// `-X`, upper-cased.
    method: Option<String>,
    /// `-f` and `-F` fields as `(key, value)`, in order.
    fields: Vec<(String, String)>,
}

impl Parsed {
    /// The method gh uses: `-X`, else POST with fields and GET without.
    fn method(&self) -> &str {
        match &self.method {
            Some(m) => m,
            None if self.fields.is_empty() => "GET",
            None => "POST",
        }
    }

    fn field(&self, key: &str) -> Vec<&str> {
        self.fields
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

/// gh api flag spellings crew knows: `(short, long, takes a value)`.
const FLAGS: [(&str, &str, bool); 13] = [
    ("-X", "--method", true),
    ("-f", "--raw-field", true),
    ("-F", "--field", true),
    ("-q", "--jq", true),
    ("-t", "--template", true),
    ("-H", "--header", true),
    ("", "--input", true),
    ("", "--hostname", true),
    ("", "--repo", true),
    ("", "--paginate", false),
    ("", "--slurp", false),
    ("-i", "--include", false),
    ("", "--silent", false),
];

/// `arg`'s long name and inline value (`--name=v`, `-Xv`, `-X=v`, the way
/// gh's flag parser reads them), or `None` when it is no flag crew knows.
fn flag(arg: &str) -> Option<(&'static str, bool, Option<&str>)> {
    if let Some(long) = arg.strip_prefix("--") {
        let (name, inline) = long
            .split_once('=')
            .map_or((long, None), |(n, v)| (n, Some(v)));
        let &(_, l, value) = FLAGS.iter().find(|f| &f.1[2..] == name)?;
        return (value || inline.is_none()).then_some((l, value, inline));
    }
    let short = arg.get(..2)?;
    let rest = &arg[2..];
    let &(_, l, value) = FLAGS.iter().find(|f| !f.0.is_empty() && f.0 == short)?;
    let inline = (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(rest));
    (value || inline.is_none()).then_some((l, value, inline))
}

/// Reads gh api's arguments; `Err` refuses them.
fn parse(args: &[String]) -> Result<Parsed, String> {
    let mut p = Parsed::default();
    let mut endpoint = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if !arg.starts_with('-') {
            if endpoint.replace(arg.clone()).is_some() {
                return Err("give one endpoint".to_owned());
            }
            continue;
        }
        let (name, takes, inline) =
            flag(arg).ok_or_else(|| format!("`{arg}` is not a gh api flag crew allows"))?;
        let value = match (takes, inline) {
            (false, _) => String::new(),
            (true, Some(v)) => v.to_owned(),
            (true, None) => it.next().cloned().ok_or(format!("{name} needs a value"))?,
        };
        match name {
            "--method" => {
                if value.is_empty() || p.method.replace(value.to_ascii_uppercase()).is_some() {
                    return Err("give --method once, with a method".to_owned());
                }
            }
            "--raw-field" | "--field" => {
                let (key, v) = value
                    .split_once('=')
                    .filter(|(k, _)| !k.is_empty())
                    .ok_or(format!("{name} needs key=value"))?;
                if name == "--field" && v.starts_with('@') {
                    return Err(format!("-F {key}=@… reads a file; give the value itself"));
                }
                p.fields.push((key.to_owned(), v.to_owned()));
            }
            "--header" => return Err("-H/--header is not allowed".to_owned()),
            "--input" => return Err("--input is not allowed: give fields with -f/-F".to_owned()),
            "--hostname" => return Err("--hostname is not allowed: crew calls github.com".into()),
            "--repo" => return Err("put --repo right after `gh api`".to_owned()),
            _ => {} // --jq, --template and the switches shape gh's output only.
        }
    }
    p.endpoint = endpoint.ok_or("give the endpoint, e.g. `graphql` or `repos/<owner>/<repo>/…`")?;
    Ok(p)
}

/// Whether `args` (gh api's arguments) are a call crew runs for a session
/// whose own repo is `own` (`owner/repo`).
pub fn classify(args: &[String], own: &str) -> Result<Call, Refusal> {
    let p = parse(args).map_err(Refusal::new)?;
    if p.endpoint.trim_start_matches('/') == "graphql" {
        return graphql_call(&p);
    }
    rest_call(&p, own)
}

/// A GraphQL call: a read, or one allowed mutation with its thread.
fn graphql_call(p: &Parsed) -> Result<Call, Refusal> {
    let refuse = |r: String| Refusal::at(Kind::GraphqlRead, "graphql", r);
    if p.method.as_deref().is_some_and(|m| m != "POST") {
        return Err(refuse("GraphQL goes by POST".to_owned()));
    }
    let [doc] = p.field("query")[..] else {
        return Err(refuse("give the document as one `-f query=…`".to_owned()));
    };
    let kind = if graphql::mutates(doc) {
        Kind::GraphqlMutation
    } else {
        Kind::GraphqlRead
    };
    match graphql::read(doc).map_err(|r| Refusal::at(kind, "graphql", r))? {
        graphql::Doc::Read => Ok(Call {
            kind: Kind::GraphqlRead,
            endpoint: "graphql".to_owned(),
            thread: None,
        }),
        graphql::Doc::Mutation { field, thread } => {
            let refuse = |r: String| Refusal::at(Kind::GraphqlMutation, &field, r);
            let id = match thread {
                graphql::Thread::Literal(id) => id,
                graphql::Thread::Variable(var) => match p.field(&var)[..] {
                    [id] => id.to_owned(),
                    _ => return Err(refuse(format!("give the thread id once, as -f {var}=…"))),
                },
            };
            if id.is_empty()
                || id.len() > 100
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-=".contains(&b))
            {
                return Err(refuse("that is not a review thread id".to_owned()));
            }
            Ok(Call {
                kind: Kind::GraphqlMutation,
                endpoint: field,
                thread: Some(id),
            })
        }
    }
}

/// `%XX` decoded; anything else kept as it is.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A REST call: a GET in the own repo, or one of the three writes.
fn rest_call(p: &Parsed, own: &str) -> Result<Call, Refusal> {
    let method = p.method();
    let kind = if method == "GET" {
        Kind::RestGet
    } else {
        Kind::RestWrite
    };
    let raw = p.endpoint.strip_prefix('/').unwrap_or(&p.endpoint);
    let (path, query) = raw
        .split_once('?')
        .map_or((raw, None), |(a, q)| (a, Some(q)));
    let refuse = |r: String| Refusal::at(kind, path, r);
    let decoded = percent_decode(path);
    let segs: Vec<&str> = decoded.split('/').collect();
    if decoded.contains(['\\', '#']) || segs.iter().any(|s| s.is_empty() || *s == "." || *s == "..")
    {
        return Err(refuse(format!(
            "`{path}`: no `..`, `.`, empty segments, `#` or `\\` in a path"
        )));
    }
    let repo = match segs[..] {
        ["repos", owner, name, ..] => format!("{owner}/{name}").to_ascii_lowercase(),
        _ => return Err(refuse(format!("`{path}` is not under repos/{own}/"))),
    };
    if repo != own.to_ascii_lowercase() {
        return Err(refuse(format!("{repo} is not this session's repo ({own})")));
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let want: &[&str] = match (method, &segs[3..]) {
        ("GET", _) => {
            return Ok(Call {
                kind,
                endpoint: path.to_owned(),
                thread: None,
            })
        }
        ("POST", ["pulls", n, "comments"]) if digits(n) => &["body", "in_reply_to"],
        ("POST", ["pulls", n, "comments", id, "replies"]) if digits(n) && digits(id) => &["body"],
        ("POST", ["pulls", "comments", id, "reactions"]) if digits(id) => &["content"],
        ("POST", _) => return Err(refuse(format!("POST {path} is not on the list"))),
        (m, _) => return Err(refuse(format!("{m} is not allowed"))),
    };
    let mut keys: Vec<&str> = p.fields.iter().map(|(k, _)| k.as_str()).collect();
    keys.sort_unstable();
    if query.is_some() || keys != want {
        return Err(refuse(format!(
            "POST {path} takes exactly the fields {} (no ?query)",
            want.join(" and ")
        )));
    }
    Ok(Call {
        kind,
        endpoint: path.to_owned(),
        thread: None,
    })
}
