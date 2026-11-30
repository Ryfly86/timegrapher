//! Opening the input for Listen off the window's frame (#2698).
//!
//! Core waits up to [`capture::START_WAIT_S`] for the sound system to start
//! an input's sound, and a sound server that never answers takes all of
//! it. On the frame, the window stopped for that long before it said why.
//! The input now opens on a thread of its own: the window draws on,
//! saying it is opening, with Listen not pressed again meanwhile, and the
//! frame that finds it open starts listening as before. Whatever waits on
//! the input (a test's start) goes ahead then, however the opening went.
//! Stopping before then lets the opening go: an input opened after that
//! is closed on its own thread.

use super::*;

/// What goes ahead once the input has opened, or failed to.
pub(in crate::app) type AfterOpen = Box<dyn FnOnce(&mut TimegrapherApp) + Send>;

/// The status line while the input opens.
pub(in crate::app) const OPENING_TEXT: &str = "Opening the microphone…";

/// What the input opens for.
pub(in crate::app) enum OpenFor {
    /// A new session, with the inputs' clock corrections as loaded.
    Start(clockstore::ClockStore),
    /// The paused session, carried on.
    Resume,
}

/// The input being opened, and what waits on it.
pub(in crate::app) struct Opening {
    /// The input asked for, as chosen when it began to open: the menu
    /// can change while it opens (Trevor 168 on #2726).
    device: Option<String>,
    away: inputs::OpenAway,
    open_for: OpenFor,
    then: Vec<AfterOpen>,
}

impl TimegrapherApp {
    /// Whether the input is being opened.
    pub(in crate::app) fn opening_input(&self) -> bool {
        self.bench.recording.opening_input.is_some()
    }

    /// Open the chosen input at `rate` (any when none) for `open_for`, off
    /// the frame. The status line says so while it opens.
    pub(in crate::app) fn open_input_for(&mut self, rate: Option<u32>, open_for: OpenFor) {
        let device = self.bench.recording.device.clone();
        let away = inputs::open_away(device.clone(), rate);
        self.put_opening(Opening {
            device,
            away,
            open_for,
            then: Vec::new(),
        });
    }

    /// Wait on `opening`; take its answer now if it has one.
    pub(in crate::app) fn put_opening(&mut self, opening: Opening) {
        self.bench.recording.opening_input = Some(opening);
        self.take_opened();
        if self.opening_input() {
            self.info_msg(OPENING_TEXT.into());
        }
    }

    /// Do `then` once the input has opened or failed to: now when none is
    /// opening.
    pub(in crate::app) fn when_opened(&mut self, then: impl FnOnce(&mut Self) + Send + 'static) {
        match self.bench.recording.opening_input.as_mut() {
            Some(o) => o.then.push(Box::new(then)),
            None => then(self),
        }
    }

    /// The microphone menu, `w` wide (its name cut in the `middle` where
    /// it can't show whole), opening a pick made while an input opens.
    pub(in crate::app) fn input_menu(&mut self, ui: &mut egui::Ui, w: f32, middle: bool) {
        let before = self.bench.recording.device.clone();
        self.device_menu(ui, w, middle);
        if self.bench.recording.device != before {
            self.open_the_pick();
        }
    }

    /// The sample rate the paused session was heard at, which a Resume
    /// opens the input at and must find again.
    pub(in crate::app) fn paused_rate(&self) -> Option<u32> {
        self.bench.recording.live.as_ref().map(|l| l.sample_rate())
    }

    /// Another input picked in the microphone menu while one opens: let
    /// that opening go and open the pick instead, for what the first was
    /// opening for, with what waited on it (#2733). Otherwise the first
    /// input's failure would show under the pick, and the pick go untried.
    pub(in crate::app) fn open_the_pick(&mut self) {
        let picked = self.bench.recording.device.clone();
        let Some(o) = self
            .bench
            .recording
            .opening_input
            .take_if(|o| o.device != picked)
        else {
            return;
        };
        applog::info("another input picked while one opened: that opening was let go");
        // A resume opens at the paused session's sample rate, as it did.
        let rate = match o.open_for {
            OpenFor::Start(_) => None,
            OpenFor::Resume => self.paused_rate(),
        };
        self.put_opening(Opening {
            away: inputs::open_away(picked.clone(), rate),
            device: picked,
            open_for: o.open_for,
            then: o.then,
        });
    }

    /// The input opening, once it has answered: listening starts or
    /// carries on, or the status line says why not; then what waited on
    /// it goes ahead. Each frame, from `poll`.
    pub(in crate::app) fn take_opened(&mut self) {
        let opening = &self.bench.recording.opening_input;
        let Some(answer) = opening.as_ref().and_then(|o| o.away.answer()) else {
            return;
        };
        let Some(o) = self.bench.recording.opening_input.take() else {
            return;
        };
        self.bench.test.ready_while_opening = None;
        if self.message.as_ref().is_some_and(|m| m.0 == OPENING_TEXT) {
            self.message = None;
        }
        match (answer.and_then(|r| r), o.open_for) {
            (Ok(c), OpenFor::Start(clocks)) => self.started(c, o.device.as_deref(), &clocks),
            (Ok(c), OpenFor::Resume) => self.resumed(c, o.device.as_deref()),
            (Err(e), _) => self.input_failed(&e),
        }
        for then in o.then {
            then(self);
        }
    }

    /// Stop pressed while the input opens: let the opening go, and set up
    /// again the test whose Start Test waited on it, as before the press
    /// (#2735).
    pub(in crate::app) fn stop_opening(&mut self) {
        let ready = self.bench.test.ready_while_opening.take();
        self.drop_opening();
        if ready.is_some() {
            self.bench.test.test_ready = ready;
        }
    }

    /// Let go of the input being opened, and of what waits on it.
    pub(in crate::app) fn drop_opening(&mut self) {
        self.bench.test.ready_while_opening = None;
        if self.bench.recording.opening_input.take().is_some() {
            if self.message.as_ref().is_some_and(|m| m.0 == OPENING_TEXT) {
                self.message = None;
            }
            applog::info("the input opening was let go");
        }
    }

    /// How the microphone menu names `c`, opened as its choice `device`;
    /// the input's own name when the menu doesn't list it.
    fn device_label(&self, c: &Capture, device: Option<&str>) -> String {
        capture::choices(&self.bench.recording.devices)
            .into_iter()
            .find(|ch| Some(ch.id.as_str()) == device)
            .map_or_else(|| c.label.clone(), |ch| ch.label)
    }

    /// A new session listening to `c`, just opened as `device`, its clock
    /// corrected from `clocks`.
    fn started(&mut self, c: Capture, device: Option<&str>, clocks: &clockstore::ClockStore) {
        let label = self.device_label(&c, device);
        applog::info(&format!(
            "microphone opened: {label}, {} Hz, {}-bit",
            c.sample_rate, c.bits
        ));
        // A new take: nothing of it masked yet.
        self.put_masked(Vec::new());
        self.bench.take.opened_masks = None;
        self.bench.take.opened_positions = None;
        self.put_take_clock(None, None);
        self.put_take_breaks(None, None);
        self.bench.take.masking = false;
        self.bench.take.brush = None;
        self.reset_session(
            c.sample_rate,
            format!("{label} at {} Hz, {}-bit", c.sample_rate, c.bits),
        );
        self.bench.recording.opened_at = Instant::now();
        self.bench.recording.audio_at = None;
        self.bench.recording.gaps = None;
        self.session.listen();
        self.put_input_clock(clocks.get(&c.label).cloned());
        self.bench.recording.clock_track = Some(ClockTrack {
            device: c.label.clone(),
            shown: label.clone(),
            tracker: timegrapher_core::clock::ClockTracker::new(c.sample_rate),
            next_s: CLOCK_MEASURE_S,
            fit: None,
        });
        // Every session is kept as it goes, so it can be saved at any
        // point; it is thrown away with a new session unless saved.
        let info = self.info(&c.label, c.sample_rate, c.bits);
        match Recorder::start(&scratch_dir(), info) {
            Ok(mut r) => {
                r.keep_saved_hours_in_copy(); // #2040
                self.session.recorder = Some(r);
            }
            Err(e) => self.error(format!(
                "Can't keep the sound for saving later: {e}. The readings still work."
            )),
        }
        self.bench.recording.input_fault = None;
        self.bench.recording.capture = Some(c);
        self.apply_agc();
    }

    /// The paused session carried on with `c`, just opened as `device`.
    fn resumed(&mut self, c: Capture, device: Option<&str>) {
        let shown = self.device_label(&c, device);
        if let Some(why) = self.resume_refusal(&c.label, &shown, c.sample_rate) {
            return self.error(why);
        }
        let paused = match self.session.resume(&c.label) {
            Ok(p) => p,
            Err(e) => return self.error(e.to_string()),
        };
        if let Some(l) = self.bench.recording.live.as_mut() {
            l.skip(paused);
            self.session.resumed_at(l.duration_s());
        }
        // A settling begun at Resume is left out, too.
        self.mask_engine();
        self.bench.recording.opened_at = Instant::now();
        self.bench.recording.audio_at = None;
        self.bench.recording.gaps = None;
        self.bench.panes_view.strip_end = None;
        self.message = None;
        applog::info(&format!("microphone resumed at {} Hz", c.sample_rate));
        self.bench.recording.input_fault = None;
        self.bench.recording.capture = Some(c);
        self.apply_agc();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::quiet_input;
    use crate::away::Away;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::Arc;

    type Answer = Result<Capture, String>;

    /// An app whose input is opening for a new session, answered when the
    /// test sends.
    fn opening_app() -> (TimegrapherApp, Sender<Answer>) {
        let mut app = TimegrapherApp::with_devices(Vec::new(), None);
        let (tx, rx) = channel();
        app.put_opening(Opening {
            device: None,
            away: Away::on(rx),
            open_for: OpenFor::Start(clockstore::ClockStore::default()),
            then: Vec::new(),
        });
        (app, tx)
    }

    fn base(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("otg-opening-{name}-{}", std::process::id()))
    }

    /// Frames go on while the sound system hasn't answered: the status
    /// line says the input is opening, Listen can't start a second one,
    /// and the frame that finds it open starts listening.
    #[test]
    fn the_window_draws_on_while_the_input_opens() {
        let (mut app, tx) = opening_app();
        for _ in 0..3 {
            app.poll();
            assert!(app.opening_input() && !app.running());
            assert_eq!(app.message, Some((OPENING_TEXT.to_string(), false)));
        }
        // Listen pressed again meanwhile opens nothing more.
        app.start_microphone();
        assert!(app.opening_input());
        assert_eq!(
            app.repaint_every(),
            Some(std::time::Duration::from_millis(100))
        );
        let dir = base("draws-on");
        let (c, _audio) = quiet_input(&dir);
        tx.send(Ok(c)).unwrap();
        app.poll();
        assert!(!app.opening_input());
        assert!(app.running() && app.session.mic(), "{:?}", app.message);
        assert_eq!(app.message, None, "the opening line goes once open");
        app.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An input that doesn't open says why, as on the frame before.
    #[test]
    fn an_input_that_fails_to_open_says_why() {
        let (mut app, tx) = opening_app();
        tx.send(Err(capture::START_TEXT.to_string())).unwrap();
        app.poll();
        assert!(!app.opening_input() && !app.running());
        let (m, error) = app.message.clone().unwrap();
        assert!(error && m.starts_with("Can't open the input."), "{m}");
        assert!(app.bench.recording.input_fault.is_some());
    }

    /// A test started while the input opens begins once it is open, and
    /// not when it fails.
    #[test]
    fn a_test_waits_on_the_input_opening() {
        let (mut app, tx) = opening_app();
        app.start_guided(None);
        assert!(
            app.bench.test.guided.is_none(),
            "not before the input opens"
        );
        let dir = base("test-waits");
        let (c, _audio) = quiet_input(&dir);
        tx.send(Ok(c)).unwrap();
        app.poll();
        assert!(app.running());
        assert!(app.bench.test.guided.is_some(), "{:?}", app.message);
        app.stop();
        let _ = std::fs::remove_dir_all(dir);

        let (mut app, tx) = opening_app();
        app.start_guided(None);
        tx.send(Err("no".into())).unwrap();
        app.poll();
        assert!(app.bench.test.guided.is_none());
    }

    /// Stop while the input opens lets it go: what waited on it never
    /// goes ahead, and an input opened after is not taken.
    #[test]
    fn stopping_lets_the_opening_go() {
        let (mut app, tx) = opening_app();
        let ran = Arc::new(AtomicBool::new(false));
        let seen = ran.clone();
        app.when_opened(move |_| seen.store(true, Ordering::SeqCst));
        app.stop();
        assert!(!app.opening_input());
        assert_eq!(app.message, None, "the opening line goes with it");
        let dir = base("stopped");
        let (c, _audio) = quiet_input(&dir);
        assert!(tx.send(Ok(c)).is_err(), "nothing waits for it");
        app.poll();
        assert!(!app.running());
        assert!(!ran.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// However long the input takes to open, Listen's button is Stop, and
    /// pressing it lets the opening go: what waited on it never goes
    /// ahead, and Listen is offered again (#2735).
    #[test]
    fn stop_lets_an_opening_go_however_long_it_takes() {
        let (mut app, tx) = opening_app();
        let ran = Arc::new(AtomicBool::new(false));
        let seen = ran.clone();
        app.when_opened(move |_| seen.store(true, Ordering::SeqCst));
        let ctx = crate::app::tests::themed();
        let at = egui::pos2(8.0 + LISTEN_BUTTON / 2.0, 8.0 + LISTEN_BUTTON / 2.0);
        let pass = |app: &mut TimegrapherApp, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..crate::app::tests::screen()
            };
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.listen_buttons(ui, false));
            });
            crate::app::tests::painted_text(&out)
        };
        for _ in 0..2 {
            pass(&mut app, Vec::new());
        }
        assert!(app.opening_input());
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        pass(
            &mut app,
            vec![egui::Event::PointerMoved(at), button(true), button(false)],
        );
        assert!(!app.opening_input(), "Stop let the opening go");
        assert_eq!(app.message, None, "the opening line goes with it");
        let dir = base("stop-button");
        let (c, _audio) = quiet_input(&dir);
        assert!(tx.send(Ok(c)).is_err(), "nothing waits for it");
        app.poll();
        assert!(!app.running());
        assert!(!ran.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Stop while a test's Start Test waits on the input opening sets the
    /// test up again: Start Test is offered once more, as before the
    /// press (#2735, Hugh 95).
    #[test]
    fn stop_while_a_tests_opening_sets_the_test_up_again() {
        for kind in [NewTake::Positions, NewTake::Poise] {
            let (mut app, tx) = opening_app();
            app.bench.test.test_ready = Some(kind);
            app.start_ready_test();
            assert_eq!(app.bench.test.test_ready, None, "{kind:?} started");
            assert!(app.opening_input());
            app.stop_opening();
            assert!(!app.opening_input());
            assert!(tx.send(Err("late".into())).is_err(), "let go");
            assert_eq!(app.ready_test(), Some(kind));
        }
        // Once the opening has answered, a later Stop sets nothing up.
        let (mut app, tx) = opening_app();
        app.bench.test.test_ready = Some(NewTake::Positions);
        app.start_ready_test();
        tx.send(Err("no".into())).unwrap();
        app.poll();
        assert_eq!(app.bench.test.ready_while_opening, None);
    }

    /// The session on show can't be kept as its analysis while the next
    /// session's input opens: once open, the new session takes its sound
    /// away from under the read (Felix 136 on #2726).
    #[test]
    fn the_session_shown_is_not_kept_while_the_next_opens() {
        let dir = base("keep");
        let mut app = TimegrapherApp::with_devices(Vec::new(), None);
        app.reset_session(48000, "test".into());
        app.session.listen();
        let info = app.info("test", 48000, 16);
        app.session.recorder = Some(Recorder::start(&dir.join("live"), info).unwrap());
        assert!(app.can_save_analysis());
        let (tx, rx) = channel();
        app.put_opening(Opening {
            device: None,
            away: Away::on(rx),
            open_for: OpenFor::Start(clockstore::ClockStore::default()),
            then: Vec::new(),
        });
        assert!(!app.can_save_analysis());
        tx.send(Err("no".into())).unwrap();
        app.poll();
        assert!(app.can_save_analysis(), "the session stays when it fails");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A session is named for the input it opened, not for one picked in
    /// the menu while it opened (Trevor 168 on #2726).
    #[test]
    fn a_session_is_named_for_the_input_it_opened() {
        let device = |id: &str, name: &str| InputDevice {
            id: id.into(),
            name: name.into(),
            manufacturer: None,
            is_default: false,
            default_config: None,
            supported: Vec::new(),
        };
        let mut app = TimegrapherApp::with_devices(
            vec![device("a", "Input A"), device("b", "Input B")],
            None,
        );
        app.bench.recording.device = Some("a".into());
        let (tx, rx) = channel();
        app.put_opening(Opening {
            device: app.bench.recording.device.clone(),
            away: Away::on(rx),
            open_for: OpenFor::Start(clockstore::ClockStore::default()),
            then: Vec::new(),
        });
        app.bench.recording.device = Some("b".into());
        let dir = base("named");
        let (c, _audio) = quiet_input(&dir);
        tx.send(Ok(c)).unwrap();
        app.poll();
        assert!(app.running(), "{:?}", app.message);
        let shown = &app.bench.recording.clock_track.as_ref().unwrap().shown;
        assert_eq!(shown, "Input A");
        app.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Asks that would open the input again, or set up another take, are
    /// refused while it opens: a Resume asked twice (a test's Start during
    /// a Resume opening) and a new take (Trevor 168 on #2726).
    #[test]
    fn nothing_opens_or_sets_up_another_take_while_the_input_opens() {
        let mut app = TimegrapherApp::with_devices(Vec::new(), None);
        let (_tx, rx) = channel::<Answer>();
        app.put_opening(Opening {
            device: None,
            away: Away::on(rx),
            open_for: OpenFor::Resume,
            then: Vec::new(),
        });
        app.resume_microphone();
        assert!(app.opening_input(), "{:?}", app.message);
        assert_eq!(app.message, Some((OPENING_TEXT.to_string(), false)));
        app.new_take(NewTake::Positions, true);
        assert_eq!(app.bench.test.test_ready, None, "no take set up");
        assert!(app.opening_input());
    }

    /// New Session while the input opens lets that opening go and opens
    /// the input again for the new session, as it does while listening.
    #[test]
    fn a_new_session_while_the_input_opens_opens_it_again() {
        let (mut app, tx) = opening_app();
        app.new_session();
        assert!(tx.send(Err("late".into())).is_err(), "the first let go");
        // Opened again: in tests, as on a computer with no input.
        assert!(
            app.bench.recording.input_fault.is_some(),
            "{:?}",
            app.message
        );
    }

    /// Two inputs listed, "a" opening for a new session, answered when
    /// the test sends.
    fn opening_a() -> (TimegrapherApp, Sender<Answer>) {
        let device = |id: &str| InputDevice {
            id: id.into(),
            name: format!("Input {id}"),
            manufacturer: None,
            is_default: false,
            default_config: None,
            supported: Vec::new(),
        };
        let mut app = TimegrapherApp::with_devices(vec![device("a"), device("b")], None);
        app.bench.recording.device = Some("a".into());
        let (tx, rx) = channel();
        app.put_opening(Opening {
            device: app.bench.recording.device.clone(),
            away: Away::on(rx),
            open_for: OpenFor::Start(clockstore::ClockStore::default()),
            then: Vec::new(),
        });
        (app, tx)
    }

    /// Another input picked while one opens is opened instead, and what
    /// waited on the first waits on it: the first's failure never shows
    /// under the pick (#2733). The same input picked again opens nothing
    /// more.
    #[test]
    fn another_input_picked_while_one_opens_is_opened_instead() {
        let (mut app, tx) = opening_a();
        let ran = Arc::new(AtomicBool::new(false));
        let seen = ran.clone();
        app.when_opened(move |_| seen.store(true, Ordering::SeqCst));
        app.open_the_pick();
        assert!(app.opening_input(), "the same input: still opening");
        assert!(!ran.load(Ordering::SeqCst));
        app.bench.recording.device = Some("b".into());
        app.open_the_pick();
        assert!(tx.send(Err("a hangs".into())).is_err(), "the first let go");
        // Opened: in tests, as on a computer with no such input.
        assert!(!app.opening_input());
        assert!(ran.load(Ordering::SeqCst), "what waited went ahead");
        let (m, error) = app.message.clone().unwrap();
        assert!(error && m.contains("'b'"), "the pick was tried: {m}");
    }

    /// Rescan pressed in the microphone menu `draw` draws while "a"
    /// opens: in tests the list comes back empty, so the pick moves off
    /// "a", and that pick, made in the menu, lets "a" go (#2733).
    fn rescan_while_a_opens(draw: impl Fn(&mut TimegrapherApp, &egui::Context)) {
        let (mut app, tx) = opening_a();
        let ran = Arc::new(AtomicBool::new(false));
        let seen = ran.clone();
        app.when_opened(move |_| seen.store(true, Ordering::SeqCst));
        let ctx = crate::app::tests::themed();
        let mut out = None;
        for _ in 0..2 {
            out = Some(ctx.run(crate::app::tests::screen(), |ctx| draw(&mut app, ctx)));
        }
        let at = out
            .unwrap()
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "Rescan" => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            })
            .expect("Rescan drawn");
        assert!(app.opening_input());
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let input = egui::RawInput {
            events: vec![egui::Event::PointerMoved(at), button(true), button(false)],
            ..crate::app::tests::screen()
        };
        let _ = ctx.run(input, |ctx| draw(&mut app, ctx));
        assert_eq!(app.bench.recording.device, None, "the pick moved");
        assert!(tx.send(Err("a hangs".into())).is_err(), "\"a\" let go");
        assert!(!app.opening_input());
        assert!(ran.load(Ordering::SeqCst), "what waited went ahead");
    }

    /// A pick in Settings > Microphone while an input opens is opened.
    #[test]
    fn a_pick_in_settings_while_one_opens_is_opened() {
        rescan_while_a_opens(|app, ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.microphone_page(ui));
        });
    }

    /// A pick in Set Up the Microphone while an input opens is opened.
    #[test]
    fn a_pick_in_the_sheet_while_one_opens_is_opened() {
        rescan_while_a_opens(|app, ctx| {
            app.setup_sheet = true;
            app.setup_tried = true;
            app.setup_sheet_dialog(ctx);
        });
    }

    /// Words drawn by `draw`'s third frame.
    fn drawn(
        app: &mut TimegrapherApp,
        draw: impl Fn(&mut TimegrapherApp, &egui::Context),
    ) -> String {
        let ctx = crate::app::tests::themed();
        let mut out = None;
        for _ in 0..3 {
            out = Some(ctx.run(crate::app::tests::screen(), |ctx| draw(app, ctx)));
        }
        crate::app::tests::painted_text(&out.unwrap())
    }

    /// While the input opens, Set Up the Microphone says so, in the main
    /// window's words, not "Not listening." (#2734); and the Microphone
    /// row in Settings says so, not an earlier input's failure (#2733).
    #[test]
    fn the_sheet_and_the_microphone_row_say_the_input_is_opening() {
        let (mut app, _tx) = opening_a();
        app.setup_sheet = true;
        app.setup_tried = true;
        let sheet = drawn(&mut app, |app, ctx| app.setup_sheet_dialog(ctx));
        assert!(sheet.contains(OPENING_TEXT), "{sheet}");
        assert!(!sheet.contains("Not listening."), "{sheet}");
        app.setup_sheet = false;
        let fault = "Can't open the input. An earlier input failed.";
        app.bench.recording.input_fault = Some(fault.into());
        let row = |app: &mut TimegrapherApp, ctx: &egui::Context| {
            egui::CentralPanel::default().show(ctx, |ui| app.microphone_page(ui));
        };
        let page = drawn(&mut app, row);
        assert!(
            page.contains(OPENING_TEXT) && !page.contains(fault),
            "{page}"
        );
        app.drop_opening();
        let page = drawn(&mut app, row);
        assert!(
            page.contains(fault),
            "the failure again once let go: {page}"
        );
    }

    /// With nothing opening, what waits on the input goes ahead at once.
    #[test]
    fn with_nothing_opening_what_waits_goes_ahead_now() {
        let mut app = TimegrapherApp::with_devices(Vec::new(), None);
        let ran = Arc::new(AtomicBool::new(false));
        let seen = ran.clone();
        app.when_opened(move |_| seen.store(true, Ordering::SeqCst));
        assert!(ran.load(Ordering::SeqCst));
    }
}
