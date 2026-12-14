//! The images `image build` makes ([`Variant`]): the base, the browser
//! image, and an image per set of [`Toolchains`] on either.

use super::{CONTAINERFILE, CONTAINERFILE_BROWSER, CONTAINERFILE_TOOLCHAINS, IMAGE};
use crate::PROGRAM;

/// A set of toolchains (`go`, `pnpm`, `python`, `rust`, `terraform`), one
/// bit per entry of [`crate::plan::TOOLCHAINS`], so it is `Copy` and always
/// in the same order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Toolchains(u8);

impl Toolchains {
    /// The set of `names`; `Err` names the first unknown one.
    pub(crate) fn of<S: AsRef<str>>(names: &[S]) -> Result<Self, String> {
        let mut bits = 0u8;
        for name in names {
            let name = name.as_ref();
            let i = crate::plan::TOOLCHAINS
                .iter()
                .position(|t| *t == name)
                .ok_or_else(|| {
                    format!(
                        "unknown toolchain `{name}`; use any of {}",
                        crate::plan::TOOLCHAINS.join(", ")
                    )
                })?;
            bits |= 1 << i;
        }
        Ok(Self(bits))
    }

    /// Whether the set is empty.
    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The names in the set, in [`crate::plan::TOOLCHAINS`] order.
    pub(crate) fn names(self) -> Vec<&'static str> {
        crate::plan::TOOLCHAINS
            .iter()
            .enumerate()
            .filter(|(i, _)| self.0 & (1 << i) != 0)
            .map(|(_, t)| *t)
            .collect()
    }
}

/// One image `image build` can make: the base, optionally with Playwright
/// and Chromium (`browser`), optionally with a set of toolchains on top.
/// Each set is its own image, and its tag lists it:
///
/// ```text
/// beagle-sandbox                       base
/// beagle-sandbox-browser               base + browser
/// beagle-sandbox-go-rust               base + go + rust
/// beagle-sandbox-browser-pnpm          browser + pnpm
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Variant {
    /// Built on the browser image.
    pub browser: bool,
    /// The toolchains layered on top.
    pub toolchains: Toolchains,
}

impl Variant {
    /// `beagle-sandbox`: the agent image.
    pub(crate) const BASE: Self = Self {
        browser: false,
        toolchains: Toolchains(0),
    };

    /// `beagle-sandbox-browser`: the base plus Playwright and headless
    /// Chromium, built `FROM` the base.
    pub(crate) const BROWSER: Self = Self {
        browser: true,
        toolchains: Toolchains(0),
    };

    /// The image a plan runs in: from its frontmatter's `browser = true`
    /// and `toolchains = [...]`. A malformed plan gets the base; `plan
    /// check` reports why.
    pub(crate) fn for_plan(plan_text: &str) -> Self {
        Self {
            browser: crate::plan::browser(plan_text),
            toolchains: Toolchains::of(&crate::plan::toolchains(plan_text)).unwrap_or_default(),
        }
    }

    /// The image name without the tag: `beagle-sandbox`, then `-browser`,
    /// then each toolchain.
    fn name(self) -> String {
        let mut name = IMAGE.to_owned();
        if self.browser {
            name.push_str("-browser");
        }
        for t in self.toolchains.names() {
            name.push('-');
            name.push_str(t);
        }
        name
    }

    /// The image reference, e.g. `beagle-sandbox-browser:0.1.0`.
    pub(crate) fn tag(self) -> String {
        format!("{}:{}", self.name(), env!("CARGO_PKG_VERSION"))
    }

    /// The image a tag names, as [`Variant::tag`] writes it; `None` for
    /// any other image.
    pub(crate) fn from_tag(tag: &str) -> Option<Self> {
        let name = tag.split_once(':').map_or(tag, |(name, _)| name);
        let name = name.strip_prefix("localhost/").unwrap_or(name);
        let rest = name.strip_prefix(IMAGE)?;
        let (browser, rest) = match rest.strip_prefix("-browser") {
            Some(rest) => (true, rest),
            None => (false, rest),
        };
        let names: Vec<&str> = match rest {
            "" => Vec::new(),
            rest => rest.strip_prefix('-')?.split('-').collect(),
        };
        let toolchains = Toolchains::of(&names).ok()?;
        Some(Self {
            browser,
            toolchains,
        })
    }

    /// The command that builds this image (and its parents).
    pub(crate) fn build_command(self) -> String {
        let mut cmd = format!("{PROGRAM} image build");
        if self.browser {
            cmd.push_str(" --browser");
        }
        if !self.toolchains.is_empty() {
            cmd.push_str(" --toolchains ");
            cmd.push_str(&self.toolchains.names().join(","));
        }
        cmd
    }

    /// The image this one is built `FROM`; `None` for the base.
    pub(crate) fn parent(self) -> Option<Self> {
        if !self.toolchains.is_empty() {
            Some(Self {
                toolchains: Toolchains::default(),
                ..self
            })
        } else if self.browser {
            Some(Self::BASE)
        } else {
            None
        }
    }

    /// The Containerfile's name in the build dir, and its text.
    pub(super) fn containerfile(self) -> (&'static str, &'static str) {
        if !self.toolchains.is_empty() {
            ("Containerfile.toolchains", CONTAINERFILE_TOOLCHAINS)
        } else if self.browser {
            ("Containerfile.browser", CONTAINERFILE_BROWSER)
        } else {
            ("Containerfile", CONTAINERFILE)
        }
    }

    /// What `image build` makes for this image: it and its parents,
    /// parents first.
    pub(crate) fn to_build(self) -> Vec<Self> {
        let mut out = vec![self];
        while let Some(parent) = out.last().and_then(|v| v.parent()) {
            out.push(parent);
        }
        out.reverse();
        out
    }
}
