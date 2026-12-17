//! Signing in to a proxy that answers 407, as .NET's `AuthenticationHelper` does: the proxy's challenges read from
//! `Proxy-Authenticate`, the strongest scheme both sides speak picked (Negotiate, NTLM, Digest, Basic, in that order),
//! and the `Proxy-Authorization` values for Basic and Digest (RFC 7616: MD5 and SHA-256, plain and `-sess`, with
//! `qop=auth` or without a qop). NTLM and Negotiate tokens come from the operating system ([`crate::sys::NtAuth`]).

use base64::Engine;

/// The sign-in schemes .NET answers a 407 with, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Scheme {
    Basic,
    Digest,
    Ntlm,
    Negotiate,
}

impl Scheme {
    /// The name as a header writes it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Basic => "Basic",
            Self::Digest => "Digest",
            Self::Ntlm => "NTLM",
            Self::Negotiate => "Negotiate",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [Self::Basic, Self::Digest, Self::Ntlm, Self::Negotiate].into_iter().find(|s| s.name().eq_ignore_ascii_case(name))
    }
}

/// One challenge of a `Proxy-Authenticate` header: the scheme and what follows it (a token for NTLM and Negotiate,
/// parameters for Digest and Basic).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Challenge {
    pub(crate) scheme: String,
    pub(crate) data: String,
}

/// The challenges of every `Proxy-Authenticate` value. A value may hold several, separated by commas, as
/// `AuthenticationHeaderValue` reads them: a new challenge starts at a token that is not followed by `=`, and the
/// `name=value` items after it are its parameters.
pub(crate) fn challenges<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<Challenge> {
    let mut out: Vec<Challenge> = Vec::new();
    for value in values {
        for item in split_outside_quotes(value) {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            let (first, rest) = match item.find([' ', '\t']) {
                Some(i) => (&item[..i], item[i..].trim_start()),
                None => (item, ""),
            };
            if first.contains('=') || rest.starts_with('=') {
                // A parameter of the challenge before it.
                if let Some(last) = out.last_mut() {
                    if !last.data.is_empty() {
                        last.data.push_str(", ");
                    }
                    last.data.push_str(item);
                }
                continue;
            }
            out.push(Challenge { scheme: first.to_string(), data: rest.to_string() });
        }
    }
    out
}

/// Splits at commas that are not inside a quoted string.
fn split_outside_quotes(value: &str) -> Vec<&str> {
    let (mut parts, mut start, mut quoted, mut escaped) = (Vec::new(), 0, false, false);
    for (i, c) in value.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ',' if !quoted => {
                parts.push(&value[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&value[start..]);
    parts
}

/// The challenge data the proxy gave for `scheme`, if it offered it (`TryGetChallengeDataForScheme`).
pub(crate) fn challenge_for(challenges: &[Challenge], scheme: Scheme) -> Option<&str> {
    challenges.iter().find(|c| Scheme::from_name(&c.scheme) == Some(scheme)).map(|c| c.data.as_str())
}

/// The scheme to answer with (`TryGetAuthenticationChallenge`): the strongest the proxy offers that `usable` allows.
pub(crate) fn pick(challenges: &[Challenge], usable: impl Fn(Scheme) -> bool) -> Option<Scheme> {
    [Scheme::Negotiate, Scheme::Ntlm, Scheme::Digest, Scheme::Basic].into_iter().find(|&s| usable(s) && challenge_for(challenges, s).is_some())
}

/// `Basic` over `user:password` in UTF-8 (`SetBasicAuthToken`).
pub(crate) fn basic(user: &str, password: &str) -> String {
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}")))
}

/// A Digest challenge's parameters, read as `DigestResponse.Parse` reads them: names in any case; `realm`, `nonce`,
/// `opaque` and `qop` must be quoted; an empty value only for `opaque`, `domain` and `realm`; reading stops at the
/// first item it cannot read.
#[derive(Debug, Default)]
pub(crate) struct DigestChallenge {
    parameters: Vec<(String, String)>,
}

impl DigestChallenge {
    pub(crate) fn parse(data: &str) -> Self {
        let mut parameters = Vec::new();
        let bytes = data.as_bytes();
        let mut i = 0;
        let space = |b: u8| b == b' ' || b == b'\t';
        while i < bytes.len() {
            while i < bytes.len() && space(bytes[i]) {
                i += 1;
            }
            let key_start = i;
            while i < bytes.len() && bytes[i] != b'=' && !space(bytes[i]) {
                i += 1;
            }
            if i == bytes.len() {
                break;
            }
            let key = &data[key_start..i];
            while i < bytes.len() && space(bytes[i]) {
                i += 1;
            }
            if i == bytes.len() || bytes[i] != b'=' {
                break;
            }
            while i < bytes.len() && (space(bytes[i]) || bytes[i] == b'=') {
                i += 1;
            }
            if key.is_empty() || i == bytes.len() {
                break;
            }
            let must_quote = ["realm", "nonce", "opaque", "qop"].iter().any(|k| k.eq_ignore_ascii_case(key));
            let quoted = bytes[i] == b'"';
            if must_quote && !quoted {
                break;
            }
            let mut value = String::new();
            if quoted {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    // `\"` stays as written, as .NET keeps it.
                    if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'"') {
                        value.push_str("\\\"");
                        i += 2;
                        continue;
                    }
                    let c = data[i..].chars().next().unwrap_or_default();
                    value.push(c);
                    i += c.len_utf8();
                }
                i += 1;
            } else {
                while i < bytes.len() && bytes[i] != b',' && !space(bytes[i]) {
                    let c = data[i..].chars().next().unwrap_or_default();
                    value.push(c);
                    i += c.len_utf8();
                }
            }
            while i < bytes.len() && space(bytes[i]) {
                i += 1;
            }
            if i < bytes.len() {
                if bytes[i] != b',' {
                    break;
                }
                i += 1;
            }
            let empty_allowed = ["opaque", "domain", "realm"].iter().any(|k| k.eq_ignore_ascii_case(key));
            if value.is_empty() && !empty_allowed {
                break;
            }
            if parameters.iter().any(|(k, _): &(String, String)| k.eq_ignore_ascii_case(key)) {
                // `Dictionary.Add` throws on a repeated name, which ends the sign-in; keeping the first is kinder.
                continue;
            }
            parameters.push((key.to_string(), value));
        }
        Self { parameters }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.parameters.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }

    /// `stale=true`: the nonce ran out, the credentials were right (`IsServerNonceStale`).
    pub(crate) fn is_stale(&self) -> bool {
        self.get("stale") == Some("true")
    }
}

/// The hex digest of `data` with the challenge's algorithm (`ComputeHash`): SHA-256 for `SHA-256` and
/// `SHA-256-sess`, MD5 otherwise.
fn hash(data: &str, algorithm: &str) -> String {
    if algorithm.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("SHA-256")) {
        crate::crypto::sha256_hex(data.as_bytes())
    } else {
        crate::crypto::md5_hex(data.as_bytes())
    }
}

/// The `Proxy-Authorization` value for a Digest challenge (`GetDigestTokenForCredential`), or `None` when it cannot
/// be answered: an algorithm other than MD5 and SHA-256 (plain or `-sess`), no nonce or realm, or only `auth-int`
/// offered, which needs the body's hash and is not spoken here. `method` and `uri` are the request's as .NET hashes
/// them (the target's path and query; `CONNECT` and `/` for a tunnel). `cnonce` is fresh for every answer.
pub(crate) fn digest(user: &str, password: &str, method: &str, uri: &str, challenge: &DigestChallenge, cnonce: &str) -> Option<String> {
    let given_algorithm = challenge.get("algorithm");
    let algorithm = given_algorithm.unwrap_or("MD5");
    if !["MD5", "MD5-sess", "SHA-256", "SHA-256-sess"].iter().any(|a| a.eq_ignore_ascii_case(algorithm)) {
        return None;
    }
    let nonce = challenge.get("nonce")?;
    let realm = challenge.get("realm")?;
    let opaque = challenge.get("opaque");
    let qop = challenge.get("qop");
    if let Some(qop) = qop {
        // .NET answers with `auth` unless `auth-int` is the only one offered.
        let only_int = qop.find("auth-int").is_some_and(|at| qop.find("auth") == Some(at) && !qop[at + "auth-int".len()..].contains("auth"));
        if only_int {
            return None;
        }
    }
    let mut out = Vec::new();
    if challenge.get("userhash") == Some("true") {
        out.push(format!("username=\"{}\"", hash(&format!("{user}:{realm}"), algorithm)));
        out.push("userhash=true".to_string());
    } else if !user.is_ascii() {
        out.push(format!("username*={}", encode_5987(user)));
    } else {
        out.push(format!("username=\"{user}\""));
    }
    out.push(format!("realm=\"{realm}\""));
    out.push(format!("nonce=\"{nonce}\""));
    out.push(format!("uri=\"{uri}\""));
    let mut a1 = format!("{user}:{realm}:{password}");
    if algorithm.to_ascii_lowercase().ends_with("sess") {
        a1 = format!("{}:{nonce}:{cnonce}", hash(&a1, algorithm));
    }
    let a2 = format!("{method}:{uri}");
    let response = match qop {
        Some(_) => hash(&format!("{}:{nonce}:00000001:{cnonce}:auth:{}", hash(&a1, algorithm), hash(&a2, algorithm)), algorithm),
        None => hash(&format!("{}:{nonce}:{}", hash(&a1, algorithm), hash(&a2, algorithm)), algorithm),
    };
    out.push(format!("response=\"{response}\""));
    if let Some(opaque) = opaque {
        out.push(format!("opaque=\"{opaque}\""));
    }
    if let Some(algorithm) = given_algorithm {
        out.push(format!("algorithm={algorithm}"));
    }
    if qop.is_some() {
        out.push("qop=auth".to_string());
        out.push("nc=00000001".to_string());
        out.push(format!("cnonce=\"{cnonce}\""));
    }
    Some(format!("Digest {}", out.join(", ")))
}

/// RFC 5987's `UTF-8''` form of a non-ASCII user name (`HeaderUtilities.Encode5987`).
fn encode_5987(value: &str) -> String {
    let mut out = String::from("utf-8''");
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A fresh client nonce: 16 letters and digits, as .NET makes them (`GetRandomAlphaNumericString`).
pub(crate) fn cnonce() -> String {
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut bytes = [0u8; 16];
    if crate::sys::os_random(&mut bytes).is_err() {
        bytes.iter_mut().for_each(|b| *b = fastrand::u8(..));
    }
    bytes.iter().map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_algorithm_with_text_past_ascii_hashes_with_md5_and_does_not_panic() {
        assert_eq!(hash("x", "SHA-256-sess"), crate::crypto::sha256_hex(b"x"));
        // A character of two bytes across byte 7: the proxy's text decides nothing but the hash.
        assert_eq!(hash("x", "SHA-25é"), hash("x", "MD5"));
    }

    #[test]
    fn challenges_split_per_scheme() {
        let got = challenges(["Negotiate", "NTLM", "Digest realm=\"rig, the proxy\", nonce=\"abc\", qop=\"auth,auth-int\", Basic realm=\"rig\""]);
        assert_eq!(
            got,
            vec![
                Challenge { scheme: "Negotiate".into(), data: "".into() },
                Challenge { scheme: "NTLM".into(), data: "".into() },
                Challenge { scheme: "Digest".into(), data: "realm=\"rig, the proxy\", nonce=\"abc\", qop=\"auth,auth-int\"".into() },
                Challenge { scheme: "Basic".into(), data: "realm=\"rig\"".into() },
            ]
        );
        // An NTLM challenge token keeps its padding.
        assert_eq!(challenges(["NTLM TlRMTVNTUAACAAAA=="]), vec![Challenge { scheme: "NTLM".into(), data: "TlRMTVNTUAACAAAA==".into() }]);
    }

    #[test]
    fn the_strongest_usable_scheme_wins() {
        let offered = challenges(["Basic realm=\"x\"", "Digest realm=\"x\", nonce=\"n\"", "NTLM", "Negotiate"]);
        assert_eq!(pick(&offered, |_| true), Some(Scheme::Negotiate));
        assert_eq!(pick(&offered, |s| s != Scheme::Negotiate), Some(Scheme::Ntlm));
        // Where NTLM and Negotiate are not spoken, Digest beats Basic.
        assert_eq!(pick(&offered, |s| s <= Scheme::Digest), Some(Scheme::Digest));
        assert_eq!(pick(&offered, |s| s == Scheme::Basic), Some(Scheme::Basic));
        assert_eq!(pick(&challenges(["Bearer realm=\"x\""]), |_| true), None);
        // Scheme names match in any case.
        assert_eq!(pick(&challenges(["digest realm=\"x\", nonce=\"n\""]), |_| true), Some(Scheme::Digest));
    }

    #[test]
    fn basic_is_user_colon_password() {
        assert_eq!(basic("user", "pass"), "Basic dXNlcjpwYXNz");
        assert_eq!(basic("user", ""), "Basic dXNlcjo=");
    }

    #[test]
    fn digest_parameters_read_as_dotnet_reads_them() {
        let c = DigestChallenge::parse("realm=\"rig\", nonce=\"n1\", qop=\"auth\", stale=true, algorithm=MD5");
        assert_eq!((c.get("REALM"), c.get("nonce"), c.get("qop"), c.get("algorithm")), (Some("rig"), Some("n1"), Some("auth"), Some("MD5")));
        assert!(c.is_stale());
        // An unquoted nonce ends the reading there.
        let c = DigestChallenge::parse("realm=\"rig\", nonce=n1, qop=\"auth\"");
        assert_eq!((c.get("realm"), c.get("nonce"), c.get("qop")), (Some("rig"), None, None));
        // An empty realm or opaque is kept, an empty nonce is not.
        let c = DigestChallenge::parse("realm=\"\", opaque=\"\", nonce=\"\"");
        assert_eq!((c.get("realm"), c.get("opaque"), c.get("nonce")), (Some(""), Some(""), None));
    }

    /// RFC 7616 §3.9.1, MD5 and SHA-256.
    #[test]
    fn digest_matches_rfc_7616() {
        let data = "realm=\"http-auth@example.org\", qop=\"auth, auth-int\", algorithm=MD5, nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\"";
        let cnonce = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        let md5 = digest("Mufasa", "Circle of Life", "GET", "/dir/index.html", &DigestChallenge::parse(data), cnonce).unwrap();
        assert_eq!(
            md5,
            "Digest username=\"Mufasa\", realm=\"http-auth@example.org\", nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", uri=\"/dir/index.html\", response=\"8ca523f5e9506fed4657c9700eebdbec\", opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\", algorithm=MD5, qop=auth, nc=00000001, cnonce=\"f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ\""
        );
        let sha = digest("Mufasa", "Circle of Life", "GET", "/dir/index.html", &DigestChallenge::parse(&data.replace("MD5", "SHA-256")), cnonce).unwrap();
        assert!(sha.contains("response=\"753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1\""), "{sha}");
        assert!(sha.contains("algorithm=SHA-256,"), "{sha}");
    }

    /// RFC 2617 §3.5: no algorithm given (MD5, and none written back).
    #[test]
    fn digest_matches_rfc_2617() {
        let challenge = DigestChallenge::parse("realm=\"testrealm@host.com\", qop=\"auth,auth-int\", nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"");
        let header = digest("Mufasa", "Circle Of Life", "GET", "/dir/index.html", &challenge, "0a4f113b").unwrap();
        assert!(header.contains("response=\"6629fae49393a05397450978507c4ef1\""), "{header}");
        assert!(!header.contains("algorithm"), "{header}");
    }

    /// Without a qop (RFC 2069) and with the `-sess` algorithms, against values worked out by hand with the same
    /// formulas .NET uses.
    #[test]
    fn digest_without_qop_and_sess() {
        let plain = DigestChallenge::parse("realm=\"rig\", nonce=\"abc\"");
        let header = digest("rig", "secret", "CONNECT", "/", &plain, "c").unwrap();
        let ha1 = hash("rig:rig:secret", "MD5");
        let ha2 = hash("CONNECT:/", "MD5");
        assert!(header.contains(&format!("response=\"{}\"", hash(&format!("{ha1}:abc:{ha2}"), "MD5"))), "{header}");
        assert!(!header.contains("qop") && !header.contains("cnonce"), "{header}");

        let sess = DigestChallenge::parse("realm=\"rig\", nonce=\"abc\", qop=\"auth\", algorithm=SHA-256-sess");
        let header = digest("rig", "secret", "POST", "/up", &sess, "cn").unwrap();
        let ha1 = hash(&format!("{}:abc:cn", hash("rig:rig:secret", "SHA-256")), "SHA-256");
        let ha2 = hash("POST:/up", "SHA-256");
        assert!(header.contains(&format!("response=\"{}\"", hash(&format!("{ha1}:abc:00000001:cn:auth:{ha2}"), "SHA-256"))), "{header}");
    }

    #[test]
    fn digest_refuses_what_it_cannot_answer() {
        let answer = |data: &str| digest("u", "p", "GET", "/", &DigestChallenge::parse(data), "c");
        assert!(answer("realm=\"r\", nonce=\"n\", algorithm=SHA-512").is_none());
        assert!(answer("realm=\"r\"").is_none());
        assert!(answer("nonce=\"n\"").is_none());
        assert!(answer("realm=\"r\", nonce=\"n\", qop=\"auth-int\"").is_none());
        assert!(answer("realm=\"r\", nonce=\"n\", qop=\"auth-int,auth\"").is_some());
    }

    #[test]
    fn digest_user_names_hashed_or_encoded() {
        let header = digest("Mufasa", "p", "GET", "/", &DigestChallenge::parse("realm=\"r\", nonce=\"n\", userhash=true"), "c").unwrap();
        assert!(header.starts_with(&format!("Digest username=\"{}\", userhash=true, ", hash("Mufasa:r", "MD5"))), "{header}");
        let header = digest("J\u{e4}s\u{f8}n", "p", "GET", "/", &DigestChallenge::parse("realm=\"r\", nonce=\"n\""), "c").unwrap();
        assert!(header.starts_with("Digest username*=utf-8''J%C3%A4s%C3%B8n, "), "{header}");
    }

    #[test]
    fn cnonces_are_sixteen_alphanumerics() {
        let (a, b) = (cnonce(), cnonce());
        assert_eq!(a.len(), 16);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(a, b);
    }
}
