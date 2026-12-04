//! The Hark system tray icon. A click opens a native menu whose items send typed
//! actions to the daemon; the daemon alone owns dictation, pasting, the glossary
//! and opening the browser.
use ksni::{MenuItem, Tray, TrayMethods, menu::StandardItem};
use std::time::Duration;
use tokio::sync::{mpsc, watch};

/// An action chosen from the tray menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAction {
    PasteLast,
    TeachName,
    /// Opens the gateway's glossary page in the default browser.
    OpenGlossary,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Activity {
    #[default]
    Ready,
    Recording,
    /// Uploading, pasting or teaching.
    Working,
}
/// What the menu shows; the daemon publishes it after every event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub activity: Activity,
    /// A dictation is remembered for "Paste last dictation".
    pub has_last: bool,
}
pub const PASTE_LAST: &str = "Paste last dictation";
pub const TEACH_NAME: &str = "Teach selected name";
pub const EDIT_GLOSSARY: &str = "Edit glossary";
const ICON: &str = "audio-input-microphone";

struct HarkTray {
    status: Status,
    keys: String,
    actions: mpsc::Sender<TextAction>,
}
impl HarkTray {
    fn item(&self, label: &str, enabled: bool, action: TextAction) -> MenuItem<Self> {
        StandardItem {
            label: label.into(),
            enabled,
            // A click on a stale (greyed) item still reaches the daemon, which
            // re-checks and explains; a full queue means a click is already pending.
            activate: Box::new(move |tray: &mut Self| {
                let _ = tray.actions.try_send(action);
            }),
            ..Default::default()
        }
        .into()
    }
}
impl Tray for HarkTray {
    const MENU_ON_ACTIVATE: bool = true;
    fn id(&self) -> String {
        "hark".into()
    }
    fn title(&self) -> String {
        "Hark".into()
    }
    fn icon_name(&self) -> String {
        ICON.into()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            icon_name: ICON.into(),
            title: "Hark dictation".into(),
            description: description(self.status, &self.keys),
            icon_pixmap: vec![],
        }
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let ready = self.status.activity == Activity::Ready;
        vec![
            self.item(
                PASTE_LAST,
                ready && self.status.has_last,
                TextAction::PasteLast,
            ),
            self.item(TEACH_NAME, ready, TextAction::TeachName),
            // Only opens a browser, so it stays available while Hark is busy.
            self.item(EDIT_GLOSSARY, true, TextAction::OpenGlossary),
        ]
    }
    fn watcher_online(&self) {
        eprintln!("tray: status notifier watcher available; icon registered");
    }
    fn watcher_offline(&self, reason: ksni::OfflineReason) -> bool {
        eprintln!("tray: status notifier watcher unavailable ({reason:?}); waiting for it");
        true // Keep serving; ksni re-registers when the watcher returns.
    }
}
fn description(status: Status, keys: &str) -> String {
    let state = match status.activity {
        Activity::Ready if status.has_last => "Ready.",
        Activity::Ready => "Ready. Nothing to paste yet.",
        Activity::Recording => "Recording.",
        Activity::Working => "Working on the last request.",
    };
    format!("{state} Dictate with {keys}. Click the icon to paste, teach or edit names.")
}
/// "Ctrl+Space (clean) or Ctrl+Shift+Space (raw)"
pub fn dictation_keys(shortcuts: &[crate::config::Shortcut]) -> String {
    shortcuts
        .iter()
        .map(|s| format!("{} ({})", s.key, s.mode))
        .collect::<Vec<_>>()
        .join(" or ")
}

/// Serves the tray for the daemon's lifetime. Failures are logged and retried;
/// they never reach dictation. Ends when the daemon drops the status sender.
pub fn spawn(
    mut status: watch::Receiver<Status>,
    keys: String,
    actions: mpsc::Sender<TextAction>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut delay = Duration::from_secs(1);
        loop {
            let tray = HarkTray {
                status: *status.borrow_and_update(),
                keys: keys.clone(),
                actions: actions.clone(),
            };
            // Require an initial registration so a watcher starting alongside
            // Hark cannot slip between a failed registration and subscription.
            let handle = match tray.spawn().await {
                Ok(handle) => handle,
                Err(e) => {
                    eprintln!("tray unavailable: {e}; retrying in {} s", delay.as_secs());
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(60));
                    continue;
                }
            };
            delay = Duration::from_secs(1);
            eprintln!("tray: icon offered to the system tray");
            let mut alive = tokio::time::interval(Duration::from_secs(5));
            loop {
                tokio::select! {
                    changed = status.changed() => {
                        if changed.is_err() {
                            handle.shutdown().await;
                            return;
                        }
                        let next = *status.borrow_and_update();
                        if handle.update(|t| t.status = next).await.is_none() {
                            break;
                        }
                    }
                    _ = alive.tick() => if handle.is_closed() { break },
                }
            }
            eprintln!("tray service stopped; restarting it");
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::HashMap,
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        sync::{Arc, Mutex},
    };
    use zbus::zvariant::{OwnedValue, Value};

    #[test]
    fn menu_greys_paste_without_text_and_text_actions_while_busy() {
        let (tx, _rx) = mpsc::channel(1);
        let mut tray = HarkTray {
            status: Status::default(),
            keys: "Ctrl+Space (clean)".into(),
            actions: tx,
        };
        let enabled = |tray: &HarkTray| -> Vec<(String, bool)> {
            tray.menu()
                .into_iter()
                .map(|item| match item {
                    MenuItem::Standard(i) => (i.label, i.enabled),
                    _ => panic!("only standard items"),
                })
                .collect()
        };
        assert_eq!(
            enabled(&tray),
            [
                (PASTE_LAST.into(), false),
                (TEACH_NAME.into(), true),
                (EDIT_GLOSSARY.into(), true)
            ]
        );
        assert!(tray.tool_tip().description.contains("Nothing to paste yet"));
        tray.status.has_last = true;
        assert_eq!(
            enabled(&tray),
            [
                (PASTE_LAST.into(), true),
                (TEACH_NAME.into(), true),
                (EDIT_GLOSSARY.into(), true)
            ]
        );
        for activity in [Activity::Recording, Activity::Working] {
            tray.status.activity = activity;
            assert_eq!(
                enabled(&tray),
                [
                    (PASTE_LAST.into(), false),
                    (TEACH_NAME.into(), false),
                    (EDIT_GLOSSARY.into(), true)
                ]
            );
        }
        let tip = tray.tool_tip();
        assert_eq!(tip.title, "Hark dictation");
        assert!(tip.description.contains("Dictate with Ctrl+Space (clean)."));
    }

    #[test]
    fn dictation_keys_lists_every_shortcut() {
        let c = crate::config::Config::default();
        assert_eq!(
            dictation_keys(&c.shortcuts),
            "Ctrl+Space (clean) or Ctrl+Shift+Space (raw)"
        );
    }

    struct Bus(std::process::Child, String);
    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn private_bus() -> Bus {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("private test dbus-daemon");
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Bus(child, address.trim().into())
    }
    type Registered = Arc<Mutex<Vec<String>>>;
    struct Watcher(Registered);
    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        async fn register_status_notifier_item(
            &self,
            service: &str,
            #[zbus(header)] header: zbus::message::Header<'_>,
        ) {
            let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
            self.0.lock().unwrap().push(format!("{service} {sender}"));
        }
        async fn register_status_notifier_host(&self, _service: &str) {}
        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }
    }
    async fn watcher(address: &str, registered: Registered) -> zbus::Connection {
        zbus::connection::Builder::address(address)
            .unwrap()
            .name("org.kde.StatusNotifierWatcher")
            .unwrap()
            .serve_at("/StatusNotifierWatcher", Watcher(registered))
            .unwrap()
            .build()
            .await
            .unwrap()
    }
    async fn until<F: Fn() -> bool>(what: &str, ready: F) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !ready() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
    }
    type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
    /// (id, label, enabled) of each top-level item, read as a tray host would.
    async fn items(menu: &zbus::Proxy<'_>) -> Vec<(i32, String, bool)> {
        let (_, (_, _, children)): (u32, Layout) = menu
            .call("GetLayout", &(0i32, -1i32, Vec::<String>::new()))
            .await
            .unwrap();
        children
            .into_iter()
            .map(|child| {
                let (id, props, _): Layout = Value::from(child).downcast().unwrap();
                let label: String = props["label"].try_clone().unwrap().try_into().unwrap();
                let enabled = props
                    .get("enabled")
                    .map(|v| bool::try_from(v.try_clone().unwrap()).unwrap())
                    .unwrap_or(true);
                (id, label, enabled)
            })
            .collect()
    }

    /// ksni only uses the session bus, so this runs in a child test process whose
    /// DBUS_SESSION_BUS_ADDRESS is a private dbus-daemon. Never the live desktop bus.
    #[test]
    fn menu_round_trip_and_watcher_restart_on_private_bus() {
        let bus = private_bus();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tray::tests::private_bus_child",
                "--ignored",
                "--nocapture",
            ])
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.1)
            .env("HARK_TRAY_TEST_BUS", &bus.1)
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}");
        // The filter must have run the child, not matched nothing.
        assert!(stdout.contains("test result: ok. 1 passed"), "{stdout}");
    }

    #[tokio::test]
    #[ignore = "run by menu_round_trip_and_watcher_restart_on_private_bus"]
    async fn private_bus_child() {
        let address = std::env::var("HARK_TRAY_TEST_BUS").expect("only run via the parent test");
        assert_eq!(
            std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap(),
            address,
            "refusing to touch a non-private session bus"
        );
        // No watcher yet: the tray must still start and wait, not fail.
        let (status_tx, status_rx) = watch::channel(Status::default());
        let (action_tx, mut actions) = mpsc::channel(1);
        let task = spawn(status_rx, "Ctrl+Space (clean)".into(), action_tx);
        let host = zbus::connection::Builder::address(address.as_str())
            .unwrap()
            .build()
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!task.is_finished());

        // The watcher appears: the item registers with it.
        let registered = Registered::default();
        let first = watcher(&address, registered.clone()).await;
        until("registration", || registered.lock().unwrap().len() == 1).await;
        let entry = registered.lock().unwrap()[0].clone();
        let (service, _) = entry.split_once(' ').unwrap();
        let item = zbus::Proxy::new(
            &host,
            service.to_owned(),
            "/StatusNotifierItem",
            "org.kde.StatusNotifierItem",
        )
        .await
        .unwrap();
        assert!(item.get_property::<bool>("ItemIsMenu").await.unwrap());
        assert_eq!(
            item.get_property::<String>("IconName").await.unwrap(),
            "audio-input-microphone"
        );
        let menu_path: zbus::zvariant::OwnedObjectPath = item.get_property("Menu").await.unwrap();
        let menu = zbus::Proxy::new(
            &host,
            service.to_owned(),
            menu_path,
            "com.canonical.dbusmenu",
        )
        .await
        .unwrap();
        let menu_items = items(&menu).await;
        let labels: Vec<_> = menu_items
            .iter()
            .map(|(_, l, e)| (l.as_str(), *e))
            .collect();
        assert_eq!(
            labels,
            [
                (PASTE_LAST, false),
                (TEACH_NAME, true),
                (EDIT_GLOSSARY, true)
            ]
        );

        // A host's click arrives at the daemon as a typed action.
        let teach = menu_items[1].0;
        menu.call::<_, _, ()>("Event", &(teach, "clicked", Value::from(0i32), 0u32))
            .await
            .unwrap();
        let action = tokio::time::timeout(Duration::from_secs(2), actions.recv())
            .await
            .unwrap();
        assert_eq!(action, Some(TextAction::TeachName));

        // Daemon state greys and ungreys the text actions; Edit glossary stays.
        status_tx.send_replace(Status {
            activity: Activity::Working,
            has_last: true,
        });
        tokio::time::timeout(Duration::from_secs(2), async {
            while items(&menu)
                .await
                .iter()
                .any(|(_, l, e)| *e && l != EDIT_GLOSSARY)
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("busy state never greyed the text actions");
        let busy = items(&menu).await;
        assert_eq!(busy[2].1, EDIT_GLOSSARY);
        assert!(busy[2].2, "Edit glossary must stay enabled while busy");
        menu.call::<_, _, ()>("Event", &(busy[2].0, "clicked", Value::from(0i32), 0u32))
            .await
            .unwrap();
        let action = tokio::time::timeout(Duration::from_secs(2), actions.recv())
            .await
            .unwrap();
        assert_eq!(action, Some(TextAction::OpenGlossary));
        status_tx.send_replace(Status {
            activity: Activity::Ready,
            has_last: true,
        });
        tokio::time::timeout(Duration::from_secs(2), async {
            while !items(&menu).await.iter().all(|(_, _, e)| *e) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("ready state never enabled the menu");
        let paste = items(&menu).await[0].0;
        menu.call::<_, _, ()>("Event", &(paste, "clicked", Value::from(0i32), 0u32))
            .await
            .unwrap();
        let action = tokio::time::timeout(Duration::from_secs(2), actions.recv())
            .await
            .unwrap();
        assert_eq!(action, Some(TextAction::PasteLast));

        // Plasma restarts: the watcher goes away and a new one appears.
        drop(first);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let again = Registered::default();
        let _second = watcher(&address, again.clone()).await;
        until("re-registration", || again.lock().unwrap().len() == 1).await;
        assert!(again.lock().unwrap()[0].starts_with(service));

        // Dropping the daemon's status sender ends the tray.
        drop(status_tx);
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }
}
