use super::is_host;
use glob::MatchOptions;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

const DEEPEST: usize = 16;
const FOR_GIT: [&str; 8] = [
    "github.com",
    "gitlab.com",
    "bitbucket.org",
    "codeberg.org",
    "git.sr.ht",
    "dev.azure.com",
    "visualstudio.com",
    "aur.archlinux.org",
];
const ITSELF: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

#[derive(Default)]
struct Host {
    names: Vec<String>,
    address: Option<String>,
    user: Option<String>,
}

impl Host {
    fn addresses(&self) -> impl Iterator<Item = String> {
        let address = self.address.as_deref().unwrap_or("%h");
        self.names
            .iter()
            .map(|name| address.replace("%h", name).to_lowercase())
    }

    fn is_for_git(&self) -> bool {
        self.user.as_deref() == Some("git") || self.addresses().any(|it| is_for_git(&it))
    }
}

pub fn known() -> Vec<String> {
    std::env::home_dir().map_or_else(Vec::new, |home| known_in(&home))
}

fn known_in(home: &Path) -> Vec<String> {
    let mut hosts = vec![];
    read_config(&home.join(".ssh/config"), home, 0, &mut hosts);
    let mut seen: HashSet<String> = hosts.iter().flat_map(Host::addresses).collect();
    let visited = read(&home.join(".ssh/known_hosts"));
    let visited = visited.lines().rev().filter_map(visited_host);
    let configured = hosts.iter().filter(|host| !host.is_for_git());
    let mut all: Vec<String> = vec![];
    for name in configured.flat_map(|host| &host.names) {
        if !all.contains(name) {
            all.push(name.clone());
        }
    }
    seen.extend(
        hosts
            .iter()
            .flat_map(|host| host.names.iter().map(|name| name.to_lowercase())),
    );
    for name in visited {
        if !is_for_git(name) && seen.insert(name.to_lowercase()) {
            all.push(name.to_owned());
        }
    }
    all.retain(|name| is_host(name) && !ITSELF.contains(&&**name));
    all
}

fn is_for_git(address: &str) -> bool {
    let address = address.to_lowercase();
    FOR_GIT.iter().any(|its| {
        let before = address.strip_suffix(its);
        before.is_some_and(|before| before.is_empty() || before.ends_with('.'))
    })
}

fn read(file: &Path) -> String {
    let bytes = file.is_file().then(|| std::fs::read(file).ok()).flatten();
    String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned()
}

fn read_config(file: &Path, home: &Path, depth: usize, hosts: &mut Vec<Host>) {
    let mut now = None;
    for line in read(file).lines() {
        let Some((keyword, values)) = setting(line) else {
            continue;
        };
        match &*keyword {
            "host" => {
                let is_name = |name: &String| !name.contains(['*', '?', '!']);
                now = Some(hosts.len());
                hosts.push(Host {
                    names: values.into_iter().filter(is_name).collect(),
                    ..Host::default()
                });
            }
            "match" => now = None,
            "include" if depth < DEEPEST => {
                let files = values.iter().flat_map(|value| included(value, home));
                files.for_each(|file| read_config(&file, home, depth + 1, hosts));
            }
            "hostname" | "user" => {
                if let Some(host) = now.and_then(|at| hosts.get_mut(at)) {
                    let its = match &*keyword {
                        "user" => &mut host.user,
                        _ => &mut host.address,
                    };
                    *its = its.take().or_else(|| values.into_iter().next());
                }
            }
            _ => {}
        }
    }
}

fn setting(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    let ends = line.find(|it: char| it.is_whitespace() || it == '=')?;
    let (keyword, rest) = line.split_at(ends);
    if keyword.starts_with('#') {
        return None;
    }
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    Some((keyword.to_lowercase(), words(rest)))
}

fn words(text: &str) -> Vec<String> {
    let mut all = vec![];
    let mut rest = text.trim_start();
    while !rest.is_empty() && !rest.starts_with('#') {
        let (word, after) = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
        };
        all.push(word.to_owned());
        rest = after.trim_start();
    }
    all
}

fn included(pattern: &str, home: &Path) -> Vec<PathBuf> {
    let pattern = match pattern.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => home.join(".ssh").join(pattern),
    };
    let options = MatchOptions {
        require_literal_leading_dot: true,
        ..MatchOptions::new()
    };
    let files = glob::glob_with(&pattern.to_string_lossy(), options);
    files.map_or_else(|_| vec![], |files| files.flatten().collect())
}

fn visited_host(line: &str) -> Option<&str> {
    let names = line.split_whitespace().next()?;
    let is_plain = !names.starts_with(['#', '@', '|', '[']) && !names.contains(['*', '?', '!']);
    names.split(',').next().filter(|_| is_plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use meh_testing::Folder;

    fn known(files: &[(&str, &str)]) -> Vec<String> {
        let home = Folder::new();
        for (name, text) in files {
            let file = home.join(".ssh").join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        known_in(&home)
    }

    #[test]
    fn a_config_lists_its_names_in_order_without_patterns_and_git() {
        let config = r#"
            # Host old
            Host atlas "build box" forge # ours
                HostName 10.0.0.4
            host=staging
            Host * !atlas *.internal
                User me
            Host work
                HostName github.com
            Host mirror
                User git
            Match host lab
                User git
            Host atlas -oProxyCommand=x
        "#;
        assert_eq!(known(&[("config", config)]), ["atlas", "forge", "staging"]);
    }

    #[test]
    fn what_a_config_includes_counts_too() {
        let files = [
            (
                "config",
                "Host zero\nInclude config.d/* ~/.ssh/more\nUser me\nHost last",
            ),
            ("config.d/a", "Host first"),
            ("config.d/b", "Host second\nInclude b"),
            ("config.d/.old", "Host hidden"),
            ("more", "Host third\nInclude more\nInclude missing"),
        ];
        let mut all = known(&files);
        assert_eq!(all.pop().as_deref(), Some("last"));
        assert_eq!(all, ["zero", "first", "second", "third"]);
    }

    #[test]
    fn hosts_visited_come_after_and_the_latest_first() {
        let config = "Host atlas\nHostName Atlas.Example.com\nHost web\nHostName %h.example.com";
        let visited = "\
old.example.com,10.0.0.9 ssh-ed25519 AAAA
|1|c2FsdA==|aGFzaA== ssh-ed25519 AAAA
[port.example.com]:2222 ssh-ed25519 AAAA
@revoked bad.example.com ssh-ed25519 AAAA
github.com ssh-ed25519 AAAA
ssh.github.com ssh-ed25519 AAAA
notgithub.com ssh-ed25519 AAAA
atlas.example.com ssh-ed25519 AAAA
web.example.com ssh-ed25519 AAAA
localhost ssh-ed25519 AAAA
new.example.com ssh-ed25519 AAAA
new.example.com ssh-rsa AAAA
";
        assert_eq!(
            known(&[("config", config), ("known_hosts", visited)]),
            [
                "atlas",
                "web",
                "new.example.com",
                "notgithub.com",
                "old.example.com"
            ]
        );
    }

    #[test]
    fn nothing_there_is_no_hosts() {
        assert!(known(&[]).is_empty());
    }
}
