use std::collections::VecDeque;
use std::sync::mpsc::{RecvError, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::error::{error, error_for, UiError, UiErrorKind};
use crate::ids::{Revision, ViewId};

use luwe_sdk_controls::{ActionId, ControlId};
pub use luwe_sdk_controls::{ExtendedUserEventKind, ItemId, MenuOrigin, MenuTarget};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserEventKind {
    Activated,
    SelectionRequested {
        value: String,
    },
    SwitchRequested {
        desired: bool,
    },
    FieldEditRequested {
        value: String,
    },
    TextEditRequested {
        value: String,
    },
    CheckRequested {
        desired: bool,
    },
    SliderValueRequested {
        value: i32,
    },
    CollectionSelectionRequested {
        selected_item_ids: Vec<ItemId>,
        item_id: ItemId,
    },
    CollectionMenuRequested {
        origin: MenuOrigin,
        target: MenuTarget,
    },
}

/// Neutral user intention with stable view, control and action identifiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserEvent {
    pub view_id: ViewId,
    pub control_id: ControlId,
    pub action_id: ActionId,
    pub revision: Revision,
    pub kind: UserEventKind,
}

pub(crate) fn convert_legacy_kind(kind: luwe_sdk_controls::UserEventKind) -> UserEventKind {
    match kind {
        luwe_sdk_controls::UserEventKind::Activated => UserEventKind::Activated,
        luwe_sdk_controls::UserEventKind::SelectionRequested { value } => {
            UserEventKind::SelectionRequested { value }
        }
        luwe_sdk_controls::UserEventKind::SwitchRequested { desired } => {
            UserEventKind::SwitchRequested { desired }
        }
        luwe_sdk_controls::UserEventKind::FieldEditRequested { value } => {
            UserEventKind::FieldEditRequested { value }
        }
    }
}

pub(crate) fn convert_extended_kind(kind: ExtendedUserEventKind) -> UserEventKind {
    match kind {
        ExtendedUserEventKind::Existing(kind) => convert_legacy_kind(kind),
        ExtendedUserEventKind::TextEditRequested { value } => {
            UserEventKind::TextEditRequested { value }
        }
        ExtendedUserEventKind::CheckRequested { desired } => {
            UserEventKind::CheckRequested { desired }
        }
        ExtendedUserEventKind::SliderValueRequested { value } => {
            UserEventKind::SliderValueRequested { value }
        }
        ExtendedUserEventKind::CollectionSelectionRequested {
            selected_item_ids,
            item_id,
        } => UserEventKind::CollectionSelectionRequested {
            selected_item_ids,
            item_id,
        },
        ExtendedUserEventKind::CollectionMenuRequested { origin, target } => {
            UserEventKind::CollectionMenuRequested { origin, target }
        }
    }
}

pub(crate) trait StreamSource<T> {
    fn try_next(&self) -> Result<Option<T>, UiError>;
    fn next(&self) -> Result<Option<T>, UiError>;
    fn recv_timeout(&self, timeout: Duration) -> Result<Option<T>, UiError>;
}

/// Clonable neutral event stream. All clones observe the same items.
pub struct EventStream<T> {
    source: Arc<dyn StreamSource<T>>,
}

impl<T> Clone for EventStream<T> {
    fn clone(&self) -> Self {
        Self {
            source: Arc::clone(&self.source),
        }
    }
}

impl<T: 'static> EventStream<T> {
    pub(crate) fn new(source: Arc<dyn StreamSource<T>>) -> Self {
        Self { source }
    }

    /// Stream that is already terminal, used when subscribing to an invalid or
    /// closed scope.
    pub(crate) fn terminal(error: UiError) -> Self {
        let queue = EventQueue::new();
        queue.terminate(error);
        queue_stream(queue, None)
    }

    /// Blocks until the next item arrives or the stream reaches its terminal
    /// state. Terminal states repeat on every later call.
    pub fn next(&self) -> Result<Option<T>, UiError> {
        self.source.next()
    }

    pub fn try_next(&self) -> Result<Option<T>, UiError> {
        self.source.try_next()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Option<T>, UiError> {
        self.source.recv_timeout(timeout)
    }
}

struct QueueState<T> {
    items: VecDeque<T>,
    terminal: Option<UiError>,
}

/// Ordered queue with a sticky terminal error. Queued items are delivered
/// before a terminal error unless the terminal state cancels them.
pub(crate) struct EventQueue<T> {
    state: Mutex<QueueState<T>>,
    condvar: Condvar,
}

impl<T> EventQueue<T> {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(QueueState {
                items: VecDeque::new(),
                terminal: None,
            }),
            condvar: Condvar::new(),
        })
    }

    pub(crate) fn push(&self, item: T) {
        let mut state = self.lock();
        if state.terminal.is_some() {
            return;
        }
        state.items.push_back(item);
        drop(state);
        self.condvar.notify_all();
    }

    pub(crate) fn terminate(&self, error: UiError) {
        let mut state = self.lock();
        if state.terminal.is_none() {
            state.terminal = Some(error);
        }
        drop(state);
        self.condvar.notify_all();
    }

    pub(crate) fn terminate_cancelling(&self, error: UiError) {
        let mut state = self.lock();
        state.items.clear();
        if state.terminal.is_none() {
            state.terminal = Some(error);
        }
        drop(state);
        self.condvar.notify_all();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, QueueState<T>> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn pop_ready(&self) -> Result<Option<T>, UiError> {
        let mut state = self.lock();
        if let Some(item) = state.items.pop_front() {
            return Ok(Some(item));
        }
        match &state.terminal {
            Some(error) => Err(error.clone()),
            None => Ok(None),
        }
    }

    fn wait_for_change(&self, timeout: Option<Duration>) {
        let state = self.lock();
        if state.items.is_empty() && state.terminal.is_none() {
            match timeout {
                Some(timeout) => {
                    let _ = self.condvar.wait_timeout(state, timeout);
                }
                None => {
                    drop(self.condvar.wait(state));
                }
            }
        }
    }

    pub(crate) fn pending(&self) -> Vec<T>
    where
        T: Clone,
    {
        self.lock().items.iter().cloned().collect()
    }
}

struct QueueSource<T> {
    queue: Arc<EventQueue<T>>,
    pump: Option<Arc<dyn Fn()>>,
}

const PUMP_INTERVAL: Duration = Duration::from_millis(5);

impl<T> QueueSource<T> {
    fn pump(&self) {
        if let Some(pump) = &self.pump {
            pump();
        }
    }
}

impl<T> StreamSource<T> for QueueSource<T> {
    fn try_next(&self) -> Result<Option<T>, UiError> {
        self.pump();
        self.queue.pop_ready()
    }

    fn next(&self) -> Result<Option<T>, UiError> {
        loop {
            self.pump();
            if let Some(item) = self.queue.pop_ready()? {
                return Ok(Some(item));
            }
            if self.pump.is_some() {
                self.queue.wait_for_change(Some(PUMP_INTERVAL));
            } else {
                self.queue.wait_for_change(None);
            }
        }
    }

    fn recv_timeout(&self, timeout: Duration) -> Result<Option<T>, UiError> {
        let deadline = Instant::now() + timeout;
        loop {
            self.pump();
            if let Some(item) = self.queue.pop_ready()? {
                return Ok(Some(item));
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            let remaining = deadline - now;
            let wait = if self.pump.is_some() {
                remaining.min(PUMP_INTERVAL)
            } else {
                remaining
            };
            self.queue.wait_for_change(Some(wait));
        }
    }
}

pub(crate) fn queue_stream<T: 'static>(
    queue: Arc<EventQueue<T>>,
    pump: Option<Arc<dyn Fn()>>,
) -> EventStream<T> {
    EventStream::new(Arc::new(QueueSource { queue, pump }))
}

struct LegacyControlsSource {
    view_id: ViewId,
    control_id: Arc<Mutex<ControlId>>,
    stream: luwe_sdk_controls::EventStream,
    terminal: Mutex<Option<UiError>>,
}

impl LegacyControlsSource {
    fn map(&self, event: luwe_sdk_controls::UserEvent) -> UserEvent {
        let control_id = self
            .control_id
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        UserEvent {
            view_id: self.view_id,
            control_id,
            action_id: event.action_id,
            revision: event.model_revision,
            kind: convert_legacy_kind(event.kind),
        }
    }

    fn disconnected(&self) -> UiError {
        let mut terminal = self
            .terminal
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        terminal
            .get_or_insert_with(|| error("view_events", UiErrorKind::ViewClosed))
            .clone()
    }

    fn sticky_terminal(&self) -> Option<UiError> {
        self.terminal
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
}

impl StreamSource<UserEvent> for LegacyControlsSource {
    fn try_next(&self) -> Result<Option<UserEvent>, UiError> {
        if let Some(error) = self.sticky_terminal() {
            return Err(error);
        }
        match self.stream.try_recv() {
            Ok(event) => Ok(Some(self.map(event))),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(self.disconnected()),
        }
    }

    fn next(&self) -> Result<Option<UserEvent>, UiError> {
        if let Some(error) = self.sticky_terminal() {
            return Err(error);
        }
        match self.stream.recv() {
            Ok(event) => Ok(Some(self.map(event))),
            Err(RecvError) => Err(self.disconnected()),
        }
    }

    fn recv_timeout(&self, timeout: Duration) -> Result<Option<UserEvent>, UiError> {
        if let Some(error) = self.sticky_terminal() {
            return Err(error);
        }
        match self.stream.recv_timeout(timeout) {
            Ok(event) => Ok(Some(self.map(event))),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(self.disconnected()),
        }
    }
}

struct ExtendedControlsSource {
    view_id: ViewId,
    stream: luwe_sdk_controls::ExtendedEventStream,
    terminal: Mutex<Option<UiError>>,
}

impl ExtendedControlsSource {
    fn map(&self, event: luwe_sdk_controls::ExtendedUserEvent) -> UserEvent {
        UserEvent {
            view_id: self.view_id,
            control_id: event.control_id,
            action_id: event.action_id,
            revision: event.model_revision,
            kind: convert_extended_kind(event.kind),
        }
    }

    fn disconnected(&self) -> UiError {
        let mut terminal = self
            .terminal
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        terminal
            .get_or_insert_with(|| error("view_events", UiErrorKind::ViewClosed))
            .clone()
    }

    fn sticky_terminal(&self) -> Option<UiError> {
        self.terminal
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
}

impl StreamSource<UserEvent> for ExtendedControlsSource {
    fn try_next(&self) -> Result<Option<UserEvent>, UiError> {
        if let Some(error) = self.sticky_terminal() {
            return Err(error);
        }
        match self.stream.try_recv() {
            Ok(event) => Ok(Some(self.map(event))),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(self.disconnected()),
        }
    }

    fn next(&self) -> Result<Option<UserEvent>, UiError> {
        if let Some(error) = self.sticky_terminal() {
            return Err(error);
        }
        match self.stream.recv() {
            Ok(event) => Ok(Some(self.map(event))),
            Err(RecvError) => Err(self.disconnected()),
        }
    }

    fn recv_timeout(&self, timeout: Duration) -> Result<Option<UserEvent>, UiError> {
        if let Some(error) = self.sticky_terminal() {
            return Err(error);
        }
        match self.stream.recv_timeout(timeout) {
            Ok(event) => Ok(Some(self.map(event))),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(self.disconnected()),
        }
    }
}

pub(crate) fn legacy_controls_stream(
    view_id: ViewId,
    control_id: Arc<Mutex<ControlId>>,
    stream: luwe_sdk_controls::EventStream,
) -> EventStream<UserEvent> {
    EventStream::new(Arc::new(LegacyControlsSource {
        view_id,
        control_id,
        stream,
        terminal: Mutex::new(None),
    }))
}

pub(crate) fn extended_controls_stream(
    view_id: ViewId,
    stream: luwe_sdk_controls::ExtendedEventStream,
) -> EventStream<UserEvent> {
    EventStream::new(Arc::new(ExtendedControlsSource {
        view_id,
        stream,
        terminal: Mutex::new(None),
    }))
}

pub(crate) fn view_closed_event_error(view_id: ViewId) -> UiError {
    error_for(
        "view_events",
        &view_id.value.to_string(),
        UiErrorKind::ViewClosed,
    )
}
