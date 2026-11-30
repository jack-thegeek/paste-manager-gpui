//! Reads an image off the X11 clipboard and re-encodes it as PNG.
//!
//! arboard asks only for `image/png` and decodes it as PNG; WeChat serves BMP
//! bytes under that name, so its images never arrived. Here the bytes are
//! sniffed with `image::load_from_memory` instead of trusting the target name.

use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

/// Mime targets worth asking for, in order.
const TARGETS: [&str; 2] = ["image/png", "image/bmp"];

pub struct ImageClip {
    conn: RustConnection,
    window: Window,
    clipboard: Atom,
    prop: Atom,
}

impl ImageClip {
    pub fn new() -> Option<Self> {
        let (conn, screen_num) = RustConnection::connect(None).ok()?;
        let screen = &conn.setup().roots[screen_num];
        let window = conn.generate_id().ok()?;
        conn.create_window(
            screen.root_depth,
            window,
            screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new(),
        )
        .ok()?;
        let atom = |name: &str| {
            conn.intern_atom(false, name.as_bytes())
                .ok()?
                .reply()
                .ok()
                .map(|r| r.atom)
        };
        let clipboard = atom("CLIPBOARD")?;
        let prop = atom("PASTE_MANAGER_IMAGE")?;
        Some(Self {
            conn,
            window,
            clipboard,
            prop,
        })
    }

    /// PNG bytes of the clipboard image, or `None` when there is none.
    pub fn read_png(&self) -> Option<Vec<u8>> {
        TARGETS.iter().find_map(|target| {
            let bytes = self.read_target(target)?;
            let decoded = image::load_from_memory(&bytes).ok()?.to_rgba8();
            let mut out = std::io::Cursor::new(Vec::new());
            decoded.write_to(&mut out, image::ImageFormat::Png).ok()?;
            Some(out.into_inner())
        })
    }

    /// All bytes the owner serves for `target`, following X11's INCR protocol
    /// for anything that does not fit in one property.
    fn read_target(&self, target: &str) -> Option<Vec<u8>> {
        let target = self.atom(target);
        self.conn
            .convert_selection(
                self.window,
                self.clipboard,
                target,
                self.prop,
                x11rb::CURRENT_TIME,
            )
            .ok()?;
        self.conn.flush().ok()?;

        let deadline = Instant::now() + Duration::from_millis(400);
        let mut incr = false;
        let mut bytes = Vec::new();
        loop {
            if Instant::now() > deadline {
                return None;
            }
            let Some(event) = self.conn.poll_for_event().ok()? else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            match event {
                x11rb::protocol::Event::SelectionNotify(e) => {
                    if e.property == x11rb::NONE {
                        return None;
                    }
                    let reply = self
                        .conn
                        .get_property(true, self.window, self.prop, AtomEnum::ANY, 0, u32::MAX / 4)
                        .ok()?
                        .reply()
                        .ok()?;
                    if reply.type_ == self.atom("INCR") {
                        incr = true;
                        self.conn.delete_property(self.window, self.prop).ok()?;
                        self.conn.flush().ok()?;
                    } else {
                        bytes.extend_from_slice(&reply.value);
                        return Some(bytes);
                    }
                }
                x11rb::protocol::Event::PropertyNotify(e) if incr && e.atom == self.prop => {
                    let reply = self
                        .conn
                        .get_property(true, self.window, self.prop, AtomEnum::ANY, 0, u32::MAX / 4)
                        .ok()?
                        .reply()
                        .ok()?;
                    if reply.value_len == 0 {
                        return Some(bytes);
                    }
                    bytes.extend_from_slice(&reply.value);
                    self.conn.delete_property(self.window, self.prop).ok()?;
                    self.conn.flush().ok()?;
                }
                _ => {}
            }
        }
    }

    fn atom(&self, name: &str) -> Atom {
        self.conn
            .intern_atom(false, name.as_bytes())
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
            .unwrap_or(x11rb::NONE)
    }
}
