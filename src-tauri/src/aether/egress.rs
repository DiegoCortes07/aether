//! Egress policy for AETHER's `web_fetch` (G-05, G-06): pure, no network. Only GET over https, no
//! credentials, only public addresses (checked after resolving and on every redirect), bounded and
//! opaque-free URLs, no secrets, no cookies. The fetch itself (W-02) must connect to `Checked::addrs`.
use crate::persistence::AuditEntry;
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const MAX_URL_CHARS: usize = 500;
const MAX_REDIRECTS: usize = 3;
const MAX_AUDIT_PATH_CHARS: usize = 80;
const MAX_AUDIT_FIELD_CHARS: usize = 64;
const BASE64_RUN: usize = 32;
const HEX_RUN: usize = 24;

/// Name resolution is injected so the policy stays pure and tests can lie about DNS.
pub trait Resolver {
    fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, String>;
}

/// A URL that passed every rule. There is deliberately no cookie, header or method state here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// Normalized, without fragment.
    pub url: String,
    pub host: String,
    pub path: String,
    /// The checked public addresses the fetch must connect to.
    pub addrs: Vec<IpAddr>,
}

/// Why a request was refused: one variant per rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    Malformed,
    Scheme,
    Credentials,
    Port,
    TooLong,
    Name,
    NumericHost,
    Unresolved,
    Private,
    Opaque,
    Secret,
    Redirects,
}

impl Blocked {
    /// Fixed text; never echoes the input.
    pub fn why(&self) -> &'static str {
        match self {
            Blocked::Malformed => "La dirección no es válida",
            Blocked::Scheme => "Solo se permite https",
            Blocked::Credentials => "La dirección no puede llevar usuario ni contraseña",
            Blocked::Port => "Solo se permite el puerto 443",
            Blocked::TooLong => "La dirección supera los 500 caracteres",
            Blocked::Name => "El nombre pertenece a la red local o interna",
            Blocked::NumericHost => "Un host numérico solo se acepta como IPv4 o IPv6 canónica",
            Blocked::Unresolved => "El nombre no se pudo resolver",
            Blocked::Private => "La dirección es privada o reservada",
            Blocked::Opaque => "La dirección contiene una secuencia opaca larga",
            Blocked::Secret => "La dirección contiene un secreto",
            Blocked::Redirects => "Demasiadas redirecciones",
        }
    }
}

/// The host of a URL once classified: an IP literal or a lowercased DNS name.
enum Host {
    Literal(IpAddr),
    Name(String),
}

impl Host {
    fn text(&self) -> String {
        match self {
            Host::Literal(ip) => ip.to_string(),
            Host::Name(name) => name.clone(),
        }
    }

    fn in_url(&self) -> String {
        match self {
            Host::Literal(IpAddr::V6(ip)) => format!("[{ip}]"),
            other => other.text(),
        }
    }
}

pub fn check_url(url: &str, resolver: &dyn Resolver) -> Result<Checked, Blocked> {
    let (host, target, path) = checked_parts(url)?;
    let addrs = public_addresses(&host, resolver)?;
    Ok(Checked { url: format!("https://{}{target}", host.in_url()), host: host.text(), path, addrs })
}

/// Applies every URL rule except DNS resolution. Use this before proposal approval so
/// malformed or secret-bearing addresses are rejected without a network lookup.
pub(crate) fn validate_url(url: &str) -> Result<(), Blocked> {
    checked_parts(url).map(|_| ())
}

fn checked_parts(url: &str) -> Result<(Host, String, String), Blocked> {
    let (authority, rest) = split_url(url)?;
    let host = parse_authority(authority)?;
    let target = path_and_query(rest);
    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    if crate::assistant::redact(url) != url || secret_in_query(query) {
        return Err(Blocked::Secret);
    }
    if has_opaque_run(path, query) || opaque_host(&host) {
        return Err(Blocked::Opaque);
    }
    let path = path.to_owned();
    Ok((host, target, path))
}

/// `hop` is the number of redirects already followed; the 4th is refused.
pub fn check_redirect(prev: &Checked, location: &str, hop: usize, resolver: &dyn Resolver) -> Result<Checked, Blocked> {
    if hop >= MAX_REDIRECTS {
        return Err(Blocked::Redirects);
    }
    well_formed(location)?;
    check_url(&resolve(prev, location)?, resolver)
}

/// Rule 12 (Malformed): no empty input, backslashes, whitespace or control characters; judged before anything else.
fn well_formed(input: &str) -> Result<(), Blocked> {
    let bad = |c: char| c.is_control() || c.is_whitespace() || c == '\\';
    if input.is_empty() || input.chars().any(bad) { Err(Blocked::Malformed) } else { Ok(()) }
}

/// Rules 1 and 6 (https only, 500 characters): returns the authority and everything after it.
fn split_url(url: &str) -> Result<(&str, &str), Blocked> {
    well_formed(url)?;
    let (scheme, after) = url.split_once("://").ok_or(Blocked::Scheme)?;
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(Blocked::Scheme);
    }
    if url.chars().count() > MAX_URL_CHARS {
        return Err(Blocked::TooLong);
    }
    let (authority, rest) = after.split_at(after.find(['/', '?', '#']).unwrap_or(after.len()));
    if authority.is_empty() { Err(Blocked::Malformed) } else { Ok((authority, rest)) }
}

/// Rules 2, 4 and 5 on the authority: no userinfo, only port 443, a classified host.
fn parse_authority(authority: &str) -> Result<Host, Blocked> {
    if authority.contains('@') {
        return Err(Blocked::Credentials);
    }
    let (host, port, bracketed) = split_port(authority)?;
    if let Some(port) = port {
        check_port(port)?;
    }
    classify_host(host, bracketed)
}

/// Splits `host[:port]` and `[v6][:port]`; anything left over after the brackets is malformed.
fn split_port(authority: &str) -> Result<(&str, Option<&str>, bool), Blocked> {
    if let Some(inner) = authority.strip_prefix('[') {
        let (host, after) = inner.split_once(']').ok_or(Blocked::Malformed)?;
        let port = if after.is_empty() { None } else { Some(after.strip_prefix(':').ok_or(Blocked::Malformed)?) };
        return Ok((host, port, true));
    }
    Ok(match authority.split_once(':') {
        Some((host, port)) => (host, Some(port), false),
        None => (authority, None, false),
    })
}

/// Rule 5: the only explicit port is exactly 443.
fn check_port(port: &str) -> Result<(), Blocked> {
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Blocked::Malformed);
    }
    if port == "443" { Ok(()) } else { Err(Blocked::Port) }
}

/// Rule 4: reserved names are refused, a numeric host must be a canonical dotted quad or a bracketed IPv6.
fn classify_host(raw: &str, bracketed: bool) -> Result<Host, Blocked> {
    if bracketed {
        return raw.parse::<Ipv6Addr>().map(|ip| Host::Literal(IpAddr::V6(ip))).map_err(|_| Blocked::Malformed);
    }
    let lower = raw.to_ascii_lowercase();
    let name = lower.strip_suffix('.').unwrap_or(&lower);
    if !valid_name(name) {
        return Err(Blocked::Malformed);
    }
    let tld = name.rsplit('.').next().unwrap_or_default();
    if matches!(tld, "localhost" | "local" | "internal") {
        return Err(Blocked::Name);
    }
    if !numeric_like(tld) {
        return Ok(Host::Name(name.to_owned()));
    }
    dotted_quad(name).map(|ip| Host::Literal(IpAddr::V4(ip))).ok_or(Blocked::NumericHost)
}

/// Rule 12 (Malformed): ASCII letters, digits and hyphens in non-empty labels of at most 63 bytes.
fn valid_name(name: &str) -> bool {
    let label_ok = |l: &str| {
        (1..=63).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    name.len() <= 253 && name.split('.').all(label_ok)
}

/// Rule 4: decimal or `0x` hexadecimal last label, the shape resolvers read as a number.
fn numeric_like(label: &str) -> bool {
    label.bytes().all(|b| b.is_ascii_digit()) || label.strip_prefix("0x").is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Rule 4: exactly four decimal octets, no leading zeros.
fn dotted_quad(name: &str) -> Option<Ipv4Addr> {
    let octet = |p: &str| {
        let plain = p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()) && (p == "0" || !p.starts_with('0'));
        if plain { p.parse::<u8>().ok() } else { None }
    };
    let [a, b, c, d] = <[&str; 4]>::try_from(name.split('.').collect::<Vec<_>>()).ok()?;
    Some(Ipv4Addr::new(octet(a)?, octet(b)?, octet(c)?, octet(d)?))
}

/// Rule 11: the fragment is dropped and an empty path becomes `/`.
fn path_and_query(rest: &str) -> String {
    let without_fragment = rest.split('#').next().unwrap_or_default();
    if without_fragment.starts_with('/') { without_fragment.to_owned() } else { format!("/{without_fragment}") }
}

/// Rule 3: literals are judged as they are, names are resolved now, and every answer must be public.
fn public_addresses(host: &Host, resolver: &dyn Resolver) -> Result<Vec<IpAddr>, Blocked> {
    let addrs = match host {
        Host::Literal(ip) => vec![*ip],
        Host::Name(name) => resolver.resolve(name).map_err(|_| Blocked::Unresolved)?,
    };
    if addrs.is_empty() {
        return Err(Blocked::Unresolved);
    }
    if addrs.iter().all(is_public) { Ok(addrs) } else { Err(Blocked::Private) }
}

fn is_public(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(*a),
        IpAddr::V6(a) => public_v6(*a),
    }
}

/// Rule 3 (IPv4): loopback, private, link-local (cloud metadata), shared, documentation, benchmarking, multicast and reserved.
fn public_v4(addr: Ipv4Addr) -> bool {
    let [a, b, c, _] = addr.octets();
    let reserved = a == 0 || a == 10 || a == 127 || a >= 224
        || (a == 100 && b & 0xC0 == 64)
        || (a == 169 && b == 254)
        || (a == 172 && b & 0xF0 == 16)
        || (a == 192 && b == 168)
        || (a == 198 && b & 0xFE == 18)
        || matches!((a, b, c), (192, 0, 0) | (192, 0, 2) | (192, 88, 99) | (198, 51, 100) | (203, 0, 113));
    !reserved
}

/// Rule 3 (IPv6): addresses that embed an IPv4 are judged by it; everything else must be global unicast (2000::/3),
/// which already refuses `::`, `::1`, site-local, link-local, unique-local (`fd00:ec2::254`), multicast and local-use NAT64.
fn public_v6(addr: Ipv6Addr) -> bool {
    let s = addr.segments();
    match embedded_v4(s) {
        Some(v4) => public_v4(v4),
        None => s[0] & 0xe000 == 0x2000 && !non_global_v6(s),
    }
}

/// The IPv4 carried by IPv4-mapped (`::ffff:0:0/96`), NAT64 and 6to4 addresses. IPv4-compatible `::a.b.c.d` (deprecated)
/// and IPv4-translated `::ffff:0:0:0/96` carry none we trust: both are outside 2000::/3, so they are refused whatever they embed.
fn embedded_v4(s: [u16; 8]) -> Option<Ipv4Addr> {
    let last32 = Ipv4Addr::from((u32::from(s[6]) << 16) | u32::from(s[7]));
    let mapped = s[..5] == [0; 5] && s[5] == 0xffff;
    let nat64 = s[..2] == [0x64, 0xff9b] && s[2..6] == [0; 4]; // 64:ff9b::/96
    if mapped || nat64 {
        return Some(last32);
    }
    (s[0] == 0x2002).then(|| six_to_four(s)) // 2002::/16
}

/// 6to4 carries the IPv4 in bits 16-47.
fn six_to_four(s: [u16; 8]) -> Ipv4Addr {
    Ipv4Addr::from((u32::from(s[1]) << 16) | u32::from(s[2]))
}

/// Inside 2000::/3 but never public: Teredo and the IETF block 2001::/23, documentation 2001:db8::/32 and 3fff::/20.
fn non_global_v6(s: [u16; 8]) -> bool {
    (s[0] == 0x2001 && (s[1] & 0xfe00 == 0 || s[1] == 0x0db8)) || (s[0] == 0x3fff && s[1] & 0xf000 == 0)
}

/// Rule 8: a query parameter (split on `&`; `redact` itself treats `;` as a delimiter) that it would change is a secret,
/// wherever it sits in the query.
/// `redact` judges a whole token, so a parameter is also judged inside a dummy URL (the way the first one always was,
/// which keeps long ordinary `key=value` pairs such as `utm_campaign=...` out) and as its bare pieces (a bare token).
fn secret_in_query(query: &str) -> bool {
    query.split('&').any(|param| {
        let as_url = format!("https://h/?{param}");
        crate::assistant::redact(&as_url) != as_url || param.split('=').any(|piece| crate::assistant::redact(piece) != piece)
    })
}

/// Rule 7: a base64-looking run of 32 or a hex run of 24 in a path segment, query key or query value.
fn has_opaque_run(path: &str, query: &str) -> bool {
    let pairs = query.split('&').flat_map(|pair| pair.splitn(2, '='));
    path.split('/').chain(pairs).any(opaque_piece)
}

/// Rule 7 on a DNS name: the same test over each label; IP literals have no labels to hide data in.
fn opaque_host(host: &Host) -> bool {
    match host {
        Host::Name(name) => name.split('.').any(opaque_piece),
        Host::Literal(_) => false,
    }
}

fn opaque_piece(piece: &str) -> bool {
    longest_run(piece, |c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')) >= BASE64_RUN
        || longest_run(piece, |c| c.is_ascii_hexdigit()) >= HEX_RUN
}

fn longest_run(text: &str, in_run: fn(char) -> bool) -> usize {
    text.split(|c| !in_run(c)).map(|run| run.chars().count()).max().unwrap_or(0)
}

/// Rule 9: resolves a `Location` against the previous URL (dot segments included) into an absolute URL.
fn resolve(prev: &Checked, location: &str) -> Result<String, Blocked> {
    let head = location.split(['/', '?', '#']).next().unwrap_or_default();
    if head.contains(':') {
        return Ok(location.to_owned());
    }
    if location.starts_with("//") {
        return Ok(format!("https:{location}"));
    }
    let (scheme, after) = prev.url.split_once("://").ok_or(Blocked::Malformed)?;
    let origin = format!("{scheme}://{}", after.split('/').next().unwrap_or_default());
    let current = &prev.url[origin.len()..];
    let merged = if location.starts_with('/') {
        location.to_owned()
    } else if location.starts_with('?') {
        format!("{}{location}", prev.path)
    } else if location.starts_with('#') {
        format!("{current}{location}")
    } else {
        format!("{}/{location}", prev.path.rsplit_once('/').map_or("", |(dir, _)| dir))
    };
    let (path, tail) = merged.split_at(merged.find(['?', '#']).unwrap_or(merged.len()));
    Ok(format!("{origin}{}{tail}", remove_dots(path)))
}

/// Rule 9: `.` and `..` path segments are resolved before the target is judged.
fn remove_dots(path: &str) -> String {
    let segments: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    let mut kept: Vec<&str> = Vec::new();
    for segment in &segments {
        match *segment {
            "." => {}
            ".." => {
                kept.pop();
            }
            other => kept.push(other),
        }
    }
    if segments.last().is_some_and(|s| matches!(*s, "." | "..")) {
        kept.push("");
    }
    format!("/{}", kept.join("/"))
}

fn web_fetch_entry(id: &str, timestamp: u64, status: &str, payload: Value) -> AuditEntry {
    AuditEntry {
        id: id.to_owned(), timestamp, action_kind: "web_fetch".to_owned(), target_session: None,
        payload: payload.to_string(), approved_by_user: false, execution_status: status.to_owned(),
    }
}

/// G-06: an allowed request records host, a path cut to 80 characters (never query or fragment), size, status and turn.
pub fn audit_entry(id: &str, timestamp: u64, checked: &Checked, bytes: u64, status: &str, turn: &str) -> AuditEntry {
    let path: String = checked.path.split(['?', '#']).next().unwrap_or_default().chars().take(MAX_AUDIT_PATH_CHARS).collect();
    let (status, turn) = (audit_field(status), audit_field(turn));
    let payload = json!({ "host": checked.host, "path": path, "bytes": bytes, "status": status, "turn": turn });
    web_fetch_entry(id, timestamp, &status, payload)
}

/// Caller-supplied text is cut to 64 characters before it reaches a row.
fn audit_field(text: &str) -> String {
    text.chars().take(MAX_AUDIT_FIELD_CHARS).collect()
}

/// G-06: a refused request records only the host (or `?`), the fixed reason and the turn.
pub fn audit_blocked(id: &str, timestamp: u64, url: &str, why: &Blocked, turn: &str) -> AuditEntry {
    let payload = json!({ "host": audit_host(url), "reason": why.why(), "turn": audit_field(turn) });
    web_fetch_entry(id, timestamp, "blocked", payload)
}

/// Best-effort host of an unchecked URL: no userinfo, port, path, query or fragment; `?` when it is not plain,
/// including a backslash, a `?`/`#` cutting the authority before an `@`, or a non-numeric port (hidden userinfo).
fn audit_host(url: &str) -> String {
    let full = url.split_once("://").map_or("", |(_, after)| after.split('/').next().unwrap_or_default());
    let authority = full.split(['?', '#']).next().unwrap_or_default();
    if full.contains('\\') || (authority.len() != full.len() && full.contains('@')) {
        return "?".to_owned();
    }
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = match host.strip_prefix('[') {
        Some(inner) => inner.split(']').next().unwrap_or_default(),
        None => match host.split_once(':') {
            Some((_, port)) if !port.bytes().all(|b| b.is_ascii_digit()) => "",
            Some((name, _)) => name,
            None => host,
        },
    };
    let plain = !host.is_empty() && host.len() <= 253 && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'));
    if plain { host.to_ascii_lowercase() } else { "?".to_owned() }
}

#[cfg(test)]
mod tests;
