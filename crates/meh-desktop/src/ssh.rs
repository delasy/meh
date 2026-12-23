pub mod hosts;

use crate::{brings::Brings, carried::Carried, said, setup::Joining, without_window};
use meh_client::link::Following;
use meh_link::{
    client,
    listen::is_itself,
    pairing::Code,
    problem::{Exit, Problem, Reason},
    release::Version,
};
use meh_proto::{id::DeviceId, system::System};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    io::{BufRead as _, Write as _},
    net::Ipv6Addr,
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    net::{TcpListener, TcpStream},
    process::Command,
    runtime::Handle,
    sync::{mpsc::UnboundedSender, oneshot},
    task::JoinSet,
};

const SCRIPT: &str = concat!(include_str!("path.sh"), include_str!("ssh.sh"));
const ASKS: &str = "MEH_SSH_ASKS";
const LAST_WORDS: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub enum Goal {
    Join {
        to: Joining,
        were_online: BTreeSet<DeviceId>,
        leaves: bool,
    },
    Gateway {
        code: Code,
        leaves: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doing {
    Connecting,
    Sending(String),
    SettingUp { was_sent: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Secret,
    YesOrNo,
    Trust { key: String },
    Notice,
}

#[derive(Debug)]
pub struct Question {
    pub words: String,
    pub kind: Kind,
    pub answer: oneshot::Sender<Option<String>>,
}

impl Question {
    pub fn label(&self) -> String {
        let words = &self.words;
        if let Some(who) = words.strip_suffix("'s password") {
            return format!("Password for {who}");
        }
        let key = words
            .strip_prefix("Enter passphrase for key '")
            .and_then(|rest| rest.strip_suffix('\''));
        match key.and_then(|key| key.rsplit(['/', '\\']).next()) {
            Some(key) => format!("Passphrase for {key}"),
            None => words.clone(),
        }
    }
}

#[derive(Debug)]
pub enum News {
    Doing(Doing),
    Asks(Question),
    Answered,
    Done(Result<Reached, SshError>),
}

#[derive(Debug)]
pub enum Reached {
    Joined(Option<DeviceId>),
    Gateway {
        addresses: Vec<String>,
        code: Option<Code>,
    },
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum SshError {
    #[error("ssh isn't on this device")]
    NoSsh,
    #[error("couldn't run ssh: {0}")]
    Run(String),
    #[error("{0}")]
    Refused(String),
    #[error("{0} didn't let you in. Check the name before the @, and the password")]
    NotLetIn(String),
    #[error("connect as yourself, not root. Agents get the same rights as the user they run as")]
    Root,
    #[error("meh runs agents on Linux and macOS, and that's {0}")]
    Unsupported(String),
    #[error("it's one of your devices already")]
    AlreadyYours(DeviceId),
    #[error("it's a Windows PC")]
    Windows,
    #[error("it can't reach your gateway")]
    CantReach(String),
    #[error("it belongs to {gateway}")]
    Elsewhere { gateway: String, answers: bool },
    #[error(
        "it already runs threads for {0}. Connect to {0} instead, by its name or with the link that meh setup code prints there"
    )]
    RunsFor(String),
    #[error(
        "it isn't on a private network, so nothing else can connect to it. Install Tailscale on both, then try again"
    )]
    ShutIn,
    #[error("{0}")]
    Said(String),
    #[error("the connection ended before it was done")]
    Ended,
}

impl SshError {
    fn run(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::NotFound => Self::NoSsh,
            _ => Self::Run(error.to_string()),
        }
    }

    pub fn is_about_getting_in(&self) -> bool {
        matches!(
            self,
            Self::NoSsh
                | Self::Run(_)
                | Self::Refused(_)
                | Self::NotLetIn(_)
                | Self::Ended
                | Self::Windows
        )
    }
}

pub fn is_host(host: &str) -> bool {
    !host.is_empty() && !host.starts_with('-') && !host.contains(char::is_whitespace)
}

pub fn set_up(runtime: &Handle, host: String, goal: Goal, brings: Brings) -> Following<News> {
    let ssh = Ssh {
        program: "ssh".into(),
        asks_with: std::env::current_exe().unwrap_or_default(),
        host,
    };
    Following::start(runtime, move |tell| async move {
        let done = ssh.set_up(&goal, &brings, &tell).await;
        let _ = tell.send(News::Done(done));
    })
}

struct Ssh {
    program: OsString,
    asks_with: PathBuf,
    host: String,
}

impl Ssh {
    async fn set_up(
        &self,
        goal: &Goal,
        brings: &Brings,
        tell: &UnboundedSender<News>,
    ) -> Result<Reached, SshError> {
        let _ = tell.send(News::Doing(Doing::Connecting));
        let listener = TcpListener::bind("127.0.0.1:0").await;
        let listener = listener.map_err(|error| SshError::Run(error.to_string()))?;
        let port = listener.local_addr().map_or(0, |address| address.port());
        let secret = format!("{:032x}", rand::random::<u128>());
        let asks = format!("{port} {secret}");
        tokio::select! {
            done = self.talk(goal, brings, &asks, tell) => done,
            never = pass_on_questions(listener, &secret, tell) => match never {},
        }
    }

    fn command(&self, asks: &str) -> Command {
        let mut ssh = std::process::Command::new(&self.program);
        without_window(&mut ssh);
        if std::env::var_os("DISPLAY").is_none() {
            ssh.env("DISPLAY", ":0");
        }
        ssh.env("SSH_ASKPASS", &self.asks_with)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env(ASKS, asks)
            .args(["-T", "-o", "ConnectTimeout=15", "-o", "Compression=yes"])
            .args(["-o", "ServerAliveInterval=15", "-o", "ControlMaster=no"])
            .args(["-o", "ClearAllForwardings=yes", "-o", "RemoteCommand=none"])
            .args(["--", &self.host, &remote_command()]);
        let mut ssh = Command::from(ssh);
        ssh.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        ssh
    }

    async fn talk(
        &self,
        goal: &Goal,
        brings: &Brings,
        asks: &str,
        tell: &UnboundedSender<News>,
    ) -> Result<Reached, SshError> {
        let mut ssh = self.command(asks).spawn().map_err(SshError::run)?;
        let (Some(mut to), Some(from), Some(mut errors)) =
            (ssh.stdin.take(), ssh.stdout.take(), ssh.stderr.take())
        else {
            return Err(SshError::Ended);
        };
        let talk = async {
            let _ = to.write_all(SCRIPT.as_bytes()).await;
            let _ = to.flush().await;
            let mut lines = BufReader::new(from).lines();
            let there = loop {
                let line = lines.next_line().await.ok().flatten()?;
                if let Some(there) = There::read(&line) {
                    break there;
                }
            };
            let brings = match there.wants() {
                Some(file) => brings.get(file).await,
                None => Ok(None),
            };
            let brings = match brings {
                Ok(brings) => brings,
                Err(error) => return Some(Err(SshError::Said(error.to_string()))),
            };
            let order = match order(&there, goal, brings.as_ref()) {
                Ok(order) => order,
                Err(error) => return Some(Err(error)),
            };
            let was_sent = order.brings.is_some();
            let _ = tell.send(News::Doing(match was_sent {
                true => Doing::Sending(there.describe()),
                false => Doing::SettingUp { was_sent },
            }));
            if let Err(error) = order.send(to).await {
                return Some(Err(error));
            }
            let mut said = String::new();
            loop {
                let line = lines.next_line().await.ok().flatten()?;
                if line == "meh-placed" {
                    let _ = tell.send(News::Doing(Doing::SettingUp { was_sent }));
                } else if let Some(status) = line.strip_prefix("meh-ended ") {
                    return Some(read_end(status, &said, goal, &there));
                } else {
                    said.push_str(&line);
                    said.push('\n');
                }
            }
        };
        let mut listening = JoinSet::new();
        listening.spawn(async move {
            let mut bytes = vec![];
            let _ = errors.read_to_end(&mut bytes).await;
            String::from_utf8_lossy(&bytes).into_owned()
        });
        if let Some(done) = talk.await {
            return done;
        }
        let complaints = tokio::time::timeout(LAST_WORDS, listening.join_next()).await;
        let complaints = complaints.ok().flatten().and_then(Result::ok);
        Err(why_not(&self.host, &complaints.unwrap_or_default()))
    }
}

fn remote_command() -> String {
    let script = SCRIPT.len();
    format!(r#"exec /bin/sh -c 'eval "$(dd bs=1 count={script} 2> /dev/null)"'"#)
}

#[derive(Debug, PartialEq)]
struct There {
    system: String,
    chip: String,
    is_root: bool,
    role: String,
    has: Option<Version>,
    address: Option<String>,
    device: Option<DeviceId>,
    gateway: Option<DeviceId>,
}

impl There {
    fn read(line: &str) -> Option<Self> {
        let words: Vec<_> = line.strip_prefix("meh-there ")?.split(' ').collect();
        let [system, chip, user, role, has, address, device, gateway] = words.as_slice() else {
            return None;
        };
        Some(Self {
            system: (*system).to_owned(),
            chip: (*chip).to_owned(),
            is_root: *user == "0",
            role: (*role).to_owned(),
            has: has.parse().ok(),
            address: Some((*address).to_owned()).filter(|address| address != "-"),
            device: device.parse().ok(),
            gateway: gateway.parse().ok(),
        })
    }

    fn describe(&self) -> String {
        let system = match self.system.as_str() {
            "Darwin" => "macOS",
            other => other,
        };
        let chip = match self.chip.as_str() {
            "x86_64" | "amd64" => "x86-64",
            "aarch64" | "arm64" => "ARM",
            other => other,
        };
        format!("{system} on {chip}")
    }

    fn wants(&self) -> Option<&'static str> {
        let is_set_up = ["worker", "gateway"].contains(&&*self.role);
        let may_be_replaced = !is_set_up || self.has.is_none();
        self.file().filter(|_| may_be_replaced && !self.is_root)
    }

    fn file(&self) -> Option<&'static str> {
        let is_mac = match self.system.as_str() {
            "Linux" => false,
            "Darwin" => true,
            _ => return None,
        };
        let is_arm = match self.chip.as_str() {
            "x86_64" | "amd64" => false,
            "aarch64" | "arm64" => true,
            _ => return None,
        };
        Some(System::of(is_mac, is_arm).mehd())
    }
}

#[derive(PartialEq)]
struct Order<'a> {
    brings: Option<&'a Carried>,
    what: &'static str,
    code: String,
    more: String,
}

fn order<'a>(
    there: &There,
    goal: &Goal,
    brings: Option<&'a Carried>,
) -> Result<Order<'a>, SshError> {
    if there.is_root {
        return Err(SshError::Root);
    }
    if there.file().is_none() {
        let what = format!("{} on {}", there.system, there.chip);
        return Err(SshError::Unsupported(what));
    }
    let is_worker = there.role == "worker";
    if let Goal::Join { were_online, .. } = goal
        && let Some(device) = there
            .device
            .filter(|it| is_worker && were_online.contains(it))
    {
        return Err(SshError::AlreadyYours(device));
    }
    let is_ours = matches!(goal, Goal::Join { to, .. } if there.gateway == Some(to.gateway));
    let is_back = is_worker && is_ours;
    let brings = brings.filter(|it| there.has.is_none() || there.has < it.build.version());
    let (what, code, more) = match goal {
        _ if there.role == "gateway" => ("code", String::new(), String::new()),
        Goal::Join { to, leaves, .. } => {
            let what = if *leaves || is_back { "rejoin" } else { "join" };
            (what, to.code.clone(), to.addresses.join(" "))
        }
        Goal::Gateway { code, leaves } => {
            let leave = if *leaves { "leave" } else { "" };
            ("gateway", code.reveal().to_owned(), leave.to_owned())
        }
    };
    Ok(Order {
        brings,
        what,
        code,
        more,
    })
}

impl Order<'_> {
    async fn send(&self, mut to: tokio::process::ChildStdin) -> Result<(), SshError> {
        let failed = |error: std::io::Error| SshError::Run(error.to_string());
        let mut brings = match self.brings {
            Some(brings) => {
                let file = tokio::fs::File::open(&brings.path).await.map_err(failed)?;
                let size = file.metadata().await.map_err(failed)?.len();
                Some((file, size))
            }
            None => None,
        };
        let size = brings.as_ref().map_or(0, |(_, size)| *size);
        let head = format!("{size}\n{}\n{}\n{}\n", self.what, self.code, self.more);
        if to.write_all(head.as_bytes()).await.is_err() {
            return Ok(());
        }
        if let Some((file, _)) = &mut brings {
            let _ = tokio::io::copy(file, &mut to).await;
        }
        let _ = to.shutdown().await;
        Ok(())
    }
}

fn read_end(status: &str, said: &str, goal: &Goal, there: &There) -> Result<Reached, SshError> {
    let said = said.trim();
    match (status, goal) {
        ("0", Goal::Join { .. }) if there.role != "gateway" => {
            let device = said
                .lines()
                .find_map(|line| line.strip_prefix("meh-device "));
            Ok(Reached::Joined(
                device.and_then(|it| it.trim().parse().ok()),
            ))
        }
        ("0", _) => {
            let link = said::link(said).ok_or_else(|| why_it_failed(status, said, goal, there))?;
            let own = client::read_invitation(&link).and_then(|(_, code)| code);
            if link.starts_with("https://127.") && elsewhere(there.address.as_deref()).is_some() {
                return Err(SshError::ShutIn);
            }
            Ok(Reached::Gateway {
                addresses: addresses(&link, there.address.as_deref()),
                code: own.or_else(|| match goal {
                    Goal::Gateway { code, .. } => Some(code.clone()),
                    Goal::Join { .. } => None,
                }),
            })
        }
        _ => Err(why_it_failed(status, said, goal, there)),
    }
}

fn why_it_failed(status: &str, said: &str, goal: &Goal, there: &There) -> SshError {
    let Some(problem) = said::problem(said) else {
        let first = said.lines().map(str::trim).find(|line| !line.is_empty());
        return SshError::Said(first.unwrap_or("it stopped without saying why").to_owned());
    };
    let is_out_of_reach = status.parse() == Ok(Exit::Unreachable as u8);
    match (&problem.reason, goal) {
        (
            Some(Reason::HasAnotherGateway { gateway, answers }),
            Goal::Join { leaves: false, .. },
        ) => SshError::Elsewhere {
            gateway: gateway.clone(),
            answers: *answers,
        },
        (
            Some(Reason::HasAnotherGateway {
                gateway,
                answers: true,
            }),
            Goal::Gateway { .. },
        ) => SshError::RunsFor(gateway.clone()),
        (_, Goal::Join { .. }) if is_out_of_reach && there.role != "gateway" => {
            let why = problem.details.first().map(String::as_str);
            let why = why.unwrap_or("Put both on one network, or on Tailscale.");
            SshError::CantReach(why.to_owned())
        }
        _ => SshError::Said(from_there(&problem)),
    }
}

fn elsewhere(reached_at: Option<&str>) -> Option<&str> {
    reached_at.filter(|at| !is_itself(at))
}

fn addresses(link: &str, reached_at: Option<&str>) -> Vec<String> {
    let port = crate::setup::port_of(link);
    let same = elsewhere(reached_at).map(|at| match at.parse::<Ipv6Addr>() {
        Ok(at) => format!("[{at}]:{port}"),
        Err(_) => format!("{at}:{port}"),
    });
    let mut all: Vec<_> = same.into_iter().collect();
    for address in client::read_invitation(link).map_or(vec![], |(them, _)| them) {
        if !all.contains(&address) {
            all.push(address);
        }
    }
    all
}

fn from_there(problem: &Problem) -> String {
    let text = problem.text.replace("this device", "that device");
    match &problem.hint {
        Some(hint) => format!("{text}. Try there: {hint}"),
        None => text,
    }
}

fn why_not(host: &str, complaints: &str) -> SshError {
    let is_windows = ["is not recognized", "'exec'", "\"exec\""];
    if is_windows.iter().any(|it| complaints.contains(it)) {
        return SshError::Windows;
    }
    if complaints.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        let name = host.rsplit_once('@').map_or(host, |(_, name)| name);
        return SshError::Refused(format!(
            "its key isn't the one ssh knows, so it may be another device. If you reinstalled it, run: ssh-keygen -R {name}"
        ));
    }
    if complaints.contains("Host key verification failed") {
        return SshError::Refused("you didn't trust its key, so nothing was sent".to_owned());
    }
    if complaints.contains("Permission denied") {
        return SshError::NotLetIn(host.to_owned());
    }
    if complaints.contains("Could not resolve hostname") {
        return SshError::Refused(
            "ssh can't find it. Check the name, or type its address".to_owned(),
        );
    }
    let mut lines = complaints.lines().map(str::trim);
    let last = lines.rfind(|line| !line.is_empty() && !line.starts_with("Warning:"));
    match last {
        Some(last) => {
            let last = last.strip_prefix("ssh: ").unwrap_or(last);
            SshError::Refused(last.trim_end_matches('.').to_owned())
        }
        None => SshError::Ended,
    }
}

#[derive(Serialize, Deserialize)]
struct Asked {
    secret: String,
    prompt: String,
    hint: String,
}

async fn pass_on_questions(
    listener: TcpListener,
    secret: &str,
    tell: &UnboundedSender<News>,
) -> std::convert::Infallible {
    let mut open = JoinSet::new();
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                open.spawn(pass_on(stream, secret.to_owned(), tell.clone()));
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
        while open.try_join_next().is_some() {}
    }
}

async fn pass_on(stream: TcpStream, secret: String, tell: UnboundedSender<News>) -> Option<()> {
    const PATIENCE: Duration = Duration::from_secs(5);
    const LONGEST: u64 = 64 * 1024;
    let (from, mut to) = stream.into_split();
    let mut from = BufReader::new(from.take(LONGEST));
    let mut line = String::new();
    let read = tokio::time::timeout(PATIENCE, from.read_line(&mut line));
    read.await.ok()?.ok()?;
    let asked: Asked = serde_json::from_str(&line).ok()?;
    if asked.secret != secret {
        return None;
    }
    let (answer, answered) = oneshot::channel();
    let question = question(&asked.prompt, &asked.hint, answer);
    tell.send(News::Asks(question)).ok()?;
    let mut rest = vec![];
    let answer = tokio::select! {
        answer = answered => answer.unwrap_or_default(),
        _ = from.read_to_end(&mut rest) => None,
    };
    let answer = serde_json::to_string(&answer).ok()?;
    let _ = to.write_all(format!("{answer}\n").as_bytes()).await;
    tell.send(News::Answered).ok()
}

fn question(prompt: &str, hint: &str, answer: oneshot::Sender<Option<String>>) -> Question {
    let key = prompt.split_whitespace().find(|word| {
        let word = word.trim_end_matches('.');
        word.starts_with("SHA256:")
    });
    let kind = match (hint, key) {
        ("none", _) => Kind::Notice,
        (_, Some(key)) if prompt.contains("(yes/no") => Kind::Trust {
            key: key.trim_end_matches('.').to_owned(),
        },
        ("confirm", _) => Kind::YesOrNo,
        _ if prompt.contains("(yes/no") => Kind::YesOrNo,
        _ => Kind::Secret,
    };
    let words = prompt.trim().trim_end_matches(':').to_owned();
    Question {
        words,
        kind,
        answer,
    }
}

pub fn answer_ssh() -> Option<bool> {
    let asks = std::env::var(ASKS).ok()?;
    let prompt = std::env::args().nth(1).unwrap_or_default();
    let hint = std::env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
    Some(answer_from(&asks, prompt, hint).is_some_and(|answer| {
        let mut out = std::io::stdout();
        writeln!(out, "{answer}").and_then(|()| out.flush()).is_ok()
    }))
}

fn answer_from(asks: &str, prompt: String, hint: String) -> Option<String> {
    let (port, secret) = asks.split_once(' ')?;
    let port: u16 = port.parse().ok()?;
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    let asked = Asked {
        secret: secret.to_owned(),
        prompt,
        hint,
    };
    let asked = serde_json::to_string(&asked).ok()?;
    stream.write_all(format!("{asked}\n").as_bytes()).ok()?;
    let mut answer = String::new();
    std::io::BufReader::new(stream)
        .read_line(&mut answer)
        .ok()?;
    serde_json::from_str::<Option<String>>(&answer).ok()?
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use meh_link::build::Build;
    use std::{os::unix::fs::PermissionsExt as _, path::Path};
    use tokio::sync::mpsc::unbounded_channel;

    fn id(n: u64) -> DeviceId {
        format!("{n:026}").parse().unwrap()
    }

    struct Place(meh_testing::Folder);

    const PRETEND_SSH: &str = r#"#!/bin/sh
here=$(dirname "$0")
if [ -e "$here/refuses" ]; then cat "$here/refuses" >&2; exit 255; fi
for last; do :; done
echo "a greeting from .bashrc"
exec env -i PATH="$PATH" HOME="$here/there" SHELL=/bin/sh SSH_CONNECTION="10.0.0.1 5 100.64.0.7 22" /bin/sh -c "$last"
"#;

    const PRETEND_MEHD: &str = r#"#!/bin/sh
[ "$1" != --version ] || { echo "mehd VERSION"; exit; }
echo "$*" >> "$HOME/asked"
echo "$PATH" > "$HOME/path"
case "$*" in
  *unreachable*) echo '{"error":{"exit":"unreachable","text":"it is far","details":["Install Tailscale here."],"hint":"again"}}' >&2; exit 4 ;;
  *lost*--leave* | *busy*--leave*) ;;
  *busy*) echo '{"error":{"exit":"failed","reason":{"code":"has_another_gateway","gateway":"office","answers":true},"text":"taken"}}' >&2; exit 1 ;;
  *lost*) echo '{"error":{"exit":"failed","reason":{"code":"has_another_gateway","gateway":"office","answers":false},"text":"lost"}}' >&2; exit 1 ;;
  *older*) echo '{"error":{"exit":"failed","text":"this device already belongs to atlas","hint":"meh setup reset"}}' >&2; exit 1 ;;
  "setup gateway --code"*)
    [ -e "$HOME/started" ] || { echo '{"error":{"exit":"not_started","text":"timed out"}}' >&2; exit 7; }
    echo '{"link":"https://192.168.1.24:7433"}' ;;
  "setup gateway --json")
    touch "$HOME/started"
    [ ! -e "$HOME/busy" ] || { echo '{"error":{"exit":"failed","text":"port 7433 is taken","hint":"meh logs"}}' >&2; exit 1; }
    echo '{"link":"https://192.168.1.24:7433/#DEF567"}' ;;
  "setup code --json")
    [ ! -e "$HOME/stopped" ] || { echo '{"error":{"exit":"unreachable","text":"it has stopped"}}' >&2; exit 4; }
    echo '{"link":"https://192.168.1.24:7433/#ABC234"}' ;;
  *stuck*) echo '{"error":{"exit":"not_started","text":"timed out"}}' >&2; exit 7 ;;
  "start --json")
    [ ! -e "$HOME/stopped" ] || { echo '{"error":{"exit":"unreachable","text":"it still doesnt start on this device"}}' >&2; exit 4; }
    touch "$HOME/started" ;;
esac
"#;

    impl Place {
        fn new() -> Self {
            let place = Self(meh_testing::Folder::new());
            std::fs::create_dir_all(place.0.join("there/.meh")).unwrap();
            place.program("ssh", PRETEND_SSH);
            place
        }

        fn program(&self, at: &str, text: &str) -> PathBuf {
            let at = self.0.join(at);
            crate::pretend::program(&at, text);
            at
        }

        fn mehd(&self, at: &str, version: &str) -> PathBuf {
            self.program(at, &PRETEND_MEHD.replace("VERSION", version))
        }

        fn carries(&self, version: &str) -> Carried {
            crate::pretend::carried(self.mehd("carried", version), version)
        }

        fn has_role(&self, role: &str) {
            let config = format!(
                "{{\n  \"name\": \"x\",\n  \"role\": {{\n    \"role\": \"{role}\"\n  }}\n}}"
            );
            std::fs::write(self.0.join("there/.meh/meh.json"), config).unwrap();
        }

        fn is_worker(&self, device: u64, gateway: u64) {
            let [device, gateway] = [device, gateway].map(id);
            let config = format!(
                "{{\n  \"device\": \"{device}\",\n  \"role\": {{\n    \"role\": \"worker\",\n    \"paired\": {{\n      \"gateway\": \"{gateway}\"\n    }}\n  }}\n}}"
            );
            std::fs::write(self.0.join("there/.meh/meh.json"), config).unwrap();
        }

        fn read(&self, at: &str) -> String {
            std::fs::read_to_string(self.0.join("there").join(at)).unwrap_or_default()
        }

        async fn set_up(&self, goal: Goal, brings: &Brings) -> Result<Reached, SshError> {
            let ssh = Ssh {
                program: self.0.join("ssh").into(),
                asks_with: PathBuf::new(),
                host: "you@atlas".into(),
            };
            let (tell, _news) = unbounded_channel();
            ssh.set_up(&goal, brings, &tell).await
        }
    }

    fn is_program(at: &Path) -> bool {
        at.metadata()
            .is_ok_and(|about| about.permissions().mode() & 0o111 != 0)
    }

    fn join(addresses: &[&str]) -> Goal {
        Goal::Join {
            to: Joining {
                gateway: id(1),
                addresses: addresses.iter().map(ToString::to_string).collect(),
                code: "K7Q4M2".into(),
            },
            were_online: [id(2)].into(),
            leaves: false,
        }
    }

    fn gateway() -> Goal {
        Goal::Gateway {
            code: "K7Q4M2".parse().unwrap(),
            leaves: false,
        }
    }

    #[tokio::test]
    async fn a_new_device_gets_mehd_and_joins_at_the_address_it_can_reach() {
        let place = Place::new();
        let brings = Brings::for_a_gateway(vec![place.carries("0.1.0-dev.2")]);
        let joined = place.set_up(join(&["unreachable:1", "atlas:7433"]), &brings);
        assert!(matches!(joined.await, Ok(Reached::Joined(None))));
        assert!(is_program(&place.0.join("there/.local/bin/meh")));
        assert_eq!(
            place.read("asked"),
            "setup join unreachable:1 --code K7Q4M2 --json\nsetup join atlas:7433 --code K7Q4M2 --json\n"
        );
        let nowhere = place.set_up(join(&["unreachable:1"]), &brings).await;
        let why = "Install Tailscale here.".to_owned();
        assert_eq!(nowhere.unwrap_err(), SshError::CantReach(why));
    }

    #[tokio::test]
    async fn a_gateway_that_didnt_start_is_started_again() {
        let place = Place::new();
        let brings = Brings::for_a_gateway(vec![place.carries("0.1.0-dev.2")]);
        let reached = place.set_up(gateway(), &brings).await.unwrap();
        let Reached::Gateway { addresses, code } = reached else {
            panic!("it's a worker");
        };
        assert_eq!(addresses, ["100.64.0.7:7433", "192.168.1.24:7433"]);
        assert_eq!(code.unwrap().reveal(), "K7Q4M2");
        assert_eq!(
            place.read("asked"),
            "setup gateway --code K7Q4M2 --json\nstart --json\nsetup gateway --code K7Q4M2 --json\n"
        );
    }

    #[tokio::test]
    async fn a_device_that_is_set_up_keeps_its_mehd() {
        let place = Place::new();
        place.mehd("there/.local/bin/mehd", "0.1.0-dev.1");
        place.has_role("gateway");
        let brings = Brings::for_a_gateway(vec![place.carries("0.1.0-dev.2")]);
        for goal in [join(&["atlas:7433"]), gateway()] {
            let reached = place.set_up(goal, &brings).await.unwrap();
            let Reached::Gateway { code, .. } = reached else {
                panic!("it left its own settings behind");
            };
            assert_eq!(code.unwrap().reveal(), "ABC234", "it made one of its own");
        }
        assert_eq!(
            place.read("asked"),
            "setup code --json\nsetup code --json\n"
        );
        assert!(place.read(".local/bin/mehd").contains("dev.1"));

        place.has_role("worker");
        let refused = place.set_up(join(&["older:1"]), &brings).await;
        let said = "that device already belongs to atlas. Try there: meh setup reset";
        assert_eq!(refused.unwrap_err(), SshError::Said(said.into()));
        assert!(place.read(".local/bin/mehd").contains("dev.1"));
    }

    #[tokio::test]
    async fn a_device_that_is_online_is_recognised_and_any_other_comes_back() {
        let place = Place::new();
        place.mehd("there/.local/bin/mehd", "0.1.0-dev.1");
        place.is_worker(2, 1);
        let ours = place
            .set_up(join(&["atlas:7433"]), &Brings::for_a_gateway(vec![]))
            .await;
        let device = id(2);
        assert_eq!(ours.unwrap_err(), SshError::AlreadyYours(device));
        assert_eq!(place.read("asked"), "", "it's left alone");
        std::fs::remove_file(place.0.join("there/.local/bin/mehd")).unwrap();

        place.is_worker(3, 1);
        let brings = Brings::for_a_gateway(vec![place.carries("0.1.0-dev.2")]);
        let joined = place.set_up(join(&["atlas:7433"]), &brings).await.unwrap();
        let Reached::Joined(Some(device)) = joined else {
            panic!("it doesn't say which device it is");
        };
        assert_eq!(device, id(3));
        assert_eq!(
            place.read("asked"),
            "setup join atlas:7433 --code K7Q4M2 --leave --json\n"
        );
        assert!(place.read(".local/bin/mehd").contains("dev.2"));

        let newer = Brings::for_a_gateway(vec![place.carries("0.1.0-dev.3")]);
        let again = place.set_up(join(&["atlas:7433"]), &newer).await;
        assert!(matches!(again, Ok(Reached::Joined(Some(_)))));
        let kept = place.read(".local/bin/mehd").contains("dev.2");
        assert!(kept, "its gateway updates it");
    }

    #[tokio::test]
    async fn a_gateway_whose_mehd_was_deleted_gets_it_back() {
        let place = Place::new();
        place.has_role("gateway");
        let brings = Brings::for_a_gateway(vec![place.carries("0.1.0-dev.2")]);
        let reached = place.set_up(gateway(), &brings).await;
        assert!(matches!(reached, Ok(Reached::Gateway { .. })));
        assert!(place.read(".local/bin/mehd").contains("dev.2"));
    }

    #[tokio::test]
    async fn another_gateway_is_only_left_when_you_say_so() {
        let place = Place::new();
        place.mehd("there/.local/bin/mehd", "0.1.0-dev.1");
        place.is_worker(3, 9);
        for (its_gateway, answers) in [("lost:1", false), ("busy:1", true)] {
            let refused = place
                .set_up(join(&[its_gateway]), &Brings::for_a_gateway(vec![]))
                .await
                .unwrap_err();
            let gateway = "office".to_owned();
            assert_eq!(refused, SshError::Elsewhere { gateway, answers });
            let mut goal = join(&[its_gateway]);
            if let Goal::Join { leaves, .. } = &mut goal {
                *leaves = true;
            }
            let joined = place.set_up(goal, &Brings::for_a_gateway(vec![])).await;
            assert!(matches!(joined, Ok(Reached::Joined(Some(_)))));
        }
    }

    #[test]
    fn a_host_is_never_an_option() {
        assert!(is_host("dana@cloud-01"));
        for bad in ["", "-oProxyCommand=x", "a b"] {
            assert!(!is_host(bad), "{bad}");
        }
    }

    #[test]
    fn a_passphrase_is_asked_for_by_the_name_of_its_key() {
        let label = |prompt: &str| question(prompt, "", oneshot::channel().0).label();
        for prompt in [
            "Enter passphrase for key '/home/dana/.ssh/id_ed25519': ",
            "Enter passphrase for key 'C:\\Users\\dana/.ssh/id_ed25519': ",
        ] {
            assert_eq!(label(prompt), "Passphrase for id_ed25519");
        }
        assert_eq!(label("Verification code: "), "Verification code");
    }

    #[test]
    fn a_windows_pc_is_told_apart_by_what_its_shell_says() {
        for said in [
            "'exec' is not recognized as an internal or external command,\r\noperable program or batch file.\r\n",
            "Der Befehl \"exec\" ist entweder falsch geschrieben oder\r\n",
            "exec : The term 'exec' is not recognized as the name of a cmdlet\r\n",
        ] {
            assert_eq!(why_not("office", said), SshError::Windows);
        }
        let missing = why_not("forge", "sh: exec: /bin/sh: not found\n");
        assert!(matches!(missing, SshError::Refused(_)));
    }

    #[tokio::test]
    async fn a_gateway_that_stopped_is_started_and_its_own_words_are_passed_on() {
        let place = Place::new();
        place.mehd("there/.local/bin/mehd", "0.1.0-dev.1");
        place.has_role("gateway");
        place.program("there/stopped", "");
        let reached = place
            .set_up(join(&["atlas:7433"]), &Brings::for_a_gateway(vec![]))
            .await
            .unwrap();
        let Reached::Gateway { code, .. } = reached else {
            panic!("it's a gateway");
        };
        assert_eq!(code.unwrap().reveal(), "DEF567");
        assert_eq!(
            place.read("asked"),
            "setup code --json\nsetup gateway --json\n"
        );

        place.program("there/busy", "");
        let busy = place
            .set_up(join(&["atlas:7433"]), &Brings::for_a_gateway(vec![]))
            .await;
        let said = "port 7433 is taken. Try there: meh logs";
        assert_eq!(busy.unwrap_err(), SshError::Said(said.into()));
    }

    #[tokio::test]
    async fn only_a_gateway_that_didnt_answer_counts_as_out_of_reach() {
        let place = Place::new();
        place.mehd("there/.local/bin/mehd", "0.1.0-dev.1");
        place.program("there/stopped", "");
        let joined = place
            .set_up(
                join(&["stuck:1", "atlas:7433"]),
                &Brings::for_a_gateway(vec![]),
            )
            .await;
        let said = "it still doesnt start on that device";
        assert_eq!(joined.unwrap_err(), SshError::Said(said.into()));
        assert_eq!(
            place.read("asked"),
            "setup join stuck:1 --code K7Q4M2 --json\nstart --json\n",
            "it joined, so it doesn't join again"
        );
    }

    #[tokio::test]
    async fn a_profile_that_leaves_something_running_doesnt_hold_it_up() {
        let place = Place::new();
        place.mehd("there/.local/bin/mehd", "0.1.0-dev.1");
        let at = place.0.join("there/.profile");
        let runs_on = format!("while [ -e '{}' ]; do sleep 0.05; done &", at.display());
        let profile = format!("{runs_on}\necho hello\nPATH=/own/tools:$PATH\n");
        std::fs::write(at, profile).unwrap();
        let brings = Brings::for_a_gateway(vec![]);
        let joining = place.set_up(join(&["atlas:7433"]), &brings);
        let joined = meh_testing::soon(joining).await;
        assert!(matches!(joined, Ok(Reached::Joined(_))));
        assert!(place.read("path").starts_with("/own/tools:"));
    }

    #[tokio::test]
    async fn what_ssh_says_is_put_plainly() {
        let place = Place::new();
        for (said, why) in [
            (
                "Warning: something\r\nssh: Could not resolve hostname atlas: Name or service not known\r\n",
                "ssh can't find it. Check the name, or type its address",
            ),
            (
                "ssh: connect to host atlas port 22: Connection refused\r\n",
                "connect to host atlas port 22: Connection refused",
            ),
            (
                "Host key verification failed.\r\n",
                "you didn't trust its key, so nothing was sent",
            ),
        ] {
            std::fs::write(place.0.join("refuses"), said).unwrap();
            let refused = place
                .set_up(join(&["atlas:7433"]), &Brings::for_a_gateway(vec![]))
                .await;
            assert_eq!(refused.unwrap_err(), SshError::Refused(why.into()));
        }
        let denied = "you@atlas: Permission denied (publickey,password).\r\n";
        let refused = why_not("you@atlas", denied);
        assert_eq!(refused, SshError::NotLetIn("you@atlas".into()));
        let changed =
            "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed.\n";
        let SshError::Refused(why) = why_not("you@atlas", changed) else {
            panic!("it was let in");
        };
        assert!(why.ends_with("run: ssh-keygen -R atlas"));
    }

    fn there(system: &str, user: &str, has: &str) -> There {
        There::read(&format!("meh-there {system} x86_64 {user} - {has} - - -")).unwrap()
    }

    #[test]
    fn only_a_device_without_a_newer_one_is_sent_a_mehd() {
        let carried = Carried {
            path: "mehd-linux-x64".into(),
            build: Build {
                file: "mehd-linux-x64".into(),
                version: "0.1.0-dev.2".into(),
                sum: "sum".into(),
                size: 7,
                ..Build::default()
            },
        };
        let brings = |there: &There| {
            let brings = there.wants().filter(|file| *file == carried.build.file);
            let order = order(there, &gateway(), brings.map(|_| &carried));
            order.map(|it| it.brings.is_some())
        };
        assert_eq!(brings(&there("Linux", "1000", "-")), Ok(true));
        assert_eq!(brings(&there("Linux", "1000", "0.1.0-dev.1")), Ok(true));
        assert_eq!(brings(&there("Linux", "1000", "0.1.0-dev.2")), Ok(false));
        assert_eq!(brings(&there("Darwin", "1000", "-")), Ok(false));
        assert_eq!(brings(&there("Linux", "0", "-")), Err(SshError::Root));
        assert!(brings(&there("FreeBSD", "1000", "-")).is_err());
        assert_eq!(There::read("meh-there Linux"), None);
    }

    #[test]
    fn the_way_ssh_got_in_is_tried_first() {
        let link = "https://10.0.0.2:7000/#ABC234,10.0.0.3:7000";
        let all = |at| addresses(link, Some(at));
        assert_eq!(
            all("fd7a::7"),
            ["[fd7a::7]:7000", "10.0.0.2:7000", "10.0.0.3:7000"]
        );
        let known = ["10.0.0.2:7000", "10.0.0.3:7000"];
        assert_eq!(all("10.0.0.2"), known, "it's in the link already");
        assert_eq!(all("127.0.0.1"), known, "that's this computer");
    }

    #[test]
    fn an_app_is_sent_to_the_gateway_of_a_device_that_has_one() {
        let end = |status: &str, said: &str, at: &str| {
            let line = format!("meh-there Linux x86_64 1000 - - {at} - -");
            let there = There::read(&line).unwrap();
            read_end(status, said, &gateway(), &there)
        };
        let its = |answers| {
            let gateway = "my atlas".to_owned();
            let problem = Problem::from("this device is taken")
                .because(Reason::HasAnotherGateway { gateway, answers });
            serde_json::json!({ "error": problem }).to_string()
        };
        let refused = end("1", &its(true), "10.0.0.2").unwrap_err();
        assert_eq!(refused, SshError::RunsFor("my atlas".into()));
        let refused = end("1", &its(false), "10.0.0.2").unwrap_err();
        assert!(matches!(refused, SshError::Said(_)), "{refused}");
    }

    #[test]
    fn a_gateway_only_its_own_device_can_reach_says_so_at_once() {
        let end = |link: &str, at: &str| {
            let line = format!("meh-there Linux x86_64 1000 - - {at} - -");
            let said = serde_json::json!({ "link": link }).to_string();
            read_end("0", &said, &gateway(), &There::read(&line).unwrap())
        };
        let alone = "https://127.0.0.1:7433/#K7Q4M2";
        assert_eq!(end(alone, "203.0.113.5").unwrap_err(), SshError::ShutIn);
        assert!(end(alone, "127.0.0.1").is_ok());
        assert!(end("https://10.0.0.2:7433/#K7Q4M2", "203.0.113.5").is_ok());
    }

    #[tokio::test]
    async fn only_our_own_ssh_can_ask_and_gets_the_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tell, mut news) = unbounded_channel();
        let passing = tokio::spawn(async move {
            pass_on_questions(listener, "ours", &tell).await;
        });
        let ask = |secret: &str, prompt: &str, hint: &str| {
            let (asks, prompt, hint) = (format!("{port} {secret}"), prompt.into(), hint.into());
            meh_telemetry::blocking(move || answer_from(&asks, prompt, hint))
        };
        assert_eq!(ask("another", "Password:", "").await.unwrap(), None);

        let asked = ask("ours", "you@atlas's password: ", "");
        let Some(News::Asks(question)) = news.recv().await else {
            panic!("nothing asked");
        };
        assert_eq!(question.words, "you@atlas's password");
        assert_eq!(question.kind, Kind::Secret);
        assert_eq!(question.label(), "Password for you@atlas");
        question.answer.send(Some("a \"b\" ü".into())).unwrap();
        assert_eq!(asked.await.unwrap().as_deref(), Some("a \"b\" ü"));
        assert!(matches!(news.recv().await, Some(News::Answered)));

        let prompt = "The authenticity of host 'atlas (10.0.0.2)' can't be established.\nED25519 key fingerprint is SHA256:abc/d+e.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ";
        let asked = ask("ours", prompt, "");
        let Some(News::Asks(question)) = news.recv().await else {
            panic!("nothing asked");
        };
        let key = "SHA256:abc/d+e".to_owned();
        assert_eq!(question.kind, Kind::Trust { key });
        drop(question);
        assert_eq!(asked.await.unwrap(), None);
        passing.abort();
    }
}
