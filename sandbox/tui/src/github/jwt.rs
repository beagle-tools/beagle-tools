//! The GitHub App's private key and the RS256 JWT it signs.
//!
//! GitHub hands out the key as PEM, PKCS#1 (`BEGIN RSA PRIVATE KEY`); a
//! PKCS#8 (`BEGIN PRIVATE KEY`) copy works too. `ring` signs (it is in the
//! lockfile already, for `beagle serve`), so no JWT crate is needed: the
//! token is two base64url JSON objects and a signature.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};

/// Seconds before now the JWT says it was issued, for clock drift
/// (GitHub's own advice).
const BACKDATE: i64 = 60;

/// Seconds the JWT lives; GitHub allows at most 600.
const LIFETIME: i64 = 540;

/// The App's private key, parsed. `Debug` never shows it.
pub struct AppKey(RsaKeyPair);

impl std::fmt::Debug for AppKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppKey(<hidden>)")
    }
}

impl AppKey {
    /// Parses a PEM RSA private key.
    ///
    /// # Errors
    /// What is wrong with it, without quoting it.
    pub fn from_pem(pem: &str) -> Result<Self, String> {
        let (label, der) = decode_pem(pem)?;
        let pair = match label.as_str() {
            "RSA PRIVATE KEY" => RsaKeyPair::from_der(&der),
            "PRIVATE KEY" => RsaKeyPair::from_pkcs8(&der),
            other => {
                return Err(format!(
                    "expected an RSA private key, found a PEM `{other}` block"
                ))
            }
        };
        pair.map(Self)
            .map_err(|e| format!("not a usable RSA private key ({e})"))
    }

    /// A JWT for `app_id`, valid from a minute before `now` (Unix seconds)
    /// for nine minutes: what GitHub wants to hand out installation tokens.
    ///
    /// # Errors
    /// When signing fails.
    pub fn jwt(&self, app_id: u64, now: i64) -> Result<String, String> {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = serde_json::json!({
            "iat": now - BACKDATE,
            "exp": now + LIFETIME,
            "iss": app_id,
        });
        let input = format!("{header}.{}", URL_SAFE_NO_PAD.encode(claims.to_string()));
        let mut signature = vec![0; self.0.public().modulus_len()];
        self.0
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                input.as_bytes(),
                &mut signature,
            )
            .map_err(|_| "signing the GitHub App JWT failed".to_owned())?;
        Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }

    /// The public key (DER `RSAPublicKey`), for checking signatures in tests.
    #[cfg(test)]
    pub(crate) fn public_der(&self) -> Vec<u8> {
        use ring::signature::KeyPair;
        self.0.public_key().as_ref().to_vec()
    }
}

/// The first PEM block: its label and decoded body.
fn decode_pem(pem: &str) -> Result<(String, Vec<u8>), String> {
    let mut lines = pem.lines().map(str::trim);
    let label = lines
        .find_map(|l| {
            l.strip_prefix("-----BEGIN ")
                .and_then(|l| l.strip_suffix("-----"))
        })
        .ok_or("not a PEM file (no `-----BEGIN …-----` line)")?
        .to_owned();
    let end = format!("-----END {label}-----");
    let mut body = String::new();
    for line in lines.by_ref() {
        if line == end {
            let der = STANDARD
                .decode(&body)
                .map_err(|_| format!("the `{label}` block is not valid base64"))?;
            return Ok((label, der));
        }
        if line.contains(':') {
            return Err("the key is encrypted; GitHub's keys aren't, download a new one".into());
        }
        body.push_str(line);
    }
    Err(format!("the `{label}` block has no `{end}` line"))
}
