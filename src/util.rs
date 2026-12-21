//! Small helpers without dependencies: SHA-256 (v1.3 HashUrl ids), base64 (DPAPI blobs),
//! DPAPI secrets (ICS feed URLs, same format as v1.3: "dpapi:" + base64).

pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 { msg.push(0); }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 { w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]); }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 { h[i] = h[i].wrapping_add(v[i]); }
    }
    let mut out = [0u8; 32];
    for i in 0..8 { out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes()); }
    out
}

/// v1.3 HashUrl: first 16 hex digits (upper case) of SHA-256 of the UTF-8 text
pub fn hash16(s: &str) -> String {
    sha256(s.as_bytes()).iter().take(8).map(|b| format!("{b:02X}")).collect()
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn b64_encode(d: &[u8]) -> String {
    let mut o = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 { if k <= c.len() { o.push(B64[(n >> (18 - 6 * k) & 63) as usize] as char); } else { o.push('='); } }
    }
    o
}
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut o = vec![];
    let mut buf = 0u32;
    let mut n = 0;
    for ch in s.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if ch == b'=' { break; }
        let v = B64.iter().position(|&x| x == ch)? as u32;
        buf = buf << 6 | v;
        n += 6;
        if n >= 8 { n -= 8; o.push((buf >> n) as u8); buf &= (1 << n) - 1; }
    }
    Some(o)
}

/// v1.3 WindowsDpapiSecretProtector entropy (to read its feed URLs) and ours (to store them)
pub const V13_ENTROPY: &str = "FlashCal.IcsFeedSecret.v1";
pub const OWN_ENTROPY: &str = "FlashCal2.IcsFeedSecret.v2";
const PREFIX: &str = "dpapi:";

pub fn protect(plain: &str) -> Option<String> { protect_with(plain, OWN_ENTROPY) }

/// DPAPI (current user) with an explicit entropy; tests use v1.3's to build its files
pub fn protect_with(plain: &str, entropy: &str) -> Option<String> {
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData};
    let p = plain.trim();
    if p.is_empty() { return None; }
    let mut inb = CRYPT_INTEGER_BLOB { cbData: p.len() as u32, pbData: p.as_ptr() as *mut u8 };
    let mut ent = CRYPT_INTEGER_BLOB { cbData: entropy.len() as u32, pbData: entropy.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(&mut inb, None, Some(&mut ent), None, None, 0x1 /* CRYPTPROTECT_UI_FORBIDDEN */, &mut out).ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(out.pbData as *mut _)));
        Some(format!("{PREFIX}{}", b64_encode(&v)))
    }
}

/// "dpapi:..." with the given entropy, or a plain value (v1.3 legacy `url` field)
pub fn unprotect(v: &str, entropy: &str) -> Option<String> {
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptUnprotectData};
    let t = v.trim();
    if t.is_empty() { return None; }
    let Some(b) = t.strip_prefix(PREFIX) else { return Some(t.to_string()) };
    let mut raw = b64_decode(b)?;
    let mut inb = CRYPT_INTEGER_BLOB { cbData: raw.len() as u32, pbData: raw.as_mut_ptr() };
    let mut ent = CRYPT_INTEGER_BLOB { cbData: entropy.len() as u32, pbData: entropy.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(&mut inb, None, Some(&mut ent), None, None, 0x1 /* CRYPTPROTECT_UI_FORBIDDEN */, &mut out).ok()?;
        let s = String::from_utf8(std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec()).ok();
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(out.pbData as *mut _)));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sha_and_b64() {
        assert_eq!(sha256(b"abc").iter().map(|b| format!("{b:02x}")).collect::<String>(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256(b"").iter().map(|b| format!("{b:02x}")).collect::<String>(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hash16("abc"), "BA7816BF8F01CFEA");
        for s in ["", "a", "ab", "abc", "abcd", "hello world!"] { assert_eq!(b64_decode(&b64_encode(s.as_bytes())).unwrap(), s.as_bytes()); }
        assert_eq!(b64_encode(b"hello"), "aGVsbG8=");
    }
    #[test]
    fn dpapi_round_trip_and_entropy_isolation() {
        let p = protect("https://example.com/cal.ics").unwrap();
        assert!(p.starts_with("dpapi:") && !p.contains("example"));
        assert_eq!(unprotect(&p, OWN_ENTROPY).as_deref(), Some("https://example.com/cal.ics"));
        assert_eq!(unprotect(&p, V13_ENTROPY), None, "another app's entropy cannot read it");
        assert_eq!(unprotect("https://plain.example/x.ics", V13_ENTROPY).as_deref(), Some("https://plain.example/x.ics"));
    }
}

/// A COM apartment held for a scope: initialised on creation, uninitialised on drop when the
/// call succeeded (S_OK and S_FALSE both count, as CoInitializeEx asks). Declare it before the
/// COM objects it serves so it drops after them.
pub struct Com(bool);
impl Com {
    pub fn sta() -> Com { Com::init(windows::Win32::System::Com::COINIT_APARTMENTTHREADED) }
    pub fn mta() -> Com { Com::init(windows::Win32::System::Com::COINIT_MULTITHREADED) }
    fn init(mode: windows::Win32::System::Com::COINIT) -> Com { Com(unsafe { windows::Win32::System::Com::CoInitializeEx(None, mode) }.is_ok()) }
}
impl Drop for Com {
    fn drop(&mut self) { if self.0 { unsafe { windows::Win32::System::Com::CoUninitialize() } } }
}
