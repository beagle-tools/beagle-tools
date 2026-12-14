//! Field shapes a `plan:` block is checked against when the manifest
//! loads: repos, logins, authors, branches and input file names. The
//! sandbox's `plan check` has the final word on the rendered plan.

/// `owner/name` with GitHub's characters.
pub fn is_repo(text: &str) -> bool {
    let ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    matches!(text.split_once('/'), Some((owner, name)) if ok(owner) && ok(name))
}

/// A GitHub login: letters, digits and single interior dashes.
pub fn is_login(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 39
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !text.starts_with('-')
        && !text.ends_with('-')
        && !text.contains("--")
}

/// An input is a plain file name in the parent's data dir: no paths.
pub(super) fn check_input(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("{{");
    if ok {
        Ok(())
    } else {
        Err(format!(
            "plan.inputs: {name:?} must be a file name in the parent step's data dir (no paths)"
        ))
    }
}

/// `Name <email>`, as the sandbox's frontmatter `author` takes it.
pub(super) fn is_author(text: &str) -> bool {
    let Some((name, rest)) = text.trim().split_once('<') else {
        return false;
    };
    let Some(email) = rest.strip_suffix('>') else {
        return false;
    };
    !name.trim().is_empty()
        && !name.contains('>')
        && !email.contains(char::is_whitespace)
        && !email.contains('<')
        && email.split_once('@').is_some_and(|(user, host)| {
            !user.is_empty() && host.contains('.') && !host.contains('@')
        })
}

/// A stack branch (or prefix) the sandbox will push to: a plain branch
/// name, never the base or a main branch. One holding a `{{param}}` is
/// checked by `beagle sandbox plan check` once it is filled in.
pub(super) fn check_branch(field: &str, branch: &str, base: &str) -> Result<(), String> {
    if branch.contains("{{") {
        return Ok(());
    }
    let plain = !branch.is_empty()
        && branch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
        && !branch.starts_with(['/', '-'])
        && !branch.ends_with(['/', '.'])
        && !branch.contains("..")
        && !branch.contains("//")
        && !branch.starts_with("refs/")
        && !branch.to_ascii_lowercase().ends_with(".lock");
    if !plain {
        return Err(format!(
            "{field}: {branch:?} is not a plain branch name (letters, digits, -_./)"
        ));
    }
    if branch == base || ["main", "master", "HEAD"].contains(&branch) {
        return Err(format!(
            "{field}: {branch:?} is the base or a main branch; stack PRs need their own"
        ));
    }
    Ok(())
}
