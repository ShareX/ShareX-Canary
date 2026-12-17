//! The pasted-code fallback of OAuth sign-in, for providers whose registered redirect URI cannot be a loopback
//! address: the provider shows a code (or PIN) after approval and the user pastes it into the app.

use crate::url;
use sharex_l10n::{tr, uploaders as s};

/// Longest code or PIN accepted. Real codes are a few dozen to a few hundred characters.
pub const MAX_PASTED_CODE: usize = 2048;

/// Turns what the user pasted into the authorization code or PIN.
///
/// Accepts the bare code, or the whole address of the page the provider redirected to (`...?code=...`), because
/// users copy either. Surrounding whitespace is dropped. Rejects empty input, anything over [`MAX_PASTED_CODE`],
/// inner whitespace or control characters, and a pasted address with an `error` or a repeated `code`.
pub fn normalize_pasted_code(input: &str) -> Result<String, String> {
    let text = input.trim();
    if text.is_empty() {
        return Err(tr(s::OAuthPaste_Empty_code).into());
    }
    if text.len() > MAX_PASTED_CODE {
        return Err(tr(s::OAuthPaste_Code_too_long).into());
    }
    let candidate = if text.contains("://") || text.contains('?') {
        // `?code=` may be followed by a `#fragment`; the query ends at it.
        let no_fragment = text.split('#').next().unwrap_or(text);
        let query = url::parse_query(no_fragment);
        if query.iter().any(|(k, _)| k == "error") {
            return Err(tr(s::OAuthPaste_Error_instead_of_code).into());
        }
        let mut codes = query.iter().filter(|(k, _)| k == "code");
        let first = codes.next().map(|(_, v)| v.clone());
        if codes.next().is_some() {
            return Err(tr(s::OAuthPaste_Several_codes).into());
        }
        first.ok_or_else(|| tr(s::OAuthPaste_No_code).to_string())?
    } else {
        text.to_string()
    };
    if candidate.is_empty() || candidate.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(tr(s::OAuthPaste_Not_a_code).into());
    }
    Ok(candidate)
}

/// Turns what the user pasted into an OAuth 1.0a verifier or PIN.
///
/// Accepts the bare verifier, or the whole callback address (`...?oauth_token=...&oauth_verifier=...`).
/// Rejects empty input, anything over [`MAX_PASTED_CODE`], inner whitespace or control characters, and a pasted
/// address with an `error` or a repeated `oauth_verifier`.
pub fn normalize_pasted_verifier(input: &str) -> Result<String, String> {
    let text = input.trim();
    if text.is_empty() {
        return Err(tr(s::OAuthPaste_Empty_verifier).into());
    }
    if text.len() > MAX_PASTED_CODE {
        return Err(tr(s::OAuthPaste_Verifier_too_long).into());
    }
    let candidate = if text.contains("://") || text.contains('?') {
        let no_fragment = text.split('#').next().unwrap_or(text);
        let query = url::parse_query(no_fragment);
        if query.iter().any(|(k, _)| k == "error") {
            return Err(tr(s::OAuthPaste_Error_instead_of_verifier).into());
        }
        let mut verifiers = query.iter().filter(|(k, _)| k == "oauth_verifier");
        let first = verifiers.next().map(|(_, v)| v.clone());
        if verifiers.next().is_some() {
            return Err(tr(s::OAuthPaste_Several_verifiers).into());
        }
        first.ok_or_else(|| tr(s::OAuthPaste_No_verifier).to_string())?
    } else {
        text.to_string()
    };
    if candidate.is_empty() || candidate.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(tr(s::OAuthPaste_Not_a_verifier).into());
    }
    Ok(candidate)
}
