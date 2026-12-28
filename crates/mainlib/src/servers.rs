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
    /// The person here whose agents and workflows it may use. Without one, it only looks.
    #[serde(default)]
    pub agents: Option<String>,
    /// Whether it may also answer when one of those agents asks to do something once.
    #[serde(default)]
    pub allow_once: bool,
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
        match &self.agents {
            Some(person) if !rules::is_user_name(person) => Err(format!(
                "{}: agents: {person:?} is not a Linux user name",
                self.name
            )),
            None if self.allow_once => Err(format!(
                "{}: allow_once: this needs agents, with the person whose agents they are",
                self.name
            )),
            _ => Ok(()),
        }?;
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
                "name: {name:?} is not a name; use small letters, digits and dashes, a letter first, at most {}",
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
# Keep the keys in this file to yourself. Some also let their holder use someone's agents and
# workflows on that server, which is nearly all that person can do there.
version: 1
servers:
";

const SHARED_HEAD: &str = "\
# Servers that may look at this one, each with its own key. They can change nothing here,
# unless agents is set.
# Add one with: sudo mainlib server share NAME
#
#   user   the person here whose view it gets
#   hash   of its key, which is only shown once
#   agents      the person here whose agents and workflows it may use
#   allow_once  true: it may also allow what those agents ask, one thing at a time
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
    /// Whose agents and workflows a server may use, and whether it may allow what they ask.
    pub agents: Option<String>,
    pub allow_once: bool,
}

pub const HELP: &str = "\
Shows another server on this dashboard, when both are on the same network or VPN.

On the server to look at:
  sudo mainlib server share NAME      let the server NAME look here; prints the line to use there
       [--user PERSON]                whose view it gets; without it, yours
       [--address ADDRESS:PORT]       where it finds this server
       [--agents PERSON]              also let it use the agents and workflows of PERSON here
       [--allow-once]                 and allow what those agents ask, one thing at a time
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
            "{name:?} cannot be the name of a server; use small letters, digits and dashes, a letter first"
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
    if let Some(person) = here.agents.as_deref() {
        if !is_user(person) {
            return Err(format!("there is no Linux user called {person}"));
        }
        if !rules::may_sign_in(&here.config.allowed_users, person) {
            return Err(format!(
                "{person} may not sign in here, so nobody can use their agents"
            ));
        }
    } else if here.allow_once {
        return Err("--allow-once needs --agents PERSON".into());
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
    let hash = hash(&secret);
    let mut lines = vec![("user", user), ("hash", &*hash)];
    if let Some(person) = here.agents.as_deref() {
        lines.push(("agents", person));
    }
    if here.allow_once {
        lines.push(("allow_once", "true"));
    }
    here.shared.put::<Shared>(name, &lines)?;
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
         {} An earlier key of {name} no longer works.{more}",
        own_name(&here.hostname),
        may_do(name, user, here.agents.as_deref(), here.allow_once)
    ))
}

/// What a key lets another server do, in words.
fn may_do(name: &str, user: &str, agents: Option<&str>, allow_once: bool) -> String {
    let looks = format!("It lets {name} see what {user} sees here");
    match agents {
        None => format!("{looks}, and change nothing."),
        Some(person) => format!(
            "{looks}, and use the agents and workflows of {person} here. They work with the rights of {person}. \
             {name} {} allow what those agents ask.",
            if allow_once { "can also" } else { "cannot" }
        ),
    }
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
        let more = match &one.agents {
            Some(person) if one.allow_once => {
                format!(", use the agents of {person}, and allow what they ask")
            }
            Some(person) => format!(" and use the agents of {person}"),
            None => String::new(),
        };
        lines.push(format!(
            "{} may see what {} sees here{more}",
            one.name, one.user
        ));
    }
    if lines.is_empty() {
        return Ok(format!("No other server is linked.\n\n{HELP}"));
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, testing::temp_dir};

    fn key() -> String {
        format!("mlv_{}{}", "a".repeat(64), "b".repeat(32))
    }

    #[test]
    fn a_key_has_two_parts() {
        let key = key();
        let read = Key::read(&key).unwrap();
        assert_eq!(read.certificate, "a".repeat(64));
        assert_eq!(read.secret, "b".repeat(32));
        for bad in [
            "",
            &key[1..],
            &key[..99],
            &format!("{key}b"),
            &key.replace('a', "A"),
            &key.replace('b', "g"),
            &key.replace('b', "é"),
        ] {
            assert!(Key::read(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn addresses_have_a_name_and_a_port() {
        assert_eq!(split_address("nas:8443"), Some(("nas", 8443)));
        assert_eq!(split_address("my_nas.lan-1:1"), Some(("my_nas.lan-1", 1)));
        assert_eq!(split_address("[fd7a::1]:8443"), Some(("fd7a::1", 8443)));
        for bad in [
            "nas",
            "nas:",
            "nas:0",
            "nas:70000",
            ":8443",
            "fd7a::1:8443",
            "[nas]:8443",
            "https://nas:8443",
            "nas\r\nX: y:8443",
            "a b:1",
            &format!("{}:1", "a".repeat(254)),
        ] {
            assert_eq!(split_address(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn mistakes_in_the_files_are_named() {
        let key = key();
        let good = format!("{{name: nas, address: 'nas:1', key: {key}}}");
        let linked = |list: &str| parse_linked(&format!("version: 1\nservers: [{list}]\n"));
        assert_eq!(linked(&good).unwrap()[0].address, "nas:1");
        assert_eq!(parse_linked("version: 1\nservers:\n"), Ok(vec![]));
        assert_eq!(parse_linked("version: 1\n"), Ok(vec![]));
        let nine: Vec<_> = (0..9)
            .map(|i| good.replace("nas,", &format!("nas{i},")))
            .collect();
        assert_eq!(linked(&nine[..8].join(", ")).unwrap().len(), 8);
        for (list, words) in [
            (nine.join(", "), "at most 8"),
            (format!("{good}, {good}"), "two servers"),
            (good.replace("nas,", "Nas,"), "is not a name"),
            (good.replace("nas:1", "nas"), "address:"),
            (good.replace("mlv_", "mainlib_"), "key:"),
            (good.replace("key", "keys"), "keys"),
        ] {
            let mistake = linked(&list).unwrap_err();
            assert!(mistake.contains(words), "{mistake}");
        }
        assert!(
            parse_linked("servers: []\n")
                .unwrap_err()
                .contains("version")
        );
        let other = parse_linked("version: 1\nshared: []\n").unwrap_err();
        assert!(other.contains("shared"), "{other}");

        let hash = "c".repeat(64);
        let shared = |user: &str, hash: &str| {
            let one = format!("{{name: box, user: '{user}', hash: {hash}}}");
            parse_shared(&format!("version: 1\nshared: [{one}]\n"))
        };
        assert_eq!(shared("alex", &hash).unwrap()[0].user, "alex");
        assert!(shared("a b", &hash).unwrap_err().contains("user name"));
        assert!(shared("alex", "cc").unwrap_err().contains("hash"));
        let with = |more: &str| shared("alex", &format!("{hash}, {more}"));
        let one = with("agents: sam, allow_once: true").unwrap().remove(0);
        assert_eq!((one.agents.as_deref(), one.allow_once), (Some("sam"), true));
        let one = shared("alex", &hash).unwrap().remove(0);
        assert_eq!((one.agents, one.allow_once), (None, false));
        assert!(with("agents: a b").unwrap_err().contains("agents:"));
        assert!(with("allow_once: true").unwrap_err().contains("allow_once"));
    }

    #[test]
    fn changing_a_file_keeps_the_rest_of_it() {
        let path = temp_dir().join("servers.yaml");
        let file = File::linked(&path);
        let key = key();
        let put = |name: &str, address: &str| {
            file.put::<Linked>(name, &[("address", &quoted(address)), ("key", &key)])
        };
        let names = || -> Vec<_> {
            let all = file.all::<Linked>().unwrap();
            all.into_iter().map(|one| one.name).collect()
        };
        assert_eq!(file.remove::<Linked>("nas"), Ok(false));
        assert!(!path.exists());
        put("nas", "nas:1").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
        let text = fs::read_to_string(&path).unwrap() + "  # the big one\n";
        fs::write(&path, text).unwrap();
        put("tower", "[fd7a::1]:2").unwrap();
        put("nas", "nas:3").unwrap();
        assert_eq!(names(), ["tower", "nas"]);
        assert_eq!(file.all::<Linked>().unwrap()[1].address, "nas:3");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(LINKED_HEAD) && text.contains("# the big one"));
        assert_eq!(file.remove::<Linked>("nas"), Ok(true));
        assert_eq!(names(), ["tower"]);
        assert_eq!(file.remove::<Linked>("tower"), Ok(true));
        assert!(names().is_empty());
        fs::write(&path, "version: 1\nservers: []\n").unwrap();
        put("nas", "nas:1").unwrap();
        assert_eq!(names(), ["nas"]);

        // One that cannot be read is not taken for an empty one.
        let folder = File::linked(temp_dir());
        let error = folder.remove::<Linked>("nas").unwrap_err();
        assert!(error.contains("mainlib-test-"), "{error}");

        // Written by hand in another way, it is left alone.
        let other = format!("version: 1\nservers: [{{name: nas, address: 'nas:1', key: {key}}}]\n");
        fs::write(&path, &other).unwrap();
        assert!(put("tower", "tower:1").is_err());
        let by_hand = file.remove::<Linked>("nas").unwrap_err();
        assert!(by_hand.contains("yourself"), "{by_hand}");
        assert_eq!(fs::read_to_string(&path).unwrap(), other);
    }

    #[test]
    fn a_vpn_address_comes_first() {
        let ips =
            |list: &[&str]| -> Vec<IpAddr> { list.iter().map(|ip| ip.parse().unwrap()).collect() };
        let here = ips(&[
            "127.0.0.1",
            "192.168.1.5",
            "169.254.3.3",
            "fe80::1",
            "::1",
            "fd7a:115c:a1e0::7",
            "100.101.2.3",
        ]);
        let found = |listen: &[&str]| -> Vec<String> {
            let listen: Vec<_> = listen.iter().map(|a| a.parse().unwrap()).collect();
            let all = addresses(&listen, &here);
            all.iter().map(SocketAddr::to_string).collect()
        };
        assert_eq!(
            found(&["0.0.0.0:8443"]),
            ["100.101.2.3:8443", "192.168.1.5:8443"]
        );
        assert_eq!(
            found(&["[::]:1", "0.0.0.0:1"]),
            ["100.101.2.3:1", "[fd7a:115c:a1e0::7]:1", "192.168.1.5:1"]
        );
        assert_eq!(found(&["10.0.0.1:8443", "127.0.0.1:1"]), ["10.0.0.1:8443"]);
        assert!(found(&["127.0.0.1:8443"]).is_empty());
        for (ip, is) in [
            ("100.64.0.1", true),
            ("100.127.0.1", true),
            ("100.128.0.1", false),
            ("100.63.0.1", false),
            ("10.64.0.1", false),
            ("fd7a:115c:a1e1::1", false),
        ] {
            assert_eq!(is_tailscale(&ip.parse().unwrap()), is, "{ip}");
        }
        assert!(interfaces().iter().any(IpAddr::is_loopback));
    }

    #[test]
    fn a_host_name_becomes_a_name_for_the_other_server() {
        for (host, name) in [
            ("nas", "nas"),
            ("My_NAS.example.org", "my-nas"),
            ("", "server"),
            ("-", "server"),
            ("this", "server"),
            ("7", "server"),
        ] {
            assert_eq!(own_name(host), name);
        }
        assert_eq!(own_name(&"a".repeat(60)).len(), 30);
    }

    fn here(dir: &Path) -> Here<'_> {
        let settings = "version: 1\nlisten: ['192.0.2.7:8443']\nallowed_users: [alex]\n";
        Here {
            linked: File::linked(dir.join("servers.yaml")),
            shared: File::shared(dir.join("shared.yaml")),
            tls: dir,
            hostname: "nas.example.org".into(),
            config: Config::parse(settings).unwrap(),
            user: Some("alex".into()),
            address: None,
            agents: None,
            allow_once: false,
        }
    }

    fn run(here: &Here, line: &str) -> Result<String, String> {
        let words: Vec<_> = line.split(' ').map(str::to_string).collect();
        tool(here, &words, |user| user != "nobody-here")
    }

    #[test]
    fn sharing_prints_the_line_for_the_other_server() {
        let dir = temp_dir();
        cert::make(&dir, vec!["nas".into()]).unwrap();
        let mut here = here(&dir);
        let said = run(&here, "share box").unwrap();
        let start = "sudo mainlib server add nas 192.0.2.7:8443 ";
        let key = said.split_once(start).unwrap().1.lines().next().unwrap();
        let read = Key::read(key).unwrap();
        assert_eq!(read.certificate, cert::print(&dir).unwrap());
        let shared = here.shared.all::<Shared>().unwrap();
        assert_eq!(shared[0].hash, hash(read.secret));
        assert_eq!(
            (&*shared[0].name, &*shared[0].user, shared.len()),
            ("box", "alex", 1)
        );
        let text = fs::read_to_string(dir.join("shared.yaml")).unwrap();
        assert!(!text.contains(read.secret));

        // A second key replaces the first.
        run(&here, "share box").unwrap();
        let again = here.shared.all::<Shared>().unwrap();
        assert!(again.len() == 1 && again[0].hash != shared[0].hash);
        let list = run(&here, "list").unwrap();
        assert!(list.contains("box may see what alex sees here"), "{list}");

        here.address = Some("nas.lan:8443".into());
        assert!(run(&here, "share box").unwrap_err().contains("names"));
        here.config.names = vec!["nas.lan".into()];
        assert!(
            run(&here, "share box")
                .unwrap()
                .contains("nas nas.lan:8443")
        );
        here.address = Some("nas.lan".into());
        assert!(run(&here, "share box").unwrap_err().contains("a port"));
        here.address = None;
        here.config.listen = vec!["127.0.0.1:8443".parse().unwrap()];
        assert!(run(&here, "share box").unwrap_err().contains("listen"));
        for (user, words) in [
            (None, "--user"),
            (Some("nobody-here"), "no Linux user"),
            (Some("sam"), "may not sign in"),
        ] {
            here.user = user.map(str::to_string);
            let error = run(&here, "share box").unwrap_err();
            assert!(error.contains(words), "{error}");
        }

        assert!(run(&here, "unshare box").is_ok());
        assert!(run(&here, "unshare box").unwrap_err().contains("box"));
        assert!(here.shared.all::<Shared>().unwrap().is_empty());
    }

    #[test]
    fn agents_are_only_shared_when_that_was_said() {
        let dir = temp_dir();
        cert::make(&dir, vec!["nas".into()]).unwrap();
        let mut here = here(&dir);
        let shared = |here: &Here| here.shared.all::<Shared>().unwrap().remove(0);
        let said = run(&here, "share box").unwrap();
        assert!(said.contains("and change nothing"), "{said}");
        assert_eq!(shared(&here).agents, None);

        here.allow_once = true;
        let error = run(&here, "share box").unwrap_err();
        assert!(error.contains("--agents"), "{error}");
        for (person, words) in [("nobody-here", "no Linux user"), ("sam", "may not sign in")] {
            here.agents = Some(person.into());
            let error = run(&here, "share box").unwrap_err();
            assert!(error.contains(words), "{error}");
        }

        here.agents = Some("alex".into());
        let said = run(&here, "share box").unwrap();
        assert!(said.contains("box can also allow"), "{said}");
        let one = shared(&here);
        assert_eq!(
            (one.agents.as_deref(), one.allow_once),
            (Some("alex"), true)
        );
        let list = run(&here, "list").unwrap();
        assert!(list.contains("use the agents of alex, and allow"), "{list}");

        // A new key without it takes it back.
        here.allow_once = false;
        let said = run(&here, "share box").unwrap();
        assert!(said.contains("box cannot allow"), "{said}");
        assert!(!shared(&here).allow_once);
        let list = run(&here, "list").unwrap();
        assert!(list.ends_with("and use the agents of alex"), "{list}");
        here.agents = None;
        run(&here, "share box").unwrap();
        assert_eq!(shared(&here).agents, None);
    }

    #[test]
    fn a_server_that_does_not_answer_is_not_added() {
        let dir = temp_dir();
        let here = here(&dir);
        let key = key();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = closed.local_addr().unwrap();
        drop(closed);
        let line = format!("add tower {address} {key}");
        let error = run(&here, &line).unwrap_err();
        assert!(error.contains("tower was not added"), "{error}");
        assert!(here.linked.all::<Linked>().unwrap().is_empty());
        assert!(run(&here, &format!("add tower tower {key}")).is_err());
        assert!(run(&here, &format!("add T tower:1 {key}")).is_err());
        assert!(run(&here, "list").unwrap().contains("No other server"));

        let address = quoted(&address.to_string());
        here.linked
            .put::<Linked>("tower", &[("address", &address), ("key", &key)])
            .unwrap();
        let list = run(&here, "list").unwrap();
        assert!(list.contains("tower at") && list.contains("cannot be reached"));
        let said = run(&here, "remove tower").unwrap();
        assert!(said.contains("sudo mainlib server unshare nas"), "{said}");
        assert!(run(&here, "remove tower").is_err());
        assert_eq!(run(&here, "help"), Ok(HELP.into()));
    }
}
