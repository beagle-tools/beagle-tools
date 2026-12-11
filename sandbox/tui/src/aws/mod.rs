//! The sandbox's AWS identity: a read-only role in a personal account,
//! assumed on the host for each run, whose temporary keys are the only AWS
//! credential the agent ever sees (`sandbox/docs/aws-setup.md`).
//!
//! ```text
//! aws iam create-access-key ─(pipe)─▶ beagle sandbox auth set-aws
//!                                            │ (assumer user's key)
//!                                            ▼
//!                       Keychain  service beagle-sandbox.aws-assumer-key
//!                                            │ load (never prompts)
//!                                            ▼
//! runner ── sts::Sts (aws CLI, isolated env) ── assume-role beagle-sandbox-readonly
//!   │         session sandbox-<id>, ≤ 1 h, tag beagle-s3-objects=read if opted in
//!   ▼
//! podman exec --env AWS_ACCESS_KEY_ID --env AWS_SECRET_ACCESS_KEY --env AWS_SESSION_TOKEN …
//!   (values only in podman's environment; refreshed before an iteration
//!    that would start with under 15 minutes left)
//! ```
//!
//! Only a plan whose `## May` has an `AWS:` line gets AWS credentials
//! ([`plan::access`]); every other plan runs with none. A line ending
//! `via profile <name>` uses SSO mode instead ([`sso`]): the keys come from
//! the Mac's current login for that profile, and no assumer key is needed.
//!
//! The key lives in the Keychain through the same store as Claude's token
//! ([`crate::auth::SecretStore`]), under its own service.

pub mod check;
pub mod plan;
pub mod sso;
pub mod store;
pub mod sts;

#[cfg(test)]
mod plan_tests;
#[cfg(test)]
pub(crate) mod sso_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod sts_tests;

pub use plan::Access;

/// The IAM path the template puts the user and the role under.
pub const IAM_PATH: &str = "/beagle-sandbox/";

/// The role every sandbox assumes (`sandbox/deploy/aws/readonly-role.yaml`).
pub const ROLE_NAME: &str = "beagle-sandbox-readonly";

/// The IAM user whose key `auth set-aws` stores; it can only assume the role.
pub const ASSUMER_USER: &str = "beagle-sandbox-assumer";

/// The session tag that lifts the role's deny on reading S3 objects.
pub const S3_OBJECTS_TAG: (&str, &str) = ("beagle-s3-objects", "read");

/// Session names start with this (the role's trust policy requires it).
pub const SESSION_PREFIX: &str = "sandbox-";

/// The template, embedded so tests can check it against these names.
pub const TEMPLATE: &str = include_str!("../../../deploy/aws/readonly-role.yaml");
