//! winit delivers external file drops on X11 and Windows, but its Wayland
//! backend does not bind a data device. Handle file offers on the same display
//! as the editor, on a queue separate from winit's surface and input events.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::{
    collections::HashMap,
    ffi::OsString,
    io::{self, Read},
    os::{
        fd::AsFd,
        unix::{ffi::OsStringExt, net::UnixStream},
    },
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    backend::{Backend, ObjectId},
    delegate_noop, event_created_child,
    protocol::{
        wl_data_device as device, wl_data_device_manager as manager, wl_data_offer as offer,
        wl_registry, wl_seat, wl_surface::WlSurface,
    },
};

const URI_LIST: &str = "text/uri-list";
const MAX_OFFER_BYTES: usize = 1024 * 1024;

/// Owns the auxiliary Wayland queue and state for external file drops only.
pub struct FileDrop {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
}

/// Tracks seats, currently accepted offers and transfers pending completion.
struct State {
    surface: ObjectId,
    manager: Option<manager::WlDataDeviceManager>,
    seats: HashMap<u32, (wl_seat::WlSeat, Option<device::WlDataDevice>)>,
    drag: HashMap<ObjectId, offer::WlDataOffer>,
    transfers: Vec<Transfer>,
}

/// A nonblocking URI-list receive with bounded size and lifetime.
struct Transfer {
    offer: offer::WlDataOffer,
    stream: UnixStream,
    bytes: Vec<u8>,
    deadline: Instant,
}

impl FileDrop {
    /// Creates a drop receiver only for a native Wayland window.
    /// Borrows the existing display rather than opening a second connection.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = cc.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(window) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        // eframe owns the display and surface. The editor drops this queue
        // in on_exit, while both handles are still valid.
        // SAFETY: The handles refer to the live eframe Wayland display and
        // surface; the auxiliary queue must be dropped before their teardown.
        let (connection, surface) = unsafe {
            (
                Connection::from_backend(Backend::from_foreign_display(
                    display.display.as_ptr().cast(),
                )),
                ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()).ok()?,
            )
        };
        let queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        let state = State {
            surface,
            manager: None,
            seats: HashMap::new(),
            drag: HashMap::new(),
            transfers: Vec::new(),
        };
        if let Err(error) = connection.flush() {
            tracing::warn!(%error, "Wayland file drop initialization");
        }
        Some(Self {
            connection,
            queue,
            state,
        })
    }

    /// Dispatches pending events and collects completed file transfers without
    /// waiting for the compositor or sender to produce additional data.
    pub fn receive(&mut self) -> Result<Vec<PathBuf>, String> {
        self.queue
            .dispatch_pending(&mut self.state)
            .map_err(|error| error.to_string())?;
        let mut paths = Vec::new();
        let mut rejected = None;
        self.state.transfers.retain_mut(|transfer| {
            let result = if Instant::now() > transfer.deadline {
                Err("File drop timed out".into())
            } else {
                transfer.read()
            };
            // Keep incomplete transfers for the next UI iteration. Destroy
            // completed or rejected offers, finishing only completed receives.
            match result {
                Ok(false) => return true,
                Ok(true) => {
                    transfer.offer.finish();
                    match parse_uris(&transfer.bytes) {
                        Ok(files) => paths.extend(files),
                        Err(error) => rejected = Some(error),
                    }
                }
                Err(error) => rejected = Some(error),
            }
            transfer.offer.destroy();
            false
        });
        self.connection.flush().map_err(|error| error.to_string())?;
        rejected.map_or(Ok(paths), Err)
    }
}

impl Transfer {
    /// Returns true at EOF, false when the sender has not provided more data.
    fn read(&mut self) -> Result<bool, String> {
        let mut buffer = [0; 8192];
        loop {
            match self.stream.read(&mut buffer) {
                Ok(0) => return Ok(true),
                Ok(size) => {
                    if self.bytes.len() + size > MAX_OFFER_BYTES {
                        return Err("File drop list is too large".into());
                    }
                    self.bytes.extend_from_slice(&buffer[..size]);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(format!("Could not read dropped files: {error}")),
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => match interface.as_str() {
                // Manager and seat announcements may arrive in either order.
                // Attach a data device once both are known.
                "wl_data_device_manager" if version >= 3 => {
                    let manager: manager::WlDataDeviceManager = registry.bind(name, 3, qh, ());
                    for (seat, device) in state.seats.values_mut() {
                        *device = Some(manager.get_data_device(seat, qh, ()));
                    }
                    state.manager = Some(manager);
                }
                "wl_seat" if version >= 5 => {
                    let seat = registry.bind(name, 5, qh, ());
                    let device = state
                        .manager
                        .as_ref()
                        .map(|manager| manager.get_data_device(&seat, qh, ()));
                    state.seats.insert(name, (seat, device));
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                if let Some((seat, device)) = state.seats.remove(&name) {
                    if let Some(device) = device {
                        if let Some(offer) = state.drag.remove(&device.id()) {
                            offer.destroy();
                        }
                        device.release();
                    }
                    seat.release();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<device::WlDataDevice, ()> for State {
    event_created_child!(State, device::WlDataDevice, [
        0 => (offer::WlDataOffer, OfferData::default())
    ]);

    fn event(
        state: &mut Self,
        device: &device::WlDataDevice,
        event: device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            device::Event::Enter {
                serial,
                surface,
                id: Some(offer),
                ..
            } => {
                // Accept only URI offers directed at this editor surface.
                // Negotiate copy semantics so the sender retains its files.
                if state.surface == surface.id()
                    && offer
                        .data::<OfferData>()
                        .is_some_and(|data| data.uri.load(Relaxed))
                {
                    offer.accept(serial, Some(URI_LIST.into()));
                    offer.set_actions(manager::DndAction::Copy, manager::DndAction::Copy);
                    if let Some(previous) = state.drag.insert(device.id(), offer) {
                        previous.destroy();
                    }
                } else {
                    offer.accept(serial, None);
                    offer.destroy();
                }
            }
            device::Event::Leave => {
                if let Some(offer) = state.drag.remove(&device.id()) {
                    offer.destroy();
                }
            }
            device::Event::Drop => {
                if let Some(offer) = state.drag.remove(&device.id()) {
                    let copy = offer
                        .data::<OfferData>()
                        .is_some_and(|data| data.copy.load(Relaxed));
                    // Transfer through a nonblocking local stream rather than
                    // blocking the GUI thread while the sender writes the list.
                    match UnixStream::pair().and_then(|(read, write)| {
                        read.set_nonblocking(true)?;
                        Ok((read, write))
                    }) {
                        Ok((stream, write)) if copy => {
                            offer.receive(URI_LIST.into(), write.as_fd());
                            state.transfers.push(Transfer {
                                offer,
                                stream,
                                bytes: Vec::new(),
                                deadline: Instant::now() + Duration::from_secs(10),
                            });
                        }
                        _ => offer.destroy(),
                    }
                }
            }
            // Clipboard ownership and paste remain with eframe.
            device::Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
    }
}

/// Records the advertised MIME type and the negotiated copy action.
#[derive(Default)]
struct OfferData {
    uri: AtomicBool,
    copy: AtomicBool,
}

impl Dispatch<offer::WlDataOffer, OfferData> for State {
    fn event(
        _: &mut Self,
        _: &offer::WlDataOffer,
        event: offer::Event,
        data: &OfferData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            offer::Event::Offer { mime_type } if mime_type == URI_LIST => {
                data.uri.store(true, Relaxed)
            }
            offer::Event::Action { dnd_action } => {
                data.copy.store(
                    dnd_action == WEnum::Value(manager::DndAction::Copy),
                    Relaxed,
                );
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore manager::WlDataDeviceManager);
delegate_noop!(State: ignore wl_seat::WlSeat);

/// Parses local file URIs into native Unix paths, preserving percent-encoded
/// bytes and rejecting remote authorities, raw query/fragment markers and NULs.
fn parse_uris(bytes: &[u8]) -> Result<Vec<PathBuf>, String> {
    let list = std::str::from_utf8(bytes).map_err(|_| "Invalid file drop list")?;
    list.lines()
        .filter(|uri| !uri.is_empty() && !uri.starts_with('#'))
        .map(|uri| {
            let uri = uri
                .strip_prefix("file://")
                .ok_or("Drop local video files")?;
            let uri = uri
                .strip_prefix("localhost")
                .filter(|path| path.starts_with('/'))
                .unwrap_or(uri);
            if !uri.starts_with('/') || uri.starts_with("//") || uri.contains(['#', '?']) {
                return Err("Drop local video files".into());
            }
            // Decode only after checking URI structure: an encoded delimiter
            // belongs to the filename rather than URI syntax.
            let bytes = percent_encoding::percent_decode_str(uri).collect::<Vec<_>>();
            if bytes.contains(&0) {
                return Err("Invalid path in file drop".into());
            }
            Ok(PathBuf::from(OsString::from_vec(bytes)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_preserves_spaces_unicode_and_encoded_delimiters() {
        let uris =
            b"# comment\r\nfile:///tmp/Spool%20%C3%BC.MOV\r\nfile://localhost/tmp/A%2BB%23.mkv\r\n";
        assert_eq!(
            parse_uris(uris).unwrap(),
            [
                PathBuf::from("/tmp/Spool ü.MOV"),
                PathBuf::from("/tmp/A+B#.mkv")
            ]
        );
        assert!(parse_uris(b"file:///tmp/good.mp4\r\nhttps://host/remote.mov").is_err());
        assert!(parse_uris(b"file://host/share/a.mov").is_err());
        assert!(parse_uris(b"file:///tmp/%00.mov").is_err());
    }
}
