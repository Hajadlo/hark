use crate::{
    audio,
    config::Config,
    feedback, hotkeys,
    insert::{self, PasteKind},
    overlay,
    state::{Effect, Gestures},
    tray::{self, TextAction},
    upload::Uploader,
};
use anyhow::{Context, Result};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

#[derive(Clone)]
struct Pending {
    wav: Vec<u8>,
    mode: String,
}
#[derive(Default)]
struct Uploads {
    pending: Option<Pending>,
    in_flight: bool,
}
impl Uploads {
    fn discard(&mut self) {
        self.pending = None;
    }
    fn new_recording(&mut self) {
        self.discard();
    }
    fn begin(&mut self, pending: Pending) -> bool {
        // All daemon WAVs are our canonical 44-byte header, 16 kHz mono PCM16.
        if pending.wav.len() < 44 + crate::wav::RATE as usize / 5 * 2 {
            return false;
        }
        self.pending = Some(pending);
        self.in_flight = true;
        true
    }
    fn complete(&mut self, consume: bool, gestures: &mut Gestures) {
        self.in_flight = false;
        if consume {
            self.pending = None;
        }
        // A terminal rejection consumes audio; retryable failures keep it independent of readiness.
        gestures.ready();
    }
    fn retry(&mut self, gestures: &mut Gestures) -> (Effect, Option<Pending>) {
        if self.in_flight || !gestures.is_ready() {
            return (Effect::Busy, None);
        }
        let pending = self.pending.clone();
        if pending.is_some() {
            self.in_flight = true;
            gestures.busy();
        }
        (Effect::None, pending)
    }
}
fn upload(uploader: Uploader, pending: Pending, tx: mpsc::Sender<Result<String>>) {
    tokio::spawn(async move {
        let result = uploader.transcribe(&pending.wav, &pending.mode).await;
        let _ = tx.send(result).await;
    });
}
/// A tray menu click arrives while the menu is still closing; this leaves time
/// for it to close and for keyboard focus to return to the window it came from.
const MENU_SETTLE: Duration = Duration::from_millis(300);
fn start_insertion<F>(tx: mpsc::Sender<Result<()>>, settle: Duration, work: F)
where
    F: FnOnce(insert::Deadline) -> Result<()> + Send + 'static,
{
    tokio::spawn(async move {
        tokio::time::sleep(settle).await;
        let _ = tx.send(insert::bounded_insertion(work).await).await;
    });
}
type SharedKeyboard = Arc<Mutex<insert::Keyboard>>;
/// Starts the bounded clipboard paste of `text`; false when it was only printed.
fn begin_insertion(
    keyboard: &Option<SharedKeyboard>,
    test_insertion: bool,
    delay: u64,
    settle: Duration,
    tx: &mpsc::Sender<Result<()>>,
    text: String,
    kind: PasteKind,
) -> bool {
    if let Some(k) = keyboard {
        let keyboard = k.clone();
        start_insertion(tx.clone(), settle, move |deadline| {
            let mut k = keyboard
                .try_lock()
                .map_err(|_| anyhow::anyhow!("insertion keyboard is still busy"))?;
            insert::insert(&text, &mut k, delay, deadline, kind)
        });
        true
    } else if test_insertion {
        start_insertion(tx.clone(), settle, move |deadline| {
            insert::insert_print(text, delay, deadline)
        });
        true
    } else {
        println!("{text}");
        false
    }
}
/// The last nonempty transcript the server returned. Memory only: never written
/// to disk, kept through later errors and "nothing heard", lost on restart.
#[derive(Default)]
struct LastText(Option<String>);
impl LastText {
    fn record(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.0 = Some(text.to_owned());
        }
    }
}
#[derive(Debug, PartialEq)]
enum Plan {
    Busy,
    NothingToPaste,
    Paste(String),
    Teach,
    OpenGlossary,
}
/// Text actions never start, stop or queue behind dictation, uploads or
/// another clipboard operation. Opening the glossary page touches none of
/// them, so it runs even while Hark is busy.
fn plan(action: TextAction, idle: bool, last: &LastText) -> Plan {
    match action {
        TextAction::OpenGlossary => Plan::OpenGlossary,
        _ if !idle => Plan::Busy,
        TextAction::PasteLast => last.0.clone().map_or(Plan::NothingToPaste, Plan::Paste),
        TextAction::TeachName => Plan::Teach,
    }
}
/// What the tray menu shows for the daemon's current state.
fn tray_status(recording: bool, idle: bool, last: &LastText) -> tray::Status {
    tray::Status {
        activity: if recording {
            tray::Activity::Recording
        } else if idle {
            tray::Activity::Ready
        } else {
            tray::Activity::Working
        },
        has_last: last.0.is_some(),
    }
}
/// The server's term rules (docs/api.md), checked before sending; never echoes the text.
fn glossary_term(selection: &str) -> Result<String> {
    let term = selection.trim();
    anyhow::ensure!(
        (1..=64).contains(&term.chars().count())
            && !term.chars().any(char::is_control)
            && !term.contains(',')
            && !term.contains(": ")
            && !term.starts_with('#'),
        "select one name: 1–64 characters on one line, no commas"
    );
    Ok(term.to_owned())
}
/// The gateway's owner-authenticated glossary page; carries no token or text.
fn glossary_url(base: &str) -> String {
    format!("{base}/#glossary")
}
/// Asks the desktop's default handler to open `url`, off the daemon loop.
fn open_in_browser(program: &str, url: String, tx: mpsc::Sender<Result<()>>) {
    let program = program.to_owned();
    tokio::spawn(async move {
        let result = async {
            let status = tokio::process::Command::new(&program)
                .arg(&url)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .status()
                .await
                .with_context(|| format!("could not run {program}"))?;
            anyhow::ensure!(status.success(), "{program} failed ({status})");
            Ok(())
        }
        .await;
        let _ = tx.send(result).await;
    });
}
/// Some(added) after the POST; None when nothing was selected (nothing is sent).
fn teach(uploader: Uploader, tx: mpsc::Sender<Result<Option<bool>>>) {
    tokio::spawn(async move {
        let result: Result<Option<bool>> = async {
            let selection = tokio::task::spawn_blocking(insert::primary_selection).await??;
            match selection {
                Some(selection) => uploader
                    .add_term(&glossary_term(&selection)?)
                    .await
                    .map(Some),
                None => Ok(None),
            }
        }
        .await;
        let _ = tx.send(result).await;
    });
}
pub async fn run(c: Config, test_insertion: bool) -> Result<()> {
    for key in c.legacy_keys() {
        eprintln!("warning: {key} is no longer used; Paste and Teach are in the Hark tray menu");
    }
    let uploader = Uploader::new(&c)?;
    let (action_tx, mut actions) = mpsc::channel(16);
    let notifications = feedback::Notifications::new(action_tx);
    let (event_tx, mut events) = mpsc::channel(64);
    let test_daemon = c.device == "test" && c.insert == "print";
    let backend = if test_daemon {
        hotkeys::Backend::bind_test(&c.shortcuts, event_tx).await?
    } else {
        hotkeys::Backend::bind(&c.shortcuts, event_tx).await?
    };
    // Wait for Handy before creating a virtual keyboard; startup must not churn
    // libinput devices on the live desktop while Handy owns the default chords.
    let keyboard = if c.insert == "paste" {
        Some(Arc::new(Mutex::new(
            tokio::task::spawn_blocking(insert::Keyboard::new).await??,
        )))
    } else {
        None
    };
    let (insert_tx, mut inserted) = mpsc::channel::<Result<()>>(1);
    let mut inserting = false;
    let overlay = overlay::Overlay::new(c.overlay, c.overlay_output.clone());
    let (done_tx, mut done) = mpsc::channel::<Result<String>>(1);
    let mut gestures = Gestures::new(c.tap_ms);
    let clock = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    let mut recording: Option<audio::Recording> = None;
    let mut mode = String::new();
    let mut uploads = Uploads::default();
    let mut last = LastText::default();
    let (taught_tx, mut taught) = mpsc::channel::<Result<Option<bool>>>(1);
    let mut teaching = false;
    let glossary_page = glossary_url(&c.url);
    let (opened_tx, mut opened) = mpsc::channel::<Result<()>>(4);
    let (tray_tx, mut tray_actions) = mpsc::channel::<TextAction>(1);
    let (status_tx, status_rx) = tokio::sync::watch::channel(tray::Status::default());
    // The tray runs beside dictation; its failures are logged and retried there.
    let tray_task = (c.tray && !test_daemon)
        .then(|| tray::spawn(status_rx, tray::dictation_keys(&c.shortcuts), tray_tx));
    let outcome:Result<()>=async {
        loop {
            let effect=tokio::select! {
                event=events.recv()=> {
                    let e=event.context("shortcut backend disconnected")??;
                    let now=e.received.saturating_duration_since(clock).as_millis() as u64;
                    eprintln!("{now} ms {} {}",if e.pressed {"Pressed"} else {"Released"},e.key);
                    if e.pressed {
                        let binding=c.shortcuts.iter().find(|s|s.key==e.key).context("unknown shortcut")?;
                        gestures.press(&e.key,&binding.mode,now)
                    } else {
                        let effect=gestures.release(&e.key,now);
                        if gestures.is_toggle() {
                            overlay.set(overlay::State::Recording{mode:mode.clone(),toggle:true});
                        }
                        effect
                    }
                },
                Some(action)=tray_actions.recv()=> {
                    let idle=gestures.is_ready() && !uploads.in_flight && !inserting && !teaching;
                    // Keep a pending Retry/Discard notification rather than replacing it.
                    let notify=uploads.pending.is_none();
                    match plan(action,idle,&last) {
                        Plan::Busy=> {
                            eprintln!("tray: {action:?} while busy; ignored");
                            if notify {
                                notifications.notice("Hark is busy","Wait until Hark finishes the current dictation or request, then choose it again.");
                            }
                            Effect::Busy
                        },
                        Plan::NothingToPaste=> {
                            eprintln!("paste last: no dictation yet");
                            overlay.set(overlay::State::NothingHeard);
                            audio::sound(c.sounds,350.0);
                            if notify {
                                notifications.notice("Nothing to paste yet","Dictate first. Hark keeps your last dictation until it restarts.");
                            }
                            Effect::None
                        },
                        Plan::Paste(text)=> {
                            // Replays the remembered text; no recording, upload or ASR.
                            eprintln!("paste last: {} characters",text.chars().count());
                            if begin_insertion(&keyboard,test_insertion,c.restore_delay_ms,MENU_SETTLE,&insert_tx,text,PasteKind::Replay) {
                                gestures.busy();
                                inserting=true;
                            } else {
                                overlay.set(overlay::State::Done);
                            }
                            Effect::None
                        },
                        Plan::Teach=> {
                            gestures.busy();
                            teaching=true;
                            overlay.set(overlay::State::Processing);
                            teach(uploader.clone(),taught_tx.clone());
                            Effect::None
                        },
                        Plan::OpenGlossary=> {
                            eprintln!("tray: opening the glossary page");
                            open_in_browser("xdg-open",glossary_page.clone(),opened_tx.clone());
                            Effect::None
                        },
                    }
                },
                Some(result)=opened.recv()=> {
                    match result {
                        Ok(())=>eprintln!("glossary page handed to the default browser"),
                        Err(e)=> {
                            let message=c.redact(&e.to_string());
                            eprintln!("could not open the glossary page: {message}");
                            // Keep a pending Retry/Discard notification rather than replacing it.
                            if uploads.pending.is_none() {
                                notifications.notice("Could not open the glossary",&format!("{message}. Open {glossary_page} in a browser."));
                            }
                        },
                    }
                    Effect::None
                },
                _=tick.tick()=>gestures.tick(clock.elapsed().as_millis() as u64),
                result=done.recv(),if uploads.in_flight=> {
                    let result=result.context("upload worker disconnected")?;
                    uploads.complete(result.is_ok() || result.as_ref().err().is_some_and(crate::upload::terminal),&mut gestures);
                    match result {
                        Ok(text)=> {
                            // A successful response consumes the audio even if insertion fails.
                            notifications.close();
                            eprintln!("upload complete");
                            // Remember it before pasting, so a failed paste can be replayed.
                            last.record(&text);
                            if text.is_empty() {
                                overlay.set(overlay::State::NothingHeard);
                                audio::sound(c.sounds,350.0);
                            } else if begin_insertion(&keyboard,test_insertion,c.restore_delay_ms,Duration::ZERO,&insert_tx,text,PasteKind::Dictation) {
                                gestures.busy();
                                inserting=true;
                            } else {
                                overlay.set(overlay::State::Done);
                            }
                        },
                        Err(e)=> {
                            overlay.set(overlay::State::Failed);
                            let message=c.redact(&e.to_string());
                            let retry=uploads.pending.is_some();
                            eprintln!("upload failed: {message}; {}",if retry {"audio retained for Retry or Discard"} else {"terminal rejection; audio discarded"});
                            audio::sound(c.sounds,200.0);
                            notifications.error(&message,retry);
                        },
                    }
                    Effect::None
                },
                result=inserted.recv(),if inserting=> {
                    inserting=false;
                    gestures.ready();
                    match result.context("insertion worker disconnected")? {
                        Ok(())=>overlay.set(overlay::State::Done),
                        Err(e)=> {
                            overlay.set(overlay::State::Failed);
                            let message=c.redact(&e.to_string());
                            eprintln!("insertion failed: {message}");
                            if uploads.pending.is_none() {
                                notifications.error(&message,false);
                            }
                            audio::sound(c.sounds,200.0);
                        },
                    }
                    Effect::None
                },
                result=taught.recv(),if teaching=> {
                    teaching=false;
                    gestures.ready();
                    // Keep a pending Retry/Discard notification rather than replacing it.
                    let notify=uploads.pending.is_none();
                    match result.context("glossary worker disconnected")? {
                        Ok(Some(added))=> {
                            // The selected name itself is never logged or shown.
                            eprintln!("glossary: selected name {}",if added {"added"} else {"already present"});
                            overlay.set(overlay::State::Done);
                            audio::sound(c.sounds,660.0);
                            if notify {
                                notifications.notice(if added {"Added to glossary"} else {"Already in glossary"},"Dictation will use this spelling of the selected name.");
                            }
                        },
                        Ok(None)=> {
                            eprintln!("glossary: nothing selected; nothing sent");
                            overlay.set(overlay::State::NothingHeard);
                            audio::sound(c.sounds,350.0);
                            if notify {
                                notifications.notice("Glossary not updated","Nothing was selected. Highlight the name, then choose Teach selected name again.");
                            }
                        },
                        Err(e)=> {
                            let message=c.redact(&e.to_string());
                            eprintln!("glossary update failed: {message}");
                            overlay.set(overlay::State::Failed);
                            audio::sound(c.sounds,200.0);
                            if notify {
                                notifications.notice("Glossary not updated",&message);
                            }
                        },
                    }
                    Effect::None
                },
                Some(action)=actions.recv()=> {
                    if uploads.in_flight || inserting || teaching {
                        Effect::Busy
                    } else {
                        match action {
                            feedback::Action::Retry=> {
                                let (effect,pending)=uploads.retry(&mut gestures);
                                if let Some(p)=pending {
                                    overlay.set(overlay::State::Processing);
                                    upload(uploader.clone(),p,done_tx.clone());
                                }
                                effect
                            },
                            feedback::Action::Discard=> {
                                if uploads.pending.is_some() {
                                    uploads.discard();
                                    overlay.set(overlay::State::Idle);
                                    notifications.close();
                                }
                                Effect::None
                            },
                        }
                    }
                },
                _=hotkeys::shutdown()=>break,
            };
            match effect {
                Effect::Start(m)=> {
                    match audio::Recording::start(c.input_device.as_deref(),overlay.level.clone()) {
                    Ok(r)=> {
                        uploads.new_recording();
                        notifications.close();
                        // Queued actions belong to the discarded recording's notification.
                        while actions.try_recv().is_ok() {}
                        recording=Some(r);
                        mode=m;
                        overlay.set(overlay::State::Recording{mode:mode.clone(),toggle:false});
                        audio::sound(c.sounds,880.0);
                    },
                    Err(e)=> {
                        overlay.set(overlay::State::Failed);
                        gestures.ready();
                        let message=c.redact(&e.to_string());
                        eprintln!("capture: {message}");
                        audio::sound(c.sounds,200.0);
                        notifications.error(&message,uploads.pending.is_some());
                    },
                    }
                },
                Effect::Stop=> {
                    overlay.set(overlay::State::Processing);
                    audio::sound(c.sounds,660.0);
                    if let Some(r)=recording.take() {
                        match r.finish() {
                            Ok(wav)=> {
                                let p=Pending{wav,mode:mode.clone()};
                                if uploads.begin(p.clone()) {
                                    eprintln!("uploading {} WAV bytes, mode={mode}",p.wav.len());
                                    upload(uploader.clone(),p,done_tx.clone());
                                } else {
                                    eprintln!("nothing heard: recording shorter than 200 ms; not uploaded");
                                    gestures.ready();
                                    overlay.set(overlay::State::NothingHeard);
                                    audio::sound(c.sounds,350.0);
                                }
                            },
                            Err(e)=> {
                                overlay.set(overlay::State::Failed);
                                gestures.ready();
                                let message=c.redact(&e.to_string());
                                notifications.error(&message,false);
                                audio::sound(c.sounds,200.0);
                            },
                        }
                    }
                },
                Effect::Busy=>audio::sound(c.sounds,300.0),
                Effect::None=>{},
            }
            let idle=gestures.is_ready() && !uploads.in_flight && !inserting && !teaching;
            status_tx.send_if_modified(|s| {
                let next=tray_status(recording.is_some(),idle,&last);
                std::mem::replace(s,next)!=next
            });
        }
        Ok(())
    }.await;
    backend.close().await;
    notifications.close();
    drop(status_tx);
    if let Some(task) = tray_task {
        // Removes the icon now rather than when the bus notices the exit.
        let _ = tokio::time::timeout(Duration::from_secs(1), task).await;
    }
    outcome
}
#[cfg(test)]
mod tests {
    use super::*;
    fn pending(byte: u8) -> Pending {
        Pending {
            wav: crate::wav::encode(&vec![byte as i16; 3200]),
            mode: "raw".into(),
        }
    }
    #[test]
    fn empty_and_short_recordings_never_reach_upload() {
        for samples in [0, 1, 3199] {
            let mut uploads = Uploads::default();
            let p = Pending {
                wav: crate::wav::encode(&vec![0; samples]),
                mode: "raw".into(),
            };
            assert!(!uploads.begin(p));
            assert!(!uploads.in_flight);
            assert!(uploads.pending.is_none());
        }
        let mut uploads = Uploads::default();
        assert!(uploads.begin(pending(1))); // Exactly 200 ms is uploadable.
    }
    #[tokio::test]
    async fn stalled_clipboard_does_not_queue_hotkeys_and_next_press_starts() {
        use std::{io::Write, os::unix::net::UnixStream};
        let (mut reader, mut owner) = UnixStream::pair().unwrap();
        owner.write_all(b"owner never sends EOF").unwrap();
        let mut gestures = Gestures::new(300);
        gestures.busy();
        let (tx, mut done) = mpsc::channel(1);
        start_insertion(tx, Duration::ZERO, move |_| {
            insert::read_pipe(
                &mut reader,
                &mut vec![],
                Instant::now() + Duration::from_millis(250),
            )
        });
        // This branch runs while the insertion worker is blocked waiting for EOF.
        tokio::select! {
            _=tokio::time::sleep(Duration::from_millis(30))=>assert_eq!(gestures.press("a","raw",30),Effect::Busy),
            _=done.recv()=>panic!("clipboard did not stall"),
        }
        let result = tokio::time::timeout(Duration::from_millis(500), done.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(result.is_err());
        gestures.ready(); // Same completion transition as the real daemon.
        assert_eq!(gestures.press("a", "raw", 300), Effect::Start("raw".into()));
        drop(owner);
    }
    #[test]
    fn last_text_survives_empty_results_and_feeds_paste_without_upload() {
        let mut last = LastText::default();
        let uploads = Uploads::default();
        assert_eq!(
            plan(TextAction::PasteLast, true, &last),
            Plan::NothingToPaste
        );
        last.record("Ahoj, Kateřino.");
        // "Nothing heard" and whitespace never replace the remembered text.
        last.record("");
        last.record("  ");
        assert_eq!(
            plan(TextAction::PasteLast, true, &last),
            Plan::Paste("Ahoj, Kateřino.".into())
        );
        // Replay is planned from memory alone: no audio is pending or uploading.
        assert!(uploads.pending.is_none() && !uploads.in_flight);
        last.record("Druhý diktát.");
        assert_eq!(
            plan(TextAction::PasteLast, true, &last),
            Plan::Paste("Druhý diktát.".into())
        );
    }
    #[test]
    fn client_actions_never_touch_a_recording_or_busy_daemon() {
        let mut last = LastText::default();
        last.record("text");
        let mut gestures = Gestures::new(300);
        assert_eq!(gestures.press("a", "raw", 0), Effect::Start("raw".into()));
        gestures.release("a", 10); // Toggle recording: any dictation press would stop it.
        for action in [TextAction::PasteLast, TextAction::TeachName] {
            assert_eq!(plan(action, gestures.is_ready(), &last), Plan::Busy);
        }
        assert!(
            gestures.is_toggle(),
            "client action must not stop the recording"
        );
        assert_eq!(plan(TextAction::TeachName, true, &last), Plan::Teach);
        // Opening the glossary page never waits for or touches dictation.
        for idle in [false, true] {
            assert_eq!(
                plan(TextAction::OpenGlossary, idle, &last),
                Plan::OpenGlossary
            );
        }
        assert!(gestures.is_toggle());
    }
    #[tokio::test]
    async fn glossary_page_opens_as_one_argument_and_reports_failures() {
        let url = glossary_url("https://linuxbox.example.ts.net:8766");
        assert_eq!(url, "https://linuxbox.example.ts.net:8766/#glossary");
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("argv");
        let opener = dir.path().join("xdg-open");
        std::fs::write(
            &opener,
            format!(
                "#!/bin/sh\nprintf '%s|' \"$#\" \"$@\" > '{}'\n",
                seen.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (tx, mut rx) = mpsc::channel(1);
        async fn result(rx: &mut mpsc::Receiver<Result<()>>) -> Result<()> {
            tokio::time::timeout(Duration::from_secs(5), rx.recv())
                .await
                .unwrap()
                .unwrap()
        }
        open_in_browser(opener.to_str().unwrap(), url.clone(), tx.clone());
        result(&mut rx).await.unwrap();
        assert_eq!(std::fs::read_to_string(&seen).unwrap(), format!("1|{url}|"));
        open_in_browser("false", url.clone(), tx.clone());
        let failed = result(&mut rx).await.unwrap_err().to_string();
        assert!(failed.starts_with("false failed"), "{failed}");
        let missing = dir.path().join("missing-opener");
        open_in_browser(missing.to_str().unwrap(), url, tx);
        let failed = result(&mut rx).await.unwrap_err().to_string();
        assert!(failed.starts_with("could not run"), "{failed}");
    }
    #[test]
    fn tray_status_greys_menu_while_recording_or_working() {
        use tray::Activity::*;
        let mut last = LastText::default();
        let status = |recording, idle, last: &LastText| {
            let s = tray_status(recording, idle, last);
            (s.activity, s.has_last)
        };
        assert_eq!(status(false, true, &last), (Ready, false));
        last.record("text");
        assert_eq!(status(false, true, &last), (Ready, true));
        // Recording wins over idle-looking gestures (toggle recording).
        assert_eq!(status(true, false, &last), (Recording, true));
        assert_eq!(status(false, false, &last), (Working, true));
    }
    #[test]
    fn glossary_term_accepts_names_and_rejects_non_names_without_echo() {
        assert_eq!(
            glossary_term("  Kateřina Nováková \n").unwrap(),
            "Kateřina Nováková"
        );
        for bad in [
            "",
            "   ",
            "Jan\nNovák",
            "Novák, Jan",
            "Re: Zero",
            "#tag",
            &"ř".repeat(65),
        ] {
            let error = glossary_term(bad).unwrap_err().to_string();
            assert!(
                bad.trim().is_empty() || !error.contains(bad.trim()),
                "{error}"
            );
        }
        assert!(glossary_term(&"ř".repeat(64)).is_ok());
    }
    #[test]
    fn terminal_rejection_discards_audio_without_retry() {
        let mut uploads = Uploads::default();
        let mut gestures = Gestures::new(300);
        uploads.begin(pending(1));
        uploads.complete(true, &mut gestures);
        assert!(gestures.is_ready());
        assert!(uploads.retry(&mut gestures).1.is_none());
    }
    #[test]
    fn failed_upload_is_ready_and_new_recording_replaces_audio() {
        let mut gestures = Gestures::new(300);
        let mut uploads = Uploads::default();
        gestures.busy();
        uploads.begin(pending(1));
        uploads.complete(false, &mut gestures);
        assert!(gestures.is_ready());
        assert!(!uploads.in_flight);
        assert_eq!(uploads.pending.as_ref().unwrap().wav, pending(1).wav);
        // No notification-close event participates in dictation state.
        assert_eq!(
            gestures.press("a", "clean", 500),
            Effect::Start("clean".into())
        );
        uploads.new_recording();
        assert!(uploads.pending.is_none());
        uploads.begin(pending(2));
        assert_eq!(uploads.pending.as_ref().unwrap().wav, pending(2).wav);
    }
    #[test]
    fn retry_is_busy_during_hold_toggle_and_upload() {
        for toggle in [false, true] {
            let mut gestures = Gestures::new(300);
            let mut uploads = Uploads::default();
            uploads.begin(pending(1));
            uploads.complete(false, &mut gestures);
            gestures.press("a", "raw", 0);
            if toggle {
                gestures.release("a", 10);
            }
            let (effect, retry) = uploads.retry(&mut gestures);
            assert_eq!(effect, Effect::Busy);
            assert!(retry.is_none());
            assert!(!uploads.in_flight);
            assert_eq!(gestures.tick(600_000), Effect::Stop);
            gestures.ready();
            let (effect, retry) = uploads.retry(&mut gestures);
            assert_eq!(effect, Effect::None);
            assert_eq!(retry.unwrap().wav, pending(1).wav);
            assert!(uploads.in_flight);
            assert_eq!(uploads.retry(&mut gestures).0, Effect::Busy);
            assert_eq!(gestures.press("b", "clean", 600_001), Effect::Busy);
        }
    }
    #[test]
    fn retry_failure_retains_audio_success_and_discard_consume_it() {
        let mut gestures = Gestures::new(300);
        let mut uploads = Uploads::default();
        uploads.begin(pending(1));
        uploads.complete(false, &mut gestures);
        assert!(uploads.retry(&mut gestures).1.is_some());
        uploads.complete(false, &mut gestures);
        assert!(gestures.is_ready());
        assert!(uploads.retry(&mut gestures).1.is_some());
        uploads.complete(true, &mut gestures);
        assert!(uploads.pending.is_none());
        assert!(gestures.is_ready());
        uploads.begin(pending(2));
        uploads.complete(false, &mut gestures);
        uploads.discard();
        assert!(uploads.pending.is_none());
        assert!(gestures.is_ready());
        assert!(uploads.retry(&mut gestures).1.is_none());
    }
}
