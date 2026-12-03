use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tray_icon::menu::{Menu, MenuId, MenuItemKind};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Debug, Serialize)]
struct Entry {
    id: Option<String>,
    title: String,
    enabled: bool,
    separator: bool,
    checked: bool,
    children: Vec<Entry>,
}

fn entries(items: Vec<MenuItemKind>) -> Vec<Entry> {
    items
        .into_iter()
        .map(|item| {
            let (id, title, enabled, checked, children, separator) = match item {
                MenuItemKind::MenuItem(v) => (
                    Some(v.id().0.clone()),
                    v.text(),
                    v.is_enabled(),
                    false,
                    vec![],
                    false,
                ),
                MenuItemKind::Submenu(v) => (
                    None,
                    v.text(),
                    v.is_enabled(),
                    false,
                    entries(v.items()),
                    false,
                ),
                MenuItemKind::Predefined(_) => (None, String::new(), false, false, vec![], true),
                MenuItemKind::Check(v) => (
                    Some(v.id().0.clone()),
                    v.text(),
                    v.is_enabled(),
                    v.is_checked(),
                    vec![],
                    false,
                ),
                MenuItemKind::Icon(v) => (
                    Some(v.id().0.clone()),
                    v.text(),
                    v.is_enabled(),
                    false,
                    vec![],
                    false,
                ),
            };
            Entry {
                id,
                title,
                enabled,
                separator,
                checked,
                children,
            }
        })
        .collect()
}

fn enabled(items: &[Entry], id: &str) -> bool {
    items
        .iter()
        .any(|item| item.enabled && (item.id.as_deref() == Some(id) || enabled(&item.children, id)))
}

#[derive(Deserialize)]
#[serde(tag = "request", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Menu { claim: bool },
    Perform { session: String, id: String },
}

struct Pending {
    request: Request,
    reply: SyncSender<serde_json::Value>,
    expires: Instant,
}

pub struct Bridge {
    pending: Receiver<Pending>,
    stop: Arc<AtomicBool>,
    path: PathBuf,
    session: String,
    claimed: Option<Instant>,
    visible: bool,
}

impl Bridge {
    pub fn new(app: &str, context: egui::Context) -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?);
        let directory = home.join("Library/Application Support/Vale");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&directory)?;
        let metadata = fs::symlink_metadata(&directory)?;
        if !metadata.is_dir()
            || metadata.uid() != fs::metadata(&home)?.uid()
            || metadata.permissions().mode() & 0o077 != 0
        {
            return Err("Vale bridge directory must be private and owned by you".into());
        }
        let path = directory.join(format!("{app}.sock"));
        if let Ok(metadata) = fs::symlink_metadata(&path) {
            if !metadata.file_type().is_socket()
                || metadata.uid() != fs::metadata(&home)?.uid()
                || UnixStream::connect(&path).is_ok()
            {
                return Err("Vale bridge endpoint is already in use or invalid".into());
            }
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let (sender, pending) = mpsc::sync_channel(8);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        thread::Builder::new().name(format!("{app}-vale")).spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let reply = serve(&mut stream, &sender, &context).unwrap_or_else(|error| serde_json::json!({"ok": false, "error": error.to_string()}));
                        let _ = serde_json::to_writer(&mut stream, &reply);
                        let _ = stream.write_all(b"\n");
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(20)),
                    Err(_) => break,
                }
            }
        })?;
        Ok(Self {
            pending,
            stop,
            path,
            session: format!(
                "{}-{}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
            ),
            claimed: None,
            visible: true,
        })
    }

    pub fn poll(&mut self, menu: &Menu, title: String, tray: &tray_icon::TrayIcon) -> Vec<MenuId> {
        let items = entries(menu.items());
        let mut actions = Vec::new();
        for pending in self.pending.try_iter() {
            if Instant::now() >= pending.expires {
                continue;
            }
            let reply = match pending.request {
                Request::Menu { claim } => {
                    if claim {
                        self.claimed = Some(Instant::now());
                    }
                    serde_json::json!({"ok": true, "session": self.session, "title": title, "items": items})
                }
                Request::Perform { session, id }
                    if session == self.session && enabled(&items, &id) =>
                {
                    actions.push(MenuId::new(id));
                    serde_json::json!({"ok": true})
                }
                Request::Perform { .. } => {
                    serde_json::json!({"ok": false, "error": "Menu changed. Reopen it before trying again."})
                }
            };
            let _ = pending.reply.send(reply);
        }
        let visible = !self
            .claimed
            .is_some_and(|time| time.elapsed() < Duration::from_secs(5));
        if visible != self.visible && tray.set_visible(visible).is_ok() {
            self.visible = visible;
        }
        actions
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = fs::remove_file(&self.path);
    }
}

fn serve(
    stream: &mut UnixStream,
    sender: &SyncSender<Pending>,
    context: &egui::Context,
) -> Result<serde_json::Value> {
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut text = String::new();
    BufReader::new(&mut *stream)
        .take(1025)
        .read_line(&mut text)?;
    if text.len() > 1024 || !text.ends_with('\n') {
        return Err("Invalid Vale request".into());
    }
    let request = serde_json::from_str(&text)?;
    let (reply, receiver) = mpsc::sync_channel(1);
    sender.try_send(Pending {
        request,
        reply,
        expires: Instant::now() + Duration::from_millis(1500),
    })?;
    context.request_repaint();
    Ok(receiver.recv_timeout(Duration::from_millis(1600))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(enabled: bool) -> Entry {
        Entry {
            id: Some("pause".into()),
            title: "Pause".into(),
            enabled,
            separator: false,
            checked: false,
            children: vec![],
        }
    }

    #[test]
    fn stale_and_disabled_actions_cannot_be_dispatched() {
        assert!(enabled(&[action(true)], "pause"));
        assert!(!enabled(&[action(false)], "pause"));
        assert!(!enabled(&[action(true)], "resume"));
        let mut parent = action(false);
        parent.id = None;
        parent.children = vec![action(true)];
        assert!(!enabled(&[parent.clone()], "pause"));
        parent.enabled = true;
        assert!(enabled(&[parent], "pause"));
        assert!(
            serde_json::from_str::<Request>(
                r#"{"request":"perform","session":"s","id":"pause","path":"/tmp"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn transport_bounds_requests_and_waits_for_the_ui_acknowledgement() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let (sender, receiver) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || serve(&mut server, &sender, &egui::Context::default()));
        client
            .write_all(b"{\"request\":\"menu\",\"claim\":true}\n")
            .unwrap();
        let pending = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(matches!(pending.request, Request::Menu { claim: true }));
        pending.reply.send(serde_json::json!({"ok": true})).unwrap();
        assert_eq!(worker.join().unwrap().unwrap()["ok"], true);
        let (mut client, mut server) = UnixStream::pair().unwrap();
        client.write_all(&[b'x'; 1025]).unwrap();
        let (sender, _) = mpsc::sync_channel(1);
        assert!(serve(&mut server, &sender, &egui::Context::default()).is_err());
    }
}
