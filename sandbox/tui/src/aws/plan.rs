//! Whether a plan gets AWS at all, and which endpoints it may reach.
//!
//! A plan opts in with one line in `## May`:
//!
//! ```text
//! - AWS: s3, ec2, logs in us-east-1
//! - AWS: s3-objects in us-west-2      (also read object contents)
//! - AWS: s3, logs in us-east-1 via profile <your-sso-profile>
//! ```
//!
//! Words are services (the CLI's names), regions (`us-east-1`), or
//! `s3-objects`; `in`, `and`, `read` and `region(s)` are filler. No `AWS:`
//! line means no AWS credentials are minted or injected for the run.
//!
//! `via profile <name>` (SSO mode, [`super::sso`]) takes the keys from the
//! Mac's current login for that named profile instead of the sandbox role.
//! The name is always explicit: there is no "default profile" mode.

use crate::plan;

/// What a plan may do in AWS.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Access {
    /// Services, in the order written, without duplicates.
    pub services: Vec<String>,
    /// Regions; the first is the default region inside the sandbox.
    pub regions: Vec<String>,
    /// Whether S3 object contents may be read (`s3-objects`).
    pub s3_objects: bool,
    /// SSO mode: the host profile whose current login supplies the keys
    /// (`via profile <name>`). `None` is the sandbox role.
    pub profile: Option<String>,
}

/// Services the role denies outright; naming one is a mistake.
const DENIED: &[&str] = &["iam", "organizations", "account", "sso", "identitystore"];

/// Services with one global endpoint instead of one per region.
const GLOBAL: &[&str] = &["cloudfront", "route53"];

/// Words that carry no meaning in an `AWS:` line.
const FILLER: &[&str] = &["in", "and", "read", "region", "regions", "only"];

/// The plan's AWS access: `Ok(None)` when its `## May` has no `AWS:` line.
///
/// # Errors
/// An `AWS:` line names no service or region, an unknown word, or a
/// service the role denies.
pub fn access(plan_text: &str) -> Result<Option<Access>, String> {
    let Some(body) = plan::section(plan_text, "May") else {
        return Ok(None);
    };
    let mut found: Option<Access> = None;
    for line in body {
        let Some(rest) = aws_line(line) else {
            continue;
        };
        let access = found.get_or_insert_with(Access::default);
        let mut words = rest
            .split(|c: char| c.is_whitespace() || c == ',')
            .map(|w| w.trim_matches(|c: char| matches!(c, '`' | '(' | ')' | ';' | '.')))
            .filter(|w| !w.is_empty());
        while let Some(raw) = words.next() {
            let word = raw.to_ascii_lowercase();
            if FILLER.contains(&word.as_str()) {
                continue;
            }
            if word == "via" {
                set_profile(access, words.next(), words.next())?;
            } else if word == "s3-objects" {
                access.s3_objects = true;
                push_new(&mut access.services, "s3");
            } else if is_region(&word) {
                push_new(&mut access.regions, &word);
            } else if DENIED.contains(&word.as_str()) {
                return Err(format!(
                    "## May: AWS `{word}` is denied by the sandbox role; drop it"
                ));
            } else if is_service(&word) {
                push_new(&mut access.services, &word);
            } else {
                return Err(format!(
                    "## May: `{word}` in the AWS line is not a service or region (e.g. `- AWS: s3, ec2 in us-east-1`)"
                ));
            }
        }
    }
    match found {
        Some(a) if a.services.is_empty() => Err(
            "## May: the AWS line names no service (e.g. `- AWS: s3, ec2 in us-east-1`)".to_owned(),
        ),
        Some(a) if a.regions.is_empty() => {
            Err("## May: the AWS line names no region (e.g. `- AWS: s3 in us-east-1`)".to_owned())
        }
        Some(a) if a.s3_objects && a.profile.is_some() => Err(
            "## May: `s3-objects` only applies to the sandbox role; with `via profile` the profile's permission set decides, so write `s3`".to_owned(),
        ),
        other => Ok(other),
    }
}

/// `via profile <name>`: `kw` must be `profile` and `name` a profile name.
fn set_profile(access: &mut Access, kw: Option<&str>, name: Option<&str>) -> Result<(), String> {
    const USAGE: &str = "## May: write the AWS profile as `via profile <name>` (e.g. `- AWS: s3 in us-east-1 via profile example-readonly`)";
    if !kw.is_some_and(|k| k.eq_ignore_ascii_case("profile")) {
        return Err(USAGE.to_owned());
    }
    let Some(name) = name.filter(|n| is_profile(n)) else {
        return Err(USAGE.to_owned());
    };
    match &access.profile {
        Some(p) if p != name => Err(format!(
            "## May: AWS lines name two profiles (`{p}` and `{name}`); use one"
        )),
        _ => {
            access.profile = Some(name.to_owned());
            Ok(())
        }
    }
}

/// A profile name as `~/.aws/config` spells it: letters, digits, `-`, `_`,
/// `.`, `@`, `+`; never starting with `-` (it is passed as an argument).
pub fn is_profile(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '+'))
}

impl Access {
    /// The hosts the proxy must allow: regional STS for each region, then
    /// each service's endpoint in each region. S3 gets `.s3.<region>…` so
    /// virtual-hosted bucket names work too.
    #[must_use]
    pub fn hosts(&self) -> Vec<String> {
        let mut hosts = Vec::new();
        for region in &self.regions {
            push_new(&mut hosts, &format!("sts.{region}.amazonaws.com"));
        }
        for service in &self.services {
            if GLOBAL.contains(&service.as_str()) {
                push_new(&mut hosts, &format!("{service}.amazonaws.com"));
                continue;
            }
            for region in &self.regions {
                let host = match service.as_str() {
                    "s3" => format!(".s3.{region}.amazonaws.com"),
                    "cloudwatch" => format!("monitoring.{region}.amazonaws.com"),
                    other => format!("{other}.{region}.amazonaws.com"),
                };
                push_new(&mut hosts, &host);
            }
        }
        hosts
    }

    /// The region the sandbox's CLI and SDKs default to.
    #[must_use]
    pub fn default_region(&self) -> &str {
        self.regions.first().map_or("us-east-1", String::as_str)
    }

    /// Plain settings for the agent's environment (no secrets): the region,
    /// regional endpoints, and no profile files or instance metadata.
    #[must_use]
    pub fn env(&self) -> Vec<(&'static str, String)> {
        let region = self.default_region().to_owned();
        vec![
            ("AWS_REGION", region.clone()),
            ("AWS_DEFAULT_REGION", region),
            ("AWS_STS_REGIONAL_ENDPOINTS", "regional".to_owned()),
            ("AWS_S3_US_EAST_1_REGIONAL_ENDPOINT", "regional".to_owned()),
            ("AWS_EC2_METADATA_DISABLED", "true".to_owned()),
            ("AWS_CONFIG_FILE", "/dev/null".to_owned()),
            ("AWS_SHARED_CREDENTIALS_FILE", "/dev/null".to_owned()),
        ]
    }
}

/// The text after `AWS:` when `line` is an `AWS:` line (a bullet or not).
fn aws_line(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let line = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .unwrap_or(line)
        .trim_start();
    let head = line.get(..4)?;
    head.eq_ignore_ascii_case("aws:").then(|| &line[4..])
}

/// `us-east-1`, `eu-central-2`, `us-gov-west-1`, `ap-southeast-4`.
pub fn is_region(word: &str) -> bool {
    let parts: Vec<&str> = word.split('-').collect();
    let (geo, rest) = match parts.as_slice() {
        [geo, "gov", rest @ ..] | [geo, rest @ ..] => (*geo, rest),
        [] => return false,
    };
    matches!(rest, [dir, n] if dir.chars().all(|c| c.is_ascii_lowercase()) && !dir.is_empty()
        && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        && geo.len() == 2
        && geo.chars().all(|c| c.is_ascii_lowercase())
}

/// A service name as the CLI spells it: `s3`, `ec2`, `cloudformation`.
fn is_service(word: &str) -> bool {
    word.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && word.len() <= 40
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn push_new(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|x| x == item) {
        list.push(item.to_owned());
    }
}
