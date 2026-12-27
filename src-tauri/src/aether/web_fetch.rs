//! Bounded, public HTTPS page reads for the normal Aether web-tool path.
use crate::aether::egress::{self, Resolver};
use crate::web_research::{self, NativeAnswer};
use std::io::{self, Read};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const MAX_BODY_BYTES: u64 = 256 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const FETCH_UNAVAILABLE: &str = "No se pudo leer esa página pública.";
const FETCH_BLOCKED: &str = "La lectura web está desactivada o la dirección no está permitida.";

/// Validates the URL without resolving DNS or making a network request.
pub(crate) fn validate(url: &str) -> Result<(), String> {
    if !enabled() { return Err(FETCH_BLOCKED.into()); }
    egress::validate_url(url).map_err(|blocked| blocked.why().to_owned())?;
    // A page must also be a displayable public citation. Narrow the first release
    // to ordinary paths, never numeric hosts, signed URLs or encoded credentials.
    let rest = url.strip_prefix("https://").ok_or(FETCH_BLOCKED)?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.strip_suffix(":443").unwrap_or(authority);
    if url.contains(['?', '#', '%']) || !web_research::citation_url(&format!("https://{host}/{path}"), "\0") {
        return Err(FETCH_BLOCKED.into());
    }
    Ok(())
}

/// Reads one public HTML or plain-text page, without credentials, cookies, proxies or redirects.
pub(crate) fn fetch(url: &str, stop: &AtomicBool) -> Result<NativeAnswer, String> {
    if !web_research::active(stop) || !enabled() { return Err("cancelled".into()); }
    validate(url)?;
    let resolver = SystemResolver;
    let checked = egress::check_url(url, &resolver).map_err(|blocked| blocked.why().to_owned())?;
    if !web_research::active(stop) { return Err("cancelled".into()); }

    let pinned: Vec<SocketAddr> = checked.addrs.iter().copied().map(|ip| SocketAddr::new(ip, 443)).collect();
    let expected = format!("{}:443", checked.host);
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout(REQUEST_TIMEOUT)
        .timeout_connect(REQUEST_TIMEOUT)
        .timeout_read(REQUEST_TIMEOUT)
        .timeout_write(REQUEST_TIMEOUT)
        .redirects(0)
        .resolver(move |netloc: &str| {
            if netloc == expected { Ok(pinned.clone()) }
            else { Err(io::Error::new(io::ErrorKind::InvalidInput, "unexpected authority")) }
        })
        .build();
    if !web_research::active(stop) || !enabled() { return Err("cancelled".into()); }
    let response = agent.get(&checked.url).set("Accept-Encoding", "identity").call().map_err(|_| FETCH_UNAVAILABLE)?;
    if !(200..300).contains(&response.status()) { return Err(FETCH_UNAVAILABLE.into()); }
    let content_type = response.header("Content-Type").unwrap_or("").to_ascii_lowercase();
    let mime = content_type.split(';').next().unwrap_or("").trim();
    let html = mime == "text/html";
    if !html && mime != "text/plain" { return Err(FETCH_UNAVAILABLE.into()); }

    let mut bytes = Vec::new();
    response.into_reader().take(MAX_BODY_BYTES + 1).read_to_end(&mut bytes).map_err(|_| FETCH_UNAVAILABLE)?;
    if bytes.len() as u64 > MAX_BODY_BYTES { return Err("La página supera el tamaño máximo de lectura.".into()); }
    if !web_research::active(stop) { return Err("cancelled".into()); }
    let raw = String::from_utf8_lossy(&bytes);
    let (title, text) = if html { html_text(&raw) } else { (String::new(), raw.into_owned()) };
    let text = compact(&text, 12_000);
    if text.trim().is_empty() { return Err(FETCH_UNAVAILABLE.into()); }
    web_research::native_evidence(&text, vec![(title, checked.url)], None)
}

fn enabled() -> bool {
    !crate::offline::enabled() && crate::web_research::settings::load().mode != crate::web_research::settings::Mode::Local
}

struct SystemResolver;
impl Resolver for SystemResolver {
    fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        (host, 443).to_socket_addrs().map(|rows| rows.map(|row| row.ip()).collect()).map_err(|_| "unresolved".into())
    }
}

/// Extracts a small amount of visible text without interpreting HTML as markup or following links.
fn html_text(raw: &str) -> (String, String) {
    let lower = raw.to_ascii_lowercase();
    let title = tag_content(raw, &lower, "title").unwrap_or_default();
    let mut visible = String::with_capacity(raw.len().min(32 * 1024));
    let mut pos = 0;
    let mut hidden: Option<&str> = None;
    while pos < raw.len() {
        let tail = &lower[pos..];
        let next = tail.find('<').map(|n| pos + n).unwrap_or(raw.len());
        if hidden.is_none() && next > pos { visible.push_str(&raw[pos..next]); }
        if next == raw.len() { break; }
        let end = match raw[next..].find('>') { Some(n) => next + n + 1, None => break };
        let tag = lower[next..end].trim_start_matches('<').trim_start_matches('/').trim();
        if hidden.is_none() {
            if tag.starts_with("script") { hidden = Some("script"); }
            else if tag.starts_with("style") { hidden = Some("style"); }
        } else if tag.starts_with(hidden.unwrap_or_default()) {
            hidden = None;
        }
        visible.push(' ');
        pos = end;
    }
    (compact(&decode_entities(&title), 160), compact(&decode_entities(&visible), 12_000))
}

fn tag_content(raw: &str, lower: &str, name: &str) -> Option<String> {
    let start = lower.find(&format!("<{name}")).and_then(|at| lower[at..].find('>').map(|end| at + end + 1))?;
    let close = lower[start..].find(&format!("</{name}"))? + start;
    Some(raw[start..close].to_owned())
}

fn decode_entities(raw: &str) -> String {
    raw.replace("&nbsp;", " ").replace("&#160;", " ").replace("&amp;", "&")
        .replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

fn compact(raw: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    let mut count = 0;
    for ch in raw.chars() {
        if ch.is_whitespace() { space = !out.is_empty(); continue; }
        if space { out.push(' '); space = false; }
        if count >= limit { break; }
        if !ch.is_control() { out.push(ch); count += 1; }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proposal_never_needs_dns_and_only_accepts_public_page_paths() {
        assert!(validate("https://fly.io:443/hackmas/").is_ok());
        for url in ["http://fly.io/", "https://localhost/", "https://8.8.8.8/", "https://[::1]/",
            "https://fly.io:81/", "https://fly.io/%61", "https://fly.io/?key=test", "https://a@fly.io/"] {
            assert!(validate(url).is_err(), "{url}");
        }
        assert!(fetch("https://fly.io/", &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn page_text_excludes_scripts_and_styles() {
        let (title, body) = html_text("<title>Hackmas</title><script>bad</script><style>bad</style><p>Fly &amp; Rust</p>");
        assert_eq!(title, "Hackmas");
        assert!(body.contains("Fly & Rust") && !body.contains("bad"));
    }
}
