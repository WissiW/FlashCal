//! "Check for updates", port of v1.3 UpdateChecker: GitHub releases/latest, semantic version
//! compare, release link kept only if it is under the project's releases page.

use crate::net::Http;

pub const API: &str = "https://api.github.com/repos/WissiW/FlashCal/releases/latest";
pub const ALLOWED_PREFIX: &str = "https://github.com/WissiW/FlashCal/releases/";

#[derive(Debug, Clone, PartialEq)]
pub struct Update { pub latest: String, pub url: Option<String>, pub newer: bool }

fn norm(v: &str) -> String {
    let t = v.trim();
    let t = t.strip_prefix(['v', 'V']).unwrap_or(t);
    t.split('-').next().unwrap_or(t).to_string()
}
fn parse(v: &str) -> Option<(u64, u64, u64)> {
    let n = norm(v);
    let p: Vec<&str> = n.split('.').collect();
    if p.is_empty() || p.len() > 4 || p[0].is_empty() { return None; }
    let g = |i: usize| -> Option<u64> { match p.get(i) { Some(x) => x.parse().ok(), None => Some(0) } };
    if p.len() < 2 { return None; } // .NET Version.TryParse needs major.minor
    Some((g(0)?, g(1)?, g(2)?))
}
pub fn is_newer(current: &str, candidate: &str) -> bool {
    match (parse(current), parse(candidate)) { (Some(a), Some(b)) => b > a, _ => false }
}
pub fn sanitize_release_url(raw: &str) -> Option<String> {
    let u = crate::ics::parse_url(raw)?;
    if u.scheme != "https" { return None; }
    let abs = u.absolute();
    // a prefix match is not enough: "releases/../../x" resolves outside the project
    let pq = u.path_query.to_ascii_lowercase();
    if pq.contains("/../") || pq.contains("/./") || pq.ends_with("/..") || pq.contains("%2e") || pq.contains('\\') { return None; }
    if abs.to_ascii_lowercase().starts_with(&ALLOWED_PREFIX.to_ascii_lowercase()) { Some(abs) } else { None }
}

pub fn check(h: &mut dyn Http, current: &str) -> Result<Update, String> {
    let r = h.get(API, &[("Accept", "application/vnd.github+json".into()), ("X-GitHub-Api-Version", "2022-11-28".into())], 1024 * 1024)?;
    if !(200..300).contains(&r.status) { return Err(format!("http:{}", r.status)); }
    let v: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| "bad-json".to_string())?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("");
    let latest = norm(tag);
    if latest.is_empty() || parse(&latest).is_none() { return Err("bad-json".into()); }
    let url = v.get("html_url").and_then(|t| t.as_str()).and_then(sanitize_release_url);
    Ok(Update { newer: is_newer(current, &latest), latest, url })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Resp;
    #[test]
    fn versions_and_allowlist_like_v13() {
        assert!(is_newer("2.0.0", "v2.0.1") && is_newer("2.0.0", "2.1") && !is_newer("2.0.0", "2.0.0") && !is_newer("2.0.0", "v1.3.0") && !is_newer("2.0.0", "garbage"));
        assert!(is_newer("1.3.0", "v2.0.0-beta.1"));
        assert_eq!(sanitize_release_url("https://github.com/WissiW/FlashCal/releases/tag/v2.0.0").as_deref(), Some("https://github.com/WissiW/FlashCal/releases/tag/v2.0.0"));
        assert_eq!(sanitize_release_url("https://github.com/evil/FlashCal/releases/tag/v9"), None);
        assert_eq!(sanitize_release_url("http://github.com/WissiW/FlashCal/releases/tag/v2"), None);
        assert_eq!(sanitize_release_url("https://github.com.evil.example/WissiW/FlashCal/releases/"), None);
        assert_eq!(sanitize_release_url("https://github.com/WissiW/FlashCal/releases/../../../x/y"), None, "dot segments leave the project");
        assert_eq!(sanitize_release_url("https://github.com/WissiW/FlashCal/releases/%2e%2e/%2e%2e/x"), None);
    }
    struct F(Resp);
    impl Http for F { fn get(&mut self, u: &str, _: &[(&str, String)], _: usize) -> Result<Resp, String> { assert_eq!(u, API); Ok(self.0.clone()) } }
    #[test]
    fn reads_github_answer() {
        let body = br#"{"tag_name":"v2.1.0","html_url":"https://github.com/WissiW/FlashCal/releases/tag/v2.1.0"}"#.to_vec();
        let u = check(&mut F(Resp { status: 200, body, ..Default::default() }), "2.0.0").unwrap();
        assert_eq!(u, Update { latest: "2.1.0".into(), url: Some("https://github.com/WissiW/FlashCal/releases/tag/v2.1.0".into()), newer: true });
        assert_eq!(check(&mut F(Resp { status: 403, ..Default::default() }), "2.0.0"), Err("http:403".into()));
    }
}
