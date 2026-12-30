//! Ricelin: long-running session for the shell's Workshop tab. One Steam connection for as long as the tab is
//! open (Steam shows "Playing Wallpaper Engine" once, instead of flickering per command).
//!
//! stdin: one JSON request per line, `{"req": <any>, "cmd": "<command>", ...}`
//!   status                       -> {logged_on, account, persona}
//!   search  {query, query_type, days, page, tags, excluded_tags}
//!                                -> {total, page, results: [...]}
//!   details {ids: [..]}          -> {total, page, results: [...]} (with children = required items)
//!   inventory {ids?: [..]}       -> {subscribed: [..], installed: {id: folder}, downloading: {id: progress}}
//!   subscribe {ids: [..]}        -> {queued: [..]} at once; then "download" events
//!   unsubscribe {ids: [..]}      -> {unsubscribed: [..], errors: {id: message}}
//!   quit
//! stdout: replies `{"req", "ok": true, "data"}` / `{"req", "ok": false, "error"}` and events:
//!   {"event": "ready", account, persona}          once, after Steam connected
//!   {"event": "error", message}                   Steam unavailable (the session then exits)
//!   {"event": "names", names: {steam_id: name}}   creator names Steam loaded after a search
//!   {"event": "download", id, status, progress, message, folder, required_by?}
//!       status: subscribing | downloading | installed | error
//! The session ends when stdin closes. Downloads already handed to Steam keep going without it.
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use steamworks::{Client, ItemState, PersonaStateChange, PublishedFileId, SteamId};

use crate::policy;
use crate::search::{self, Page};
use crate::search_params::SearchParams;

const APP_ID: u32 = 431_960;
const TICK: Duration = Duration::from_millis(50);
const DOWNLOAD_TICK: Duration = Duration::from_millis(250);
/// Steam has not started a download it accepted: give up (upstream's rule)
const IDLE_LIMIT: Duration = Duration::from_secs(15);
/// Steam never answered a subscribe (connection lost): give up, as the one-shot command does
const SUBSCRIBE_LIMIT: Duration = Duration::from_secs(20);
const DOWNLOAD_LIMIT: Duration = Duration::from_mins(30);

/// Results of Steam callbacks, handed from the callback closures to the session loop
enum Internal {
    Page { req: Value, result: Result<Page, String> },
    Subscribed { id: u64, result: Result<(), String> },
    Children { id: u64, children: Vec<u64> },
    Unsubscribed { req: Value, id: u64, result: Result<(), String> },
    Persona(u64),
}

enum Stage {
    Subscribing,
    Downloading { idle_since: Option<Instant>, last: (u64, u64), reported: i64 },
}

struct Download {
    required_by: Option<u64>,
    stage: Stage,
    started: Instant,
}

/// What a look at a running download leads to
#[derive(Debug, PartialEq)]
enum Step {
    Quiet,
    Progress(i64),
    Failed(&'static str),
}

impl Download {
    /// Judges Steam's latest numbers; `active` is whether Steam works on the item or has it queued
    fn step(&mut self, now: Instant, active: bool, bytes: (u64, u64)) -> Step {
        let Stage::Downloading { idle_since, last, reported } = &mut self.stage else {
            let waited = now.duration_since(self.started);
            return if waited > SUBSCRIBE_LIMIT { Step::Failed("subscribe failed: Timeout") } else { Step::Quiet };
        };
        if bytes != *last {
            *last = bytes;
            *idle_since = None;
        }
        if active {
            *idle_since = None;
        }
        if now.duration_since(self.started) > DOWNLOAD_LIMIT {
            return Step::Failed("download timed out after 30 minutes");
        }
        if !active && now.duration_since(*idle_since.get_or_insert(now)) > IDLE_LIMIT {
            return Step::Failed("Steam did not start the download (is the account that owns Wallpaper Engine logged in?)");
        }
        let percent = (policy::progress_fraction(bytes.0, bytes.1) * 100.0).round() as i64;
        if percent == *reported {
            return Step::Quiet;
        }
        *reported = percent;
        Step::Progress(percent)
    }
}

struct PendingUnsubscribe {
    remaining: usize,
    done: Vec<String>,
    errors: serde_json::Map<String, Value>,
}

struct Session {
    client: Client,
    internal: Sender<Internal>,
    downloads: HashMap<u64, Download>,
    unsubscribes: HashMap<String, PendingUnsubscribe>,
    /// owners we asked Steam about and still wait for
    pending_names: HashSet<u64>,
    names_ready: serde_json::Map<String, Value>,
    last_download_tick: Instant,
}

fn emit(line: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn reply(req: &Value, data: &Value) {
    emit(&json!({"req": req, "ok": true, "data": data}));
}

fn fail(req: &Value, error: &str) {
    emit(&json!({"req": req, "ok": false, "error": error}));
}

fn ids_of(request: &Value) -> Vec<u64> {
    request
        .get("ids")
        .and_then(Value::as_array)
        .map(|ids| {
            ids.iter()
                .filter_map(|id| id.as_u64().or_else(|| id.as_str().and_then(|text| text.parse().ok())))
                .collect()
        })
        .unwrap_or_default()
}

/// One request, checked as far as possible without Steam
#[derive(Debug, PartialEq)]
enum Command {
    Status,
    Search(SearchParams),
    Details(Vec<u64>),
    Inventory(Vec<u64>),
    Subscribe(Vec<u64>),
    Unsubscribe(Vec<u64>),
    Quit,
}

/// The line's "req" (null if it has none) and its command, or what is wrong with it
fn parse_request(line: &str) -> (Value, Result<Command, String>) {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(error) => return (Value::Null, Err(format!("bad request: {error}"))),
    };
    let ids = ids_of(&request);
    let command = match request.get("cmd").and_then(Value::as_str).unwrap_or("") {
        "status" => Ok(Command::Status),
        "search" => Ok(Command::Search(SearchParams::decode(&request))),
        "details" => Ok(Command::Details(ids)),
        "inventory" => Ok(Command::Inventory(ids)),
        "subscribe" if ids.is_empty() => Err("subscribe needs ids".into()),
        "subscribe" => Ok(Command::Subscribe(ids)),
        "unsubscribe" if ids.is_empty() => Err("unsubscribe needs ids".into()),
        "unsubscribe" => Ok(Command::Unsubscribe(ids)),
        "quit" => Ok(Command::Quit),
        other => Err(format!("unknown command {other:?}")),
    };
    (request.get("req").cloned().unwrap_or(Value::Null), command)
}

/// The dependency a Wallpaper Engine preset names in its project.json (its base wallpaper), if any
fn project_dependency(folder: &str) -> Option<u64> {
    let text = std::fs::read_to_string(Path::new(folder).join("project.json")).ok()?;
    let project: Value = serde_json::from_str(&text).ok()?;
    match project.get("dependency")? {
        Value::String(id) => id.parse().ok(),
        Value::Number(id) => id.as_u64(),
        _ => None,
    }
}

impl Session {
    fn installed_folder(&self, item: PublishedFileId) -> Option<String> {
        let state = self.client.ugc().item_state(item);
        policy::install_complete(
            state.contains(ItemState::INSTALLED),
            state.contains(ItemState::DOWNLOADING),
            state.contains(ItemState::NEEDS_UPDATE),
        )
        .then(|| self.client.ugc().item_install_info(item).map(|info| info.folder))
        .flatten()
    }

    fn download_event(&self, id: u64, status: &str, progress: f64, message: &str, folder: &str) {
        let mut event = json!({
            "event": "download", "id": id.to_string(), "status": status, "progress": progress,
            "message": message, "folder": folder,
        });
        if let Some(parent) = self.downloads.get(&id).and_then(|download| download.required_by) {
            event["required_by"] = json!(parent.to_string());
        }
        emit(&event);
    }

    fn handle_request(&mut self, line: &str) -> bool {
        let (req, command) = parse_request(line);
        match command {
            Err(error) => fail(&req, &error),
            Ok(Command::Status) => reply(&req, &self.status()),
            Ok(Command::Search(params)) => {
                let internal = self.internal.clone();
                search::start_search(&self.client, &params, move |result| {
                    let _ = internal.send(Internal::Page { req, result });
                });
            }
            Ok(Command::Details(ids)) => {
                let internal = self.internal.clone();
                search::start_details(&self.client, &ids, move |result| {
                    let _ = internal.send(Internal::Page { req, result });
                });
            }
            Ok(Command::Inventory(ids)) => reply(&req, &self.inventory(&ids)),
            Ok(Command::Subscribe(ids)) => {
                for id in &ids {
                    self.queue_download(*id, None);
                }
                reply(&req, &json!({"queued": ids.iter().map(u64::to_string).collect::<Vec<_>>()}));
            }
            Ok(Command::Unsubscribe(ids)) => self.unsubscribe(&req, &ids),
            Ok(Command::Quit) => return false,
        }
        true
    }

    fn status(&self) -> Value {
        json!({
            "logged_on": self.client.user().logged_on(),
            "account": self.client.user().steam_id().raw().to_string(),
            "persona": self.client.friends().name(),
        })
    }

    fn inventory(&self, ids: &[u64]) -> Value {
        let subscribed: Vec<PublishedFileId> = self.client.ugc().subscribed_items(true);
        let check: Vec<PublishedFileId> =
            if ids.is_empty() { subscribed.clone() } else { ids.iter().copied().map(PublishedFileId).collect() };
        let mut installed = serde_json::Map::new();
        for item in check {
            if let Some(folder) = self.installed_folder(item) {
                installed.insert(item.0.to_string(), json!(folder));
            }
        }
        let downloading: serde_json::Map<String, Value> = self
            .downloads
            .keys()
            .map(|id| {
                let (current, total) =
                    self.client.ugc().item_download_info(PublishedFileId(*id)).unwrap_or((0, 0));
                (id.to_string(), json!(policy::progress_fraction(current, total)))
            })
            .collect();
        json!({
            "subscribed": subscribed.iter().map(|item| item.0.to_string()).collect::<Vec<_>>(),
            "installed": installed,
            "downloading": downloading,
        })
    }

    fn queue_download(&mut self, id: u64, required_by: Option<u64>) {
        if self.downloads.contains_key(&id) {
            return;
        }
        self.downloads.insert(id, Download { required_by, stage: Stage::Subscribing, started: Instant::now() });
        let message = if required_by.is_some() { "Subscribing to a required item..." } else { "Subscribing..." };
        self.download_event(id, "subscribing", 0.0, message, "");
        let internal = self.internal.clone();
        self.client.ugc().subscribe_item(PublishedFileId(id), move |result| {
            let _ = internal.send(Internal::Subscribed { id, result: result.map_err(|error| format!("{error:?}")) });
        });
        // its required items (Steam "children"): presets need their base wallpaper
        let internal = self.internal.clone();
        search::start_details(&self.client, &[id], move |result| {
            let children = result
                .ok()
                .and_then(|page| page.results.into_iter().next())
                .and_then(|item| item.get("children").cloned())
                .and_then(|children| serde_json::from_value::<Vec<String>>(children).ok())
                .unwrap_or_default()
                .into_iter()
                .filter_map(|child| child.parse().ok())
                .collect();
            let _ = internal.send(Internal::Children { id, children });
        });
    }

    /// queue a required item unless it is already installed and subscribed
    fn require(&mut self, parent: u64, child: u64) {
        let subscribed = self.client.ugc().item_state(PublishedFileId(child)).contains(ItemState::SUBSCRIBED);
        if subscribed && self.installed_folder(PublishedFileId(child)).is_some() {
            return;
        }
        self.queue_download(child, Some(parent));
    }

    fn unsubscribe(&mut self, req: &Value, ids: &[u64]) {
        let key = req.to_string();
        self.unsubscribes
            .insert(key, PendingUnsubscribe { remaining: ids.len(), done: Vec::new(), errors: serde_json::Map::new() });
        for &id in ids {
            let internal = self.internal.clone();
            let req = req.clone();
            self.client.ugc().unsubscribe_item(PublishedFileId(id), move |result| {
                let _ = internal
                    .send(Internal::Unsubscribed { req, id, result: result.map_err(|error| format!("{error:?}")) });
            });
        }
    }

    fn handle_internal(&mut self, message: Internal) {
        match message {
            Internal::Page { req, result } => match result {
                Ok(page) => {
                    self.request_names(&page.unknown_owners);
                    reply(&req, &json!(page));
                }
                Err(error) => fail(&req, &error),
            },
            Internal::Subscribed { id, result } => match result {
                Err(error) => {
                    self.download_event(id, "error", 0.0, &format!("subscribe failed: {error}"), "");
                    self.downloads.remove(&id);
                }
                Ok(()) => {
                    if !self.client.ugc().download_item(PublishedFileId(id), true) {
                        self.download_event(id, "error", 0.0, "Steam rejected the download", "");
                        self.downloads.remove(&id);
                    } else if let Some(download) = self.downloads.get_mut(&id) {
                        download.stage = Stage::Downloading { idle_since: None, last: (0, 0), reported: -1 };
                    }
                }
            },
            Internal::Children { id, children } => {
                for child in children {
                    self.require(id, child);
                }
            }
            Internal::Unsubscribed { req, id, result } => {
                let key = req.to_string();
                let Some(pending) = self.unsubscribes.get_mut(&key) else { return };
                match result {
                    Ok(()) => pending.done.push(id.to_string()),
                    Err(error) => {
                        pending.errors.insert(id.to_string(), json!(error));
                    }
                }
                pending.remaining -= 1;
                if pending.remaining == 0
                    && let Some(pending) = self.unsubscribes.remove(&key)
                {
                    reply(&req, &json!({"unsubscribed": pending.done, "errors": pending.errors}));
                }
            }
            Internal::Persona(owner) => {
                if self.pending_names.remove(&owner) {
                    let name = search::cached_name(&self.client, owner);
                    if !name.is_empty() {
                        self.names_ready.insert(owner.to_string(), json!(name));
                    }
                }
            }
        }
    }

    fn request_names(&mut self, owners: &[u64]) {
        for &owner in owners {
            if self.pending_names.contains(&owner) {
                continue;
            }
            // false: Steam already has it (no callback will come)
            if self.client.friends().request_user_information(SteamId::from_raw(owner), true) {
                self.pending_names.insert(owner);
            } else {
                let name = search::cached_name(&self.client, owner);
                if !name.is_empty() {
                    self.names_ready.insert(owner.to_string(), json!(name));
                }
            }
        }
    }

    fn tick_downloads(&mut self) {
        let ids: Vec<u64> = self.downloads.keys().copied().collect();
        let mut finished = Vec::new();
        let mut required = Vec::new();
        for id in ids {
            let item = PublishedFileId(id);
            let Some(download) = self.downloads.get(&id) else { continue };
            if matches!(download.stage, Stage::Downloading { .. })
                && let Some(folder) = self.installed_folder(item)
            {
                self.download_event(id, "installed", 1.0, "Installed", &folder);
                if let Some(dependency) = project_dependency(&folder) {
                    required.push((id, dependency));
                }
                finished.push(id);
                continue;
            }
            let state = self.client.ugc().item_state(item);
            let (current, total) = self.client.ugc().item_download_info(item).unwrap_or((0, 0));
            let active = policy::download_active(
                state.contains(ItemState::DOWNLOADING),
                state.contains(ItemState::DOWNLOAD_PENDING),
                total,
            );
            let progress = policy::progress_fraction(current, total);
            let Some(download) = self.downloads.get_mut(&id) else { continue };
            match download.step(Instant::now(), active, (current, total)) {
                Step::Quiet => {}
                Step::Progress(percent) => {
                    self.download_event(id, "downloading", progress, &format!("Downloading {percent}%"), "");
                }
                Step::Failed(error) => {
                    self.download_event(id, "error", progress, error, "");
                    finished.push(id);
                }
            }
        }
        for id in finished {
            self.downloads.remove(&id);
        }
        for (parent, child) in required {
            self.require(parent, child);
        }
    }

    fn flush_names(&mut self) {
        if !self.names_ready.is_empty() {
            let names = std::mem::take(&mut self.names_ready);
            emit(&json!({"event": "names", "names": names}));
        }
    }
}

/// Passes on every line that is not blank, then None once the input ends
fn read_lines(input: impl BufRead, sender: &Sender<Option<String>>) {
    for line in input.split(b'\n') {
        let Ok(line) = line else { break };
        // bytes that are not UTF-8 make a bad request, not the end of the session
        let line = String::from_utf8_lossy(&line);
        let line = line.trim();
        if !line.is_empty() && sender.send(Some(line.to_string())).is_err() {
            return;
        }
    }
    let _ = sender.send(None);
}

fn spawn_stdin() -> Receiver<Option<String>> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || read_lines(std::io::stdin().lock(), &sender));
    receiver
}

/// Handles the lines that have arrived; false once the session must end (stdin closed, or `handle` said so)
fn drain_input(input: &Receiver<Option<String>>, mut handle: impl FnMut(&str) -> bool) -> bool {
    loop {
        match input.try_recv() {
            Ok(Some(line)) => {
                if !handle(&line) {
                    return false;
                }
            }
            Ok(None) | Err(TryRecvError::Disconnected) => return false,
            Err(TryRecvError::Empty) => return true,
        }
    }
}

pub fn run() -> i32 {
    let client = match Client::init_app(APP_ID) {
        Ok(client) => client,
        Err(error) => {
            emit(&json!({"event": "error", "message": format!(
                "Steam is not running, or the account does not own Wallpaper Engine ({error})"
            )}));
            return 1;
        }
    };
    if !client.user().logged_on() {
        emit(&json!({"event": "error", "message": "Steam is running but not logged in"}));
        return 1;
    }

    let (internal, internal_receiver) = channel();
    let persona = internal.clone();
    let _persona_callback = client.register_callback(move |change: PersonaStateChange| {
        let _ = persona.send(Internal::Persona(change.steam_id.raw()));
    });
    let mut session = Session {
        client,
        internal,
        downloads: HashMap::new(),
        unsubscribes: HashMap::new(),
        pending_names: HashSet::new(),
        names_ready: serde_json::Map::new(),
        last_download_tick: Instant::now(),
    };
    let status = session.status();
    emit(&json!({"event": "ready", "account": status["account"], "persona": status["persona"]}));

    let input = spawn_stdin();
    loop {
        session.client.run_callbacks();
        while let Ok(message) = internal_receiver.try_recv() {
            session.handle_internal(message);
        }
        if !drain_input(&input, |line| session.handle_request(line)) {
            return 0;
        }
        if session.last_download_tick.elapsed() >= DOWNLOAD_TICK {
            session.last_download_tick = Instant::now();
            session.tick_downloads();
        }
        session.flush_names();
        std::thread::sleep(TICK);
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
