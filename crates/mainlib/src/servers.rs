//! Other servers. `servers.yaml` says which ones this server shows, and `shared.yaml` which ones may
//! look at this server. `mainlib server` changes both files.
//!
//! A key is only shown once. The server that gave it keeps a hash. It also says which
//! certificate that server has, so nobody in between can pretend to be it.

use std::{
    fs, io,
    net::{IpAddr, SocketAddr},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

use rules::servers::is_server_name;
use serde::{Deserialize, de::DeserializeOwned};

use crate::{agents::hash, cert, config::from_yaml, defaults, link, sessions::random_hex};

/// A server that this one shows.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Linked {
    pub name: String,
    /// Where its dashboard answers, such as `100.64.0.7:8443`.
    pub address: String,
    pub key: String,
}

/// A server that may look at this one.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Shared {
    pub name: String,
    /// The person here whose view it gets. The link ends when they may no longer sign in.
    pub user: String,
    /// The hash of its key.
    pub hash: String,
}

/// An entry of one of the two files.
trait Entry: DeserializeOwned + PartialEq {
    /// The name of the list in the file.
    const LIST: &str;
    fn name(&self) -> &str;
    fn check(&self) -> Result<(), String>;
}

impl Entry for Linked {
    const LIST: &str = "servers";

    fn name(&self) -> &str {
        &self.name
    }

    fn check(&self) -> Result<(), String> {
        if split_address(&self.address).is_none() {
            return Err(format!(
                "{}: address: use a name or address and a port, such as nas:8443",
                self.name
            ));
        }
        if Key::read(&self.key).is_none() {
            return Err(format!(
                "{}: key: this is not a key from mainlib server share",
                self.name
            ));
        }
        Ok(())
    }
}

impl Entry for Shared {
    const LIST: &str = "shared";

    fn name(&self) -> &str {
        &self.name
    }

    fn check(&self) -> Result<(), String> {
        if !rules::is_user_name(&self.user) {
            return Err(format!(
                "{}: {:?} is not a Linux user name",
                self.name, self.user
            ));
        }
        if !is_hex(&self.hash, 64) {
            return Err(format!("{}: hash: this is not a hash", self.name));
        }
        Ok(())
    }
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The parts of a key: which certificate the server has, and the secret.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key<'a> {
    pub certificate: &'a str,
    pub secret: &'a str,
}

const KEY_START: &str = "mlv_";

impl<'a> Key<'a> {
    pub fn read(text: &'a str) -> Option<Self> {
        let (certificate, secret) = text.strip_prefix(KEY_START)?.split_at_checked(64)?;
        (is_hex(certificate, 64) && is_hex(secret, 32)).then_some(Self {
            certificate,
            secret,
        })
    }
}

/// `nas:8443` or `[fd7a::1]:8443` as the name and the port. The name goes into a request, so only
/// what can be a name or an address is taken.
pub fn split_address(address: &str) -> Option<(&str, u16)> {
    let (host, port) = address.rsplit_once(':')?;
    let port = port.parse().ok().filter(|port| *port > 0)?;
    let inside = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    let good = match inside {
        Some(inside) => inside.parse::<std::net::Ipv6Addr>().is_ok(),
        None => {
            let fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
            !host.is_empty() && host.len() <= 253 && host.chars().all(fine)
        }
    };
    good.then_some((inside.unwrap_or(host), port))
}

/// Reads one of the files. `T` says which.
fn parse<T: Entry>(text: &str) -> Result<Vec<T>, String> {
    let mut file: serde_json::Map<String, serde_json::Value> = from_yaml(text)?;
    if file.remove("version") != Some(1.into()) {
        return Err("version: use 1".into());
    }
    let list = file.remove(T::LIST).unwrap_or_default();
    if let Some(other) = file.keys().next() {
        return Err(format!("\"{other}\" does not belong here"));
    }
    let entries: Option<Vec<T>> =
        serde_json::from_value(list).map_err(|error| format!("{}: {error}", T::LIST))?;
    let entries = entries.unwrap_or_default();
    if entries.len() > defaults::MOST_SERVERS {
        return Err(format!(
            "{}: there can be at most {}",
            T::LIST,
            defaults::MOST_SERVERS
        ));
    }
    for (i, entry) in entries.iter().enumerate() {
        let name = entry.name();
        if !is_server_name(name) {
            return Err(format!(
                "name: {name:?} is not a name; use small letters, digits and dashes, at most {}",
                rules::servers::MAX_SERVER_NAME
            ));
        }
        if entries[..i].iter().any(|other| other.name() == name) {
            return Err(format!("there are two servers with the name {name}"));
        }
        entry.check()?;
    }
    Ok(entries)
}

pub fn parse_linked(text: &str) -> Result<Vec<Linked>, String> {
    parse(text)
}

pub fn parse_shared(text: &str) -> Result<Vec<Shared>, String> {
    parse(text)
}

const LINKED_HEAD: &str = "\
# Servers whose readings this dashboard shows beside its own.
# Add one with the line that this command prints on the other server:
#   sudo mainlib server share NAME
# The keys in this file only let someone look, but keep them to yourself.
version: 1
servers:
";

const SHARED_HEAD: &str = "\
# Servers that may look at this one, each with its own key. They can change nothing here.
# Add one with: sudo mainlib server share NAME
#
#   user   the person here whose view it gets
#   hash   of its key, which is only shown once
version: 1
shared:
";

/// One of the two files.
pub struct File {
    pub path: PathBuf,
    head: &'static str,
}

impl File {
    pub fn linked(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            head: LINKED_HEAD,
        }
    }

    pub fn shared(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            head: SHARED_HEAD,
        }
    }

    fn wrong(&self, error: &dyn std::fmt::Display) -> String {
        format!("{}: {error}", self.path.display())
    }

    fn read(&self) -> Result<String, String> {
        match fs::read_to_string(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(self.head.into()),
            other => other.map_err(|error| self.wrong(&error)),
        }
    }

    fn all<T: Entry>(&self) -> Result<Vec<T>, String> {
        parse(&self.read()?).map_err(|error| self.wrong(&error))
    }

    /// Writes the file so that only root and the web service can read it.
    fn write(&self, text: &str) -> Result<(), String> {
        let new = self.path.with_extension("new");
        let write = || -> io::Result<()> {
            let _ = fs::remove_file(&new);
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&new)?;
            io::Write::write_all(&mut file, text.as_bytes())?;
            // Without that group, such as in a test, it stays with whoever wrote it.
            if let Ok(Some(group)) = nix::unistd::Group::from_name(defaults::SERVICE_NAME) {
                nix::unistd::fchown(&file, None, Some(group.gid))?;
            }
            file.set_permissions(fs::Permissions::from_mode(0o640))?;
            fs::rename(&new, &self.path)
        };
        write().map_err(|error| self.wrong(&error))
    }

    /// Puts an entry at the end, in place of one with the same name. Comments stay.
    fn put<T: Entry>(&self, name: &str, lines: &[(&str, &str)]) -> Result<(), String> {
        let old = self.read()?;
        let before: Vec<T> = parse(&old).map_err(|error| self.wrong(&error))?;
        let mut text =
            without(&old, name).replace(&format!("{}: []", T::LIST), &format!("{}:", T::LIST));
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("  - name: {name}\n"));
        for (key, value) in lines {
            text.push_str(&format!("    {key}: {value}\n"));
        }
        let after: Vec<T> = parse(&text).map_err(|error| self.wrong(&error))?;
        let others = |list: &[T]| list.iter().filter(|one| one.name() != name).count();
        if others(&after) != others(&before) || after.len() != others(&before) + 1 {
            return Err(self.by_hand(T::LIST));
        }
        self.write(&text)
    }

    /// Takes an entry away. False if there is none with this name.
    fn remove<T: Entry>(&self, name: &str) -> Result<bool, String> {
        let old = self.read()?;
        let before: Vec<T> = parse(&old).map_err(|error| self.wrong(&error))?;
        if !before.iter().any(|one| one.name() == name) {
            return Ok(false);
        }
        let text = without(&old, name);
        let after: Vec<T> = parse(&text).map_err(|error| self.wrong(&error))?;
        let kept: Vec<_> = before.iter().filter(|one| one.name() != name).collect();
        if after.iter().collect::<Vec<_>>() != kept {
            return Err(self.by_hand(T::LIST));
        }
        self.write(&text)?;
        Ok(true)
    }

    fn by_hand(&self, list: &str) -> String {
        format!(
            "{} is written in another way than usual. Change the list {list} there yourself",
            self.path.display()
        )
    }
}

/// The text without the entry of this name, as this program writes entries.
fn without(text: &str, name: &str) -> String {
    let start = format!("  - name: {name}");
    let mut inside = false;
    let mut kept = String::new();
    for line in text.split_inclusive('\n') {
        // An entry ends with the next one, or with anything that is not further to the right.
        inside = line.trim_end() == start || (inside && line.starts_with("    "));
        if !inside {
            kept.push_str(line);
        }
    }
    kept
}

/// Whether this is an address that Tailscale gives.
fn is_tailscale(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64,
        IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// The addresses where another server can find this one, the most useful first.
fn addresses(listen: &[SocketAddr], here: &[IpAddr]) -> Vec<SocketAddr> {
    let mut found: Vec<SocketAddr> = Vec::new();
    for open in listen {
        let every = open.ip().is_unspecified();
        let fits = |ip: &&IpAddr| ip.is_ipv4() || open.ip().is_ipv6();
        let ips: Vec<_> = if every {
            here.iter().filter(fits).copied().collect()
        } else {
            vec![open.ip()]
        };
        let link_local = |ip: &IpAddr| match ip {
            IpAddr::V4(ip) => ip.is_link_local(),
            IpAddr::V6(ip) => ip.is_unicast_link_local(),
        };
        for ip in ips {
            let address = SocketAddr::new(ip, open.port());
            if !ip.is_loopback() && !link_local(&ip) && !found.contains(&address) {
                found.push(address);
            }
        }
    }
    found.sort_by_key(|address| (!is_tailscale(&address.ip()), address.is_ipv6()));
    found
}

/// The addresses of this server on its networks.
fn interfaces() -> Vec<IpAddr> {
    let list = nix::ifaddrs::getifaddrs().into_iter().flatten();
    list.filter_map(|one| {
        let address = one.address?;
        let v4 = address.as_sockaddr_in().map(|a| IpAddr::V4(a.ip()));
        v4.or_else(|| address.as_sockaddr_in6().map(|a| IpAddr::V6(a.ip())))
    })
    .collect()
}

/// A name for this server that the other one can use for it.
fn own_name(hostname: &str) -> String {
    let first = hostname.split('.').next().unwrap_or_default();
    let name: String = first
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(rules::servers::MAX_SERVER_NAME)
        .collect();
    let name = name.trim_matches('-').to_string();
    if is_server_name(&name) {
        name
    } else {
        "server".into()
    }
}

/// What `mainlib server` needs to know about this server.
pub struct Here<'a> {
    pub linked: File,
    pub shared: File,
    pub tls: &'a Path,
    pub hostname: String,
    pub config: crate::config::Config,
    /// Whose view a server gets, and where it can find this one, if that was said.
    pub user: Option<String>,
    pub address: Option<String>,
}

pub const HELP: &str = "\
Shows another server on this dashboard, when both are on the same network or VPN.

On the server to look at:
  sudo mainlib server share NAME      let the server NAME look here; prints the line to use there
       [--user PERSON]                whose view it gets; without it, yours
       [--address ADDRESS:PORT]       where it finds this server
  sudo mainlib server unshare NAME    end that

On the server whose dashboard you open:
  sudo mainlib server add NAME ADDRESS KEY
  sudo mainlib server remove NAME

On both:
  sudo mainlib server list";

/// `mainlib server …`, for root in a terminal. Gives what to print.
pub fn tool(
    here: &Here,
    words: &[String],
    is_user: impl Fn(&str) -> bool,
) -> Result<String, String> {
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let named = |name: &str| {
        if is_server_name(name) {
            return Ok(());
        }
        Err(format!(
            "{name:?} cannot be the name of a server; use small letters, digits and dashes"
        ))
    };
    match words[..] {
        ["share", name] => {
            named(name)?;
            share(here, name, is_user)
        }
        ["unshare", name] => {
            named(name)?;
            if here.shared.remove::<Shared>(name)? {
                return Ok(format!("{name} can no longer look at this server."));
            }
            Err(format!("{name} does not look at this server"))
        }
        ["add", name, address, key] => {
            named(name)?;
            let server = Linked {
                name: name.into(),
                address: address.into(),
                key: key.into(),
            };
            server.check()?;
            let about = link::about(&server).map_err(|error| {
                format!(
                    "{error}\n{name} was not added. Run the same line again once that is solved."
                )
            })?;
            here.linked
                .put::<Linked>(name, &[("address", &quoted(address)), ("key", key)])?;
            let host = about["system"]["hostname"].as_str().unwrap_or(name);
            Ok(format!(
                "{name} is linked. It answered as {host}, and appears on the dashboard within a few seconds."
            ))
        }
        ["remove", name] => {
            named(name)?;
            if here.linked.remove::<Linked>(name)? {
                return Ok(format!(
                    "{name} is no longer shown here. To end its key too, run on {name}:\n  \
                     sudo mainlib server unshare {}",
                    own_name(&here.hostname)
                ));
            }
            Err(format!("there is no linked server called {name}"))
        }
        ["list"] => list(here),
        _ => Ok(HELP.into()),
    }
}

/// An address with brackets would be a list in YAML.
fn quoted(text: &str) -> String {
    format!("\"{text}\"")
}

fn share(here: &Here, name: &str, is_user: impl Fn(&str) -> bool) -> Result<String, String> {
    let user = here.user.as_deref();
    let user = user.ok_or("say whose view it gets: --user PERSON")?;
    if !is_user(user) {
        return Err(format!("there is no Linux user called {user}"));
    }
    if !rules::may_sign_in(&here.config.allowed_users, user) {
        return Err(format!(
            "{user} may not sign in here. Choose someone who may with --user, or run: sudo mainlib set"
        ));
    }
    let found = addresses(&here.config.listen, &interfaces());
    let address = match (&here.address, found.first()) {
        (Some(address), _) => address.clone(),
        (None, Some(address)) => address.to_string(),
        (None, None) => {
            return Err(
                "this dashboard is only open on the server itself. Add its address on your network or VPN under listen in /etc/mainlib/config.yaml, then try again"
                    .into(),
            );
        }
    };
    if split_address(&address).is_none() {
        return Err(format!("{address:?} is not an address and a port"));
    }
    if !rules::host_is_ours(&address, &here.hostname, &here.config.names) {
        return Err(format!(
            "this dashboard does not answer to {address}. Add the name under names in /etc/mainlib/config.yaml, or use an IP address"
        ));
    }
    let certificate = cert::print(here.tls)?;
    let secret = random_hex(16);
    here.shared
        .put::<Shared>(name, &[("user", user), ("hash", &hash(&secret))])?;
    let others: Vec<_> = found
        .iter()
        .map(SocketAddr::to_string)
        .filter(|other| *other != address)
        .collect();
    let more = if others.is_empty() || here.address.is_some() {
        String::new()
    } else {
        format!(
            "\n\nIf {name} cannot reach {address}, this server is also at {}.",
            others.join(" and ")
        )
    };
    Ok(format!(
        "Run this on {name}. The key is shown only this once:\n\n  \
         sudo mainlib server add {} {address} {KEY_START}{certificate}{secret}\n\n\
         It lets {name} see what {user} sees here, and change nothing. An earlier key of {name} no longer works.{more}",
        own_name(&here.hostname)
    ))
}

fn list(here: &Here) -> Result<String, String> {
    let linked: Vec<Linked> = here.linked.all()?;
    let shared: Vec<Shared> = here.shared.all()?;
    let mut lines = Vec::new();
    for server in &linked {
        let how = match link::about(server) {
            Ok(_) => "answers".to_string(),
            Err(error) => error.to_string(),
        };
        lines.push(format!(
            "{} at {} is shown here: {how}",
            server.name, server.address
        ));
    }
    for one in &shared {
        lines.push(format!("{} may see what {} sees here", one.name, one.user));
    }
    if lines.is_empty() {
        return Ok(format!("No other server is linked.\n\n{HELP}"));
    }
    Ok(lines.join("\n"))
}
