//! Linux session idle inhibition for embedded playback.
//!
//! The pinned libmpv fork renders through the gpu-next host context, whose
//! `host_control` answers `VO_NOTIMPL` to `VOCTRL_KILL_SCREENSAVER`: embedded
//! playback therefore never reaches mpv's own screensaver handling. The
//! application owns inhibition instead, mirroring mpv's `playback_active`
//! semantics (inhibit only while a file is loaded and unpaused).
//!
//! Wayland binds `zwp_idle_inhibit_manager_v1` once per display connection and
//! creates/destroys per-surface inhibitors on the presentation surface; X11
//! suspends the screensaver on a private connection (suspension is
//! per-connection and lifts automatically if the process dies). Both are driven
//! by the same desired/surface reconciliation in [`IdleInhibit`].
//!
//! Handle lifetime contract: the caller transfers native display and window
//! owners ([`std::any::Any`] clones) into this struct for as long as a binding
//! exists, so the raw handles passed to the platform layer cannot dangle.
//! Soundness rests on that owner retention alone: it is required regardless
//! of whether the backend offers liveness tracking for the adopted objects —
//! nothing here detects the owner destroying the surface, and teardown sends
//! explicit protocol `destroy` requests because dropping our backend never
//! disconnects the borrowed display.

use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

use crate::Error;

static WAYLAND_REGISTRY_INITS: AtomicU64 = AtomicU64::new(0);

/// Cumulative Wayland `wl_registry` initializations attempted by [`IdleInhibit`].
pub fn wayland_registry_inits() -> u64 {
    WAYLAND_REGISTRY_INITS.load(Ordering::Relaxed)
}

/// Opaque owner keeping a native display or window object alive.
type Owner = Arc<dyn Any + Send + Sync>;

/// A bound inhibitor plus the owners that keep its raw handles valid.
///
/// `_bound` is an opaque RAII guard: dropping it performs the protocol
/// teardown (Wayland `zwp_idle_inhibitor_v1.destroy`, X11 resume) on a
/// best-effort basis — teardown requests are queued and flushed, while the
/// cached display session (if any) outlives `Active` via struct field order.
struct Active {
    _bound: Box<dyn Any + Send>,
    _display: Owner,
    _window: Owner,
}

enum SessionError {
    /// Transient failure (such as outbound socket `WouldBlock`): keep the
    /// cached display session so retrying does not allocate another `wl_registry`.
    Transient(Error),
    /// The bound protocol global was removed or the display connection failed
    /// fatally: retire this display session and stop retrying until `display_changed`.
    Terminal(Error),
}

trait DisplaySession: Send {
    /// Services non-blocking protocol events (such as `wl_registry.global_remove`)
    /// and returns `false` if the bound manager is no longer usable.
    fn poll(&mut self) -> Result<(), Error> {
        Ok(())
    }

    fn acquire(
        &mut self,
        surface: RawWindowHandle,
        token: u64,
    ) -> Result<Box<dyn Any + Send>, SessionError>;
}

/// Selects how [`IdleInhibit`] binds a platform inhibitor.
enum Binder {
    Native,
    #[cfg(test)]
    Recording(Arc<std::sync::Mutex<RecordingState>>),
}

/// Reconciles the desired inhibition state with the registered display and
/// presentation surface. All methods are idempotent; callers may invoke them
/// on every projection update.
pub struct IdleInhibit {
    /// Declared first so any bound per-surface inhibitor sends its `destroy`
    /// request before `session` tears down the manager/queue or `display` and
    /// `surfaces` drop the native handle owners.
    active: Option<Active>,
    /// Cached per-display manager session, dropped after `active` and before
    /// `display`'s `Owner` releases the borrowed native display connection.
    session: Option<Box<dyn DisplaySession>>,
    binder: Binder,
    desired: bool,
    /// Set once the compositor or server reports the mechanism absent, removes
    /// the bound manager global, or suffers a fatal display error; avoids
    /// re-attempting `wl_registry` initialization until `display_changed`.
    unsupported: bool,
    display: Option<(RawDisplayHandle, Owner)>,
    surfaces: Vec<SurfaceSlot>,
    selected: Option<u64>,
    /// Last bind failure, for diagnostics and the native regression report.
    last_error: Option<String>,
    next_token: u64,
}

struct SurfaceSlot {
    token: u64,
    handle: RawWindowHandle,
    owner: Owner,
}

// SAFETY: the raw display/window handles are only ever read to pass their
// pointers to thread-safe libwayland/Xlib calls; the owners that keep the
// pointed-to objects alive are `Send + Sync`, and every mutation of this
// struct happens under the caller's lock.
unsafe impl Send for IdleInhibit {}

impl IdleInhibit {
    pub const fn new() -> Self {
        Self {
            active: None,
            session: None,
            binder: Binder::Native,
            desired: false,
            unsupported: false,
            display: None,
            surfaces: Vec::new(),
            selected: None,
            last_error: None,
            next_token: 0,
        }
    }

    /// Takes ownership of the display at compositor creation.
    ///
    /// Replacing the display tears down any active inhibitor first, then the
    /// cached display session, and invalidates surfaces/selection registered
    /// against the previous display so handles from two connections can never
    /// be mixed. `desired` and monotonic surface tokens survive so stale drops
    /// from the old display remain harmless no-ops.
    pub fn display_changed<D>(&mut self, display: D)
    where
        D: HasDisplayHandle + Send + Sync + 'static,
    {
        self.active = None;
        self.session = None;
        self.surfaces.clear();
        self.selected = None;
        let handle = display.display_handle().ok().map(|handle| handle.as_raw());
        self.display = handle.map(|handle| (handle, Arc::new(display) as Owner));
        self.unsupported = false;
        self.last_error = None;
    }

    /// Registers a native surface without changing presentation ownership.
    /// The returned token must be selected explicitly and dropped on teardown.
    pub fn register_surface<W>(&mut self, window: W) -> u64
    where
        W: HasWindowHandle + Send + Sync + 'static,
    {
        self.next_token += 1;
        let token = self.next_token;
        let handle = window.window_handle().ok().map(|handle| handle.as_raw());
        if let Some(handle) = handle {
            self.surfaces.push(SurfaceSlot {
                token,
                handle,
                owner: Arc::new(window),
            });
        }
        token
    }

    /// Binds inhibition to the selected presentation surface, including an
    /// older still-live surface when returning from picture-in-picture.
    pub fn select_surface(&mut self, token: Option<u64>) {
        if self.selected == token {
            return;
        }
        self.active = None;
        self.selected = token;
        self.sync();
    }

    /// Drops the registration for a destroyed surface. A stale drop (the
    /// compositor creates the replacement surface before dropping the old one)
    /// must not clear the newer registration or its binding.
    pub fn surface_dropped(&mut self, token: u64) {
        self.surfaces.retain(|slot| slot.token != token);
        if self.selected == Some(token) {
            self.selected = None;
            self.active = None;
        }
    }

    /// Drives the desired state from the playback projection. Acquires on the
    /// rising edge, releases on the falling edge, and services pending protocol
    /// notifications on steady calls.
    pub fn set_desired(&mut self, desired: bool) {
        self.desired = desired;
        self.sync();
    }

    /// Releases any binding, tears down the cached display session, and forgets
    /// all registered handles. Used at compositor teardown; `desired` is
    /// preserved so a later compositor can re-acquire without re-assertion.
    pub fn shutdown(&mut self) {
        self.active = None;
        self.session = None;
        self.surfaces.clear();
        self.selected = None;
        self.display = None;
        self.unsupported = false;
        self.last_error = None;
    }

    /// Whether a platform inhibitor is currently bound.
    pub fn inhibited(&self) -> bool {
        self.active.is_some()
    }

    /// Whether inhibition is currently requested by the session.
    pub fn desired(&self) -> bool {
        self.desired
    }

    /// The most recent bind failure, cleared on the next successful bind.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    fn poll_session(&mut self) -> bool {
        let Some(session) = self.session.as_mut() else {
            return true;
        };
        if let Err(error) = session.poll() {
            // Drop active inhibitor before retiring the session whose manager created it.
            self.active = None;
            self.session = None;
            self.unsupported = true;
            self.last_error = Some(error.to_string());
            return false;
        }
        true
    }

    fn sync(&mut self) {
        if !self.poll_session() {
            return;
        }
        if !self.desired || self.unsupported {
            self.active = None;
            return;
        }
        if self.active.is_some() {
            return;
        }
        let Some((display, display_owner)) = self.display.clone() else {
            return;
        };
        let Some(surface_index) = self
            .surfaces
            .iter()
            .position(|slot| Some(slot.token) == self.selected)
        else {
            return;
        };
        let surface_token = self.surfaces[surface_index].token;
        let surface_handle = self.surfaces[surface_index].handle;
        let surface_owner = Arc::clone(&self.surfaces[surface_index].owner);

        if self.session.is_none() {
            let opened = match &self.binder {
                Binder::Native => open_native_session(display, Arc::clone(&display_owner)),
                #[cfg(test)]
                Binder::Recording(state) => open_recording_session(Arc::clone(state)),
            };
            match opened {
                Ok(Some(session)) => {
                    self.session = Some(session);
                }
                Ok(None) => {
                    self.unsupported = true;
                    self.last_error = None;
                    return;
                }
                Err(SessionError::Transient(error)) => {
                    self.last_error = Some(error.to_string());
                    return;
                }
                Err(SessionError::Terminal(error)) => {
                    self.unsupported = true;
                    self.last_error = Some(error.to_string());
                    return;
                }
            }
        }

        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.acquire(surface_handle, surface_token) {
            Ok(bound) => {
                self.last_error = None;
                self.active = Some(Active {
                    _bound: bound,
                    _display: display_owner,
                    _window: surface_owner,
                });
            }
            Err(SessionError::Transient(error)) => {
                self.last_error = Some(error.to_string());
            }
            Err(SessionError::Terminal(error)) => {
                self.session = None;
                self.unsupported = true;
                self.last_error = Some(error.to_string());
            }
        }
    }
}

impl Default for IdleInhibit {
    fn default() -> Self {
        Self::new()
    }
}

fn open_native_session(
    display: RawDisplayHandle,
    display_owner: Owner,
) -> Result<Option<Box<dyn DisplaySession>>, SessionError> {
    match display {
        RawDisplayHandle::Wayland(display) => {
            // SAFETY: `display_owner` is moved into `wayland::Session` and
            // dropped last, keeping the real libwayland `wl_display` from
            // winit's `client_system` backend valid for the session's lifetime.
            unsafe { wayland::Session::new(display.display.as_ptr().cast(), display_owner) }
                .map(|session| session.map(|session| Box::new(session) as Box<dyn DisplaySession>))
        }
        RawDisplayHandle::Xcb(_) | RawDisplayHandle::Xlib(_) => x11::Session::new()
            .map(|session| session.map(|session| Box::new(session) as Box<dyn DisplaySession>)),
        _ => Ok(None),
    }
}

#[cfg(target_os = "linux")]
mod wayland {
    use std::any::Any;
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;

    use raw_window_handle::RawWindowHandle;
    use wayland_client::backend::{Backend, ObjectId, WaylandError};
    use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::protocol::wl_surface::WlSurface;
    use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
    use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
    use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;

    use super::{DisplaySession, Error, Owner, SessionError, WAYLAND_REGISTRY_INITS};

    /// Private queue state tracking whether the compositor removed the bound
    /// `zwp_idle_inhibit_manager_v1` global while the display stays open.
    struct State {
        manager_name: Option<u32>,
        manager_removed: bool,
    }

    impl Dispatch<WlRegistry, GlobalListContents> for State {
        fn event(
            state: &mut Self,
            _: &WlRegistry,
            event: <WlRegistry as Proxy>::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::GlobalRemove { name } = event {
                if state.manager_name == Some(name) {
                    state.manager_removed = true;
                }
            }
        }
    }

    impl Dispatch<ZwpIdleInhibitManagerV1, ()> for State {
        fn event(
            _: &mut Self,
            _: &ZwpIdleInhibitManagerV1,
            _: <ZwpIdleInhibitManagerV1 as Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ZwpIdleInhibitorV1, ()> for State {
        fn event(
            _: &mut Self,
            _: &ZwpIdleInhibitorV1,
            _: <ZwpIdleInhibitorV1 as Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    struct BoundInhibitor {
        inhibitor: ZwpIdleInhibitorV1,
        connection: Connection,
    }

    impl Drop for BoundInhibitor {
        fn drop(&mut self) {
            self.inhibitor.destroy();
            let _ = self.connection.flush();
        }
    }

    /// Cached Wayland `zwp_idle_inhibit_manager_v1` bound once per display.
    ///
    /// Field order matters: `manager` and `globals` send teardown requests on
    /// `connection`/`queue` before `_display` releases the foreign `wl_display`.
    pub struct Session {
        manager: ZwpIdleInhibitManagerV1,
        globals: Option<GlobalList>,
        state: State,
        queue: EventQueue<State>,
        connection: Connection,
        _display: Owner,
    }

    impl Session {
        /// Initializes one `wl_registry` on the foreign display and binds
        /// `zwp_idle_inhibit_manager_v1` for reuse across pause/resume, reopen,
        /// and PiP surface transitions.
        ///
        /// # Safety
        /// `display` must be a live libwayland `wl_display` kept valid by
        /// `display_owner` for the lifetime of the returned session.
        pub unsafe fn new(
            display: *mut c_void,
            display_owner: Owner,
        ) -> Result<Option<Self>, SessionError> {
            // SAFETY: `display_owner` retains the live `wl_display` and is
            // stored as the final field of `Session`.
            let backend = unsafe { Backend::from_foreign_display(display.cast()) };
            let connection = Connection::from_backend(backend);
            // Count before `registry_queue_init`: it sends `wl_display.get_registry`
            // prior to its fallible initial roundtrip.
            WAYLAND_REGISTRY_INITS.fetch_add(1, Ordering::Relaxed);
            #[expect(
                clippy::disallowed_methods,
                reason = "sole per-display Wayland global initialization; reused across all inhibitor transitions"
            )]
            let (globals, mut queue) =
                registry_queue_init::<State>(&connection).map_err(|error| {
                    SessionError::Terminal(Error::from(format!(
                        "Wayland registry roundtrip failed: {error}"
                    )))
                })?;
            let mut state = State {
                manager_name: None,
                manager_removed: false,
            };
            let _ = queue.dispatch_pending(&mut state);

            let interface = ZwpIdleInhibitManagerV1::interface().name;
            let found = globals.contents().with_list(|list| {
                list.iter()
                    .find(|global| global.interface == interface)
                    .map(|global| (global.name, global.version))
            });
            let Some((manager_name, version)) = found else {
                globals.destroy();
                let _ = connection.flush();
                return Ok(None);
            };
            if version < 1 {
                globals.destroy();
                let _ = connection.flush();
                return Err(SessionError::Terminal(Error::from(
                    "idle-inhibit bind: unsupported version",
                )));
            }
            state.manager_name = Some(manager_name);
            let manager: ZwpIdleInhibitManagerV1 =
                globals
                    .registry()
                    .bind(manager_name, 1, &queue.handle(), ());

            match connection.flush() {
                Ok(()) => {}
                Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => {
                    manager.destroy();
                    globals.destroy();
                    let _ = connection.flush();
                    return Err(SessionError::Terminal(Error::from(format!(
                        "Wayland manager flush failed: {error}"
                    ))));
                }
            }

            Ok(Some(Self {
                manager,
                globals: Some(globals),
                state,
                queue,
                connection,
                _display: display_owner,
            }))
        }

        fn drain_pending(&mut self) -> Result<(), Error> {
            match self.connection.flush() {
                Ok(()) => {}
                Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => {
                    return Err(Error::from(format!(
                        "Wayland idle queue flush failed: {error}"
                    )))
                }
            }
            self.queue
                .dispatch_pending(&mut self.state)
                .map_err(|error| {
                    Error::from(format!("Wayland idle queue dispatch failed: {error}"))
                })?;
            if self.state.manager_removed {
                return Err(Error::from(
                    "Wayland zwp_idle_inhibit_manager_v1 global was removed",
                ));
            }
            Ok(())
        }
    }

    impl DisplaySession for Session {
        fn poll(&mut self) -> Result<(), Error> {
            self.drain_pending()
        }

        fn acquire(
            &mut self,
            surface: RawWindowHandle,
            _token: u64,
        ) -> Result<Box<dyn Any + Send>, SessionError> {
            self.drain_pending().map_err(SessionError::Terminal)?;
            let RawWindowHandle::Wayland(surface) = surface else {
                return Err(SessionError::Terminal(Error::from(
                    "Wayland display with a non-Wayland surface",
                )));
            };
            // SAFETY: `IdleInhibit` retains the surface owner inside `Active`
            // until `BoundInhibitor` is dropped, and `from_ptr` verifies the
            // libwayland proxy's interface matches `wl_surface`.
            let surface = unsafe {
                ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast())
                    .and_then(|id| WlSurface::from_id(&self.connection, id))
                    .map_err(|_| {
                        SessionError::Terminal(Error::from("surface handle is not a wl_surface"))
                    })?
            };
            let inhibitor = self
                .manager
                .create_inhibitor(&surface, &self.queue.handle(), ());
            match self.connection.flush() {
                // `WouldBlock` leaves the serialized `create_inhibitor` request
                // queued in `wayland-backend`; retain the bound guard and flush
                // remaining bytes on subsequent ticks rather than churning
                // create/destroy pairs under backpressure.
                Ok(()) => Ok(Box::new(BoundInhibitor {
                    inhibitor,
                    connection: self.connection.clone(),
                })),
                Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    Ok(Box::new(BoundInhibitor {
                        inhibitor,
                        connection: self.connection.clone(),
                    }))
                }
                Err(error) => {
                    inhibitor.destroy();
                    Err(SessionError::Terminal(Error::from(format!(
                        "Wayland flush failed: {error}"
                    ))))
                }
            }
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            let _ = self.queue.dispatch_pending(&mut self.state);
            self.manager.destroy();
            if let Some(globals) = self.globals.take() {
                globals.destroy();
            }
            let _ = self.connection.flush();
        }
    }
}

mod x11 {
    use std::any::Any;

    use raw_window_handle::RawWindowHandle;
    use x11rb::connection::Connection;
    use x11rb::errors::ConnectionError;
    use x11rb::protocol::screensaver;
    use x11rb::rust_connection::RustConnection;

    use super::{DisplaySession, Error, SessionError};

    /// Verified XScreenSaver capability on `$DISPLAY`; each active inhibition
    /// holds a private X11 connection so process exit lifts suspension.
    pub struct Session;

    impl Session {
        pub fn new() -> Result<Option<Self>, SessionError> {
            let (connection, _) = x11rb::connect(None)
                .map_err(|error| SessionError::Transient(Error::from(error.to_string())))?;
            let version = match screensaver::query_version(&connection, 1, 1) {
                Ok(cookie) => match cookie.reply() {
                    Ok(reply) => reply,
                    Err(_) => {
                        return Err(SessionError::Transient(Error::from(
                            "XScreenSaver version query failed",
                        )))
                    }
                },
                Err(ConnectionError::UnsupportedExtension) => return Ok(None),
                Err(error) => return Err(SessionError::Transient(Error::from(error.to_string()))),
            };
            if version.server_major_version < 1
                || (version.server_major_version == 1 && version.server_minor_version < 1)
            {
                return Ok(None);
            }
            Ok(Some(Self))
        }
    }

    impl DisplaySession for Session {
        fn acquire(
            &mut self,
            _surface: RawWindowHandle,
            _token: u64,
        ) -> Result<Box<dyn Any + Send>, SessionError> {
            let (connection, _) = x11rb::connect(None)
                .map_err(|error| SessionError::Transient(Error::from(error.to_string())))?;
            let inhibitor = Inhibitor { connection };
            inhibitor.suspend(1).map_err(SessionError::Transient)?;
            Ok(Box::new(inhibitor))
        }
    }

    struct Inhibitor {
        connection: RustConnection,
    }

    impl Inhibitor {
        fn suspend(&self, suspend: u32) -> Result<(), Error> {
            screensaver::suspend(&self.connection, suspend)
                .map_err(|error| Error::from(error.to_string()))?
                .check()
                .map_err(|error| Error::from(error.to_string()))?;
            self.connection
                .flush()
                .map_err(|error| Error::from(error.to_string()))
        }
    }

    impl Drop for Inhibitor {
        /// Lifts the suspension best-effort; closing the connection would
        /// release it anyway.
        fn drop(&mut self) {
            let _ = self.suspend(0);
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    SessionOpened(usize),
    SessionClosed(usize),
    Acquired(usize, u64),
    Released(usize, u64),
}

#[cfg(test)]
#[derive(Default)]
struct RecordingState {
    events: Vec<Event>,
    next_session: usize,
    fail_next_acquire_transient: bool,
    fail_next_acquire_terminal: bool,
    remove_manager: bool,
}

#[cfg(test)]
struct RecordedSession {
    id: usize,
    state: Arc<std::sync::Mutex<RecordingState>>,
}

#[cfg(test)]
impl DisplaySession for RecordedSession {
    fn poll(&mut self) -> Result<(), Error> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.remove_manager {
            guard.remove_manager = false;
            return Err(Error::from("manager global removed"));
        }
        Ok(())
    }

    fn acquire(
        &mut self,
        _surface: RawWindowHandle,
        token: u64,
    ) -> Result<Box<dyn Any + Send>, SessionError> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.fail_next_acquire_transient {
            guard.fail_next_acquire_transient = false;
            return Err(SessionError::Transient(Error::from("would block")));
        }
        if guard.fail_next_acquire_terminal {
            guard.fail_next_acquire_terminal = false;
            return Err(SessionError::Terminal(Error::from("display disconnected")));
        }
        guard.events.push(Event::Acquired(self.id, token));
        Ok(Box::new(RecordedBound {
            session_id: self.id,
            token,
            state: Arc::clone(&self.state),
        }))
    }
}

#[cfg(test)]
impl Drop for RecordedSession {
    fn drop(&mut self) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .events
            .push(Event::SessionClosed(self.id));
    }
}

#[cfg(test)]
struct RecordedBound {
    session_id: usize,
    token: u64,
    state: Arc<std::sync::Mutex<RecordingState>>,
}

#[cfg(test)]
impl Drop for RecordedBound {
    fn drop(&mut self) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .events
            .push(Event::Released(self.session_id, self.token));
    }
}

#[cfg(test)]
fn open_recording_session(
    state: Arc<std::sync::Mutex<RecordingState>>,
) -> Result<Option<Box<dyn DisplaySession>>, SessionError> {
    let id = {
        let mut guard = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.next_session += 1;
        let id = guard.next_session;
        guard.events.push(Event::SessionOpened(id));
        id
    };
    Ok(Some(Box::new(RecordedSession { id, state })))
}

#[cfg(test)]
impl IdleInhibit {
    /// A controller whose binder records session and surface acquire/release
    /// events without touching a native display server.
    fn recording(state: Arc<std::sync::Mutex<RecordingState>>) -> Self {
        Self {
            binder: Binder::Recording(state),
            ..Self::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raw_window_handle::{
        DisplayHandle, HandleError, RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle,
        WaylandWindowHandle, WindowHandle,
    };
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::Mutex;

    struct FakeWindow(u8);

    impl HasWindowHandle for FakeWindow {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let handle = WaylandWindowHandle::new(
                NonNull::new((&raw const self.0).cast_mut().cast::<c_void>()).unwrap(),
            );
            // SAFETY: the sentinel pointer is never dereferenced by the
            // recording binder; it only distinguishes handle identity.
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Wayland(handle)) })
        }
    }

    #[derive(Clone)]
    struct FakeDisplay(u8);

    impl HasDisplayHandle for FakeDisplay {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            let handle = WaylandDisplayHandle::new(
                NonNull::new((&raw const self.0).cast_mut().cast::<c_void>()).unwrap(),
            );
            // SAFETY: see FakeWindow.
            Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Wayland(handle)) })
        }
    }

    fn state() -> Arc<Mutex<RecordingState>> {
        Arc::new(Mutex::new(RecordingState::default()))
    }

    fn taken(state: &Arc<Mutex<RecordingState>>) -> Vec<Event> {
        std::mem::take(
            &mut state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .events,
        )
    }

    #[test]
    fn reuses_one_display_session_across_pause_reopen_and_pip_handoffs() {
        let state = state();
        let mut inhibit = IdleInhibit::recording(Arc::clone(&state));
        inhibit.display_changed(FakeDisplay(1));
        let main = inhibit.register_surface(FakeWindow(1));
        inhibit.select_surface(Some(main));

        // Lazily opens session 1 on the rising edge and ignores duplicate true.
        inhibit.set_desired(true);
        inhibit.set_desired(true);
        assert!(inhibit.inhibited());
        assert_eq!(
            taken(&state),
            [Event::SessionOpened(1), Event::Acquired(1, main)]
        );

        // Pause releases the surface inhibitor while keeping session 1 cached.
        inhibit.set_desired(false);
        assert!(!inhibit.inhibited());
        assert_eq!(taken(&state), [Event::Released(1, main)]);

        // Unpause re-acquires on session 1 without another registry roundtrip.
        inhibit.set_desired(true);
        assert_eq!(taken(&state), [Event::Acquired(1, main)]);

        // PiP transfer and return reuse session 1.
        let pip = inhibit.register_surface(FakeWindow(2));
        inhibit.select_surface(Some(pip));
        inhibit.select_surface(Some(main));
        inhibit.surface_dropped(pip);
        assert_eq!(
            taken(&state),
            [
                Event::Released(1, main),
                Event::Acquired(1, pip),
                Event::Released(1, pip),
                Event::Acquired(1, main),
            ]
        );

        // Last-window close into Background Residency and reopen still reuse session 1.
        inhibit.surface_dropped(main);
        let reopened = inhibit.register_surface(FakeWindow(3));
        inhibit.select_surface(Some(reopened));
        assert_eq!(
            taken(&state),
            [Event::Released(1, main), Event::Acquired(1, reopened)]
        );
    }

    #[test]
    fn binds_when_surface_arrives_after_desired() {
        let state = state();
        let mut inhibit = IdleInhibit::recording(Arc::clone(&state));
        inhibit.display_changed(FakeDisplay(1));
        inhibit.set_desired(true);
        assert!(!inhibit.inhibited());
        assert_eq!(taken(&state), []);

        let token = inhibit.register_surface(FakeWindow(1));
        inhibit.select_surface(Some(token));
        assert!(inhibit.inhibited());
        assert_eq!(
            taken(&state),
            [Event::SessionOpened(1), Event::Acquired(1, token)]
        );
    }

    #[test]
    fn stale_surface_drop_keeps_the_newer_binding() {
        let state = state();
        let mut inhibit = IdleInhibit::recording(Arc::clone(&state));
        inhibit.display_changed(FakeDisplay(1));
        let old = inhibit.register_surface(FakeWindow(1));
        inhibit.select_surface(Some(old));
        inhibit.set_desired(true);
        taken(&state);

        let new = inhibit.register_surface(FakeWindow(2));
        inhibit.select_surface(Some(new));
        assert_eq!(
            taken(&state),
            [Event::Released(1, old), Event::Acquired(1, new)]
        );
        inhibit.surface_dropped(old);
        assert!(inhibit.inhibited());
        assert_eq!(taken(&state), []);

        inhibit.surface_dropped(new);
        assert!(!inhibit.inhibited());
        assert_eq!(taken(&state), [Event::Released(1, new)]);
    }

    #[test]
    fn display_replacement_releases_inhibitor_before_session_and_rejects_old_surfaces() {
        let state = state();
        let mut inhibit = IdleInhibit::recording(Arc::clone(&state));
        inhibit.display_changed(FakeDisplay(1));
        let surface_a = inhibit.register_surface(FakeWindow(1));
        inhibit.select_surface(Some(surface_a));
        inhibit.set_desired(true);
        taken(&state);

        // Replacing the display tears down surface_a's inhibitor BEFORE closing
        // session 1, and never pairs session 2 with surface_a.
        inhibit.display_changed(FakeDisplay(2));
        assert!(!inhibit.inhibited());
        assert_eq!(
            taken(&state),
            [Event::Released(1, surface_a), Event::SessionClosed(1)]
        );

        let surface_b = inhibit.register_surface(FakeWindow(2));
        inhibit.select_surface(Some(surface_b));
        assert!(inhibit.inhibited());
        assert_eq!(
            taken(&state),
            [Event::SessionOpened(2), Event::Acquired(2, surface_b)]
        );

        // A late drop of display 1's surface cannot disturb display 2's binding.
        inhibit.surface_dropped(surface_a);
        assert!(inhibit.inhibited());
        assert_eq!(taken(&state), []);
    }

    #[test]
    fn transient_flush_error_retains_session_for_retry_without_new_registry() {
        let state = state();
        state.lock().unwrap().fail_next_acquire_transient = true;
        let mut inhibit = IdleInhibit::recording(Arc::clone(&state));
        inhibit.display_changed(FakeDisplay(1));
        let token = inhibit.register_surface(FakeWindow(1));
        inhibit.select_surface(Some(token));

        inhibit.set_desired(true);
        assert!(!inhibit.inhibited());
        assert_eq!(inhibit.last_error(), Some("would block"));
        assert_eq!(taken(&state), [Event::SessionOpened(1)]);

        // Next projection retries on the same cached session 1.
        inhibit.set_desired(true);
        assert!(inhibit.inhibited());
        assert_eq!(inhibit.last_error(), None);
        assert_eq!(taken(&state), [Event::Acquired(1, token)]);
    }

    #[test]
    fn manager_removal_releases_active_inhibitor_and_stops_retrying_until_display_changes() {
        let state = state();
        let mut inhibit = IdleInhibit::recording(Arc::clone(&state));
        inhibit.display_changed(FakeDisplay(1));
        let token = inhibit.register_surface(FakeWindow(1));
        inhibit.select_surface(Some(token));
        inhibit.set_desired(true);
        taken(&state);

        state.lock().unwrap().remove_manager = true;
        inhibit.set_desired(true);
        assert!(!inhibit.inhibited());
        assert_eq!(inhibit.last_error(), Some("manager global removed"));
        assert_eq!(
            taken(&state),
            [Event::Released(1, token), Event::SessionClosed(1)]
        );

        // Further projections on the same display do not allocate new sessions.
        inhibit.set_desired(true);
        assert_eq!(taken(&state), []);
    }

    #[test]
    fn shutdown_releases_inhibitor_before_closing_session() {
        let state = state();
        let mut inhibit = IdleInhibit::recording(Arc::clone(&state));
        inhibit.display_changed(FakeDisplay(1));
        let token = inhibit.register_surface(FakeWindow(1));
        inhibit.select_surface(Some(token));
        inhibit.set_desired(true);
        taken(&state);

        inhibit.shutdown();
        assert!(!inhibit.inhibited());
        assert_eq!(
            taken(&state),
            [Event::Released(1, token), Event::SessionClosed(1)]
        );

        inhibit.set_desired(true);
        assert!(!inhibit.inhibited());
        assert_eq!(taken(&state), []);
    }

    #[test]
    fn selected_surface_loss_does_not_fall_back_to_another_live_surface() {
        let state = state();
        let mut inhibit = IdleInhibit::recording(Arc::clone(&state));
        inhibit.display_changed(FakeDisplay(1));
        let main = inhibit.register_surface(FakeWindow(1));
        let pip = inhibit.register_surface(FakeWindow(2));
        inhibit.select_surface(Some(pip));
        inhibit.set_desired(true);
        taken(&state);

        inhibit.surface_dropped(pip);
        inhibit.set_desired(true);
        assert!(!inhibit.inhibited());
        assert_eq!(taken(&state), [Event::Released(1, pip)]);

        inhibit.select_surface(Some(main));
        assert!(inhibit.inhibited());
        assert_eq!(taken(&state), [Event::Acquired(1, main)]);
    }
}
