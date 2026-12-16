//! Runs the real app without a window: draws into memory and receives real
//! mouse clicks and key presses. Pictures end up in `shots/`.
use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery};
use kassasystem::{app, db, ui};
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{EventLoopProxy, Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, EventLoopError, LogicalPosition, PhysicalSize, PlatformError, Rgba8Pixel, SharedPixelBuffer, SharedString};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Job = Box<dyn FnOnce() + Send>;
static NOW: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Default)]
struct Queue(Arc<Mutex<Vec<Job>>>);

impl EventLoopProxy for Queue {
    fn quit_event_loop(&self) -> Result<(), EventLoopError> {
        Ok(())
    }
    fn invoke_from_event_loop(&self, job: Job) -> Result<(), EventLoopError> {
        self.0.lock().unwrap().push(job);
        Ok(())
    }
}

struct Headless {
    window: Rc<MinimalSoftwareWindow>,
    queue: Queue,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(NOW.load(Ordering::Relaxed))
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(self.queue.clone()))
    }
}

pub struct T {
    pub ui: ui::App,
    window: Rc<MinimalSoftwareWindow>,
    queue: Queue,
    size: (u32, u32),
    pub prefix: String,
}

impl T {
    pub fn new(dir: &Path) -> T {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let queue = Queue::default();
        slint::platform::set_platform(Box::new(Headless { window: window.clone(), queue: queue.clone() })).unwrap();
        let data = db::SharedDb::new(db::Db::open(dir).unwrap());
        let ui = ui::App::new().unwrap();
        app::launch(&ui, data, Some(app::Fake::default())).unwrap();
        ui.show().unwrap();
        let mut t = T { ui, window, queue, size: (0, 0), prefix: String::new() };
        t.resize(1400, 860);
        t
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        self.size = (w, h);
        self.window.set_size(PhysicalSize::new(w, h));
        self.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(w as f32, h as f32) });
        self.window.dispatch_event(WindowEvent::WindowActiveChanged(true));
        self.wait(50);
    }

    /// Lets time pass, in small steps.
    pub fn wait(&self, ms: u64) {
        for _ in 0..ms.div_ceil(10).max(3) {
            NOW.fetch_add(10, Ordering::Relaxed);
            slint::platform::update_timers_and_animations();
            let jobs = std::mem::take(&mut *self.queue.0.lock().unwrap());
            jobs.into_iter().for_each(|j| j());
        }
        // Drawing is what really creates the visible elements.
        self.draw();
        NOW.fetch_add(10, Ordering::Relaxed);
        slint::platform::update_timers_and_animations();
    }

    pub fn draw(&self) -> Vec<PremultipliedRgbaColor> {
        let mut buffer = vec![PremultipliedRgbaColor::default(); (self.size.0 * self.size.1) as usize];
        self.window.request_redraw();
        self.window.draw_if_needed(|r| {
            r.render(&mut buffer, self.size.0 as usize);
        });
        buffer
    }

    pub fn shot(&mut self, name: &str) {
        self.wait(30);
        self.save(name, &self.draw());
    }

    pub fn save(&self, name: &str, buffer: &[PremultipliedRgbaColor]) {
        std::fs::create_dir_all("shots").unwrap();
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(self.size.0, self.size.1);
        for (to, from) in pixels.make_mut_slice().iter_mut().zip(buffer) {
            *to = Rgba8Pixel::new(from.red, from.green, from.blue, 255);
        }
        let file = std::fs::File::create(format!("shots/{}{name}.png", self.prefix)).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(file), self.size.0, self.size.1);
        e.set_color(png::ColorType::Rgba);
        e.set_compression(png::Compression::Fast);
        e.write_header().unwrap().write_image_data(pixels.as_bytes()).unwrap();
    }

    /// All controls (not plain texts) with this label that are on screen.
    fn all(&self, label: &str) -> Vec<ElementHandle> {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let label = label.to_string();
        ElementQuery::from_root(&self.ui)
            .match_predicate(move |e| e.accessible_label().is_some_and(|l| l == label.as_str()) && e.accessible_role() != Some(AccessibleRole::Text))
            .find_all()
            .into_iter()
            .filter(|e| {
                let (x, y) = centre(e);
                x > 0. && y > 0. && x < w && y < h && e.size().width > 0.
            })
            .collect()
    }

    pub fn labels(&self) -> Vec<String> {
        ElementQuery::from_root(&self.ui)
            .match_predicate(|e| e.accessible_label().is_some_and(|l| !l.is_empty()))
            .find_all()
            .iter()
            .map(|e| format!("{:?} {}", e.accessible_role(), e.accessible_label().unwrap()))
            .collect()
    }

    pub fn has(&self, label: &str) -> bool {
        !self.all(label).is_empty()
    }

    pub fn get(&self, label: &str) -> ElementHandle {
        let found = self.all(label);
        // The one drawn last lies on top.
        found.into_iter().last().unwrap_or_else(|| panic!("'{label}' is not on screen; there is:\n{}", self.labels().join("\n")))
    }

    pub fn click_at(&self, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        self.window.dispatch_event(WindowEvent::PointerMoved { position });
        self.window.dispatch_event(WindowEvent::PointerPressed { position, button });
        self.wait(30);
        self.window.dispatch_event(WindowEvent::PointerReleased { position, button });
        self.wait(600); // so two clicks never count as a double click
    }

    pub fn hover(&self, x: f32, y: f32) {
        self.window.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
        self.wait(100);
    }

    pub fn click(&self, label: &str) {
        let (x, y) = centre(&self.get(label));
        self.click_at(x, y);
    }

    /// The first one, for a button that is also on the page behind.
    pub fn click_nth(&self, label: &str, n: usize) {
        let (x, y) = centre(&self.all(label)[n]);
        self.click_at(x, y);
    }

    pub fn drag(&self, from: (f32, f32), to: (f32, f32), halfway: impl FnOnce(&T)) {
        let button = PointerEventButton::Left;
        let at = |f: f32| LogicalPosition::new(from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
        self.window.dispatch_event(WindowEvent::PointerMoved { position: at(0.) });
        self.window.dispatch_event(WindowEvent::PointerPressed { position: at(0.), button });
        for i in 1..=10 {
            self.window.dispatch_event(WindowEvent::PointerMoved { position: at(i as f32 / 10.) });
            self.wait(10);
        }
        halfway(self);
        self.window.dispatch_event(WindowEvent::PointerReleased { position: at(1.), button });
        self.wait(600);
    }

    pub fn scroll(&self, x: f32, y: f32, by: f32) {
        let position = LogicalPosition::new(x, y);
        self.window.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0., delta_y: by });
        self.wait(400);
    }

    pub fn press(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.window.dispatch_event(WindowEvent::KeyReleased { text });
        self.wait(20);
    }

    pub fn key(&self, key: Key) {
        self.press(SharedString::from(char::from(key)));
        self.wait(50);
    }

    pub fn typing(&self, text: &str) {
        text.chars().for_each(|c| self.press(SharedString::from(c)));
    }

    /// Clicks a field, replaces its text.
    pub fn fill(&self, label: &str, text: &str) {
        self.click(label);
        self.window.dispatch_event(WindowEvent::KeyPressed { text: char::from(Key::Control).into() });
        self.press("a");
        self.window.dispatch_event(WindowEvent::KeyReleased { text: char::from(Key::Control).into() });
        self.key(Key::Delete);
        self.typing(text);
        assert_eq!(self.value(label), text, "typing in '{label}'");
    }

    pub fn value(&self, label: &str) -> String {
        self.get(label).accessible_value().unwrap_or_default().to_string()
    }

    /// Clicks something in the popup below (or above) a field. Elements in a
    /// popup only know their position inside that popup.
    pub fn click_in_popup(&self, field: &str, label: &str, popup_height: f32) {
        let f = self.get(field);
        let (at, size) = (f.absolute_position(), f.size());
        let below = at.y + size.height + 4.;
        let y = if below + popup_height + 4. > self.size.1 as f32 { at.y - popup_height - 4. } else { below };
        let inside = centre(&self.get(label));
        self.click_at(at.x + inside.0, y + inside.1);
    }

    /// Opens a dropdown and picks an option.
    pub fn choose(&self, label: &str, option: &str) {
        self.pick(label, option);
        assert_eq!(self.value(label), option, "choosing in '{label}'");
    }

    /// Same, for a choice that changes the labels themselves.
    pub fn pick(&self, label: &str, option: &str) {
        self.click(label);
        let options = ElementQuery::from_root(&self.ui)
            .match_accessible_role(AccessibleRole::ListItem)
            .find_all()
            .iter()
            .filter(|e| e.absolute_position().x == 4.)
            .count();
        self.click_in_popup(label, option, (options as f32 * 38.).min(304.) + 8.);
    }

    pub fn db<R: 'static>(&self, f: impl FnOnce(&db::Db) -> R + 'static) -> R {
        app::with(move |a| f(&a.db.lock())).unwrap()
    }
}

pub fn centre(e: &ElementHandle) -> (f32, f32) {
    let (p, s) = (e.absolute_position(), e.size());
    (p.x + s.width / 2., p.y + s.height / 2.)
}
