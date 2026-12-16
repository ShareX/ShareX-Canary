//! NTLM and Negotiate sign-in to a proxy through SSPI, as .NET's `NegotiateAuthentication` does it on Windows
//! (`WindowsNegotiateAuthenticationPal`): a client context with `ISC_REQ_CONNECTION` for the service principal
//! `HTTP/<proxy host>`, credentials from `SspiEncodeStringsAsAuthIdentity` when there are some, else the logged-on
//! user's.

use std::ffi::c_void;
use std::ptr;

use super::windows::wide;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SecHandle {
    lower: usize,
    upper: usize,
}

#[repr(C)]
struct SecBuffer {
    size: u32,
    kind: u32,
    data: *mut c_void,
}

#[repr(C)]
struct SecBufferDesc {
    version: u32,
    count: u32,
    buffers: *mut SecBuffer,
}

const SECPKG_CRED_OUTBOUND: u32 = 2;
#[cfg(test)]
const SECPKG_CRED_INBOUND: u32 = 1;
const SECURITY_NETWORK_DREP: u32 = 0;
const SECBUFFER_VERSION: u32 = 0;
const SECBUFFER_TOKEN: u32 = 2;
/// `ISC_REQ_CONNECTION`, which is all .NET asks for when it signs in to a proxy on Windows (no signing, no mutual
/// authentication, no impersonation level), and `ISC_REQ_ALLOCATE_MEMORY` so SSPI sizes the token itself.
const ISC_REQ_CONNECTION: u32 = 0x800;
const ISC_REQ_ALLOCATE_MEMORY: u32 = 0x100;
const SEC_E_OK: i32 = 0;
const SEC_I_CONTINUE_NEEDED: i32 = 0x0009_0312;
const SEC_I_COMPLETE_NEEDED: i32 = 0x0009_0313;
const SEC_I_COMPLETE_AND_CONTINUE: i32 = 0x0009_0314;

#[link(name = "secur32")]
unsafe extern "system" {
    fn AcquireCredentialsHandleW(
        principal: *const u16,
        package: *const u16,
        credential_use: u32,
        logon_id: *mut c_void,
        auth_data: *mut c_void,
        get_key_fn: *mut c_void,
        get_key_argument: *mut c_void,
        credential: *mut SecHandle,
        expiry: *mut i64,
    ) -> i32;
    fn InitializeSecurityContextW(
        credential: *mut SecHandle,
        context: *mut SecHandle,
        target_name: *const u16,
        context_req: u32,
        reserved1: u32,
        target_data_rep: u32,
        input: *mut SecBufferDesc,
        reserved2: u32,
        new_context: *mut SecHandle,
        output: *mut SecBufferDesc,
        context_attributes: *mut u32,
        expiry: *mut i64,
    ) -> i32;
    fn CompleteAuthToken(context: *mut SecHandle, token: *mut SecBufferDesc) -> i32;
    fn DeleteSecurityContext(context: *mut SecHandle) -> i32;
    fn FreeCredentialsHandle(credential: *mut SecHandle) -> i32;
    fn FreeContextBuffer(buffer: *mut c_void) -> i32;
    fn SspiEncodeStringsAsAuthIdentity(user: *const u16, domain: *const u16, password: *const u16, identity: *mut *mut c_void) -> i32;
    fn SspiFreeAuthIdentity(identity: *mut c_void);
}

/// One sign-in: the credentials handle and the context it builds up over the proxy's challenges.
pub struct NtAuth {
    credential: SecHandle,
    context: Option<SecHandle>,
    target: Vec<u16>,
    complete: bool,
}

// The handles are only used from the thread that holds the `NtAuth`; SSPI handles may move between threads.
unsafe impl Send for NtAuth {}

impl NtAuth {
    /// A client for `package` ("NTLM" or "Negotiate") signing in to `target` (`HTTP/<host>`), with `credentials` as
    /// .NET passes a `NetworkCredential` (user name, domain, password), or the logged-on user's when `None`.
    pub fn new(package: &str, target: &str, credentials: Option<(&str, &str, &str)>) -> Result<Self, String> {
        let package = wide(package);
        let mut identity: *mut c_void = ptr::null_mut();
        if let Some((user, domain, password)) = credentials {
            let (user, domain, password) = (wide(user), wide(domain), wide(password));
            let status = unsafe { SspiEncodeStringsAsAuthIdentity(user.as_ptr(), domain.as_ptr(), password.as_ptr(), &mut identity) };
            if status != SEC_E_OK {
                return Err(format!("SspiEncodeStringsAsAuthIdentity failed (0x{status:08X})"));
            }
        }
        let mut credential = SecHandle::default();
        let mut expiry = 0i64;
        let status = unsafe {
            AcquireCredentialsHandleW(
                ptr::null(),
                package.as_ptr(),
                SECPKG_CRED_OUTBOUND,
                ptr::null_mut(),
                identity,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut credential,
                &mut expiry,
            )
        };
        if !identity.is_null() {
            unsafe { SspiFreeAuthIdentity(identity) };
        }
        if status != SEC_E_OK {
            return Err(format!("AcquireCredentialsHandle failed (0x{status:08X})"));
        }
        Ok(Self { credential, context: None, target: wide(target), complete: false })
    }

    /// The next token for the proxy, given its last challenge token (empty for the first): `Ok(None)` once SSPI has
    /// nothing more to send.
    pub fn step(&mut self, challenge: &[u8]) -> Result<Option<Vec<u8>>, String> {
        let mut input_buffer = SecBuffer { size: challenge.len() as u32, kind: SECBUFFER_TOKEN, data: challenge.as_ptr() as *mut c_void };
        let mut input = SecBufferDesc { version: SECBUFFER_VERSION, count: 1, buffers: &mut input_buffer };
        let mut output_buffer = SecBuffer { size: 0, kind: SECBUFFER_TOKEN, data: ptr::null_mut() };
        let mut output = SecBufferDesc { version: SECBUFFER_VERSION, count: 1, buffers: &mut output_buffer };
        let mut new_context = self.context.unwrap_or_default();
        let mut attributes = 0u32;
        let mut expiry = 0i64;
        let status = unsafe {
            InitializeSecurityContextW(
                &mut self.credential,
                self.context.as_mut().map_or(ptr::null_mut(), |c| c as *mut SecHandle),
                self.target.as_ptr(),
                ISC_REQ_CONNECTION | ISC_REQ_ALLOCATE_MEMORY,
                0,
                SECURITY_NETWORK_DREP,
                if challenge.is_empty() { ptr::null_mut() } else { &mut input },
                0,
                &mut new_context,
                &mut output,
                &mut attributes,
                &mut expiry,
            )
        };
        let mut token = if output_buffer.data.is_null() {
            Vec::new()
        } else {
            let token = unsafe { std::slice::from_raw_parts(output_buffer.data as *const u8, output_buffer.size as usize) }.to_vec();
            unsafe { FreeContextBuffer(output_buffer.data) };
            token
        };
        if !matches!(status, SEC_E_OK | SEC_I_CONTINUE_NEEDED | SEC_I_COMPLETE_NEEDED | SEC_I_COMPLETE_AND_CONTINUE) {
            return Err(format!("InitializeSecurityContext failed (0x{status:08X})"));
        }
        self.context = Some(new_context);
        if matches!(status, SEC_I_COMPLETE_NEEDED | SEC_I_COMPLETE_AND_CONTINUE) {
            let mut complete_buffer = SecBuffer { size: token.len() as u32, kind: SECBUFFER_TOKEN, data: token.as_mut_ptr() as *mut c_void };
            let mut complete = SecBufferDesc { version: SECBUFFER_VERSION, count: 1, buffers: &mut complete_buffer };
            let status = unsafe { CompleteAuthToken(&mut new_context, &mut complete) };
            if status != SEC_E_OK {
                return Err(format!("CompleteAuthToken failed (0x{status:08X})"));
            }
        }
        self.complete = matches!(status, SEC_E_OK | SEC_I_COMPLETE_NEEDED);
        Ok((!token.is_empty()).then_some(token))
    }

    /// Whether SSPI considers the sign-in finished on this side.
    pub fn is_complete(&self) -> bool {
        self.complete
    }
}

#[repr(C)]
struct AddrInfoW {
    flags: i32,
    family: i32,
    socktype: i32,
    protocol: i32,
    addrlen: usize,
    canonname: *mut u16,
    addr: *mut c_void,
    next: *mut AddrInfoW,
}

const AI_CANONNAME: i32 = 0x2;

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn GetAddrInfoW(node: *const u16, service: *const u16, hints: *const AddrInfoW, result: *mut *mut AddrInfoW) -> i32;
    fn FreeAddrInfoW(info: *mut AddrInfoW);
}

/// The canonical name of `host` as `Dns.GetHostEntry(host).HostName` gives it (`getaddrinfo` with `AI_CANONNAME`),
/// for the proxy's service principal name. Winsock is already started: the proxy has been connected to by then.
pub fn canonical_name(host: &str) -> Option<String> {
    let node = wide(host);
    let hints = AddrInfoW { flags: AI_CANONNAME, family: 0, socktype: 0, protocol: 0, addrlen: 0, canonname: ptr::null_mut(), addr: ptr::null_mut(), next: ptr::null_mut() };
    let mut result: *mut AddrInfoW = ptr::null_mut();
    if unsafe { GetAddrInfoW(node.as_ptr(), ptr::null(), &hints, &mut result) } != 0 || result.is_null() {
        return None;
    }
    let name = unsafe { (*result).canonname };
    let out = (!name.is_null()).then(|| {
        let mut len = 0;
        while unsafe { *name.add(len) } != 0 {
            len += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(name, len) })
    });
    unsafe { FreeAddrInfoW(result) };
    out.filter(|n| !n.is_empty())
}

impl Drop for NtAuth {
    fn drop(&mut self) {
        unsafe {
            if let Some(mut context) = self.context.take() {
                DeleteSecurityContext(&mut context);
            }
            FreeCredentialsHandle(&mut self.credential);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[link(name = "secur32")]
    unsafe extern "system" {
        fn AcceptSecurityContext(
            credential: *mut SecHandle,
            context: *mut SecHandle,
            input: *mut SecBufferDesc,
            context_req: u32,
            target_data_rep: u32,
            new_context: *mut SecHandle,
            output: *mut SecBufferDesc,
            context_attributes: *mut u32,
            expiry: *mut i64,
        ) -> i32;
        fn QueryContextAttributesW(context: *mut SecHandle, attribute: u32, buffer: *mut c_void) -> i32;
        fn QuerySecurityContextToken(context: *mut SecHandle, token: *mut *mut c_void) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(token: *mut c_void, class: u32, information: *mut c_void, length: u32, returned: *mut u32) -> i32;
        fn ConvertSidToStringSidW(sid: *mut c_void, string: *mut *mut u16) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER: u32 = 1;

    /// The text of a null-terminated UTF-16 string.
    fn from_wide(string: *const u16) -> String {
        let mut len = 0;
        while unsafe { *string.add(len) } != 0 {
            len += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(string, len) })
    }

    /// The account of an access token, as its SID (`S-1-5-21-…`), which closes the token.
    fn token_account(token: *mut c_void) -> String {
        let mut needed = 0u32;
        unsafe { GetTokenInformation(token, TOKEN_USER, ptr::null_mut(), 0, &mut needed) };
        // The buffer is made of u64 so that the TOKEN_USER at its start is aligned.
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
        let read = unsafe { GetTokenInformation(token, TOKEN_USER, buffer.as_mut_ptr().cast(), needed, &mut needed) };
        unsafe { CloseHandle(token) };
        assert_ne!(read, 0, "GetTokenInformation(TokenUser)");
        // TOKEN_USER is a SID_AND_ATTRIBUTES, whose first field points at the SID.
        let sid = unsafe { *(buffer.as_ptr() as *const *mut c_void) };
        let mut string: *mut u16 = ptr::null_mut();
        assert_ne!(unsafe { ConvertSidToStringSidW(sid, &mut string) }, 0, "ConvertSidToStringSid");
        let account = from_wide(string);
        unsafe { LocalFree(string.cast()) };
        account
    }

    /// The account the tests run as: the logged-on user, whose credentials a sign-in without any uses.
    fn logged_on_account() -> String {
        let mut token = ptr::null_mut();
        assert_ne!(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }, 0, "OpenProcessToken");
        token_account(token)
    }

    /// The other side of [`NtAuth`]: a server context with this machine's own credentials, which tells who signed in.
    pub(crate) struct Server {
        credential: SecHandle,
        context: Option<SecHandle>,
    }

    impl Server {
        pub(crate) fn new(package: &str) -> Self {
            let package = wide(package);
            let mut credential = SecHandle::default();
            let mut expiry = 0;
            let status = unsafe {
                AcquireCredentialsHandleW(ptr::null(), package.as_ptr(), SECPKG_CRED_INBOUND, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), &mut credential, &mut expiry)
            };
            assert_eq!(status, SEC_E_OK, "AcquireCredentialsHandle (inbound)");
            Self { credential, context: None }
        }

        /// The token for the client's, and whether the server is done (`Err` with the status when it refuses).
        pub(crate) fn step(&mut self, token: &[u8]) -> Result<(Vec<u8>, bool), i32> {
            let mut input_buffer = SecBuffer { size: token.len() as u32, kind: SECBUFFER_TOKEN, data: token.as_ptr() as *mut c_void };
            let mut input = SecBufferDesc { version: SECBUFFER_VERSION, count: 1, buffers: &mut input_buffer };
            let mut output_buffer = SecBuffer { size: 0, kind: SECBUFFER_TOKEN, data: ptr::null_mut() };
            let mut output = SecBufferDesc { version: SECBUFFER_VERSION, count: 1, buffers: &mut output_buffer };
            let mut new_context = self.context.unwrap_or_default();
            let (mut attributes, mut expiry) = (0u32, 0i64);
            let status = unsafe {
                AcceptSecurityContext(
                    &mut self.credential,
                    self.context.as_mut().map_or(ptr::null_mut(), |c| c as *mut SecHandle),
                    &mut input,
                    ISC_REQ_CONNECTION | ISC_REQ_ALLOCATE_MEMORY,
                    SECURITY_NETWORK_DREP,
                    &mut new_context,
                    &mut output,
                    &mut attributes,
                    &mut expiry,
                )
            };
            let out = if output_buffer.data.is_null() {
                Vec::new()
            } else {
                let out = unsafe { std::slice::from_raw_parts(output_buffer.data as *const u8, output_buffer.size as usize) }.to_vec();
                unsafe { FreeContextBuffer(output_buffer.data) };
                out
            };
            if !matches!(status, SEC_E_OK | SEC_I_CONTINUE_NEEDED) {
                return Err(status);
            }
            self.context = Some(new_context);
            Ok((out, status == SEC_E_OK))
        }

        /// The name the client signed in with (`SECPKG_ATTR_NAMES`): `DOMAIN\user`, or `MicrosoftAccount\<email>` for
        /// a Windows account signed in with a Microsoft account.
        pub(crate) fn client_name(&mut self) -> String {
            let mut name: *mut u16 = ptr::null_mut();
            let context = self.context.as_mut().expect("signed in");
            let status = unsafe { QueryContextAttributesW(context, 1, (&mut name as *mut *mut u16).cast()) };
            assert_eq!(status, SEC_E_OK, "QueryContextAttributes(NAMES)");
            let s = from_wide(name);
            unsafe { FreeContextBuffer(name.cast()) };
            s
        }

        /// The account the client signed in as, as its SID, from the token the sign-in gives the server. Unlike the
        /// name, it is the same as the logged-on user's whichever way that user signed in to Windows.
        pub(crate) fn client_account(&mut self) -> String {
            let mut token = ptr::null_mut();
            let context = self.context.as_mut().expect("signed in");
            let status = unsafe { QuerySecurityContextToken(context, &mut token) };
            assert_eq!(status, SEC_E_OK, "QuerySecurityContextToken");
            token_account(token)
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            unsafe {
                if let Some(mut context) = self.context.take() {
                    DeleteSecurityContext(&mut context);
                }
                FreeCredentialsHandle(&mut self.credential);
            }
        }
    }

    /// Runs a whole sign-in between a client and a server on this machine: who the server saw (its name and its
    /// account's SID), or its refusal.
    pub(crate) fn sign_in(package: &str, credentials: Option<(&str, &str, &str)>) -> Result<(String, String), String> {
        let mut client = NtAuth::new(package, "HTTP/localhost", credentials)?;
        let mut server = Server::new(package);
        let mut challenge = Vec::new();
        for _ in 0..6 {
            let Some(token) = client.step(&challenge)? else { break };
            match server.step(&token) {
                Ok((_, true)) => return Ok((server.client_name(), server.client_account())),
                Ok((next, false)) => challenge = next,
                Err(status) => return Err(format!("refused (0x{status:08X})")),
            }
        }
        Err("no sign-in".into())
    }

    #[test]
    fn ntlm_signs_in_as_the_logged_on_user_without_credentials() {
        let (name, account) = sign_in("NTLM", None).unwrap();
        assert_eq!(account, logged_on_account(), "{name}");
    }

    #[test]
    fn negotiate_signs_in_as_the_logged_on_user_without_credentials() {
        let (name, account) = sign_in("Negotiate", None).unwrap();
        assert_eq!(account, logged_on_account(), "{name}");
    }

    #[test]
    #[ignore = "probe: prints what SSPI does with an empty explicit identity, as .NET passes for an empty Manual user"]
    fn empty_identity_probe() {
        println!("NTLM empty: {:?}", sign_in("NTLM", Some(("", "", ""))));
        println!("Negotiate empty: {:?}", sign_in("Negotiate", Some(("", "", ""))));
        println!("NTLM wrong: {:?}", sign_in("NTLM", Some(("nobody-here", "", "wrong"))));
    }

    /// A proxy that signs clients in with NTLM or Negotiate on each connection, as `offered` lists them, and
    /// answers with the SID of the account it signed in, or 407 with `Connection: close` when it refuses.
    fn nt_proxy(offered: &'static [&'static str]) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<crate::proxy_relay::tests::Seen>>>) {
        use crate::proxy_relay::tests::{challenge, fake_proxy, ok, Seen};
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD;
        fake_proxy(move |seen: &Seen, server: &mut Option<Server>| {
            let Some((scheme, token)) = seen.authorization().and_then(|a| a.split_once(' ').map(|(s, t)| (s.to_string(), t.to_string()))) else {
                return (challenge(offered, false), false);
            };
            let server = server.get_or_insert_with(|| Server::new(&scheme));
            match server.step(&b64.decode(token).unwrap()) {
                Ok((next, false)) => (challenge(&[&format!("{scheme} {}", b64.encode(next))], false), false),
                Ok((_, true)) => {
                    let body = if seen.head.starts_with("CONNECT") { String::new() } else { server.client_account() };
                    if body.is_empty() { ("HTTP/1.1 200 Connection established\r\n\r\n".into(), true) } else { (ok(&body), false) }
                }
                Err(_) => (challenge(offered, true), true),
            }
        })
    }

    fn logged_on(who: &str) -> bool {
        who == logged_on_account()
    }

    #[test]
    fn a_proxy_signs_in_with_ntlm_as_the_logged_on_user() {
        let (port, seen) = nt_proxy(&["NTLM", "Basic realm=\"rig\""]);
        let job = crate::proxy_relay::tests::job(port, "", "");
        let response = crate::http::send(&job, crate::http::Method::Post, "http://192.0.2.1:9/up", &[], crate::http::Body::Bytes(b"hello".to_vec(), None)).unwrap();
        assert_eq!(response.status, 200, "{}", response.text);
        assert!(logged_on(&response.text), "{}", response.text);
        let seen = seen.lock().unwrap().clone();
        // Without, then the negotiate and authenticate messages, all on one connection, each with the body.
        let schemes: Vec<_> = seen.iter().map(|s| s.authorization().map(|a| a.split(' ').next().unwrap().to_string())).collect();
        assert_eq!(schemes, [None, Some("NTLM".into()), Some("NTLM".into())]);
        assert!(seen.iter().all(|s| s.connection == 0 && s.body == b"hello"));
    }

    #[test]
    fn a_proxy_signs_in_with_negotiate_first_and_for_a_tunnel() {
        let (port, seen) = nt_proxy(&["NTLM", "Negotiate"]);
        let job = crate::proxy_relay::tests::job(port, "", "");
        let _ = crate::http::send(&job, crate::http::Method::Get, "https://upload.example.com/x", &[], crate::http::Body::None);
        let seen = seen.lock().unwrap().clone();
        assert!(seen.len() >= 2 && seen.iter().all(|s| s.head.starts_with("CONNECT upload.example.com:443 ")), "{seen:?}");
        assert!(seen[1..].iter().all(|s| s.authorization().unwrap().starts_with("Negotiate ")), "{seen:?}");
        assert!(seen.iter().all(|s| s.connection == 0), "{seen:?}");
    }

    #[test]
    fn a_proxy_refusing_the_credentials_gives_the_407() {
        let (port, _) = nt_proxy(&["NTLM"]);
        let job = crate::proxy_relay::tests::job(port, "nobody-here", "wrong");
        let response = crate::http::send(&job, crate::http::Method::Get, "http://192.0.2.1:9/x", &[], crate::http::Body::None).unwrap();
        assert_eq!(response.status, 407);
    }
}
